#![cfg_attr(not(test), windows_subsystem = "windows")]

mod catalogo;
mod cola;
mod instaladas;
mod sistema;
mod winget;

use catalogo::{Catalogo, Origen};
use cola::{Cola, Estado};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::fs::File;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::Duration;
use winget::Fin;

slint::include_modules!();

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIENDA_WINGET: &str = "ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1";

struct Tarea {
    proceso: Child,
    salida: PathBuf,
    _freno: Option<sistema::Freno>,
}

struct Programa {
    catalogo: Catalogo,
    winget: Option<PathBuf>,
    carpeta: PathBuf,
    categoria: usize,
    busqueda: String,
    cola: Cola,
    instalacion: Option<Tarea>,
    consulta: Option<Tarea>,
    parando: bool,
}

impl Programa {
    fn nuevo() -> Self {
        let mut catalogo = Catalogo::cargar();
        marcar_instaladas(&mut catalogo, &instaladas::nombres());
        if let Some(texto) = archivo_lista().and_then(|r| std::fs::read_to_string(r).ok()) {
            catalogo.leer_lista(&texto);
        }
        Self {
            catalogo,
            winget: winget::ruta(),
            carpeta: std::env::temp_dir().join("bublestart"),
            categoria: 1,
            busqueda: String::new(),
            cola: Cola::default(),
            instalacion: None,
            consulta: None,
            parando: false,
        }
    }

    /// Lanza winget sin ventana y con su salida a un archivo: así no hace falta un hilo que la lea.
    fn lanzar(&self, args: &[&str], salida: PathBuf) -> std::io::Result<Tarea> {
        let winget = self.winget.as_ref().ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&self.carpeta)?;
        let archivo = File::create(&salida)?;
        let proceso = Command::new(winget)
            .args(args)
            .stdin(Stdio::null())
            .stderr(archivo.try_clone()?)
            .stdout(archivo)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let _freno = sistema::Freno::poner(&proceso);
        Ok(Tarea { proceso, salida, _freno })
    }

    /// Pregunta a winget qué hay instalado: completa lo que el registro no muestra, como las apps de la Store.
    fn consultar_instaladas(&mut self) {
        let json = self.carpeta.join("instaladas.json");
        let destino = json.to_string_lossy().into_owned();
        let args = ["export", "-o", &destino, "--source", "winget", "--accept-source-agreements", "--disable-interactivity"];
        let tarea = self.lanzar(&args, self.carpeta.join("instaladas.log"));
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
                self.catalogo.apps[i].instalada = true;
            }
        }
        true
    }

    /// Un paso de la instalación: mira si terminó la actual y arranca la siguiente.
    fn avanzar(&mut self) {
        if let (Some(tarea), Some(i)) = (&mut self.instalacion, self.cola.en_curso()) {
            let fin = match tarea.proceso.try_wait() {
                Ok(None) => return,
                Ok(Some(estado)) => winget::interpretar(estado.code().unwrap_or(-1)),
                Err(e) => Fin::Fallo(format!("Se perdió el instalador: {e}")),
            };
            self.instalacion = None;
            self.terminar(i, Estado::Terminada(fin));
        }
        while let Some(i) = self.cola.avanzar() {
            let origen = self.catalogo.apps[self.cola.turnos[i].app].origen.clone();
            if let Origen::Web(url) = &origen {
                let estado = if sistema::abrir(url) {
                    Estado::Web
                } else {
                    Estado::Terminada(Fin::Fallo(format!("No se pudo abrir {url}")))
                };
                self.terminar(i, estado);
                continue;
            }
            let args = winget::args_instalar(&origen).unwrap_or_default();
            let registro = self.carpeta.join(format!("{}.log", origen.texto().replace(':', "-")));
            match self.lanzar(&args, registro) {
                Ok(tarea) => {
                    self.instalacion = Some(tarea);
                    return;
                }
                Err(e) => self.terminar(i, Estado::Terminada(Fin::Fallo(format!("No se pudo abrir winget: {e}")))),
            }
        }
    }

    fn terminar(&mut self, turno: usize, estado: Estado) {
        let app = &mut self.catalogo.apps[self.cola.turnos[turno].app];
        if matches!(estado, Estado::Terminada(Fin::Lista | Fin::YaEstaba | Fin::Reiniciar)) {
            app.instalada = true;
            app.elegida = false;
        }
        self.cola.turnos[turno].estado = estado;
    }

    fn visibles(&self) -> Vec<usize> {
        if !self.busqueda.trim().is_empty() {
            return self.catalogo.filtrar(&self.busqueda);
        }
        match self.categoria {
            0 => self.catalogo.elegidas(),
            n => (0..self.catalogo.apps.len()).filter(|&i| self.catalogo.apps[i].categoria == n - 1).collect(),
        }
    }

    fn mostrar_catalogo(&self, ui: &Ventana) {
        let c = &self.catalogo;
        let elegidas = c.elegidas();
        let buscando = !self.busqueda.trim().is_empty();
        let primera = Indice { nombre: "Elegidas".into(), elegidas: elegidas.len() as i32 };
        let indice = c.categorias.iter().enumerate().map(|(n, cat)| Indice {
            nombre: cat.nombre.into(),
            elegidas: elegidas.iter().filter(|&&i| c.apps[i].categoria == n).count() as i32,
        });
        ui.set_indice(modelo(std::iter::once(primera).chain(indice)));
        ui.set_filas(modelo(self.visibles().into_iter().map(|i| {
            let app = &c.apps[i];
            let nota = match (&app.origen, app.instalada) {
                (_, true) => "instalada",
                (Origen::Web(_), _) => "abre su página",
                _ => "",
            };
            Fila { id: i as i32, nombre: app.nombre.as_str().into(), nota: nota.into(), elegida: app.elegida }
        })));
        ui.set_categoria(self.categoria as i32);
        ui.set_elegidas(elegidas.len() as i32);
        ui.set_total(c.apps.len() as i32);
        ui.set_hay_instaladas(c.apps.iter().any(|a| a.instalada));
        ui.set_sin_winget(self.winget.is_none());
        let (titulo, vacio) = if buscando {
            ("Resultados", format!("No hay ninguna app con «{}».", self.busqueda.trim()))
        } else if self.categoria == 0 {
            ("Elegidas", "Todavía no elegiste ninguna. Entrá a una categoría y marcá las que quieras.".into())
        } else {
            let vacio = "Acá aparecen las apps de esta PC o de tu lista que no están en el catálogo.";
            (c.categorias[self.categoria - 1].nombre, vacio.into())
        };
        ui.set_titulo(titulo.into());
        ui.set_vacio(vacio.into());
    }

    fn mostrar_instalacion(&self, ui: &Ventana) {
        let c = &self.catalogo;
        ui.set_pasos(modelo(self.cola.turnos.iter().map(|t| {
            let app = &c.apps[t.app];
            let (tono, detalle) = match &t.estado {
                Estado::Espera => (0, "En espera".to_string()),
                Estado::EnCurso => (1, self.fase(&app.origen).to_string()),
                Estado::Terminada(Fin::Lista) => (2, "Instalada".into()),
                Estado::Terminada(Fin::YaEstaba) => (2, "Ya estaba instalada".into()),
                Estado::Terminada(Fin::Reiniciar) => (2, "Instalada. Reiniciá Windows para terminar".into()),
                Estado::Terminada(Fin::Fallo(motivo)) => (3, motivo.clone()),
                Estado::Web => (2, "Se abrió su página oficial: descargala desde ahí".into()),
                Estado::Salteada => (4, "Salteada".into()),
            };
            let color = slint::Color::from_argb_encoded(0xff00_0000 | c.categorias[app.categoria].color);
            Paso { nombre: app.nombre.as_str().into(), detalle: detalle.into(), tono, color }
        })));
        let trabajando = self.cola.quedan();
        let faltan = self.cola.pendientes_de_reintento();
        ui.set_terminadas((self.cola.terminados() - if trabajando { 0 } else { faltan }) as i32);
        ui.set_trabajando(trabajando);
        ui.set_parando(self.parando);
        ui.set_a_reintentar(faltan as i32);
        ui.set_resumen(match (trabajando, faltan) {
            (true, _) => "Va de a una y con prioridad baja, así podés seguir usando la PC. Windows puede pedirte permiso para algunas.".into(),
            (false, 0) => "Listo. Está todo lo que elegiste.".into(),
            (false, 1) => "Terminó, pero quedó 1 sin instalar.".into(),
            (false, n) => slint::format!("Terminó, pero quedaron {n} sin instalar."),
        });
        ui.set_instalando(true);
    }

    fn fase(&self, origen: &Origen) -> &'static str {
        if matches!(origen, Origen::Tienda(_)) {
            return "Instalando desde Microsoft Store";
        }
        let salida = self.instalacion.as_ref().and_then(|t| std::fs::read(&t.salida).ok()).unwrap_or_default();
        winget::fase(&String::from_utf8_lossy(&salida))
    }
}

fn marcar_instaladas(catalogo: &mut Catalogo, nombres: &[String]) {
    for app in &mut catalogo.apps {
        app.instalada |= nombres.iter().any(|n| instaladas::coincide(n, &app.registro));
    }
}

fn archivo_lista() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("bublestart-lista.txt"))
}

fn guardar_lista(catalogo: &Catalogo, ruta: &Path) -> String {
    match std::fs::write(ruta, catalogo.escribir_lista()) {
        Ok(()) => "Lista guardada junto a bublestart.exe. Copiá los dos archivos a un pendrive antes de formatear.".into(),
        Err(e) => format!("No se pudo guardar junto a bublestart.exe: {e}"),
    }
}

fn modelo<T: Clone + 'static>(datos: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(datos.collect::<Vec<T>>()))
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = Ventana::new()?;
    let programa = Rc::new(RefCell::new(Programa::nuevo()));
    // Solo corre mientras hay un proceso de winget: en reposo la app no gasta procesador.
    let reloj = Rc::new(Timer::default());

    let arrancar_reloj = {
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), Rc::downgrade(&reloj));
        move || {
            let Some(r) = reloj.upgrade() else { return };
            let (ui, programa, reloj) = (ui.clone(), programa.clone(), reloj.clone());
            r.start(TimerMode::Repeated, Duration::from_millis(400), move || {
                let Some(ui) = ui.upgrade() else { return };
                let mut p = programa.borrow_mut();
                if p.revisar_consulta() && !ui.get_instalando() {
                    p.mostrar_catalogo(&ui);
                }
                if p.cola.quedan() {
                    p.avanzar();
                    p.mostrar_instalacion(&ui);
                }
                if p.consulta.is_none() && !p.cola.quedan() {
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
        let marcar = visibles.iter().any(|&i| !p.catalogo.apps[i].elegida);
        for i in visibles {
            p.catalogo.apps[i].elegida = marcar;
        }
    }));
    ui.on_elegir_instaladas(accion(|p, _| {
        for app in &mut p.catalogo.apps {
            app.elegida |= app.instalada;
        }
        p.categoria = 0;
        p.busqueda.clear();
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
    ui.on_ir_a({
        let (ui, programa) = (ui.as_weak(), programa.clone());
        move |n| {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.categoria = n as usize;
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
            app.elegida = !app.elegida;
            p.mostrar_catalogo(&ui);
        }
    });
    ui.on_instalar({
        let (ui, programa, reloj) = (ui.as_weak(), programa.clone(), arrancar_reloj.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut p = programa.borrow_mut();
            p.cola = Cola::nueva(p.catalogo.elegidas());
            p.parando = false;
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
            p.parando = false;
            p.mostrar_instalacion(&ui);
            reloj();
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
            p.categoria = 0;
            ui.set_aviso("Se cargó tu lista guardada.".into());
        }
        p.consultar_instaladas();
        p.mostrar_catalogo(&ui);
    }
    arrancar_reloj();
    ui.run()
}
