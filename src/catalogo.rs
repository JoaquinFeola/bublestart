//! Qué apps se ofrecen, de dónde sale cada una y cómo se guarda la lista del usuario.

const TEXTO: &str = include_str!("catalogo.txt");

#[derive(Debug, Clone, PartialEq)]
pub enum Origen {
    Winget(String),
    Tienda(String),
    Web(String),
}

impl Origen {
    /// Lee un origen y rechaza todo lo que no tenga la forma esperada: puede venir de un archivo ajeno.
    pub fn leer(texto: &str) -> Option<Self> {
        if let Some(url) = texto.strip_prefix("web:") {
            return url.starts_with("https://").then(|| Self::Web(url.into()));
        }
        if let Some(id) = texto.strip_prefix("tienda:") {
            return id_valido(id).then(|| Self::Tienda(id.into()));
        }
        id_valido(texto).then(|| Self::Winget(texto.into()))
    }

    pub fn texto(&self) -> String {
        match self {
            Self::Winget(id) => id.clone(),
            Self::Tienda(id) => format!("tienda:{id}"),
            Self::Web(url) => format!("web:{url}"),
        }
    }

    pub fn mismo(&self, otro: &Self) -> bool {
        self.texto().eq_ignore_ascii_case(&otro.texto())
    }
}

fn id_valido(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || ".+-_".contains(c))
}

#[derive(Debug, Clone)]
pub struct App {
    pub nombre: String,
    pub categoria: usize,
    pub origen: Origen,
    /// Comienzo de su nombre en "Aplicaciones instaladas", en minúsculas.
    pub registro: String,
    pub instalada: bool,
    /// Versión a la que se puede actualizar, si está instalada y salió una nueva.
    pub nueva: Option<String>,
    pub elegida: bool,
}

pub struct Categoria {
    pub nombre: &'static str,
    pub color: u32,
}

pub struct Catalogo {
    pub categorias: Vec<Categoria>,
    pub apps: Vec<App>,
}

impl Catalogo {
    pub fn cargar() -> Self {
        let mut categorias = Vec::new();
        let mut apps = Vec::new();
        for linea in TEXTO.lines().map(str::trim) {
            if linea.is_empty() || linea.starts_with('#') {
                continue;
            }
            if let Some(cabecera) = linea.strip_prefix("= ") {
                let (nombre, color) = cabecera.split_once(" | #").expect("categoría sin color");
                let color = u32::from_str_radix(color, 16).expect("color inválido");
                categorias.push(Categoria { nombre, color });
                continue;
            }
            let mut partes = linea.split(" | ");
            let nombre = partes.next().unwrap_or_default();
            let origen = partes.next().and_then(Origen::leer).expect("origen inválido");
            apps.push(App {
                nombre: nombre.into(),
                categoria: categorias.len() - 1,
                origen,
                registro: partes.next().unwrap_or(nombre).to_lowercase(),
                instalada: false,
                nueva: None,
                elegida: false,
            });
        }
        // Lo que no está en el catálogo pero sí en esta PC o en la lista del usuario.
        categorias.push(Categoria { nombre: "Otras tuyas", color: 0xb9b19a });
        Self { categorias, apps }
    }

    /// Posición de la app con ese origen. Si no existe, la agrega en "Otras tuyas".
    pub fn buscar_o_agregar(&mut self, origen: Origen) -> usize {
        if let Some(i) = self.apps.iter().position(|a| a.origen.mismo(&origen)) {
            return i;
        }
        self.apps.push(App {
            nombre: origen.texto(),
            categoria: self.categorias.len() - 1,
            origen,
            registro: String::new(),
            instalada: false,
            nueva: None,
            elegida: false,
        });
        self.apps.len() - 1
    }

    pub fn elegidas(&self) -> Vec<usize> {
        (0..self.apps.len()).filter(|&i| self.apps[i].elegida).collect()
    }

    pub fn instaladas(&self) -> Vec<usize> {
        (0..self.apps.len()).filter(|&i| self.apps[i].instalada).collect()
    }

    /// Las instaladas que tienen una versión nueva.
    pub fn desactualizadas(&self) -> Vec<usize> {
        (0..self.apps.len()).filter(|&i| self.apps[i].instalada && self.apps[i].nueva.is_some()).collect()
    }

    /// Una app instalada no se puede elegir: ya no hay nada que instalar.
    pub fn marcar_instalada(&mut self, i: usize) {
        self.apps[i].instalada = true;
        self.apps[i].nueva = None;
        self.apps[i].elegida = false;
    }

    /// Apps cuyo nombre contiene el texto, sin distinguir mayúsculas ni acentos.
    pub fn filtrar(&self, texto: &str) -> Vec<usize> {
        let buscado = plano(texto.trim());
        (0..self.apps.len()).filter(|&i| plano(&self.apps[i].nombre).contains(&buscado)).collect()
    }

    pub fn escribir_lista(&self, incluir: impl Fn(&App) -> bool) -> String {
        let mut texto = String::from("# Lista de bublestart. Dejá este archivo junto a bublestart.exe.\r\n");
        for app in self.apps.iter().filter(|a| incluir(a)) {
            texto.push_str(&app.origen.texto());
            texto.push_str("\r\n");
        }
        texto
    }

    /// Marca las apps de una lista guardada, salvo las que ya están instaladas. Las direcciones web solo valen si ya están en el catálogo.
    pub fn leer_lista(&mut self, texto: &str) {
        for linea in texto.trim_start_matches('\u{feff}').lines().map(str::trim) {
            let Some(origen) = Origen::leer(linea) else { continue };
            let conocida = self.apps.iter().any(|a| a.origen.mismo(&origen));
            if matches!(origen, Origen::Web(_)) && !conocida {
                continue;
            }
            let i = self.buscar_o_agregar(origen);
            self.apps[i].elegida = !self.apps[i].instalada;
        }
    }
}

fn plano(texto: &str) -> String {
    texto
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            otra => otra,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_catalogo_no_repite_apps_ni_deja_categorias_vacias() {
        let c = Catalogo::cargar();
        assert!(c.apps.len() > 190);
        for (i, a) in c.apps.iter().enumerate() {
            assert!(!a.nombre.is_empty() && !a.registro.is_empty());
            assert!(!c.apps[..i].iter().any(|b| b.origen.mismo(&a.origen) || b.nombre == a.nombre), "repetida: {}", a.nombre);
        }
        for i in 0..c.categorias.len() - 1 {
            assert!(c.apps.iter().any(|a| a.categoria == i));
        }
    }

    #[test]
    fn rechaza_origenes_que_no_son_un_id() {
        for malo in ["", "--override", "a b", "x;calc", "x\"y", "web:http://x.com", "web:file:///c:/x", "tienda:", "..\\x"] {
            assert_eq!(Origen::leer(malo), None, "{malo}");
        }
        assert!(Origen::leer("Notepad++.Notepad++").is_some());
        assert!(Origen::leer("Microsoft.VCRedist.2015+.x64").is_some());
    }

    #[test]
    fn la_lista_se_guarda_y_se_vuelve_a_leer() {
        let mut a = Catalogo::cargar();
        for id in ["Valve.Steam", "tienda:9NKSQGP7F2NH", "Alguien.OtraApp"] {
            let i = a.buscar_o_agregar(Origen::leer(id).unwrap());
            a.apps[i].elegida = true;
        }
        let mut b = Catalogo::cargar();
        b.leer_lista(&a.escribir_lista(|app| app.elegida));
        assert_eq!(b.elegidas().len(), 3);
        assert_eq!(b.apps.last().unwrap().nombre, "Alguien.OtraApp");
    }

    #[test]
    fn lo_instalado_va_a_la_lista_pero_no_se_vuelve_a_elegir() {
        let mut a = Catalogo::cargar();
        a.leer_lista("Valve.Steam\nGit.Git");
        let steam = a.buscar_o_agregar(Origen::leer("Valve.Steam").unwrap());
        a.marcar_instalada(steam);
        assert_eq!((a.elegidas().len(), a.instaladas()), (1, vec![steam]));
        let lista = a.escribir_lista(|app| app.elegida || app.instalada);
        a.leer_lista(&lista);
        assert_eq!(a.elegidas().len(), 1, "en esta PC ya está");
        let mut otra = Catalogo::cargar();
        otra.leer_lista(&lista);
        assert_eq!(otra.elegidas().len(), 2, "en la PC nueva hay que instalarla");
    }

    #[test]
    fn deja_de_estar_desactualizada_al_actualizarla_o_sacarla() {
        let mut c = Catalogo::cargar();
        for i in [0, 1] {
            c.marcar_instalada(i);
            c.apps[i].nueva = Some("2.0".into());
        }
        assert_eq!(c.desactualizadas(), [0, 1]);
        c.marcar_instalada(0);
        c.apps[1].instalada = false;
        assert!(c.desactualizadas().is_empty());
    }

    #[test]
    fn la_lista_ignora_webs_desconocidas_y_basura() {
        let mut c = Catalogo::cargar();
        c.leer_lista("\u{feff}valve.steam\r\nweb:https://malo.example/x.exe\n--source malo\n# nota");
        assert_eq!(c.elegidas().len(), 1);
    }

    #[test]
    fn busca_sin_acentos_ni_mayusculas() {
        let c = Catalogo::cargar();
        assert_eq!(c.filtrar(" LINEAGE ").len(), 1);
        assert_eq!(c.filtrar("stéam").len(), c.filtrar("steam").len());
        assert!(c.filtrar("zzzz").is_empty());
    }
}
