//! Un solo permiso de administrador para toda la fila. La ventana sigue sin privilegios: abre otra copia
//! de bublestart con permiso, sin ventana, que solo sabe instalar o desinstalar una app del origen que le pasan.
//! Hablan por una tubería con nombre: va `instalar Valve.Steam`, vuelve el código de salida de winget.

use crate::catalogo::Origen;
use crate::instaladas::ancha;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::IntoRawHandle;
use std::process::Command;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TokenElevationType, TokenElevationTypeLimited,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, WriteFile,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, INFINITE, OpenProcessToken, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_HIDE};

const PEDIR: &str = "--pedir-permiso";
const ATENDER: &str = "--ayudante";

/// Si la persona es administradora y esta copia corre sin ese permiso. En una cuenta común no conviene:
/// el permiso lo daría otro usuario y winget instalaría para él.
pub fn hace_falta() -> bool {
    let mut tipo: TOKEN_ELEVATION_TYPE = 0;
    let mut ficha: HANDLE = null_mut();
    // SAFETY: los punteros viven toda la llamada y se pasa el tamaño real.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut ficha) == 0 {
            return false;
        }
        let mut largo = 0;
        let tamano = size_of_val(&tipo) as u32;
        let leido = GetTokenInformation(ficha, TokenElevationType, (&raw mut tipo).cast(), tamano, &raw mut largo);
        CloseHandle(ficha);
        leido != 0 && tipo == TokenElevationTypeLimited
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Accion {
    Instalar,
    Desinstalar,
}

impl Accion {
    fn texto(self) -> &'static str {
        match self {
            Self::Instalar => "instalar",
            Self::Desinstalar => "desinstalar",
        }
    }
}

/// Lee un pedido. Solo vale una acción conocida y una app de winget o de la Store.
fn leer_pedido(linea: &str) -> Option<(Accion, Origen)> {
    let (accion, origen) = linea.split_once(' ')?;
    let accion = [Accion::Instalar, Accion::Desinstalar].into_iter().find(|a| a.texto() == accion)?;
    let origen = Origen::leer(origen).filter(|o| !matches!(o, Origen::Web(_)))?;
    Some((accion, origen))
}

#[derive(Debug, PartialEq)]
pub enum Respuesta {
    Todavia,
    Codigo(i32),
    Perdido,
    /// La persona no dio el permiso: el ayudante nunca llegó a conectarse.
    SinPermiso,
}

/// Si esta copia se abrió para pedir el permiso o para atender, hace eso y devuelve `true`.
pub fn es_ayudante(hacer: impl FnMut(Accion, &Origen) -> i32) -> bool {
    let mut opciones = std::env::args().skip(1);
    let (opcion, nombre) = (opciones.next().unwrap_or_default(), opciones.next().unwrap_or_default());
    match opcion.as_str() {
        PEDIR => mostrar_permiso(&nombre),
        ATENDER => atender(&nombre, hacer),
        _ => return false,
    }
    true
}

/// Muestra el permiso de Windows y espera a que termine el ayudante: mientras este proceso viva, hay ayudante.
fn mostrar_permiso(nombre: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    let (verbo, exe, opciones) = (ancha("runas"), ancha(&exe.to_string_lossy()), ancha(&format!("{ATENDER} {nombre}")));
    let mut datos = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        // Sin una ventana en primer plano, Windows deja el permiso minimizado en la barra de tareas.
        // SAFETY: no recibe nada y puede devolver nulo.
        hwnd: unsafe { GetForegroundWindow() },
        lpVerb: verbo.as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: opciones.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: la estructura y sus cadenas viven toda la llamada; el proceso devuelto es nuestro.
    unsafe {
        if ShellExecuteExW(&raw mut datos) != 0 && !datos.hProcess.is_null() {
            WaitForSingleObject(datos.hProcess, INFINITE);
            CloseHandle(datos.hProcess);
        }
    }
}

pub struct Ayudante {
    tuberia: HANDLE,
    proceso: HANDLE,
    conectado: bool,
    por_enviar: String,
    recibido: Vec<u8>,
}

impl Ayudante {
    /// Pide el permiso sin esperar la respuesta. Lo muestra un proceso aparte: la llamada de Windows no vuelve
    /// hasta que la persona contesta, y desde la ventana la dejaría trabada y gastando procesador.
    pub fn pedir() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        Self::abrir(|nombre| {
            let proceso = Command::new(&exe).args([PEDIR, nombre]).spawn().ok()?;
            Some(proceso.into_raw_handle().cast())
        })
    }

    /// Crea la tubería y después el proceso que se va a conectar. Se queda con el proceso y lo cierra al final.
    fn abrir(lanzar: impl FnOnce(&str) -> Option<HANDLE>) -> Option<Self> {
        let hora = std::time::UNIX_EPOCH.elapsed().ok()?.as_nanos();
        let nombre = format!("{}-{hora}", std::process::id());
        // SAFETY: el nombre termina en nulo. Sin espera: la ventana nunca se queda trabada leyendo.
        let tuberia = unsafe {
            CreateNamedPipeW(
                ancha(&ruta(&nombre)).as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                null(),
            )
        };
        if tuberia == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut nuevo = Self { tuberia, proceso: null_mut(), conectado: false, por_enviar: String::new(), recibido: Vec::new() };
        nuevo.proceso = lanzar(&nombre)?;
        Some(nuevo)
    }

    /// Atiende al ayudante si ya abrió, sin esperar. Conectado quiere decir que dieron el permiso.
    pub fn conectar(&mut self) -> bool {
        if !self.conectado {
            // SAFETY: la tubería es nuestra y no espera.
            self.conectado = unsafe {
                ConnectNamedPipe(self.tuberia, null_mut());
                GetLastError() == ERROR_PIPE_CONNECTED
            };
        }
        self.conectado
    }

    pub fn hacer(&mut self, accion: Accion, origen: &Origen) {
        self.por_enviar = format!("{} {}\n", accion.texto(), origen.texto());
    }

    /// Mira si contestó, sin esperar. También manda el pedido apenas el ayudante termina de abrir.
    pub fn revisar(&mut self) -> Respuesta {
        if !self.por_enviar.is_empty() {
            let mut escritos = 0;
            let largo = self.por_enviar.len() as u32;
            // SAFETY: la tubería es nuestra y el búfer vive toda la llamada.
            let enviado = self.conectar()
                && unsafe { WriteFile(self.tuberia, self.por_enviar.as_ptr(), largo, &raw mut escritos, null_mut()) != 0 };
            if !enviado {
                return match (self.vive(), self.conectado) {
                    (true, _) => Respuesta::Todavia,
                    (false, true) => Respuesta::Perdido,
                    (false, false) => Respuesta::SinPermiso,
                };
            }
            self.por_enviar.clear();
        }
        let mut datos = [0u8; 64];
        let mut leidos = 0;
        // SAFETY: el búfer vive toda la llamada y se pasa su tamaño real.
        unsafe {
            if ReadFile(self.tuberia, datos.as_mut_ptr(), datos.len() as u32, &raw mut leidos, null_mut()) == 0
                && GetLastError() != ERROR_NO_DATA
            {
                return Respuesta::Perdido;
            }
        }
        self.recibido.extend_from_slice(&datos[..leidos as usize]);
        if self.recibido.last() != Some(&b'\n') {
            return Respuesta::Todavia;
        }
        let texto = String::from_utf8_lossy(&std::mem::take(&mut self.recibido)).into_owned();
        texto.trim().parse().map_or(Respuesta::Perdido, Respuesta::Codigo)
    }

    pub fn vive(&self) -> bool {
        // SAFETY: el proceso es nuestro; con espera cero solo consulta.
        unsafe { WaitForSingleObject(self.proceso, 0) == WAIT_TIMEOUT }
    }
}

/// Al cerrar la tubería el ayudante se queda sin pedidos y termina: el permiso no dura más que la fila.
impl Drop for Ayudante {
    fn drop(&mut self) {
        // SAFETY: los dos identificadores son nuestros y no se usan más.
        unsafe {
            CloseHandle(self.tuberia);
            if !self.proceso.is_null() {
                CloseHandle(self.proceso);
            }
        }
    }
}

fn ruta(nombre: &str) -> String {
    format!(r"\\.\pipe\bublestart-{nombre}")
}

/// El lado con permiso: atiende pedidos hasta que la ventana cierra la tubería.
/// Lo que llega se valida igual que una lista ajena; cualquier otra cosa corta la charla.
fn atender(nombre: &str, mut hacer: impl FnMut(Accion, &Origen) -> i32) {
    if nombre.is_empty() || !nombre.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return;
    }
    // Con "identification", quien esté del otro lado no puede hacerse pasar por este proceso.
    let abierta = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(ruta(nombre));
    let Ok(tuberia) = abierta else { return };
    for linea in BufReader::new(&tuberia).lines() {
        let Some((accion, origen)) = linea.ok().and_then(|l| leer_pedido(&l)) else { return };
        let codigo = hacer(accion, &origen);
        if (&tuberia).write_all(format!("{codigo}\n").as_bytes()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread::{sleep, spawn};
    use std::time::Duration;

    /// Un ayudante de mentira en un hilo. Devuelve también lo que le pidieron.
    fn de_mentira(codigos: Vec<i32>) -> (Ayudante, mpsc::Receiver<String>) {
        let (envia, recibe) = mpsc::channel();
        let ayudante = Ayudante::abrir(|nombre| {
            let nombre = nombre.to_string();
            let hilo = spawn(move || {
                sleep(Duration::from_millis(50));
                let mut codigos = codigos.into_iter();
                atender(&nombre, |accion, o| {
                    envia.send(format!("{} {}", accion.texto(), o.texto())).unwrap();
                    codigos.next().unwrap()
                });
            });
            Some(hilo.into_raw_handle().cast())
        });
        (ayudante.unwrap(), recibe)
    }

    fn esperar(a: &mut Ayudante) -> Respuesta {
        for _ in 0..200 {
            match a.revisar() {
                Respuesta::Todavia => sleep(Duration::from_millis(10)),
                otra => return otra,
            }
        }
        Respuesta::Todavia
    }

    #[test]
    fn atiende_varias_con_un_solo_ayudante() {
        let (mut a, pedidos) = de_mentira(vec![0, -1978335189]);
        a.hacer(Accion::Instalar, &Origen::Winget("Valve.Steam".into()));
        assert_eq!(a.revisar(), Respuesta::Todavia, "todavía no se conectó");
        assert_eq!(esperar(&mut a), Respuesta::Codigo(0));
        a.hacer(Accion::Desinstalar, &Origen::Tienda("9NKSQGP7F2NH".into()));
        assert_eq!(esperar(&mut a), Respuesta::Codigo(-1978335189));
        drop(a);
        assert_eq!(pedidos.iter().collect::<Vec<_>>(), ["instalar Valve.Steam", "desinstalar tienda:9NKSQGP7F2NH"], "termina al cerrar");
    }

    #[test]
    fn no_acepta_nada_que_no_sea_una_app() {
        for malo in ["instalar web:https://x.com/a.exe", "Valve.Steam", "cmd /c calc", "instalar --override", "desinstalar a b"] {
            let (mut a, pedidos) = de_mentira(vec![]);
            a.por_enviar = format!("{malo}\n");
            assert_eq!(esperar(&mut a), Respuesta::Perdido, "{malo}");
            assert_eq!(pedidos.iter().count(), 0);
        }
        atender(r"..\otra", |_, _| unreachable!());
    }

    #[test]
    fn avisa_si_no_dieron_el_permiso() {
        let mut a = Ayudante::abrir(|_| Some(spawn(|| {}).into_raw_handle().cast())).unwrap();
        a.hacer(Accion::Instalar, &Origen::Winget("Valve.Steam".into()));
        assert_eq!(esperar(&mut a), Respuesta::SinPermiso);
        assert!(!a.conectar() && Ayudante::abrir(|_| None).is_none());
    }
}
