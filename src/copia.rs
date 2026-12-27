//! Copiar carpetas, comprobar cada copia y poder retomar si se corta. Corre en un proceso aparte.
//!
//! Cada archivo se escribe con otro nombre y recién al terminar toma el suyo: nunca queda uno a medias que parezca
//! entero. Después se relee desde el disco, sin la memoria de Windows, y se compara su huella con la del original.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, FileTimes, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::UNIX_EPOCH;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN,
};

pub const REGISTRO: &str = "registro.txt";
const PARCIAL: &str = ".parcial-bublestart";
const BLOQUE: usize = 1 << 20;
/// Desde este tamaño los archivos van de a uno: de a varios harían saltar al disco de un lado a otro.
const GRANDE: u64 = 8 << 20;
const HILOS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Modo {
    Respaldar,
    Restaurar,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Carpeta {
    /// Cómo se llama adentro del respaldo.
    pub nombre: String,
    pub ruta: PathBuf,
}

/// Lo que hay que hacer. Queda escrito hasta que termina: de ahí se retoma.
#[derive(Debug, Clone, PartialEq)]
pub struct Encargo {
    pub modo: Modo,
    pub base: PathBuf,
    pub carpetas: Vec<Carpeta>,
}

impl Encargo {
    pub fn texto(&self) -> String {
        let modo = if self.modo == Modo::Respaldar { "respaldar" } else { "restaurar" };
        let mut texto = format!("{modo}\t{}\n", self.base.display());
        for c in &self.carpetas {
            texto.push_str(&format!("{}\t{}\n", c.nombre, c.ruta.display()));
        }
        texto
    }

    pub fn leer(texto: &str) -> Option<Self> {
        let mut lineas = texto.lines().map(|l| l.split_once('\t'));
        let (modo, base) = lineas.next()??;
        let modo = match modo {
            "respaldar" => Modo::Respaldar,
            "restaurar" => Modo::Restaurar,
            _ => return None,
        };
        let carpetas: Option<Vec<_>> =
            lineas.map(|l| l.map(|(nombre, ruta)| Carpeta { nombre: nombre.into(), ruta: ruta.into() })).collect();
        carpetas.filter(|c| !c.is_empty()).map(|carpetas| Self { modo, base: base.into(), carpetas })
    }
}

/// Cómo va. Los hilos suman y el proceso lo escribe para la ventana.
#[derive(Default)]
pub struct Avance {
    /// 0 mirando qué hay, 1 copiando, 2 comprobando.
    pub fase: AtomicUsize,
    /// En bytes. Cada archivo cuenta dos veces: al copiarlo y al comprobarlo.
    pub hecho: AtomicU64,
    pub total: AtomicU64,
    /// Lo que queda para la fase siguiente, así la ventana dice cuánto falta de esta.
    pub despues: AtomicU64,
    pub archivos: AtomicUsize,
    pub fallas: Mutex<Vec<String>>,
}

impl Avance {
    fn falla(&self, ruta: &Path, motivo: &str) {
        self.fallas.lock().unwrap().push(format!("{}: {motivo}", ruta.display()));
    }
}

/// Lo que se sabe de un archivo ya copiado.
#[derive(Debug, Clone, PartialEq)]
pub struct Anotado {
    pub comprobado: bool,
    huella: String,
    pub largo: u64,
    fecha: u64,
}

/// La última línea de cada archivo es la que vale. Una línea cortada por un apagón no tiene todos los campos o no
/// termina en salto de línea.
pub fn leer_registro(texto: &str) -> HashMap<String, Anotado> {
    let mut anotados = HashMap::new();
    for linea in texto.split_inclusive('\n').filter_map(|l| l.strip_suffix('\n')) {
        let campos: Vec<&str> = linea.split('\t').collect();
        let [estado @ ("C" | "V"), huella, largo, fecha, clave] = campos[..] else { continue };
        if let (64, Ok(largo), Ok(fecha)) = (huella.len(), largo.parse(), fecha.parse()) {
            anotados.insert(clave.into(), Anotado { comprobado: estado == "V", huella: huella.into(), largo, fecha });
        }
    }
    anotados
}

struct Huella(BCRYPT_HASH_HANDLE);

impl Huella {
    fn nueva() -> io::Result<Self> {
        let mut h: BCRYPT_HASH_HANDLE = null_mut();
        // SAFETY: Windows reserva la memoria del objeto cuando se le pasa nulo.
        let estado = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &raw mut h, null_mut(), 0, null(), 0, 0) };
        if estado == 0 { Ok(Self(h)) } else { Err(io::Error::other("no se pudo calcular la huella")) }
    }

    fn sumar(&mut self, datos: &[u8]) -> io::Result<()> {
        // SAFETY: el bloque vive toda la llamada y nunca pasa de BLOQUE bytes; no se modifica.
        let estado = unsafe { BCryptHashData(self.0, datos.as_ptr(), datos.len() as u32, 0) };
        if estado == 0 { Ok(()) } else { Err(io::Error::other("no se pudo calcular la huella")) }
    }

    fn texto(self) -> io::Result<String> {
        let mut bytes = [0u8; 32];
        // SAFETY: el destino mide lo que ocupa una huella SHA-256.
        let estado = unsafe { BCryptFinishHash(self.0, bytes.as_mut_ptr(), 32, 0) };
        if estado != 0 {
            return Err(io::Error::other("no se pudo calcular la huella"));
        }
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Huella {
    fn drop(&mut self) {
        // SAFETY: es nuestra y no se usa más.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

#[derive(Debug, Clone)]
struct Archivo {
    clave: String,
    de: PathBuf,
    a: PathBuf,
    largo: u64,
    fecha: u64,
}

fn con_sufijo(ruta: &Path, sufijo: &str) -> PathBuf {
    let mut texto: OsString = ruta.as_os_str().into();
    texto.push(sufijo);
    texto.into()
}

fn fecha(m: &fs::Metadata) -> u64 {
    m.modified().ok().and_then(|f| f.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// Los pendrives guardan la hora de a dos segundos.
fn es_igual(m: &fs::Metadata, largo: u64, f: u64) -> bool {
    m.len() == largo && fecha(m).abs_diff(f) <= 2
}

/// Archivos ocultos que Windows arma solo en cada PC.
fn es_propio_de_la_pc(nombre: &str) -> bool {
    nombre.eq_ignore_ascii_case("desktop.ini") || nombre.eq_ignore_ascii_case("thumbs.db")
}

/// Recorre una carpeta sin seguir accesos a otras: podrían llevar afuera o volver sobre sí mismos.
fn recorrer(de: &Path, a: &Path, clave: &str, salvo: &Path, archivos: &mut Vec<Archivo>, avance: &Avance) {
    let entradas = match fs::read_dir(de) {
        Ok(e) => e,
        Err(e) => return avance.falla(de, &motivo(&e)),
    };
    if let Err(e) = fs::create_dir_all(a) {
        return avance.falla(a, &motivo(&e));
    }
    for entrada in entradas.flatten() {
        let (ruta, nombre) = (entrada.path(), entrada.file_name());
        let Ok(m) = entrada.metadata() else {
            avance.falla(&ruta, "no se pudo leer");
            continue;
        };
        let texto = nombre.to_string_lossy();
        if m.is_symlink() || ruta == salvo || texto.ends_with(PARCIAL) {
            continue;
        }
        let clave = format!("{clave}\\{texto}");
        if m.is_dir() {
            recorrer(&ruta, &a.join(&nombre), &clave, salvo, archivos, avance);
        } else if es_propio_de_la_pc(&texto) {
        } else if m.file_attributes() & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS != 0 {
            avance.falla(&ruta, "está solo en la nube, no en esta PC");
        } else {
            archivos.push(Archivo { clave, a: a.join(&nombre), de: ruta, largo: m.len(), fecha: fecha(&m) });
        }
    }
}

/// Suma lo que ocupa una carpeta, con las mismas reglas con las que se copia.
pub fn medir(carpeta: &Path) -> u64 {
    let Ok(entradas) = fs::read_dir(carpeta) else { return 0 };
    let medidas = entradas.flatten().map(|e| match e.metadata() {
        Ok(m) if m.is_symlink() => 0,
        Ok(m) if m.is_dir() => medir(&e.path()),
        Ok(_) if es_propio_de_la_pc(&e.file_name().to_string_lossy()) => 0,
        Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS == 0 => m.len(),
        _ => 0,
    });
    medidas.sum()
}

fn motivo(e: &io::Error) -> String {
    match (e.raw_os_error(), e.kind()) {
        (Some(32 | 33), _) => "lo está usando otra app".into(),
        (Some(112 | 39), _) => "no hay más espacio".into(),
        (_, ErrorKind::PermissionDenied) => "Windows no deja leerlo o escribirlo".into(),
        (_, ErrorKind::NotFound) => "ya no está".into(),
        _ => e.to_string(),
    }
}

/// Copia y devuelve la huella de lo que leyó. Si había una copia cortada de un archivo grande, vuelve a leer el
/// comienzo del original para la huella pero escribe solo lo que falta.
fn copiar(archivo: &Archivo, avance: &Avance) -> io::Result<String> {
    let parcial = con_sufijo(&archivo.a, PARCIAL);
    let mut ya = 0;
    if archivo.largo >= GRANDE {
        let bloque = BLOQUE as u64;
        ya = fs::metadata(&parcial).map_or(0, |m| m.len()) / bloque * bloque;
        if ya > archivo.largo {
            ya = 0;
        }
    }
    let mut de = OpenOptions::new().read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN).open(&archivo.de)?;
    let mut a = OpenOptions::new().write(true).create(true).truncate(ya == 0).open(&parcial)?;
    a.set_len(ya)?;
    a.seek(SeekFrom::Start(ya))?;

    let mut huella = Huella::nueva()?;
    let mut bloque = vec![0u8; BLOQUE.min(archivo.largo as usize + 1)];
    let mut leidos = 0u64;
    loop {
        // De a bloques enteros: así lo ya copiado siempre termina en el borde de uno.
        let mut n = 0;
        while n < bloque.len() {
            match de.read(&mut bloque[n..])? {
                0 => break,
                mas => n += mas,
            }
        }
        if n == 0 {
            break;
        }
        huella.sumar(&bloque[..n])?;
        if leidos >= ya {
            a.write_all(&bloque[..n])?;
        }
        leidos += n as u64;
        avance.hecho.fetch_add(n as u64, Relaxed);
    }
    let m = de.metadata()?;
    if leidos != archivo.largo || !es_igual(&m, archivo.largo, archivo.fecha) {
        return Err(io::Error::other("cambió mientras se copiaba"));
    }
    // La marca de "bajado de internet" va aparte; sin ella Windows dejaría de advertir al abrirlo.
    const MARCA: &str = ":Zone.Identifier";
    if let Ok(marca) = fs::read(con_sufijo(&archivo.de, MARCA)) {
        let _ = fs::write(con_sufijo(&parcial, MARCA), marca);
    }
    let _ = m.modified().and_then(|f| a.set_times(FileTimes::new().set_modified(f)));
    drop(a);
    fs::rename(&parcial, &archivo.a)?;
    huella.texto()
}

/// La huella de lo que quedó en el disco. Sin memoria intermedia: si no, Windows devolvería lo que acaba de escribir.
fn releer(ruta: &Path, avance: &Avance) -> io::Result<String> {
    const BORDE: usize = 4096;
    let mut f = OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN).open(ruta)?;
    let largo = (f.metadata()?.len() as usize + 1).next_multiple_of(BORDE).min(BLOQUE);
    let mut memoria = vec![0u8; largo + BORDE];
    let corrido = memoria.as_ptr().align_offset(BORDE);
    let bloque = &mut memoria[corrido..corrido + largo];
    let mut huella = Huella::nueva()?;
    loop {
        let n = f.read(bloque)?;
        huella.sumar(&bloque[..n])?;
        avance.hecho.fetch_add(n as u64, Relaxed);
        if n < largo {
            return huella.texto();
        }
    }
}

/// Reparte el trabajo. Con `Err` se corta todo: no tiene sentido seguir.
fn repartir<T: Sync>(cosas: &[T], hilos: usize, hacer: impl Fn(&T) -> Result<(), String> + Sync) -> Result<(), String> {
    let (proxima, grave) = (AtomicUsize::new(0), Mutex::new(None));
    std::thread::scope(|s| {
        for _ in 0..hilos.min(cosas.len()) {
            s.spawn(|| {
                while grave.lock().unwrap().is_none() {
                    let Some(cosa) = cosas.get(proxima.fetch_add(1, Relaxed)) else { break };
                    if let Err(e) = hacer(cosa) {
                        *grave.lock().unwrap() = Some(e);
                    }
                }
            });
        }
    });
    grave.into_inner().unwrap().map_or(Ok(()), Err)
}

/// Los chicos primero y de a varios; los grandes, de a uno.
fn por_tamano<T: Sync>(
    mut cosas: Vec<T>,
    largo: impl Fn(&T) -> u64,
    hacer: impl Fn(&T) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let grandes = cosas.extract_if(.., |c| largo(c) >= GRANDE).collect::<Vec<_>>();
    repartir(&cosas, HILOS, &hacer)?;
    repartir(&grandes, 1, &hacer)
}

/// Dónde va un archivo al restaurar, y si ya estaba. Nunca pisa uno distinto.
fn lugar_libre(archivo: &Archivo) -> (PathBuf, bool) {
    let base = archivo.a.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let extension = archivo.a.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut lugar = archivo.a.clone();
    for n in 1.. {
        match fs::symlink_metadata(&lugar) {
            Ok(m) if es_igual(&m, archivo.largo, archivo.fecha) => return (lugar, true),
            Ok(_) => {
                let numero = if n == 1 { String::new() } else { format!(" {n}") };
                lugar = archivo.a.with_file_name(format!("{base} (respaldo{numero}){extension}"));
            }
            Err(_) => break,
        }
    }
    (lugar, false)
}

/// Hace el encargo entero. `registro` es donde anota lo que va terminando; `libre`, los bytes que entran en el destino, y
/// `maximo`, los que acepta en un solo archivo.
/// Los archivos que fallan quedan en `avance.fallas`; devuelve `Err` si hubo que cortar.
pub fn correr(encargo: &Encargo, registro: &Path, libre: u64, maximo: u64, avance: &Avance) -> Result<(), String> {
    let respaldando = encargo.modo == Modo::Respaldar;
    let mut archivos = Vec::new();
    for c in &encargo.carpetas {
        let adentro = encargo.base.join(&c.nombre);
        let (de, a) = if respaldando { (&c.ruta, &adentro) } else { (&adentro, &c.ruta) };
        recorrer(de, a, &c.nombre, &encargo.base, &mut archivos, avance);
    }
    let leer = |ruta: &Path| leer_registro(&String::from_utf8_lossy(&fs::read(ruta).unwrap_or_default()));
    let anotados = leer(registro);
    // Al restaurar, la huella buena es la que se anotó al hacer el respaldo.
    let originales = if respaldando { HashMap::new() } else { leer(&encargo.base.join(REGISTRO)) };

    let (mut por_copiar, mut por_comprobar) = (Vec::new(), Vec::new());
    let (mut total, mut hecho, mut falta) = (0, 0, 0);
    for mut archivo in archivos {
        let largo = archivo.largo;
        if largo > maximo {
            avance.falla(&archivo.de, "es muy grande para ese disco: los FAT32 aceptan hasta 4 GB por archivo");
            continue;
        }
        total += 2 * largo;
        let estaba = if respaldando {
            fs::metadata(&archivo.a).is_ok_and(|m| m.len() == largo)
        } else {
            let (lugar, estaba) = lugar_libre(&archivo);
            archivo.a = lugar;
            estaba
        };
        let anotado = anotados.get(&archivo.clave).filter(|n| n.largo == largo && n.fecha.abs_diff(archivo.fecha) <= 2);
        match anotado.or_else(|| originales.get(&archivo.clave)) {
            Some(n) if estaba && n.comprobado && anotado.is_some() => {
                hecho += 2 * largo;
                avance.archivos.fetch_add(1, Relaxed);
            }
            Some(n) if estaba => {
                hecho += largo;
                por_comprobar.push((archivo, n.huella.clone()));
            }
            _ => {
                falta += largo.saturating_sub(fs::metadata(con_sufijo(&archivo.a, PARCIAL)).map_or(0, |m| m.len()));
                por_copiar.push(archivo);
            }
        }
    }
    avance.total.store(total, Relaxed);
    avance.hecho.store(hecho, Relaxed);
    let sin_comprobar = por_copiar.iter().chain(por_comprobar.iter().map(|(a, _)| a)).map(|a| a.largo).sum();
    avance.despues.store(sin_comprobar, Relaxed);
    if falta > libre {
        return Err(format!("no entra: hacen falta {} más", tamano(falta - libre)));
    }

    let salida = OpenOptions::new().create(true).append(true).open(registro);
    let salida = Mutex::new(salida.map_err(|e| format!("no se pudo escribir el registro ({})", motivo(&e)))?);
    // Por si la última línea quedó cortada.
    let _ = salida.lock().unwrap().write_all(b"\n");
    let anotar = |estado: &str, archivo: &Archivo, huella: &str| {
        let linea = format!("{estado}\t{huella}\t{}\t{}\t{}\n", archivo.largo, archivo.fecha, archivo.clave);
        let escrito = salida.lock().unwrap().write_all(linea.as_bytes());
        escrito.map_err(|e| format!("no se pudo escribir el registro ({})", motivo(&e)))
    };
    // Una falla de un archivo se anota y se sigue; sin espacio o sin disco, no.
    let anotar_falla = |archivo: &Archivo, e: &io::Error| {
        if matches!(e.raw_os_error(), Some(112 | 39)) {
            return Err("no hay más espacio en el destino".into());
        }
        if !encargo.base.exists() {
            return Err("se desconectó el disco del respaldo".to_string());
        }
        avance.falla(&archivo.de, &motivo(e));
        Ok(())
    };
    let copiar_y_anotar = |archivo: &Archivo| -> Result<Option<String>, String> {
        let antes = avance.hecho.load(Relaxed);
        match copiar(archivo, avance) {
            Ok(huella) => {
                let mala = originales.get(&archivo.clave).is_some_and(|n| n.huella != huella);
                if mala {
                    let _ = fs::remove_file(&archivo.a);
                    avance.falla(&archivo.de, "la copia del respaldo está dañada, así que no se restauró");
                    return Ok(None);
                }
                anotar("C", archivo, &huella)?;
                Ok(Some(huella))
            }
            Err(e) => {
                // Que lo que no se copió no deje la barra corta.
                let sumado = avance.hecho.load(Relaxed).saturating_sub(antes).min(archivo.largo);
                avance.hecho.fetch_add(2 * archivo.largo - sumado, Relaxed);
                anotar_falla(archivo, &e).map(|()| None)
            }
        }
    };

    avance.fase.store(1, Relaxed);
    let copiados = Mutex::new(por_comprobar);
    por_tamano(por_copiar, |a| a.largo, |archivo| {
        if let Some(huella) = copiar_y_anotar(archivo)? {
            copiados.lock().unwrap().push((archivo.clone(), huella));
        }
        Ok(())
    })?;

    avance.despues.store(0, Relaxed);
    avance.fase.store(2, Relaxed);
    por_tamano(copiados.into_inner().unwrap(), |(a, _)| a.largo, |(archivo, huella)| {
        let bien = match releer(&archivo.a, avance) {
            Ok(h) => h == *huella,
            Err(e) => return anotar_falla(archivo, &e),
        };
        if bien {
            avance.archivos.fetch_add(1, Relaxed);
            return anotar("V", archivo, huella);
        }
        if !respaldando {
            avance.falla(&archivo.a, "no coincide con el respaldo");
            return Ok(());
        }
        // Se escribió mal: otra vez, y si vuelve a fallar el disco no es de fiar.
        let _ = fs::remove_file(&archivo.a);
        let Some(huella) = copiar_y_anotar(archivo)? else { return Ok(()) };
        if releer(&archivo.a, avance).is_ok_and(|h| h == huella) {
            avance.archivos.fetch_add(1, Relaxed);
            return anotar("V", archivo, &huella);
        }
        let _ = fs::remove_file(&archivo.a);
        avance.falla(&archivo.de, "se copió dos veces y las dos quedó distinto: puede fallar el disco de destino");
        Ok(())
    })
}

/// "31,4 GB".
pub fn tamano(bytes: u64) -> String {
    const UNIDADES: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut valor = bytes as f64 / 1024.0;
    let mut unidad = 0;
    while valor >= 1000.0 && unidad < UNIDADES.len() - 1 {
        valor /= 1024.0;
        unidad += 1;
    }
    let decimales = usize::from(unidad >= 2 && valor < 100.0);
    let valor = if unidad == 0 { valor.ceil() } else { valor };
    format!("{valor:.decimales$} {}", UNIDADES[unidad]).replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Caso {
        raiz: PathBuf,
        encargo: Encargo,
    }

    impl Caso {
        fn nuevo(nombre: &str) -> Self {
            let raiz = std::env::temp_dir().join(format!("bublestart-test-{nombre}-{}", std::process::id()));
            let origen = raiz.join("origen");
            fs::create_dir_all(origen.join("sub").join("vacía")).unwrap();
            fs::write(origen.join("uno.txt"), "hola").unwrap();
            fs::write(origen.join("desktop.ini"), "de Windows").unwrap();
            fs::write(origen.join("sub").join("ñandú.txt"), "").unwrap();
            fs::write(origen.join("sub").join("grande.bin"), datos(GRANDE as usize + 12345)).unwrap();
            let base = raiz.join("respaldo");
            fs::create_dir_all(&base).unwrap();
            let carpetas = vec![Carpeta { nombre: "Docs".into(), ruta: origen }];
            Self { raiz, encargo: Encargo { modo: Modo::Respaldar, base, carpetas } }
        }

        fn correr(&self) -> (Result<(), String>, Avance) {
            let avance = Avance::default();
            let registro = match self.encargo.modo {
                Modo::Respaldar => self.encargo.base.join(REGISTRO),
                Modo::Restaurar => self.raiz.join("restaurado.txt"),
            };
            (correr(&self.encargo, &registro, u64::MAX, u64::MAX, &avance), avance)
        }

        fn bien(&self) -> Avance {
            let (fin, avance) = self.correr();
            assert_eq!(fin, Ok(()));
            assert_eq!(*avance.fallas.lock().unwrap(), Vec::<String>::new());
            assert_eq!(avance.hecho.load(Relaxed), avance.total.load(Relaxed));
            avance
        }

        fn copia(&self, ruta: &str) -> PathBuf {
            self.encargo.base.join("Docs").join(ruta)
        }

        fn original(&self, ruta: &str) -> PathBuf {
            self.raiz.join("origen").join(ruta)
        }
    }

    impl Drop for Caso {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.raiz);
        }
    }

    fn datos(largo: usize) -> Vec<u8> {
        (0..largo).map(|i| (i * 31 + i / 251) as u8).collect()
    }

    #[test]
    fn copia_todo_y_lo_comprueba() {
        let c = Caso::nuevo("copia");
        let avance = c.bien();
        assert_eq!(avance.archivos.load(Relaxed), 3);
        assert_eq!(2 * medir(&c.original("")), avance.total.load(Relaxed), "la ventana anuncia lo que se copia");
        assert_eq!(fs::read(c.copia(r"sub\grande.bin")).unwrap(), fs::read(c.original(r"sub\grande.bin")).unwrap());
        assert!(c.copia(r"sub\vacía").is_dir() && c.copia(r"sub\ñandú.txt").is_file());
        let registro = leer_registro(&fs::read_to_string(c.encargo.base.join(REGISTRO)).unwrap());
        assert!(registro.len() == 3 && registro.values().all(|n| n.comprobado));
        let fecha_de = |r: PathBuf| fecha(&fs::metadata(r).unwrap());
        assert_eq!(fecha_de(c.copia("uno.txt")), fecha_de(c.original("uno.txt")));
    }

    #[test]
    fn otra_vez_solo_copia_lo_que_cambio() {
        let c = Caso::nuevo("cambio");
        c.bien();
        // Si la copia se volviera a escribir, esta alteración del mismo largo desaparecería.
        fs::write(c.copia("uno.txt"), "HOLA").unwrap();
        fs::write(c.original(r"sub\ñandú.txt"), "ahora tiene algo").unwrap();
        c.bien();
        assert_eq!(fs::read_to_string(c.copia("uno.txt")).unwrap(), "HOLA");
        assert_eq!(fs::read_to_string(c.copia(r"sub\ñandú.txt")).unwrap(), "ahora tiene algo");
    }

    #[test]
    fn retoma_un_archivo_cortado() {
        let c = Caso::nuevo("retoma");
        let (grande, parcial) = (c.original(r"sub\grande.bin"), con_sufijo(&c.copia(r"sub\grande.bin"), PARCIAL));
        fs::create_dir_all(parcial.parent().unwrap()).unwrap();
        fs::write(&parcial, &fs::read(&grande).unwrap()[..3 * BLOQUE + 77]).unwrap();
        c.bien();
        assert_eq!(fs::read(c.copia(r"sub\grande.bin")).unwrap(), fs::read(&grande).unwrap());
        assert!(!parcial.exists());
    }

    #[test]
    fn si_lo_cortado_estaba_mal_lo_copia_de_nuevo() {
        let c = Caso::nuevo("mal");
        let (grande, parcial) = (c.original(r"sub\grande.bin"), con_sufijo(&c.copia(r"sub\grande.bin"), PARCIAL));
        fs::create_dir_all(parcial.parent().unwrap()).unwrap();
        // Lo que deja un apagón: el archivo tiene el largo, pero los datos no llegaron al disco.
        fs::write(&parcial, vec![0u8; 5 * BLOQUE]).unwrap();
        let (fin, avance) = c.correr();
        assert_eq!((fin, avance.fallas.lock().unwrap().len()), (Ok(()), 0));
        assert_eq!(fs::read(c.copia(r"sub\grande.bin")).unwrap(), fs::read(&grande).unwrap());
    }

    #[test]
    fn lo_copiado_sin_comprobar_se_comprueba_al_retomar() {
        let c = Caso::nuevo("comprueba");
        c.bien();
        let registro = c.encargo.base.join(REGISTRO);
        let texto = fs::read_to_string(&registro).unwrap();
        let sin_v: String = texto.split_inclusive('\n').filter(|l| !l.starts_with('V')).collect();
        fs::write(&registro, sin_v + "V\tcortada").unwrap();
        fs::write(c.copia("uno.txt"), "HOLA").unwrap();
        let (fin, avance) = c.correr();
        assert_eq!((fin, avance.fallas.lock().unwrap().len()), (Ok(()), 0));
        assert_eq!(fs::read_to_string(c.copia("uno.txt")).unwrap(), "hola", "la copia dañada se rehízo");
    }

    #[test]
    fn restaurar_no_pisa_lo_que_ya_hay() {
        let mut c = Caso::nuevo("restaura");
        c.bien();
        let nueva = c.raiz.join("nueva");
        fs::create_dir_all(&nueva).unwrap();
        fs::write(nueva.join("uno.txt"), "otra versión").unwrap();
        c.encargo.modo = Modo::Restaurar;
        c.encargo.carpetas[0].ruta = nueva.clone();
        for _ in 0..2 {
            c.bien();
            assert_eq!(fs::read_to_string(nueva.join("uno.txt")).unwrap(), "otra versión");
            assert_eq!(fs::read_to_string(nueva.join("uno (respaldo).txt")).unwrap(), "hola");
            assert!(!nueva.join("uno (respaldo 2).txt").exists(), "la segunda vez reconoce lo ya restaurado");
        }
        assert_eq!(fs::metadata(nueva.join(r"sub\grande.bin")).unwrap().len(), GRANDE + 12345);
    }

    #[test]
    fn restaurar_avisa_si_el_respaldo_se_dano() {
        let mut c = Caso::nuevo("danado");
        c.bien();
        fs::write(c.copia("uno.txt"), "hxla").unwrap();
        c.encargo.modo = Modo::Restaurar;
        c.encargo.carpetas[0].ruta = c.raiz.join("nueva");
        let (fin, avance) = c.correr();
        assert_eq!(fin, Ok(()));
        assert!(avance.fallas.lock().unwrap()[0].contains("dañada"));
        assert!(!c.raiz.join("nueva").join("uno.txt").exists());
    }

    #[test]
    fn un_archivo_en_uso_no_frena_a_los_demas() {
        let c = Caso::nuevo("uso");
        let _abierto = OpenOptions::new().read(true).write(true).share_mode(0).open(c.original("uno.txt")).unwrap();
        let (fin, avance) = c.correr();
        assert_eq!(fin, Ok(()));
        let fallas = avance.fallas.lock().unwrap();
        assert!(fallas.len() == 1 && fallas[0].contains("lo está usando otra app"), "{fallas:?}");
        assert!(c.copia(r"sub\grande.bin").exists());
        assert_eq!(avance.hecho.load(Relaxed), avance.total.load(Relaxed));
    }

    #[test]
    fn sin_lugar_no_empieza() {
        let c = Caso::nuevo("lugar");
        let (registro, avance) = (c.encargo.base.join(REGISTRO), Avance::default());
        // En un FAT32 el grande no entra, pero los demás sí.
        assert_eq!(correr(&c.encargo, &registro, 1000, GRANDE, &avance), Ok(()));
        assert!(avance.fallas.lock().unwrap()[0].contains("FAT32") && c.copia("uno.txt").exists());
        let fin = correr(&c.encargo, &registro, 1000, u64::MAX, &Avance::default());
        assert!(fin.unwrap_err().contains("no entra"));
        assert!(!c.copia(r"sub\grande.bin").exists());
    }

    #[test]
    fn el_encargo_se_guarda_y_se_vuelve_a_leer() {
        let c = Caso::nuevo("encargo");
        assert_eq!(Encargo::leer(&c.encargo.texto()), Some(c.encargo.clone()));
        for roto in ["", "respaldar", "borrar\tD:\\x\na\tb\n", "respaldar\tD:\\x\n", "respaldar\tD:\\x\nsin ruta\n"] {
            assert_eq!(Encargo::leer(roto), None, "{roto}");
        }
    }

    #[test]
    fn escribe_los_tamanos() {
        let casos = [(0, "0 KB"), (1, "1 KB"), (5 << 20, "5 MB"), (33_758_083_678, "31,4 GB"), (500 << 30, "500 GB")];
        for (bytes, texto) in casos {
            assert_eq!(tamano(bytes), texto);
        }
    }
}
