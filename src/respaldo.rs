//! El apartado Respaldo: qué carpetas y discos hay, y el proceso que copia.
//!
//! La ventana nunca toca los discos: uno dormido tarda segundos en contestar y la dejaría trabada. Mirar, elegir una
//! carpeta y copiar lo hacen otras copias de este .exe, y la ventana lee lo que dejan escrito.

use crate::copia::{self, Avance, Carpeta, Encargo, Modo, REGISTRO};
use crate::instaladas::ancha;
use crate::sistema::{Tarea, lanzar};
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio, exit};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
    SHGetKnownFolderPath,
};
use windows_sys::core::GUID;

const COPIAR: &str = "--respaldar";
const MIRAR: &str = "--mirar-discos";
const ELEGIR: &str = "--elegir-carpeta";
const NOMBRE: &str = "Respaldo de bublestart";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Dónde queda anotado lo que está a medias.
pub fn local() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("bublestart")
}

/// Si esta copia se abrió para alguno de estos trabajos, lo hace y devuelve `true`.
pub fn es_proceso() -> bool {
    let mut opciones = std::env::args().skip(1);
    match opciones.next().as_deref() {
        Some(COPIAR) => copiar_todo(),
        Some(MIRAR) => mirar_todo(opciones),
        Some(ELEGIR) => {
            if let Some(ruta) = dialogo(opciones.next().and_then(|p| p.parse().ok())) {
                print!("{ruta}");
            }
        }
        _ => return false,
    }
    true
}

fn copiar_todo() {
    let local = local();
    let pedido = local.join("encargo.txt");
    let Some(encargo) = fs::read_to_string(&pedido).ok().and_then(|t| Encargo::leer(&t)) else { exit(1) };
    // SAFETY: solo pide que la PC no se suspenda mientras viva este proceso.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
    // La ventana tiene la otra punta: al pausar, cerrarse o colgarse, esto termina. Todo queda listo para retomar.
    std::thread::spawn(|| {
        let _ = std::io::stdin().read(&mut [0]);
        exit(2)
    });
    let avance = Arc::new(Avance::default());
    let informar = {
        let (avance, ruta) = (avance.clone(), local.join("avance.txt"));
        move |mensaje: &str| {
            let _ = fs::write(&ruta, Dato::de(&avance, mensaje).texto());
        }
    };
    std::thread::spawn({
        let informar = informar.clone();
        move || {
            loop {
                informar("");
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    });

    let fin = hacer(&encargo, &local, &avance);
    let _ = fs::write(local.join("fallas.txt"), avance.fallas.lock().unwrap().join("\r\n"));
    let mensaje = fin.as_ref().err().cloned().unwrap_or_default();
    // Si el otro hilo escribe justo después, la ventana igual se guía por el código de salida.
    std::thread::sleep(Duration::from_millis(20));
    informar(&mensaje);
    if fin.is_ok() {
        let _ = fs::remove_file(pedido);
    }
    exit(i32::from(fin.is_err()));
}

fn hacer(encargo: &Encargo, local: &Path, avance: &Avance) -> Result<(), String> {
    let respaldando = encargo.modo == Modo::Respaldar;
    let destino = if respaldando { &encargo.base } else { &encargo.carpetas[0].ruta };
    if respaldando {
        fs::create_dir_all(&encargo.base).map_err(|_| "no se encuentra el disco del respaldo".to_string())?;
    } else if !encargo.base.exists() {
        return Err("no se encuentra el disco del respaldo".into());
    }
    let raiz: PathBuf = destino.components().take(2).collect();
    let disco = Disco::leer(&raiz).ok_or("no se pudo leer el disco de destino")?;
    let registro = if respaldando { encargo.base.join(REGISTRO) } else { local.join("restaurado.txt") };
    let maximo = if disco.fat32 { u32::MAX.into() } else { u64::MAX };
    copia::correr(encargo, &registro, disco.libre, maximo, avance)?;
    if respaldando {
        // Para abrir bublestart desde el mismo disco en el Windows recién formateado.
        let _ = fs::copy(local.join("lista.txt"), encargo.base.join("bublestart-lista.txt"));
        if let Ok(exe) = std::env::current_exe() {
            let _ = fs::copy(exe, encargo.base.join("bublestart.exe"));
        }
    } else {
        let _ = fs::remove_file(registro);
    }
    Ok(())
}

/// Escribe los discos, con el respaldo que tengan, y después cuánto ocupa cada carpeta.
fn mirar_todo(carpetas: impl Iterator<Item = String>) {
    // SAFETY: evita que Windows muestre un cartel por cada lector de tarjetas vacío.
    let letras = unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS);
        GetLogicalDrives()
    };
    let sistema = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    for n in 0..26u8 {
        let raiz = format!("{}:\\", char::from(b'A' + n));
        // SAFETY: la cadena termina en nulo. 2 es extraíble y 3, fijo.
        let sirve = letras & (1 << n) != 0 && matches!(unsafe { GetDriveTypeW(ancha(&raiz).as_ptr()) }, 2 | 3);
        if sirve
            && !raiz.to_uppercase().starts_with(&sistema.to_uppercase())
            && let Some(disco) = Disco::leer(Path::new(&raiz))
        {
            println!("{}", disco.texto());
        }
    }
    for carpeta in carpetas {
        println!("carpeta\t{carpeta}\t{}", copia::medir(Path::new(&carpeta)));
    }
}

/// El diálogo de Windows para elegir una carpeta.
fn dialogo(de: Option<u32>) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: COM se inicia en este hilo antes de usarlo y el proceso termina enseguida; la cadena se copia antes.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let dialogo: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialogo.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        // La dueña queda bloqueada mientras se elige: si al frente hay otra app, el diálogo va suelto.
        let (frente, mut proceso) = (GetForegroundWindow(), 0);
        GetWindowThreadProcessId(frente, Some(&raw mut proceso));
        dialogo.Show((de == Some(proceso)).then_some(frente)).ok()?;
        let ruta = dialogo.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        ruta.to_string().ok()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disco {
    /// `D:\`
    pub raiz: String,
    pub etiqueta: String,
    pub libre: u64,
    fat32: bool,
    /// Lo que ocupa el respaldo que ya tiene, y sus carpetas.
    pub respaldo: Option<(u64, Vec<String>)>,
}

impl Disco {
    fn leer(raiz: &Path) -> Option<Self> {
        let ruta = ancha(&raiz.to_string_lossy());
        let (mut libre, mut etiqueta, mut sistema) = (0u64, [0u16; 64], [0u16; 32]);
        // SAFETY: las cadenas terminan en nulo y se pasa el largo real de cada búfer.
        let bien = unsafe {
            GetDiskFreeSpaceExW(ruta.as_ptr(), &raw mut libre, null_mut(), null_mut()) != 0
                && GetVolumeInformationW(
                    ruta.as_ptr(),
                    etiqueta.as_mut_ptr(),
                    etiqueta.len() as u32,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    sistema.as_mut_ptr(),
                    sistema.len() as u32,
                ) != 0
        };
        let texto = |b: &[u16]| String::from_utf16_lossy(b.split(|&c| c == 0).next().unwrap_or_default());
        let base = raiz.join(NOMBRE);
        let respaldo = fs::read(base.join(REGISTRO)).ok().map(|registro| {
            let anotados = copia::leer_registro(&String::from_utf8_lossy(&registro));
            let bytes = anotados.values().filter(|n| n.comprobado).map(|n| n.largo).sum();
            let adentro = fs::read_dir(&base).into_iter().flatten().flatten();
            let carpetas = adentro.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
            (bytes, carpetas.map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        });
        bien.then(|| Self {
            raiz: raiz.to_string_lossy().into_owned(),
            etiqueta: texto(&etiqueta),
            libre,
            fat32: texto(&sistema).eq_ignore_ascii_case("FAT32"),
            respaldo,
        })
    }

    fn texto(&self) -> String {
        let mut texto = format!("disco\t{}\t{}\t{}\t{}", self.raiz, self.etiqueta, self.libre, self.fat32);
        if let Some((bytes, carpetas)) = &self.respaldo {
            texto.push_str(&format!("\t{bytes}"));
            for c in carpetas {
                texto.push_str(&format!("\t{c}"));
            }
        }
        texto
    }

    fn de_texto(linea: &str) -> Option<Self> {
        let mut campos = linea.strip_prefix("disco\t")?.split('\t');
        Some(Self {
            raiz: campos.next()?.into(),
            etiqueta: campos.next()?.into(),
            libre: campos.next()?.parse().ok()?,
            fat32: campos.next()? == "true",
            respaldo: campos.next().and_then(|b| b.parse().ok()).map(|b| (b, campos.map(String::from).collect())),
        })
    }

    pub fn nombre(&self) -> String {
        let letra = self.raiz.trim_end_matches('\\');
        if self.etiqueta.is_empty() { format!("Disco {letra}") } else { format!("{} ({letra})", self.etiqueta) }
    }
}

/// Lo que el proceso que copia le cuenta a la ventana.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dato {
    pub fase: usize,
    pub hecho: u64,
    pub total: u64,
    /// Bytes que faltan de esta fase.
    pub falta: u64,
    pub archivos: usize,
    pub fallas: usize,
    pub mensaje: String,
}

impl Dato {
    fn de(a: &Avance, mensaje: &str) -> Self {
        let (hecho, total) = (a.hecho.load(Relaxed), a.total.load(Relaxed));
        Self {
            fase: a.fase.load(Relaxed),
            hecho,
            total,
            falta: total.saturating_sub(hecho).saturating_sub(a.despues.load(Relaxed)),
            archivos: a.archivos.load(Relaxed),
            fallas: a.fallas.lock().unwrap().len(),
            mensaje: mensaje.into(),
        }
    }

    fn texto(&self) -> String {
        let Self { fase, hecho, total, falta, archivos, fallas, mensaje } = self;
        format!("{fase}\t{hecho}\t{total}\t{falta}\t{archivos}\t{fallas}\t{mensaje}\n")
    }

    /// `None` si se leyó justo mientras se escribía.
    fn leer(texto: &str) -> Option<Self> {
        let campos: Vec<&str> = texto.strip_suffix('\n')?.split('\t').collect();
        let [fase, hecho, total, falta, archivos, fallas, mensaje] = campos[..] else { return None };
        Some(Self {
            fase: fase.parse().ok()?,
            hecho: hecho.parse().ok()?,
            total: total.parse().ok()?,
            falta: falta.parse().ok()?,
            archivos: archivos.parse().ok()?,
            fallas: fallas.parse().ok()?,
            mensaje: mensaje.into(),
        })
    }

    /// De 0 a 1.
    pub fn parte(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.hecho as f64 / self.total as f64).min(1.0) as f32 }
    }
}

pub struct Opcion {
    pub carpeta: Carpeta,
    pub tamano: Option<u64>,
    pub elegida: bool,
}

pub enum Estado {
    Nada,
    Corriendo(Child),
    /// Quedó a medias: se puede seguir.
    Pausado,
    Listo,
}

pub struct Respaldo {
    local: PathBuf,
    pub opciones: Vec<Opcion>,
    pub discos: Vec<Disco>,
    pub destino: usize,
    pub estado: Estado,
    pub modo: Modo,
    pub dato: Dato,
    mirada: Option<Tarea>,
    eleccion: Option<Tarea>,
}

impl Respaldo {
    pub fn cargar() -> Self {
        let local = local();
        let leer = |archivo: &str| fs::read_to_string(local.join(archivo)).unwrap_or_default();
        let encargo = Encargo::leer(&leer("encargo.txt"));
        let opciones = conocidas().into_iter().map(|carpeta| Opcion {
            elegida: carpeta.nombre != "Descargas",
            carpeta,
            tamano: None,
        });
        Self {
            opciones: opciones.collect(),
            discos: Vec::new(),
            destino: 0,
            estado: if encargo.is_some() { Estado::Pausado } else { Estado::Nada },
            modo: encargo.map_or(Modo::Respaldar, |e| e.modo),
            // Lo que se cuenta es cuánto faltaba, no por qué se cortó.
            dato: Dato { mensaje: String::new(), ..Dato::leer(&leer("avance.txt")).unwrap_or_default() },
            local,
            mirada: None,
            eleccion: None,
        }
    }

    pub fn corriendo(&self) -> bool {
        matches!(self.estado, Estado::Corriendo(_))
    }

    /// Si hay algo que revisar cada tanto.
    pub fn trabajando(&self) -> bool {
        self.corriendo() || self.mirada.is_some() || self.eleccion.is_some()
    }

    pub fn mirando(&self) -> bool {
        self.mirada.is_some()
    }

    pub fn mirar(&mut self) {
        let mut args = vec![MIRAR.to_string()];
        args.extend(self.opciones.iter().map(|o| o.carpeta.ruta.to_string_lossy().into_owned()));
        self.mirada = propio(&args, self.local.join("discos.txt"));
    }

    pub fn elegir_carpeta(&mut self) {
        if self.eleccion.is_none() {
            self.eleccion = propio(&[ELEGIR.to_string(), std::process::id().to_string()], self.local.join("carpeta.txt"));
        }
    }

    pub fn elegidas(&self) -> (usize, u64) {
        let elegidas = self.opciones.iter().filter(|o| o.elegida);
        elegidas.fold((0, 0), |(n, bytes), o| (n + 1, bytes + o.tamano.unwrap_or(0)))
    }

    pub fn fallas(&self) -> PathBuf {
        self.local.join("fallas.txt")
    }

    pub fn lista(&self) -> PathBuf {
        self.local.join("lista.txt")
    }

    /// Mira en qué andan los procesos. Devuelve si cambió la página y, si hay, lo que hay que contar. El avance de la
    /// copia no cuenta como cambio: redibujar la página a cada rato molestaría a quien la está usando.
    pub fn revisar(&mut self) -> (bool, Option<String>) {
        let (mut cambio, mut aviso) = (false, None);
        if let Some(tarea) = &mut self.mirada {
            let termino = !matches!(tarea.proceso.try_wait(), Ok(None));
            let texto = fs::read_to_string(&tarea.salida).unwrap_or_default();
            cambio |= self.leer_mirada(&texto) || termino;
            if termino {
                self.mirada = None;
            }
        }
        if let Some(tarea) = &mut self.eleccion
            && !matches!(tarea.proceso.try_wait(), Ok(None))
        {
            let ruta = fs::read_to_string(&tarea.salida).unwrap_or_default();
            self.eleccion = None;
            if !ruta.is_empty() {
                aviso = self.agregar(Path::new(&ruta)).err();
                cambio = true;
            }
        }
        if let Estado::Corriendo(proceso) = &mut self.estado {
            let fin = proceso.try_wait();
            if let Some(dato) = fs::read_to_string(self.local.join("avance.txt")).ok().and_then(|t| Dato::leer(&t)) {
                self.dato = dato;
            }
            if !matches!(fin, Ok(None)) {
                let bien = fin.is_ok_and(|f| f.is_some_and(|f| f.success()));
                self.estado = if bien { Estado::Listo } else { Estado::Pausado };
                self.mirar();
                cambio = true;
            }
        }
        (cambio, aviso)
    }

    fn leer_mirada(&mut self, texto: &str) -> bool {
        // Una línea a medio escribir se deja para la próxima.
        let lineas = || texto.split_inclusive('\n').filter(|l| l.ends_with('\n')).map(|l| l.trim_end_matches(['\r', '\n']));
        let discos: Vec<Disco> = lineas().filter_map(Disco::de_texto).collect();
        let mut cambio = discos != self.discos;
        if cambio {
            let elegido = self.discos.get(self.destino).map(|d| d.raiz.clone());
            let mismo = elegido.and_then(|e| discos.iter().position(|d| d.raiz == e));
            let mas_libre = || (0..discos.len()).max_by_key(|&i| discos[i].libre);
            self.destino = mismo.or_else(mas_libre).unwrap_or(0);
            self.discos = discos;
        }
        for linea in lineas() {
            let Some((ruta, bytes)) = linea.strip_prefix("carpeta\t").and_then(|l| l.split_once('\t')) else { continue };
            let bytes = bytes.parse().ok();
            for o in self.opciones.iter_mut().filter(|o| o.carpeta.ruta.as_os_str() == ruta && o.tamano != bytes) {
                o.tamano = bytes;
                cambio = true;
            }
        }
        cambio
    }

    fn agregar(&mut self, ruta: &Path) -> Result<(), String> {
        if let Some(o) = self.opciones.iter_mut().find(|o| o.carpeta.ruta == ruta) {
            o.elegida = true;
            return Ok(());
        }
        let Some(nombre) = ruta.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return Err("Elegí una carpeta, no un disco entero.".into());
        };
        if es_de_windows(ruta) {
            return Err(format!("«{nombre}» es de Windows o de los programas: no sirve copiarla a otra instalación."));
        }
        let repetido = |n: &str| self.opciones.iter().any(|o| o.carpeta.nombre.eq_ignore_ascii_case(n));
        let libre = (1..).map(|n| if n == 1 { nombre.clone() } else { format!("{nombre} {n}") }).find(|n| !repetido(n));
        let carpeta = Carpeta { nombre: libre.unwrap_or(nombre), ruta: ruta.into() };
        self.opciones.push(Opcion { carpeta, tamano: None, elegida: true });
        self.mirar();
        Ok(())
    }

    pub fn respaldar(&mut self) -> Result<(), String> {
        let Some(disco) = self.discos.get(self.destino) else { return Err("Elegí un disco.".into()) };
        let carpetas = self.opciones.iter().filter(|o| o.elegida).map(|o| o.carpeta.clone()).collect();
        let base = Path::new(&disco.raiz).join(NOMBRE);
        self.empezar(&Encargo { modo: Modo::Respaldar, base, carpetas })
    }

    /// Las carpetas personales vuelven a su lugar en esta PC; las demás van a "Recuperado", en la del usuario.
    pub fn restaurar(&mut self, disco: usize) -> Result<(), String> {
        let Some((raiz, (_, nombres))) = self.discos.get(disco).and_then(|d| Some((&d.raiz, d.respaldo.as_ref()?))) else {
            return Err("Ese disco no tiene un respaldo.".into());
        };
        let conocidas = conocidas();
        let perfil = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        let carpetas = nombres.iter().map(|nombre| {
            let ruta = conocidas.iter().find(|c| c.nombre == *nombre).map(|c| c.ruta.clone());
            Carpeta { nombre: nombre.clone(), ruta: ruta.unwrap_or_else(|| perfil.join("Recuperado").join(nombre)) }
        });
        let encargo = Encargo { modo: Modo::Restaurar, base: Path::new(raiz).join(NOMBRE), carpetas: carpetas.collect() };
        self.empezar(&encargo)
    }

    fn empezar(&mut self, encargo: &Encargo) -> Result<(), String> {
        let escrito = fs::create_dir_all(&self.local).and_then(|()| fs::write(self.local.join("encargo.txt"), encargo.texto()));
        escrito.map_err(|e| format!("No se pudo empezar: {e}"))?;
        self.modo = encargo.modo;
        self.seguir()
    }

    pub fn seguir(&mut self) -> Result<(), String> {
        let _ = fs::remove_file(self.local.join("avance.txt"));
        let proceso = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg(COPIAR)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
                .spawn()
        });
        self.dato = Dato::default();
        self.estado = Estado::Corriendo(proceso.map_err(|e| format!("No se pudo empezar: {e}"))?);
        Ok(())
    }

    /// Al soltar el proceso se cierra su entrada y termina solo.
    pub fn pausar(&mut self) {
        if self.corriendo() {
            self.estado = Estado::Pausado;
        }
    }

    /// Se olvida de lo que quedó a medias o esconde el resultado. Lo ya copiado queda en el disco.
    pub fn descartar(&mut self) {
        let _ = fs::remove_file(self.local.join("encargo.txt"));
        self.estado = Estado::Nada;
    }
}

fn propio(args: &[String], salida: PathBuf) -> Option<Tarea> {
    lanzar(std::env::current_exe().ok().as_deref(), args, salida).ok()
}

fn conocidas() -> Vec<Carpeta> {
    let lugares = [
        ("Escritorio", FOLDERID_Desktop),
        ("Documentos", FOLDERID_Documents),
        ("Imágenes", FOLDERID_Pictures),
        ("Videos", FOLDERID_Videos),
        ("Música", FOLDERID_Music),
        ("Descargas", FOLDERID_Downloads),
    ];
    let con_ruta = |(nombre, id): (&str, GUID)| Some(Carpeta { nombre: nombre.into(), ruta: conocida(&id)? });
    lugares.into_iter().filter_map(con_ruta).collect()
}

fn conocida(id: &GUID) -> Option<PathBuf> {
    let mut texto = null_mut();
    // SAFETY: Windows devuelve una cadena terminada en nulo que hay que liberar, también si falla.
    unsafe {
        let bien = SHGetKnownFolderPath(id, 0, null_mut(), &raw mut texto) == 0;
        let ruta = bien.then(|| {
            let largo = (0..).take_while(|&i| *texto.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(texto, largo)).into()
        });
        CoTaskMemFree(texto.cast::<core::ffi::c_void>().cast_const());
        ruta
    }
}

/// Copiar estas carpetas no sirve para reinstalar nada y puede traer problemas.
fn es_de_windows(ruta: &Path) -> bool {
    let ruta = ruta.to_string_lossy().to_lowercase();
    ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().any(|v| {
        let base = std::env::var(v).unwrap_or_default().to_lowercase();
        !base.is_empty() && ruta.strip_prefix(&base).is_some_and(|resto| resto.is_empty() || resto.starts_with('\\'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_discos_y_el_avance_pasan_por_texto() {
        let mut disco = Disco { raiz: "D:\\".into(), etiqueta: "Datos viejos".into(), libre: 9, fat32: true, respaldo: None };
        assert_eq!(Disco::de_texto(&disco.texto()), Some(disco.clone()));
        disco.respaldo = Some((123, vec!["Escritorio".into(), "Mis cosas".into()]));
        assert_eq!(Disco::de_texto(&disco.texto()), Some(disco));
        let dato = Dato { fase: 1, hecho: 5, total: 20, falta: 5, archivos: 2, fallas: 1, mensaje: "algo".into() };
        assert_eq!(Dato::leer(&dato.texto()), Some(dato.clone()));
        assert_eq!(dato.parte(), 0.25);
        for cortado in ["", "1\t5", "1\t5\t20\t5\t2\t1\talg"] {
            assert_eq!(Dato::leer(cortado), None);
        }
    }

    #[test]
    fn encuentra_las_carpetas_de_esta_pc() {
        let carpetas = conocidas();
        assert!(carpetas.iter().any(|c| c.nombre == "Escritorio" && c.ruta.is_dir()));
    }

    #[test]
    fn no_acepta_carpetas_de_windows_ni_discos_enteros() {
        let mut r = Respaldo::cargar();
        let antes = r.opciones.len();
        for mala in ["C:\\", r"C:\Windows\System32", r"C:\Program Files", r"C:\PROGRAM FILES (X86)\Steam"] {
            assert!(r.agregar(Path::new(mala)).is_err(), "{mala}");
        }
        assert_eq!(r.opciones.len(), antes);
        assert!(!es_de_windows(Path::new(r"C:\Windows viejo")));
    }

    #[test]
    fn elige_el_disco_con_mas_lugar_y_respeta_el_cambio() {
        let mut r = Respaldo::cargar();
        let ruta = r.opciones[0].carpeta.ruta.display().to_string();
        let texto = format!("disco\tD:\\\t\t10\tfalse\r\ndisco\tE:\\\tUSB\t50\ttrue\r\ncarpeta\t{ruta}\t77\r\ncarpeta\tcort");
        assert!(r.leer_mirada(&texto));
        assert_eq!((r.destino, r.discos[0].nombre(), r.discos[1].nombre()), (1, "Disco D:".into(), "USB (E:)".into()));
        assert_eq!(r.opciones[0].tamano, Some(77));
        r.destino = 0;
        assert!(!r.leer_mirada(&texto), "sin novedades no hay que redibujar");
        assert!(r.leer_mirada("disco\tE:\\\tUSB\t50\ttrue\ndisco\tD:\\\t\t9\tfalse\n"));
        assert_eq!(r.destino, 1, "sigue en D aunque cambie de lugar");
    }
}
