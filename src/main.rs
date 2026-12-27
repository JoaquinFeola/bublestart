#![cfg_attr(not(test), windows_subsystem = "windows")]

mod actualizacion;
mod avance;
mod ayudante;
mod catalogo;
mod cola;
mod instaladas;
mod sistema;
mod winget;

use actualizacion::Version;
use avance::Medidor;
use ayudante::{Accion, Ayudante, Respuesta};
use catalogo::{Catalogo, Origen};
use cola::{Cola, Estado};
use sistema::{Tarea, lanzar};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use winget::Fin;

slint::include_modules!();

// Las dos primeras entradas del índice no son categorías del catálogo.
const ELEGIDAS: usize = 0;
const INSTALADAS: usize = 1;
const CATEGORIAS: usize = 2;
const TRASPASO: &str = "elegidas.txt";
const TIENDA_WINGET: &str = "ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1";

/// La app que se está instalando: la instala esta copia o el ayudante con permiso.
struct Instalacion {
    propia: Option<Tarea>,
    medidor: Medidor,
}

/// La app que se está desinstalando.
struct Baja {
    app: usize,
    etapa: Etapa,
}

enum Etapa {
    Sacando(Tarea),
    /// El desinstalador necesitaba permiso: lo corre el ayudante.
    ConPermiso(Ayudante),
    /// Avisó una falla: se le pregunta a winget si la app sigue estando.
    Comprobando(Tarea),
}

/// En qué anda la búsqueda de una versión nueva de bublestart.
enum Novedad {
    Ninguna,
    Buscando(Tarea),
    Hay(Version),
    Bajando(Version, Tarea),
    Fallo(String),
}

struct Programa {
    catalogo: Catalogo,
    winget: Option<PathBuf>,
    carpeta: PathBuf,
    categoria: usize,
    busqueda: String,
    cola: Cola,
    instalacion: Option<Instalacion>,
    ayudante: Option<Ayudante>,
    sin_permiso: bool,
    baja: Option<Baja>,
    por_confirmar: Option<usize>,
    pasos: Vec<Paso>,
    consulta: Option<Tarea>,
    consulta_versiones: Option<Tarea>,
    /// La tanda en curso actualiza apps que ya estaban, en vez de instalar las elegidas.
    al_dia: bool,
    parando: bool,
    novedad: Novedad,
    recien_actualizada: bool,
}

impl Programa {
    fn nuevo() -> Self {
        let mut catalogo = Catalogo::cargar();
        marcar_instaladas(&mut catalogo, &instaladas::nombres());
        let carpeta = std::env::temp_dir().join("bublestart");
        // Si viene de actualizarse, sigue con lo que estaba elegido en vez de la lista guardada.
        let traspaso = carpeta.join(TRASPASO);
        let elegidas = std::fs::read_to_string(&traspaso).ok();
        let _ = std::fs::remove_file(&traspaso);
        let recien_actualizada = elegidas.is_some();
        if let Some(texto) = elegidas.or_else(|| std::fs::read_to_string(archivo_lista()?).ok()) {
            catalogo.leer_lista(&texto);
        }
        Self {
            catalogo,
            winget: winget::ruta(),
            carpeta,
            categoria: CATEGORIAS,
            busqueda: String::new(),
            cola: Cola::default(),
            instalacion: None,
            ayudante: None,
            sin_permiso: false,
            baja: None,
            por_confirmar: None,
            pasos: Vec::new(),
            consulta: None,
            consulta_versiones: None,
            al_dia: false,
            parando: false,
            novedad: Novedad::Ninguna,
            recien_actualizada,
        }
    }

    /// Pregunta a winget qué hay instalado: completa lo que el registro no muestra, como las apps de la Store.
    fn consultar_instaladas(&mut self) {
        let json = self.carpeta.join("instaladas.json");
        let destino = json.to_string_lossy().into_owned();
        let args = ["export", "-o", &destino, "--source", "winget", "--accept-source-agreements", "--disable-interactivity"];
        let tarea = lanzar(self.winget.as_deref(), &args, self.carpeta.join("instaladas.log"));
        self.consulta = tarea.ok().map(|t| Tarea { salida: json, ..t });
    }

    fn revisar_consulta(&mut self) -> bool {
        let Some(tarea) = &mut self.consulta else { return false };
        if matches!(tarea.proceso.try_wait(), Ok(None)) {
            return false;
        }
        let json = std::fs::read_to_string(&tarea.salida).unwrap_or_default();
        let _ = std::fs::remove_file(&tarea.salida);
        self.consulta = None;
        for id in winget::leer_export(&json) {
            if let Some(origen) = Origen::leer(&id) {
                let i = self.catalogo.buscar_o_agregar(origen);
                self.catalogo.marcar_instalada(i);
            }
        }
        let salida = self.carpeta.join("versiones.log");
        self.consulta_versiones = lanzar(self.winget.as_deref(), &winget::ARGS_VERSIONES, salida).ok();
        true
    }

    /// Anota qué apps instaladas tienen una versión nueva. Si winget no responde, no se ofrece actualizar.
    fn revisar_versiones(&mut self) -> bool {
        let Some(tarea) = &mut self.consulta_versiones else { return false };
        if matches!(tarea.proceso.try_wait(), Ok(None)) {
            return false;
        }
        let bytes = std::fs::read(&tarea.salida).unwrap_or_default();
        self.consulta_versiones = None;
        let tabla = String::from_utf8_lossy(&bytes);
        for i in self.catalogo.instaladas() {
            // Lo que está en la fila puede haberse actualizado después de la consulta.
            if self.cola.turnos.iter().any(|t| t.app == i) {
                continue;
            }
            let app = &mut self.catalogo.apps[i];
            if let Origen::Winget(id) = &app.origen {
                app.nueva = winget::version_nueva(&tabla, id);
            }
        }
        true
    }

    /// Sin internet o sin curl no dice nada: buscar versiones no tiene que molestar.
    fn buscar_novedad(&mut self) {
        let tarea = lanzar(actualizacion::curl().as_deref(), &actualizacion::args_buscar(), self.carpeta.join("version.log"));
        self.novedad = tarea.map_or(Novedad::Ninguna, Novedad::Buscando);
    }

    fn descargas(&self) -> (PathBuf, PathBuf) {
        (self.carpeta.join("bublestart-nueva.exe"), self.carpeta.join("SHA256SUMS.txt"))
    }

    fn bajar_novedad(&mut self) {
        let Novedad::Hay(version) = self.novedad else { return };
        let (exe, huellas) = self.descargas();
        let args = actualizacion::args_bajar(version, &exe, &huellas);
        self.novedad = match lanzar(actualizacion::curl().as_deref(), &args, self.carpeta.join("actualizacion.log")) {
            Ok(tarea) => Novedad::Bajando(version, tarea),
            Err(e) => Novedad::Fallo(format!("no se pudo empezar la descarga ({e})")),
        };
    }

    /// Mira si terminó la búsqueda o la descarga. `true` si cambió algo.
    fn revisar_novedad(&mut self) -> bool {
        let (Novedad::Buscando(tarea) | Novedad::Bajando(_, tarea)) = &mut self.novedad else { return false };
        let bien = match tarea.proceso.try_wait() {
            Ok(None) => return false,
            Ok(Some(estado)) => estado.success(),
            Err(_) => false,
        };
        self.novedad = match std::mem::replace(&mut self.novedad, Novedad::Ninguna) {
            Novedad::Buscando(tarea) => {
                // Para este momento la versión reemplazada ya se cerró y se puede borrar.
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::fs::remove_file(actualizacion::anterior(&exe));
                }
                let salida = std::fs::read_to_string(&tarea.salida).unwrap_or_default();
                actualizacion::leer_busqueda(&salida, Version::actual()).map_or(Novedad::Ninguna, Novedad::Hay)
            }
            Novedad::Bajando(..) if !bien => Novedad::Fallo("se cortó la descarga".into()),
            Novedad::Bajando(version, _) => match self.reiniciar_en(version) {
                Ok(()) => Novedad::Ninguna,
                Err(motivo) => Novedad::Fallo(motivo),
            },
            otra => otra,
        };
        true
    }

    /// Pone la versión descargada, la abre con las mismas apps elegidas y cierra esta.
    fn reiniciar_en(&self, version: Version) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let (bajado, huellas) = self.descargas();
        let puesta = actualizacion::aplicar(version, &bajado, &huellas, &exe);
        let _ = std::fs::remove_file(&bajado);
        let _ = std::fs::remove_file(&huellas);
        puesta?;
        let _ = std::fs::write(self.carpeta.join(TRASPASO), self.catalogo.escribir_lista(|a| a.elegida));
        Command::new(&exe).spawn().map_err(|e| format!("ya está la versión nueva, pero no se pudo abrir ({e})"))?;
        slint::quit_event_loop().map_err(|e| e.to_string())
    }

    fn mostrar_novedad(&self, ui: &Ventana) {
        let (texto, boton) = match &self.novedad {
            Novedad::Ninguna | Novedad::Buscando(_) => (String::new(), ""),
            Novedad::Hay(v) => (format!("Hay una versión nueva de bublestart: {v}."), "Actualizar y reiniciar"),
            Novedad::Bajando(v, _) => {
                (format!("Descargando bublestart {v}. Al terminar se reinicia y conserva lo que elegiste."), "")
            }
            Novedad::Fallo(motivo) => {
                (format!("No se pudo actualizar: {motivo}. Podés bajarla de su página."), "Abrir la página")
            }
        };
        ui.set_novedad(texto.into());
        ui.set_novedad_boton(boton.into());
        ui.set_actualizando(matches!(self.novedad, Novedad::Bajando(..)));
    }

    fn empezar_tanda(&mut self, apps: Vec<usize>, al_dia: bool) {
        self.cola = Cola::nueva(apps);
        self.al_dia = al_dia;
        self.parando = false;
        self.por_confirmar = None;
        self.pedir_permiso();
    }

    /// Un paso de la instalación: mira si terminó la actual y arranca la siguiente.
    fn avanzar(&mut self) {
        if let (Some(instalacion), Some(i)) = (&mut self.instalacion, self.cola.en_curso()) {
            let app = self.cola.turnos[i].app;
            let con_permiso = instalacion.propia.is_none();
            let respuesta = match (&mut instalacion.propia, &mut self.ayudante) {
                (Some(tarea), _) => match tarea.proceso.try_wait() {
                    Ok(None) => Respuesta::Todavia,
                    Ok(Some(estado)) => Respuesta::Codigo(estado.code().unwrap_or(-1)),
                    Err(_) => Respuesta::Perdido,
                },
                (None, Some(ayudante)) => ayudante.revisar(),
                (None, None) => Respuesta::Perdido,
            };
            let fin = match respuesta {
                Respuesta::Todavia => return,
                Respuesta::Codigo(winget::SIN_ADMINISTRADOR) if con_permiso => {
                    if self.empezar(app, false).is_ok() {
                        return;
                    }
                    winget::interpretar(winget::SIN_ADMINISTRADOR)
                }
                Respuesta::Codigo(codigo) => winget::interpretar(codigo),
                Respuesta::SinPermiso => {
                    self.ayudante = None;
                    self.sin_permiso = true;
                    match self.empezar(app, false) {
                        Ok(()) => return,
                        Err(e) => Fin::Fallo(format!("No se pudo abrir winget: {e}")),
                    }
                }
                Respuesta::Perdido => {
                    self.ayudante = None;
                    Fin::Fallo("Se cerró el instalador antes de terminar".into())
                }
            };
            self.instalacion = None;
            self.terminar(i, Estado::Terminada(fin));
        }
        while let Some(i) = self.cola.avanzar() {
            let app = self.cola.turnos[i].app;
            if let Origen::Web(url) = &self.catalogo.apps[app].origen {
                let estado = if sistema::abrir(url) {
                    Estado::Web
                } else {
                    Estado::Terminada(Fin::Fallo(format!("No se pudo abrir {url}")))
                };
                self.terminar(i, estado);
                continue;
            }
            match self.empezar(app, true) {
                Ok(()) => return,
                Err(e) => self.terminar(i, Estado::Terminada(Fin::Fallo(format!("No se pudo abrir winget: {e}")))),
            }
        }
        // El permiso dura lo que dura la fila.
        self.ayudante = None;
    }

    fn empezar(&mut self, app: usize, con_permiso: bool) -> std::io::Result<()> {
        let origen = &self.catalogo.apps[app].origen;
        let salida = winget::registro(&self.carpeta, origen);
        let propia = match &mut self.ayudante {
            Some(ayudante) if con_permiso => {
                // Que no se lea el registro de una instalación anterior mientras el ayudante arranca.
                let _ = std::fs::remove_file(&salida);
                ayudante.hacer(Accion::Instalar, origen);
                None
            }
            _ => Some(lanzar(self.winget.as_deref(), &winget::args_instalar(origen).unwrap_or_default(), salida)?),
        };
        self.instalacion = Some(Instalacion { propia, medidor: Medidor::nuevo() });
        Ok(())
    }

    fn terminar(&mut self, turno: usize, estado: Estado) {
        if matches!(estado, Estado::Terminada(Fin::Lista | Fin::YaEstaba | Fin::Reiniciar)) {
            self.catalogo.marcar_instalada(self.cola.turnos[turno].app);
        }
        self.cola.turnos[turno].estado = estado;
    }

    /// Con una sola app Windows pregunta como mucho una vez: el ayudante no ahorra nada.
    fn pedir_permiso(&mut self) {
        self.sin_permiso = false;
        let con_winget = |t: &&cola::Turno| {
            t.estado == Estado::Espera && !matches!(self.catalogo.apps[t.app].origen, Origen::Web(_))
        };
        if self.cola.turnos.iter().filter(con_winget).count() > 1 && ayudante::hace_falta() {
            self.ayudante = Ayudante::pedir();
        }
    }

    fn desinstalar(&mut self, i: usize) -> String {
        let app = &self.catalogo.apps[i];
        let Some(args) = winget::args_desinstalar(&app.origen) else { return desde_windows(&app.nombre) };
        match lanzar(self.winget.as_deref(), &args, self.carpeta.join("desinstalar.log")) {
            Ok(tarea) => {
                self.baja = Some(Baja { app: i, etapa: Etapa::Sacando(tarea) });
                String::new()
            }
            Err(e) => format!("No se pudo abrir winget: {e}"),
        }
    }

    /// Avanza la desinstalación. Si cambió algo, lo que hay que contar.
    fn revisar_baja(&mut self) -> Option<String> {
        let Baja { app: i, etapa } = self.baja.as_mut()?;
        let (respuesta, salida) = match etapa {
            Etapa::Sacando(tarea) | Etapa::Comprobando(tarea) => match tarea.proceso.try_wait() {
                Ok(None) => return None,
                Ok(Some(estado)) => (Respuesta::Codigo(estado.code().unwrap_or(-1)), Some(tarea.salida.clone())),
                Err(_) => (Respuesta::Perdido, None),
            },
            Etapa::ConPermiso(ayudante) => (ayudante.revisar(), None),
        };
        let codigo = match respuesta {
            Respuesta::Todavia => return None,
            Respuesta::Codigo(codigo) => codigo,
            Respuesta::Perdido | Respuesta::SinPermiso => -1,
        };
        let app = &mut self.catalogo.apps[*i];
        let sigue = format!("{} sigue instalada", app.nombre);
        if respuesta == Respuesta::SinPermiso {
            self.baja = None;
            return Some(format!("{sigue}: para sacarla hace falta el permiso de administrador."));
        }
        if matches!(etapa, Etapa::Comprobando(_)) {
            self.baja = None;
            if winget::no_la_encuentra(codigo) {
                app.instalada = false;
                return Some(format!("Se desinstaló {}.", app.nombre));
            }
            return Some(format!("{sigue}: su desinstalador falló o se canceló. Si la tenés abierta, cerrala y probá de nuevo."));
        }
        if winget::no_la_encuentra(codigo) {
            self.baja = None;
            return Some(desde_windows(&app.nombre));
        }
        if winget::interpretar(codigo) == Fin::Lista {
            self.baja = None;
            app.instalada = false;
            return Some(format!("Se desinstaló {}.", app.nombre));
        }
        let texto = salida.and_then(|s| std::fs::read(s).ok()).unwrap_or_default();
        if winget::falto_permiso(&String::from_utf8_lossy(&texto))
            && ayudante::hace_falta()
            && let Some(mut ayudante) = Ayudante::pedir()
        {
            ayudante.hacer(Accion::Desinstalar, &app.origen);
            *etapa = Etapa::ConPermiso(ayudante);
            return Some(format!("Windows te pide permiso para desinstalar {}.", app.nombre));
        }
        // Algunos desinstaladores, como el de Vivaldi, avisan una falla aunque hayan sacado la app.
        let args = winget::args_comprobar(&app.origen).unwrap_or_default();
        match lanzar(self.winget.as_deref(), &args, self.carpeta.join("comprobar.log")) {
            Ok(tarea) => {
                *etapa = Etapa::Comprobando(tarea);
                None
            }
            Err(e) => {
                self.baja = None;
                Some(format!("No se pudo comprobar si se desinstaló: {e}"))
            }
        }
    }

    fn visibles(&self) -> Vec<usize> {
        if !self.busqueda.trim().is_empty() {
            return self.catalogo.filtrar(&self.busqueda);
        }
        match self.categoria {
            ELEGIDAS => self.catalogo.elegidas(),
            INSTALADAS => {
                let mut apps = self.catalogo.instaladas();
                apps.sort_by_key(|&i| self.catalogo.apps[i].nueva.is_none());
                apps
            }
            n => (0..self.catalogo.apps.len()).filter(|&i| self.catalogo.apps[i].categoria == n - CATEGORIAS).collect(),
        }
    }

    fn mostrar_catalogo(&self, ui: &Ventana) {
        let c = &self.catalogo;
        let elegidas = c.elegidas();
        let buscando = !self.busqueda.trim().is_empty();
        let instaladas = c.instaladas().len();
        let primeras = [
            Indice { nombre: "Elegidas".into(), cuenta: elegidas.len() as i32 },
            Indice { nombre: "Instaladas".into(), cuenta: instaladas as i32 },
        ];
        let indice = c.categorias.iter().enumerate().map(|(n, cat)| Indice {
            nombre: cat.nombre.into(),
            cuenta: elegidas.iter().filter(|&&i| c.apps[i].categoria == n).count() as i32,
        });
        ui.set_indice(modelo(primeras.into_iter().chain(indice)));
        let visibles = self.visibles();
        let en_instaladas = !buscando && self.categoria == INSTALADAS;
        ui.set_en_instaladas(en_instaladas);
        ui.set_desactualizadas(c.desactualizadas().len() as i32);
        ui.set_se_puede_elegir(visibles.iter().any(|&i| !c.apps[i].instalada));
        ui.set_filas(modelo(visibles.into_iter().map(|i| {
            let app = &c.apps[i];
            let desinstalando = self.baja.as_ref().is_some_and(|b| b.app == i);
            let nota = match &app.origen {
                _ if desinstalando => "Desinstalando",
                Origen::Web(_) if !app.instalada => "abre su página",
                _ => "",
            };
            Fila {
                id: i as i32,
                nombre: app.nombre.as_str().into(),
                nota: nota.into(),
                elegida: app.elegida,
                instalada: app.instalada,
                // En las demás vistas la fila es angosta y no entran los dos botones.
                nueva: app.nueva.as_deref().filter(|_| en_instaladas).unwrap_or_default().into(),
                confirmar: self.por_confirmar == Some(i),
            }
        })));
        ui.set_categoria(self.categoria as i32);
        ui.set_elegidas(elegidas.len() as i32);
        ui.set_total(c.apps.len() as i32);
        ui.set_se_puede_guardar(instaladas + elegidas.len() > 0);
        ui.set_desinstalando(self.baja.is_some());
        ui.set_sin_winget(self.winget.is_none());
        let (titulo, vacio) = if buscando {
            ("Resultados", format!("No hay ninguna app con «{}».", self.busqueda.trim()))
        } else if self.categoria == ELEGIDAS {
            ("Elegidas", "Todavía no elegiste ninguna. Entrá a una categoría y marcá las que quieras.".into())
        } else if self.categoria == INSTALADAS {
            ("Instaladas", "No se encontró ninguna app instalada que bublestart conozca.".into())
        } else {
            let vacio = "Acá aparecen las apps de esta PC o de tu lista que no están en el catálogo.";
            (c.categorias[self.categoria - CATEGORIAS].nombre, vacio.into())
        };
        ui.set_titulo(titulo.into());
        ui.set_vacio(vacio.into());
    }

    fn mostrar_instalacion(&mut self, ui: &Ventana) {
        let esperando_permiso = self.ayudante.as_ref().is_some_and(|a| !a.conectado());
        let avance = match (&mut self.instalacion, self.cola.en_curso()) {
            _ if esperando_permiso => avance::Avance { detalle: "Esperando el permiso de Windows".into(), parte: 0.0 },
            (Some(instalacion), Some(i)) => {
                let origen = &self.catalogo.apps[self.cola.turnos[i].app].origen;
                instalacion.medidor.mirar(origen, &winget::registro(&self.carpeta, origen), &self.carpeta)
            }
            _ => avance::Avance { detalle: "Empezando".into(), parte: 0.0 },
        };
        let (hecha, ya_estaba, verbo) = if self.al_dia {
            ("Actualizada", "Ya estaba al día", "actualizar")
        } else {
            ("Instalada", "Ya estaba instalada", "instalar")
        };
        let c = &self.catalogo;
        let pasos: Vec<Paso> = self.cola.turnos.iter().map(|t| {
            let app = &c.apps[t.app];
            let (tono, detalle) = match &t.estado {
                Estado::Espera => (0, "En espera".to_string()),
                Estado::EnCurso => (1, String::new()),
                Estado::Terminada(Fin::Lista) => (2, hecha.into()),
                Estado::Terminada(Fin::YaEstaba) => (2, ya_estaba.into()),
                Estado::Terminada(Fin::Reiniciar) => (2, format!("{hecha}. Reiniciá Windows para terminar")),
                Estado::Terminada(Fin::Fallo(motivo)) => (3, motivo.clone()),
                Estado::Web => (2, "Se abrió su página oficial: descargala desde ahí".into()),
                Estado::Salteada => (4, "Salteada".into()),
            };
            let color = slint::Color::from_argb_encoded(0xff00_0000 | c.categorias[app.categoria].color);
            Paso { nombre: app.nombre.as_str().into(), detalle: detalle.into(), tono, color }
        }).collect();
        ui.set_avance(avance.parte);
        ui.set_detalle(avance.detalle.into());
        // Volver a armar la lista reinicia las animaciones: solo cuando una app cambia de estado.
        if self.pasos != pasos {
            ui.set_pasos(modelo(pasos.iter().cloned()));
            self.pasos = pasos;
        }
        let trabajando = self.cola.quedan();
        let hechas = self.cola.terminados() as f32 + if trabajando { avance.parte } else { 0.0 };
        ui.set_porcentaje((100.0 * hechas / self.cola.turnos.len().max(1) as f32) as i32);
        let faltan = self.cola.pendientes_de_reintento();
        ui.set_terminadas((self.cola.terminados() - if trabajando { 0 } else { faltan }) as i32);
        ui.set_trabajando(trabajando);
        ui.set_parando(self.parando);
        ui.set_a_reintentar(faltan as i32);
        ui.set_resumen(match (trabajando, faltan) {
            (true, _) if esperando_permiso => slint::format!("Windows te pide permiso una sola vez para {verbo} todas."),
            (true, _) if self.ayudante.is_some() => "Ya tiene permiso para todas. Va de a una y con prioridad baja, así podés seguir usando la PC.".into(),
            (true, _) if self.sin_permiso => "Sin el permiso de administrador, Windows va a preguntar por cada app que lo necesite.".into(),
            (true, _) => "Va de a una y con prioridad baja, así podés seguir usando la PC. Windows puede pedirte permiso.".into(),
            (false, 0) if self.al_dia && self.cola.turnos.len() == 1 => "Listo. Quedó al día.".into(),
            (false, 0) if self.al_dia => "Listo. Quedaron al día.".into(),
            (false, 0) => "Listo. Está todo lo que elegiste.".into(),
            (false, 1) => slint::format!("Terminó, pero quedó 1 sin {verbo}."),
            (false, n) => slint::format!("Terminó, pero quedaron {n} sin {verbo}."),
        });
        ui.set_instalando(true);
    }
}

fn marcar_instaladas(catalogo: &mut Catalogo, nombres: &[String]) {
    for i in 0..catalogo.apps.len() {
        if nombres.iter().any(|n| instaladas::coincide(n, &catalogo.apps[i].registro)) {
            catalogo.marcar_instalada(i);
        }
    }
}

/// Para lo que winget no puede sacar, abre "Aplicaciones instaladas" de Windows.
fn desde_windows(nombre: &str) -> String {
    sistema::abrir("ms-settings:appsfeatures");
    format!("winget no puede desinstalar {nombre}. Se abrió la configuración de Windows para que lo hagas desde ahí.")
}

/// Lo que corre la copia con permiso de administrador: instala o desinstala una app y devuelve el código de winget.
fn hacer_con_permiso(accion: Accion, origen: &Origen) -> i32 {
    let carpeta = std::env::temp_dir().join("bublestart");
    let (args, salida) = match accion {
        Accion::Instalar => (winget::args_instalar(origen), winget::registro(&carpeta, origen)),
        Accion::Desinstalar => (winget::args_desinstalar(origen), carpeta.join("desinstalar.log")),
    };
    let args = args.unwrap_or_default();
    let estado = lanzar(winget::ruta().as_deref(), &args, salida).and_then(|mut t| t.proceso.wait());
    estado.ok().and_then(|e| e.code()).unwrap_or(-1)
}

fn archivo_lista() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("bublestart-lista.txt"))
}

fn guardar_lista(catalogo: &Catalogo, ruta: &Path) -> String {
    match std::fs::write(ruta, catalogo.escribir_lista(|a| a.elegida || a.instalada)) {
        Ok(()) => "Lista guardada junto a bublestart.exe. Copiá los dos archivos a un pendrive antes de formatear.".into(),
        Err(e) => format!("No se pudo guardar junto a bublestart.exe: {e}"),
    }
}

fn modelo<T: Clone + 'static>(datos: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(datos.collect::<Vec<T>>()))
}

fn main() -> Result<(), slint::PlatformError> {
    if ayudante::es_ayudante(hacer_con_permiso) {
        return Ok(());
    }
    let ui = Ventana::new()?;
    let programa = Rc::new(RefCell::new(Programa::nuevo()));
    // Solo corre mientras hay un proceso de winget o una descarga: en reposo la app no gasta procesador.
    let reloj = Rc::new(Timer::default());

    let arrancar_reloj = {
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), Rc::downgrade(&reloj));
        move || {
            let Some(r) = reloj.upgrade() else { return };
            let (ui, programa, reloj) = (ui.clone(), programa.clone(), reloj.clone());
            r.start(TimerMode::Repeated, Duration::from_millis(400), move || {
                let Some(ui) = ui.upgrade() else { return };
                let mut p = programa.borrow_mut();
                let cambio = p.revisar_consulta() | p.revisar_versiones();
                if cambio && !ui.get_instalando() {
                    p.mostrar_catalogo(&ui);
                }
                if p.revisar_novedad() {
                    p.mostrar_novedad(&ui);
                }
                if let Some(aviso) = p.revisar_baja() {
                    ui.set_aviso(aviso.into());
                    p.mostrar_catalogo(&ui);
                }
                if p.cola.quedan() {
                    p.avanzar();
                    p.mostrar_instalacion(&ui);
                }
                let esperando = matches!(p.novedad, Novedad::Buscando(_) | Novedad::Bajando(..));
                if p.consulta.is_none() && p.consulta_versiones.is_none() && p.baja.is_none() && !p.cola.quedan() && !esperando {
                    if let Some(r) = reloj.upgrade() {
                        r.stop();
                    }
                }
            });
        }
    };

    // Une un botón con un cambio en el programa y vuelve a dibujar el catálogo.
    let accion = |cambio: fn(&mut Programa, &Ventana)| {
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            ui.set_aviso("".into());
            cambio(&mut p, &ui);
            p.mostrar_catalogo(&ui);
        }
    };

    ui.on_elegir_visibles(accion(|p, _| {
        let visibles = p.visibles();
        let libres: Vec<usize> = visibles.into_iter().filter(|&i| !p.catalogo.apps[i].instalada).collect();
        let marcar = libres.iter().any(|&i| !p.catalogo.apps[i].elegida);
        for i in libres {
            p.catalogo.apps[i].elegida = marcar;
        }
    }));
    ui.on_guardar_lista(accion(|p, ui| {
        let aviso = archivo_lista().map(|ruta| guardar_lista(&p.catalogo, &ruta)).unwrap_or_default();
        ui.set_aviso(aviso.into());
    }));
    ui.on_volver(accion(|p, ui| {
        p.cola = Cola::default();
        ui.set_instalando(false);
    }));
    ui.on_conseguir_winget(|| {
        sistema::abrir(TIENDA_WINGET);
    });
    ui.on_actualizar({
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), arrancar_reloj.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            if matches!(p.novedad, Novedad::Fallo(_)) {
                sistema::abrir(actualizacion::PAGINA);
                return;
            }
            p.bajar_novedad();
            p.mostrar_novedad(&ui);
            reloj();
        }
    });
    ui.on_descartar_novedad({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.novedad = Novedad::Ninguna;
            p.mostrar_novedad(&ui);
        }
    });
    ui.on_ir_a({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move |n| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.categoria = n as usize;
            p.por_confirmar = None;
            p.busqueda.clear();
            ui.set_busqueda("".into());
            p.mostrar_catalogo(&ui);
        }
    });
    ui.on_buscar({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move |texto| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.busqueda = texto.into();
            p.mostrar_catalogo(&ui);
        }
    });
    ui.on_alternar({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move |i| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            let app = &mut p.catalogo.apps[i as usize];
            app.elegida = !app.elegida && !app.instalada;
            p.mostrar_catalogo(&ui);
        }
    });
    ui.on_instalar({
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), arrancar_reloj.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            let elegidas = p.catalogo.elegidas();
            p.empezar_tanda(elegidas, false);
            p.mostrar_instalacion(&ui);
            reloj();
        }
    });
    // Con una app instalada, `winget install` la actualiza: sirve la misma fila. -1 son todas.
    ui.on_poner_al_dia({
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), arrancar_reloj.clone());
        move |i| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            let mut apps = p.catalogo.desactualizadas();
            apps.retain(|&a| i < 0 || a == i as usize);
            if apps.is_empty() || p.baja.is_some() {
                return;
            }
            ui.set_aviso("".into());
            p.empezar_tanda(apps, true);
            p.mostrar_instalacion(&ui);
            reloj();
        }
    });
    ui.on_reintentar({
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), arrancar_reloj.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.cola.reintentar();
            p.pedir_permiso();
            p.parando = false;
            p.mostrar_instalacion(&ui);
            reloj();
        }
    });
    // Desinstalar pide confirmación en la misma fila. Con `si` en falso, se arrepintió.
    ui.on_desinstalar({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move |i| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.por_confirmar = Some(i as usize);
            p.mostrar_catalogo(&ui);
        }
    });
    ui.on_confirmar({
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), arrancar_reloj.clone());
        move |si| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            let Some(i) = p.por_confirmar.take() else { return };
            if si && p.baja.is_none() {
                let aviso = p.desinstalar(i);
                ui.set_aviso(aviso.into());
                reloj();
            }
            p.mostrar_catalogo(&ui);
        }
    });
    ui.on_parar({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.cola.parar();
            p.parando = true;
            p.mostrar_instalacion(&ui);
        }
    });
    // Cerrar durante una instalación primero para la fila; un segundo intento cierra igual.
    ui.window().on_close_requested({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move || {
            let mut p = programa.borrow_mut();
            if !p.cola.quedan() || p.parando {
                return CloseRequestResponse::HideWindow;
            }
            if let Some(ui) = ui.upgrade() {
                p.cola.parar();
                p.parando = true;
                p.mostrar_instalacion(&ui);
                ui.set_resumen("Esperá a que termine esta app para no dejarla a medias. Si cerrás de nuevo, sigue sola.".into());
            }
            CloseRequestResponse::KeepWindowShown
        }
    });

    {
        let mut p = programa.borrow_mut();
        if !p.catalogo.elegidas().is_empty() {
            p.categoria = ELEGIDAS;
            ui.set_aviso("Se cargó tu lista guardada.".into());
        }
        if p.recien_actualizada {
            ui.set_aviso(slint::format!("bublestart se actualizó a la versión {}.", Version::actual()));
        }
        p.consultar_instaladas();
        p.buscar_novedad();
        p.mostrar_catalogo(&ui);
    }
    arrancar_reloj();
    ui.run()?;
    // Una descarga a medias no sigue después de cerrar.
    if let Novedad::Buscando(tarea) | Novedad::Bajando(_, tarea) = &mut programa.borrow_mut().novedad {
        let _ = tarea.proceso.kill();
    }
    Ok(())
}
