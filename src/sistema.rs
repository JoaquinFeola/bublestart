//! Lanzar programas sin trabar la PC, y abrir páginas en el navegador.

use crate::instaladas::ancha;
use std::os::windows::io::AsRawHandle;
use std::ffi::OsStr;
use std::fs::File;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Tarea {
    pub proceso: Child,
    pub salida: PathBuf,
    /// No se lee: al soltar la tarea se quitan los límites.
    pub _freno: Option<Freno>,
}

/// Lanza un programa sin ventana y con su salida a un archivo: así no hace falta un hilo que la lea.
pub fn lanzar<A: AsRef<OsStr>>(programa: Option<&Path>, args: &[A], salida: PathBuf) -> std::io::Result<Tarea> {
    let programa = programa.ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(carpeta) = salida.parent() {
        std::fs::create_dir_all(carpeta)?;
    }
    let archivo = File::create(&salida)?;
    let proceso = Command::new(programa)
        .args(args)
        .stdin(Stdio::null())
        .stderr(archivo.try_clone()?)
        .stdout(archivo)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let _freno = Freno::poner(&proceso);
    Ok(Tarea { proceso, salida, _freno })
}

/// Grupo de procesos con prioridad baja y como mucho la mitad del procesador.
/// Al soltarlo quita los límites: una app que el instalador dejó abierta no tiene que seguir frenada.
pub struct Freno(HANDLE);

impl Freno {
    pub fn poner(proceso: &Child) -> Option<Self> {
        // SAFETY: el trabajo y el proceso son válidos durante las llamadas.
        unsafe {
            let trabajo = CreateJobObjectW(null(), null());
            if trabajo.is_null() {
                return None;
            }
            let freno = Self(trabajo);
            let puesto = freno.limitar(true) && AssignProcessToJobObject(trabajo, proceso.as_raw_handle()) != 0;
            puesto.then_some(freno)
        }
    }

    fn limitar(&self, si: bool) -> bool {
        // SAFETY: son estructuras simples de Windows; en cero significan "sin límite".
        unsafe {
            let mut basico: JOBOBJECT_BASIC_LIMIT_INFORMATION = std::mem::zeroed();
            let mut cpu: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION = std::mem::zeroed();
            if si {
                basico.LimitFlags = JOB_OBJECT_LIMIT_PRIORITY_CLASS;
                basico.PriorityClass = BELOW_NORMAL_PRIORITY_CLASS;
                cpu.ControlFlags = JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP;
                cpu.Anonymous.CpuRate = 50 * 100;
            }
            let a = SetInformationJobObject(
                self.0,
                JobObjectBasicLimitInformation,
                (&raw const basico).cast(),
                size_of_val(&basico) as u32,
            );
            let b = SetInformationJobObject(
                self.0,
                JobObjectCpuRateControlInformation,
                (&raw const cpu).cast(),
                size_of_val(&cpu) as u32,
            );
            a != 0 && b != 0
        }
    }
}

impl Drop for Freno {
    fn drop(&mut self) {
        self.limitar(false);
        // SAFETY: el identificador es nuestro y no se usa más.
        unsafe { CloseHandle(self.0) };
    }
}

/// Abre una dirección con el programa que Windows tenga asignado.
pub fn abrir(url: &str) -> bool {
    // SAFETY: cadenas terminadas en nulo que viven toda la llamada.
    let r = unsafe {
        ShellExecuteW(null_mut(), ancha("open").as_ptr(), ancha(url).as_ptr(), null(), null(), SW_SHOWNORMAL)
    };
    r as isize > 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{GetPriorityClass, NORMAL_PRIORITY_CLASS};

    #[test]
    fn frena_el_proceso_y_despues_quita_los_limites() {
        let mut hijo = Command::new(r"C:\Windows\System32\ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .creation_flags(NORMAL_PRIORITY_CLASS)
            .spawn()
            .unwrap();
        let freno = Freno::poner(&hijo).expect("Windows aceptó los límites");
        let prioridad = unsafe { GetPriorityClass(hijo.as_raw_handle()) };
        assert!(freno.limitar(false));
        drop(freno);
        assert!(hijo.try_wait().unwrap().is_none(), "soltar el freno no debe cerrar la app");
        hijo.kill().unwrap();
        hijo.wait().unwrap();
        assert_eq!(prioridad, BELOW_NORMAL_PRIORITY_CLASS);
    }
}
