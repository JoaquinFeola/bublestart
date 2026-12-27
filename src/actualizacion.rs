//! Versiones nuevas de bublestart: dónde buscarlas, cómo verificarlas y cómo reemplazar el .exe.
//! Nada se descarga ni se reemplaza sin que la persona lo pida.

use std::fmt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

const REPO: &str = "https://github.com/JoaquinFeola/bublestart/releases";
pub const PAGINA: &str = "https://github.com/JoaquinFeola/bublestart/releases/latest";

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Version([u32; 3]);

impl Version {
    pub fn actual() -> Self {
        Self::leer(env!("CARGO_PKG_VERSION")).expect("la versión de Cargo.toml es x.y.z")
    }

    /// Solo acepta `x.y.z` con números: la versión termina adentro de una dirección.
    fn leer(texto: &str) -> Option<Self> {
        let mut partes = texto.split('.').map(|p| {
            let numerica = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            numerica.then(|| p.parse().ok()).flatten()
        });
        let version = [partes.next()??, partes.next()??, partes.next()??];
        partes.next().is_none().then_some(Self(version))
    }

    fn archivo(self) -> String {
        format!("bublestart-{self}-portable.exe")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

/// El curl que trae Windows, por su ruta fija.
pub fn curl() -> Option<PathBuf> {
    let ruta = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\curl.exe");
    ruta.is_file().then_some(ruta)
}

/// `-q` va primero para que un .curlrc del usuario no cambie nada, y solo se permite https.
const COMUNES: [&str; 7] = ["-q", "--silent", "--fail", "--proto", "=https", "--proto-redir", "=https"];

/// Pregunta el tamaño de un archivo sin bajarlo.
pub fn args_medir(url: &str) -> Vec<String> {
    let propios = ["--head", "--location", "--max-time", "15", "--url", url];
    COMUNES.iter().chain(&propios).map(|a| a.to_string()).collect()
}

/// La última versión sale de la redirección de la página: la API de GitHub limita las consultas por IP.
pub fn args_buscar() -> Vec<String> {
    let propios = ["--max-time", "15", "--output", "NUL", "--write-out", "%{redirect_url}", PAGINA];
    COMUNES.iter().chain(&propios).map(|a| a.to_string()).collect()
}

/// Versión a la que lleva la redirección, si es más nueva que esta.
pub fn leer_busqueda(salida: &str, actual: Version) -> Option<Version> {
    let version = salida.trim().strip_prefix(REPO)?.strip_prefix("/tag/v")?;
    Version::leer(version).filter(|v| *v > actual)
}

/// Descarga el .exe y las huellas publicadas. Corta si la conexión queda parada medio minuto.
pub fn args_bajar(version: Version, exe: &Path, huellas: &Path) -> Vec<String> {
    let base = format!("{REPO}/download/v{version}");
    let propios = [
        "--fail-early".into(),
        "--location".into(),
        "--connect-timeout".into(),
        "15".into(),
        "--speed-limit".into(),
        "1000".into(),
        "--speed-time".into(),
        "30".into(),
        "--output".into(),
        exe.to_string_lossy().into_owned(),
        format!("{base}/{}", version.archivo()),
        "--output".into(),
        huellas.to_string_lossy().into_owned(),
        format!("{base}/SHA256SUMS.txt"),
    ];
    COMUNES.iter().map(|a| a.to_string()).chain(propios).collect()
}

fn sha256(datos: &[u8]) -> Option<String> {
    let mut huella = [0u8; 32];
    let largo = u32::try_from(datos.len()).ok()?;
    // SAFETY: los punteros y largos corresponden a los dos bloques; BCryptHash no modifica la entrada.
    let estado = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, datos.as_ptr(), largo, huella.as_mut_ptr(), 32)
    };
    (estado == 0).then(|| huella.iter().map(|b| format!("{b:02x}")).collect())
}

/// Si los datos son el .exe publicado de esa versión, según el archivo de huellas.
fn coincide(datos: &[u8], huellas: &str, version: Version) -> bool {
    let publicada = huellas.lines().find_map(|linea| {
        let (huella, archivo) = linea.split_once(char::is_whitespace)?;
        (archivo.trim().trim_start_matches('*') == version.archivo()).then_some(huella)
    });
    match (publicada, sha256(datos)) {
        (Some(p), Some(s)) => p.eq_ignore_ascii_case(&s),
        _ => false,
    }
}

/// Verifica lo descargado y lo pone en lugar de `exe`. Escribe los mismos bytes que verificó,
/// para que nadie pueda cambiar el archivo temporal en el medio.
pub fn aplicar(version: Version, bajado: &Path, huellas: &Path, exe: &Path) -> Result<(), String> {
    let datos = std::fs::read(bajado).map_err(|e| format!("no se pudo leer la descarga ({e})"))?;
    let huellas = std::fs::read_to_string(huellas).unwrap_or_default();
    if !coincide(&datos, &huellas, version) {
        return Err("la descarga no coincide con la publicada, así que no se usó".into());
    }
    reemplazar(exe, &datos).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Windows no deja cambiar el archivo en su carpeta".into(),
        _ => format!("no se pudo reemplazar el archivo ({e})"),
    })
}

/// Windows no deja pisar un .exe abierto, pero sí cambiarle el nombre.
fn reemplazar(exe: &Path, datos: &[u8]) -> std::io::Result<()> {
    let (nuevo, viejo) = (exe.with_extension("nueva"), anterior(exe));
    let _ = std::fs::remove_file(&viejo);
    let escrito = std::fs::write(&nuevo, datos).and_then(|()| std::fs::rename(exe, &viejo));
    let puesto = escrito.and_then(|()| {
        std::fs::rename(&nuevo, exe).inspect_err(|_| {
            let _ = std::fs::rename(&viejo, exe);
        })
    });
    if puesto.is_err() {
        let _ = std::fs::remove_file(&nuevo);
    }
    puesto
}

/// Dónde queda la versión reemplazada hasta que la nueva la borra.
pub fn anterior(exe: &Path) -> PathBuf {
    exe.with_extension("anterior")
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: Version = Version([0, 3, 0]);
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn carpeta(nombre: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("bublestart-test-{nombre}-{}", std::process::id()));
        std::fs::create_dir_all(&c).unwrap();
        c
    }

    #[test]
    fn avisa_solo_si_la_publicada_es_mas_nueva() {
        let leer = |v: &str| leer_busqueda(&format!("{REPO}/tag/v{v}"), V);
        assert_eq!(leer("0.3.1"), Some(Version([0, 3, 1])));
        assert_eq!(leer("0.10.0"), Some(Version([0, 10, 0])));
        assert_eq!(leer("0.3.0"), None);
        assert_eq!(leer("0.2.9"), None);
    }

    #[test]
    fn ignora_respuestas_raras() {
        for salida in [
            "",
            "https://github.com/login",
            "https://otro.com/JoaquinFeola/bublestart/releases/tag/v9.0.0",
            &format!("{REPO}/tag/v9.0"),
            &format!("{REPO}/tag/v9.0.0.1"),
            &format!("{REPO}/tag/v9.0.0/../../x"),
            &format!("{REPO}/tag/v+9.0.0"),
        ] {
            assert_eq!(leer_busqueda(salida, V), None, "{salida}");
        }
    }

    #[test]
    fn descarga_solo_por_https_y_del_repositorio() {
        let args = args_bajar(V, Path::new("a.exe"), Path::new("h.txt"));
        assert_eq!(args[0], "-q");
        assert!(args.windows(2).any(|p| p == ["--proto-redir", "=https"]));
        assert!(!args.iter().any(|a| a == "-k" || a == "--insecure"));
        let urls: Vec<_> = args.iter().filter(|a| a.starts_with("http")).collect();
        assert_eq!(urls.len(), 2);
        assert!(urls.iter().all(|u| u.starts_with(&format!("{REPO}/download/v0.3.0/"))));
    }

    #[test]
    fn compara_la_huella_del_archivo_correcto() {
        assert_eq!(sha256(b"abc").as_deref(), Some(ABC));
        assert!(coincide(b"abc", &format!("00  otro.exe\n{ABC}  bublestart-0.3.0-portable.exe\n"), V));
        assert!(coincide(b"abc", &format!("{ABC} *bublestart-0.3.0-portable.exe\r\n"), V));
        assert!(!coincide(b"abd", &format!("{ABC}  bublestart-0.3.0-portable.exe"), V));
        assert!(!coincide(b"abc", &format!("{ABC}  bublestart-0.3.0-instalador.exe"), V));
        assert!(!coincide(b"abc", "", V));
    }

    #[test]
    fn aplica_la_descarga_y_guarda_la_anterior() {
        let c = carpeta("aplica");
        let (exe, bajado, huellas) = (c.join("app.exe"), c.join("bajado"), c.join("huellas"));
        std::fs::write(&exe, "vieja").unwrap();
        std::fs::write(&bajado, "abc").unwrap();
        std::fs::write(&huellas, format!("{ABC}  bublestart-0.3.0-portable.exe")).unwrap();
        aplicar(V, &bajado, &huellas, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "abc");
        assert_eq!(std::fs::read_to_string(anterior(&exe)).unwrap(), "vieja");
        std::fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn una_descarga_alterada_no_toca_el_exe() {
        let c = carpeta("alterada");
        let (exe, bajado, huellas) = (c.join("app.exe"), c.join("bajado"), c.join("huellas"));
        std::fs::write(&exe, "vieja").unwrap();
        std::fs::write(&bajado, "otra cosa").unwrap();
        std::fs::write(&huellas, format!("{ABC}  bublestart-0.3.0-portable.exe")).unwrap();
        assert!(aplicar(V, &bajado, &huellas, &exe).unwrap_err().contains("no coincide"));
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "vieja");
        assert!(!anterior(&exe).exists());
        std::fs::remove_dir_all(c).unwrap();
    }

    #[test]
    fn si_no_puede_reemplazar_no_deja_restos() {
        let c = carpeta("falta");
        let exe = c.join("no-existe.exe");
        assert!(reemplazar(&exe, b"abc").is_err());
        assert!(!exe.with_extension("nueva").exists());
        std::fs::remove_dir_all(c).unwrap();
    }
}
