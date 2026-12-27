//! Todo lo que se le pide a winget y cómo se interpreta lo que responde.

use crate::catalogo::Origen;
use std::path::{Path, PathBuf};

/// Ruta fija de winget. No se busca en el PATH ni junto al .exe: ahí alguien podría dejar uno falso.
pub fn ruta() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let ruta = PathBuf::from(base).join(r"Microsoft\WindowsApps\winget.exe");
    // Es un alias de Windows: `exists` lo da por roto, `symlink_metadata` no.
    ruta.symlink_metadata().is_ok().then_some(ruta)
}

/// Argumentos para instalar. `None` si la app no se instala con winget.
pub fn args_instalar(origen: &Origen) -> Option<Vec<&str>> {
    let (id, fuente) = match origen {
        Origen::Winget(id) => (id, "winget"),
        Origen::Tienda(id) => (id, "msstore"),
        Origen::Web(_) => return None,
    };
    Some(vec![
        "install",
        "--id",
        id,
        "--exact",
        "--source",
        fuente,
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ])
}

/// Solo para apps que ya están en la PC. winget corre el desinstalador que la app dejó registrado en Windows.
pub fn args_desinstalar(origen: &Origen) -> Option<Vec<&str>> {
    let (id, fuente) = match origen {
        Origen::Winget(id) => (id, "winget"),
        Origen::Tienda(id) => (id, "msstore"),
        Origen::Web(_) => return None,
    };
    Some(vec![
        "uninstall",
        "--id",
        id,
        "--exact",
        "--source",
        fuente,
        "--silent",
        "--accept-source-agreements",
        "--disable-interactivity",
    ])
}

/// Pregunta si una app sigue instalada: termina bien si está y con `no_la_encuentra` si no.
pub fn args_comprobar(origen: &Origen) -> Option<Vec<&str>> {
    let (id, fuente) = match origen {
        Origen::Winget(id) => (id, "winget"),
        Origen::Tienda(id) => (id, "msstore"),
        Origen::Web(_) => return None,
    };
    Some(vec!["list", "--id", id, "--exact", "--source", fuente, "--accept-source-agreements", "--disable-interactivity"])
}

/// Un .msi instalado para toda la PC no pide permiso por su cuenta: falla con uno de estos códigos de Windows
/// Installer, que winget escribe al final. Chrome es uno de esos.
pub fn falto_permiso(salida: &str) -> bool {
    let codigo = salida.split(|c: char| !c.is_ascii_digit()).rfind(|n| !n.is_empty());
    matches!(codigo, Some("1603" | "1730" | "1925"))
}

/// Dónde queda lo que responde winget al instalar esa app.
pub fn registro(carpeta: &Path, origen: &Origen) -> PathBuf {
    carpeta.join(format!("{}.log", origen.texto().replace(':', "-")))
}

/// La app se niega a instalarse con permiso de administrador, como Spotify.
pub const SIN_ADMINISTRADOR: i32 = 0x8A15_0056_u32 as i32;

/// winget no la relaciona con nada instalado, o hay más de una: se desinstala desde Windows.
pub fn no_la_encuentra(codigo: i32) -> bool {
    matches!(codigo as u32, 0x8A15_0014 | 0x8A15_0016)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fin {
    Lista,
    YaEstaba,
    Reiniciar,
    Fallo(String),
}

pub fn interpretar(codigo: i32) -> Fin {
    let motivo = match codigo as u32 {
        0 => return Fin::Lista,
        0x8A15_002B | 0x8A15_0061 | 0x8A15_010D => return Fin::YaEstaba,
        0x8A15_0109 | 0x8A15_010B => return Fin::Reiniciar,
        0x8A15_0011 => "El instalador no coincide con el original, así que no se ejecutó",
        0x8A15_0014 => "winget ya no ofrece esta app",
        0x8A15_0010 => "No hay versión para esta PC",
        0x8A15_0008 => "No se pudo descargar. Revisá la conexión",
        0x8A15_0107 | 0x8007_2EE7 | 0x8007_2EFD => "No hay conexión a internet",
        0x8A15_0056 => "No se instala como administrador. Abrí bublestart sin ese permiso",
        0x8A15_0101 | 0x8A15_0103 => "La app está abierta. Cerrala y reintentá",
        0x8A15_0102 => "Windows está instalando otra cosa. Reintentá en un rato",
        0x8A15_0104 => "Le falta otro programa para funcionar",
        0x8A15_0105 => "No hay espacio en el disco",
        0x8A15_0106 => "No alcanza la memoria. Cerrá otras apps y reintentá",
        0x8A15_010A => "Hay que reiniciar Windows antes de instalarla",
        0x8A15_010C => "Se canceló el instalador",
        otro => return Fin::Fallo(format!("El instalador falló (código 0x{otro:08X})")),
    };
    Fin::Fallo(motivo.into())
}

#[derive(Debug, PartialEq)]
pub enum Fase<'a> {
    Buscando,
    Descargando(&'a str),
    Instalando,
}

/// Qué está haciendo winget, según lo que lleva escrito. No depende del idioma:
/// la línea de descarga es una palabra y una URL, y después de ella verifica e instala.
pub fn fase(salida: &str) -> Fase<'_> {
    let mut fase = Fase::Buscando;
    for linea in salida.split(['\r', '\n']).map(str::trim) {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        if let [palabra, url] = partes[..]
            && url.starts_with("https://")
            && !palabra.ends_with(':')
        {
            fase = Fase::Descargando(url);
            continue;
        }
        let progreso = linea.contains(['█', '▒']) || linea.chars().all(|c| "-\\|/ ".contains(c));
        if matches!(fase, Fase::Descargando(_)) && !progreso {
            fase = Fase::Instalando;
        }
    }
    fase
}

/// IDs de un archivo de `winget export`, sin los componentes que Windows instala solo.
pub fn leer_export(json: &str) -> Vec<String> {
    const COMPONENTES: [&str; 12] = [
        "Microsoft.VCLibs",
        "Microsoft.VCRedist",
        "Microsoft.UI.Xaml",
        "Microsoft.WindowsAppRuntime",
        "Microsoft.DotNet.Native",
        "Microsoft.AppInstaller",
        "Microsoft.Edge",
        "Microsoft.GameInput",
        "Nvidia.PhysX",
        "OpenJS.NodeJS", // ya está en el catálogo como LTS
        "Python.Launcher",
        "EpicGames.EpicOnlineServices",
    ];
    json.split("\"PackageIdentifier\"")
        .skip(1)
        .filter_map(|resto| resto.split('"').nth(1))
        .filter(|id| !COMPONENTES.iter().any(|c| id.starts_with(c)))
        .map(String::from)
        .collect()
}

/// Lista las apps instaladas que tienen una versión nueva. No actualiza nada.
pub const ARGS_VERSIONES: [&str; 5] =
    ["upgrade", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"];

/// La versión nueva de una app en la tabla de `winget upgrade`. No mira los encabezados, que cambian con el idioma:
/// busca la fila que tiene el ID después del nombre y antes de las dos versiones.
pub fn version_nueva(tabla: &str, id: &str) -> Option<String> {
    tabla.split(['\r', '\n']).find_map(|fila| {
        let partes: Vec<&str> = fila.split_whitespace().collect();
        let lugar = partes.iter().rposition(|p| p.eq_ignore_ascii_case(id))?;
        (lugar > 0 && partes.len() > lugar + 2).then(|| partes[partes.len() - 1].into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instala_con_id_exacto_y_sin_saltear_la_verificacion() {
        let origen = Origen::Winget("Valve.Steam".into());
        let args = args_instalar(&origen).unwrap();
        assert_eq!(args[..6], ["install", "--id", "Valve.Steam", "--exact", "--source", "winget"]);
        assert!(!args.iter().any(|a| a.contains("ignore") || a.contains("force")));
        assert!(args_instalar(&Origen::Tienda("9X".into())).unwrap().contains(&"msstore"));
        assert_eq!(args_instalar(&Origen::Web("https://x".into())), None);
    }

    #[test]
    fn desinstala_solo_la_app_pedida() {
        let origen = Origen::Winget("Valve.Steam".into());
        let args = args_desinstalar(&origen).unwrap();
        assert_eq!(args[..6], ["uninstall", "--id", "Valve.Steam", "--exact", "--source", "winget"]);
        assert!(!args.iter().any(|a| ["--all", "--force", "--purge"].contains(a)));
        assert_eq!(args_desinstalar(&Origen::Web("https://x".into())), None);
        assert_eq!(args_comprobar(&origen).unwrap()[..6], ["list", "--id", "Valve.Steam", "--exact", "--source", "winget"]);
    }

    #[test]
    fn distingue_la_falta_de_permiso_de_otras_fallas() {
        assert!(falto_permiso("Found Google Chrome [Google.Chrome]\r\nUninstall failed with exit code: 1603\r\n"));
        assert!(falto_permiso("Error al desinstalar; código de salida: 1730"));
        for otra in ["", "Uninstall failed with exit code: 19", "Encontrado App 1603 [A.B]\ncódigo de salida: 2", "código: 16030"] {
            assert!(!falto_permiso(otra), "{otra}");
        }
    }

    #[test]
    fn interpreta_los_codigos_de_salida() {
        assert_eq!(interpretar(0), Fin::Lista);
        assert_eq!(interpretar(-1978335189), Fin::YaEstaba);
        assert_eq!(interpretar(0x8A15_0109_u32 as i32), Fin::Reiniciar);
        assert!(matches!(interpretar(0x8A15_0011_u32 as i32), Fin::Fallo(m) if m.contains("no se ejecutó")));
        assert!(matches!(interpretar(1), Fin::Fallo(m) if m.contains("0x00000001")));
    }

    #[test]
    fn reconoce_la_fase_en_cualquier_idioma() {
        assert_eq!(fase(""), Fase::Buscando);
        assert_eq!(fase("Encontrado Git [Git.Git]\r\nLicense: https://x.com/l\r\n"), Fase::Buscando);
        let bajando = "Descargando https://x.com/a.exe\r\n  \\  \r  ██▒▒  1 MB / 9 MB";
        assert_eq!(fase(bajando), Fase::Descargando("https://x.com/a.exe"));
        assert_eq!(fase(&format!("{bajando}\r\nEl hash se verificó correctamente\r\n")), Fase::Instalando);
    }

    #[test]
    fn encuentra_las_versiones_nuevas_en_cualquier_idioma() {
        let tabla = "\r   - \r\r\nNombre      Id              Versión  Disponible\r\n-----------------\r\n\
            Krita (x64) 5.3.3 (git 858d352) KDE.Krita       5.3.3.0  5.3.5.0\r\n\
            Python Launcher Python.Launcher < 3.14.7 3.15.3\r\n\
            Sigil 2.8.1 Sigil-Ebook.Sigil 2.8.1 2.8.7\r\n3 actualizaciones disponibles.\r\n";
        assert_eq!(version_nueva(tabla, "KDE.Krita").as_deref(), Some("5.3.5.0"));
        assert_eq!(version_nueva(tabla, "python.launcher").as_deref(), Some("3.15.3"));
        assert_eq!(version_nueva(tabla, "Sigil-Ebook.Sigil").as_deref(), Some("2.8.7"));
        for ajeno in ["Sigil", "KDE.Krita.Beta", "Git.Git", "Disponible"] {
            assert_eq!(version_nueva(tabla, ajeno), None, "{ajeno}");
        }
        assert_eq!(version_nueva("", "Git.Git"), None);
    }

    #[test]
    fn lee_el_export_sin_componentes() {
        let json = r#"{"Packages":[{"PackageIdentifier" : "Git.Git"},{"PackageIdentifier":"Microsoft.VCLibs.14"},{"PackageIdentifier" : "Valve.Steam"}]}"#;
        assert_eq!(leer_export(json), ["Git.Git", "Valve.Steam"]);
        assert!(leer_export("roto").is_empty());
    }
}
