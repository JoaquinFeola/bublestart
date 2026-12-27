//! Nombres de "Aplicaciones instaladas", leídos del registro. Es inmediato y no abre ningún proceso.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;

pub fn nombres() -> Vec<String> {
    const CLAVE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut nombres = Vec::new();
    for (raiz, vista) in [
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, 0),
    ] {
        leer(raiz, CLAVE, vista, &mut nombres);
    }
    nombres
}

fn leer(raiz: HKEY, clave: &str, vista: u32, nombres: &mut Vec<String>) {
    let mut abierta: HKEY = null_mut();
    // SAFETY: las cadenas terminan en nulo, los búferes viven toda la llamada y se pasa su tamaño real.
    unsafe {
        if RegOpenKeyExW(raiz, ancha(clave).as_ptr(), 0, KEY_READ | vista, &mut abierta) != ERROR_SUCCESS {
            return;
        }
        let valor = ancha("DisplayName");
        let mut subclave = [0u16; 256];
        for i in 0.. {
            let mut largo = subclave.len() as u32;
            if RegEnumKeyExW(abierta, i, subclave.as_mut_ptr(), &mut largo, null(), null_mut(), null_mut(), null_mut())
                != ERROR_SUCCESS
            {
                break;
            }
            let mut texto = [0u16; 512];
            let mut bytes = size_of_val(&texto) as u32;
            let leido = RegGetValueW(
                abierta,
                subclave.as_ptr(),
                valor.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                texto.as_mut_ptr().cast(),
                &mut bytes,
            );
            if leido == ERROR_SUCCESS {
                let fin = texto.iter().position(|&c| c == 0).unwrap_or(texto.len());
                nombres.push(String::from_utf16_lossy(&texto[..fin]).to_lowercase());
            }
        }
        RegCloseKey(abierta);
    }
}

pub fn ancha(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain([0]).collect()
}

/// `registro` tiene que ser el comienzo del nombre y terminar en palabra completa: "git" no es "github desktop".
pub fn coincide(nombre: &str, registro: &str) -> bool {
    !registro.is_empty()
        && nombre
            .strip_prefix(registro)
            .is_some_and(|resto| !resto.starts_with(|c: char| c.is_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coincide_por_palabra_completa() {
        assert!(coincide("git", "git"));
        assert!(coincide("node.js", "node.js"));
        assert!(coincide("winrar 7.22 (64-bit)", "winrar"));
        assert!(!coincide("github desktop", "git"));
        assert!(!coincide("cualquiera", ""));
    }

    #[test]
    fn lee_el_registro_de_esta_pc() {
        assert!(!nombres().is_empty());
    }
}
