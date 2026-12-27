//! Cuánto falta de la app en curso. winget no informa el avance cuando su salida va a un archivo:
//! se mira cuánto creció lo que está bajando y se le pregunta el tamaño total al servidor.

use crate::catalogo::Origen;
use crate::sistema::{Tarea, lanzar};
use crate::{actualizacion, winget};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

enum Total {
    SinPedir,
    Pidiendo(Tarea),
    Listo(Option<u64>),
}

pub struct Medidor {
    inicio: SystemTime,
    instalando: Option<SystemTime>,
    total: Total,
    /// Lo último que se mostró: la barra nunca retrocede.
    parte: f32,
}

pub struct Avance {
    pub detalle: String,
    /// Cuánto va de la app entera, de 0 a 1. La descarga es real; la instalación se estima por tiempo.
    pub parte: f32,
}

/// Qué parte de la barra ocupa cada etapa.
const BUSCAR: f32 = 0.05;
const BAJAR: f32 = 0.65;
const INSTALAR: f32 = 1.0 - BUSCAR - BAJAR;

/// Se acerca a 1 sin llegar, para lo que no dice cuánto falta. Con `ritmo` unidades va por dos tercios.
fn estimar(hecho: f32, ritmo: f32) -> f32 {
    0.95 * (1.0 - (-hecho / ritmo).exp())
}

impl Medidor {
    pub fn nuevo() -> Self {
        Self { inicio: SystemTime::now(), instalando: None, total: Total::SinPedir, parte: 0.0 }
    }

    pub fn mirar(&mut self, origen: &Origen, salida: &Path, carpeta: &Path) -> Avance {
        let (detalle, parte) = self.etapa(origen, salida, carpeta);
        self.parte = self.parte.max(parte);
        Avance { detalle, parte: self.parte }
    }

    fn etapa(&mut self, origen: &Origen, salida: &Path, carpeta: &Path) -> (String, f32) {
        let pasaron = |desde: SystemTime| desde.elapsed().map_or(0.0, |t| t.as_secs_f32());
        let Origen::Winget(id) = origen else {
            return ("Instalando desde Microsoft Store".into(), estimar(pasaron(self.inicio), 40.0));
        };
        let texto = std::fs::read(salida).unwrap_or_default();
        let texto = String::from_utf8_lossy(&texto);
        match winget::fase(&texto) {
            winget::Fase::Buscando => ("Buscando la última versión".into(), BUSCAR * estimar(pasaron(self.inicio), 2.0)),
            winget::Fase::Descargando(url) => {
                self.pedir_total(url, carpeta);
                let bajados = bajado(&std::env::temp_dir().join("WinGet"), id, self.inicio);
                let (detalle, parte) = describir(bajados, if let Total::Listo(total) = self.total { total } else { None });
                (detalle, BUSCAR + BAJAR * parte)
            }
            winget::Fase::Instalando => {
                let segundos = pasaron(*self.instalando.get_or_insert_with(SystemTime::now));
                (format!("Instalando, {segundos:.0} s"), BUSCAR + BAJAR + INSTALAR * estimar(segundos, 20.0))
            }
        }
    }

    fn pedir_total(&mut self, url: &str, carpeta: &Path) {
        match &mut self.total {
            Total::SinPedir => {
                let args = actualizacion::args_medir(url);
                let tarea = lanzar(actualizacion::curl().as_deref(), &args, carpeta.join("tamano.log"));
                self.total = tarea.map_or(Total::Listo(None), Total::Pidiendo);
            }
            Total::Pidiendo(tarea) => {
                if !matches!(tarea.proceso.try_wait(), Ok(None)) {
                    let cabeceras = std::fs::read(&tarea.salida).unwrap_or_default();
                    self.total = Total::Listo(leer_largo(&String::from_utf8_lossy(&cabeceras)));
                }
            }
            Total::Listo(_) => {}
        }
    }
}

/// Texto y parte de la descarga.
fn describir(bajados: u64, total: Option<u64>) -> (String, f32) {
    const MB: u64 = 1024 * 1024;
    let mb = |b: u64| b.div_ceil(MB);
    match total {
        Some(total) if bajados == total => ("Verificando la descarga".into(), 1.0),
        // Un total menor a lo bajado es de otra cosa, como una página de error.
        Some(total) if bajados > 0 && bajados < total => {
            (format!("Descargando, {} de {} MB", mb(bajados), mb(total)), (bajados as f64 / total as f64) as f32)
        }
        _ if bajados > 0 => (format!("Descargando, {} MB", mb(bajados)), estimar((bajados / MB) as f32, 100.0)),
        _ => ("Descargando".into(), 0.0),
    }
}

/// Tamaño según el servidor. Con redirecciones hay varias respuestas y vale la última.
fn leer_largo(cabeceras: &str) -> Option<u64> {
    let largo = cabeceras.lines().rev().find_map(|linea| {
        let (nombre, valor) = linea.split_once(':')?;
        nombre.eq_ignore_ascii_case("content-length").then(|| valor.trim().parse().ok())?
    });
    largo.filter(|&n| n > 0)
}

/// Lo que winget lleva bajado: el archivo más grande de esta app creado desde que empezó.
fn bajado(winget: &Path, id: &str, desde: SystemTime) -> u64 {
    let hijos = |ruta: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(ruta).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
    };
    let de_la_app = |ruta: &PathBuf| {
        let resto = ruta.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(id));
        resto.is_some_and(|r| r.starts_with('.'))
    };
    // El tamaño que figura en la carpeta se actualiza tarde: hay que abrir el archivo para saber el real.
    let largo = |ruta: &PathBuf| {
        let datos = File::open(ruta).ok()?.metadata().ok()?;
        (datos.is_file() && datos.created().ok()? >= desde).then_some(datos.len())
    };
    hijos(winget).iter().filter(|r| de_la_app(r)).flat_map(|r| hijos(r)).filter_map(|r| largo(&r)).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn describe_la_descarga() {
        const MB: u64 = 1024 * 1024;
        let (detalle, parte) = describir(28 * MB, Some(63 * MB));
        assert_eq!(detalle, "Descargando, 28 de 63 MB");
        assert!((parte - 0.444).abs() < 0.001);
        assert_eq!(describir(63 * MB, Some(63 * MB)), ("Verificando la descarga".into(), 1.0));
        assert_eq!(describir(5 * MB, None).0, "Descargando, 5 MB");
        assert_eq!(describir(5 * MB, Some(300)).0, "Descargando, 5 MB");
        assert_eq!(describir(0, Some(63 * MB)), ("Descargando".into(), 0.0));
    }

    #[test]
    fn la_barra_no_retrocede_ni_llega_al_final_antes_de_tiempo() {
        assert_eq!(estimar(0.0, 20.0), 0.0);
        assert!(estimar(10.0, 20.0) < estimar(20.0, 20.0) && estimar(1e6, 20.0) < 1.0);
        let mut m = Medidor::nuevo();
        m.parte = 0.6;
        let nada = Path::new("no-existe");
        assert_eq!(m.mirar(&Origen::Winget("A.B".into()), nada, nada).parte, 0.6);
    }

    #[test]
    fn lee_el_tamano_de_la_ultima_respuesta() {
        let r = "HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\nHTTP/2 200\r\ncontent-length: 6300\r\nserver: x\r\n\r\n";
        assert_eq!(leer_largo(r), Some(6300));
        assert_eq!(leer_largo("HTTP/2 200\r\ncontent-length: 0\r\n"), None);
        assert_eq!(leer_largo("HTTP/2 200\r\ncontent-length: x\r\n"), None);
        assert_eq!(leer_largo(""), None);
    }

    #[test]
    fn mide_solo_los_archivos_nuevos_de_la_app() {
        let base = std::env::temp_dir().join(format!("bublestart-test-avance-{}", std::process::id()));
        for (carpeta, largo) in [("Google.Chrome.1.0", 10), ("Google.Chromecast.1.0", 99), ("Otra.App.1", 99)] {
            std::fs::create_dir_all(base.join(carpeta)).unwrap();
            std::fs::write(base.join(carpeta).join("a.tmp"), vec![0; largo]).unwrap();
        }
        let hace = |s| SystemTime::now() - Duration::from_secs(s);
        assert_eq!(bajado(&base, "Google.Chrome", hace(60)), 10);
        assert_eq!(bajado(&base, "Google.Chrome", SystemTime::now() + Duration::from_secs(60)), 0);
        assert_eq!(bajado(&base.join("no-existe"), "Google.Chrome", hace(60)), 0);
        std::fs::remove_dir_all(base).unwrap();
    }
}
