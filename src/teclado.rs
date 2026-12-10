//! Las distribuciones de teclado (CAE-53, CAE-54): la de la ventana activa, las instaladas y elegir una.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SENGLISHDISPLAYNAME,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    RRF_RT_REG_SZ,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
};

const LISTA: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";

#[derive(Clone, PartialEq, Debug)]
pub struct Distribucion {
    /// Como la llama Windows mientras esta cargada (HKL)
    pub id: isize,
    pub nombre: String,
    pub idioma: String,
    pub elegida: bool,
}

/// La de la ventana activa. Las consolas no la informan: None.
pub fn actual() -> Option<isize> {
    unsafe {
        let hilo = GetWindowThreadProcessId(GetForegroundWindow(), null_mut());
        let h = GetKeyboardLayout(hilo) as isize;
        (hilo != 0 && h != 0).then_some(h)
    }
}

/// El idioma de una distribucion, como "es-AR".
pub fn idioma(id: isize) -> String {
    let mut b = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(id as u32 & 0xffff, b.as_mut_ptr(), b.len() as i32, 0) };
    String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)])
}

/// Como se llama, para mostrar.
pub fn nombre_completo(id: isize) -> String {
    nombre(id).unwrap_or_else(|| idioma(id))
}

/// Las instaladas.
pub fn lista(actual: isize) -> Vec<Distribucion> {
    let mut ids = [null_mut(); 32];
    let n = unsafe { GetKeyboardLayoutList(ids.len() as i32, ids.as_mut_ptr()) };
    ids[..n.max(0) as usize]
        .iter()
        .map(|&h| {
            let id = h as isize;
            let corto = idioma(id);
            let largo = nombre_del_idioma(&corto).unwrap_or(corto);
            Distribucion {
                id,
                nombre: nombre(id).unwrap_or_else(|| largo.clone()),
                idioma: largo,
                elegida: id == actual,
            }
        })
        .collect()
}

/// Le pide a la ventana activa que use esa distribucion, como Win + Espacio.
pub fn elegir(id: isize) {
    unsafe {
        PostMessageW(GetForegroundWindow(), WM_INPUTLANGCHANGEREQUEST, 0, id);
    }
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn nombre_del_idioma(corto: &str) -> Option<String> {
    let mut b = [0u16; 128];
    let c = anchos(corto);
    let n = unsafe {
        GetLocaleInfoEx(
            c.as_ptr(),
            LOCALE_SENGLISHDISPLAYNAME,
            b.as_mut_ptr(),
            b.len() as i32,
        )
    };
    (n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
}

/// El nombre de la distribucion ("Latin American"), que esta en el registro.
fn nombre(id: isize) -> Option<String> {
    let alto = (id as u32) >> 16;
    let carpeta = if alto & 0xf000 == 0xf000 {
        // Una variante (Dvorak, US-International): se la busca por su numero
        con_numero(&format!("{:04x}", alto & 0xfff))?
    } else {
        format!("{alto:08x}")
    };
    valor(&carpeta, "Layout Text")
}

fn valor(carpeta: &str, cual: &str) -> Option<String> {
    let (c, v) = (anchos(&format!(r"{LISTA}\{carpeta}")), anchos(cual));
    let mut b = [0u16; 128];
    let mut n = size_of_val(&b) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            c.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            b.as_mut_ptr().cast(),
            &mut n,
        )
    };
    (r == 0 && n > 2).then(|| String::from_utf16_lossy(&b[..n as usize / 2 - 1]))
}

fn con_numero(numero: &str) -> Option<String> {
    unsafe {
        let mut h: HKEY = null_mut();
        let l = anchos(LISTA);
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, l.as_ptr(), 0, KEY_READ, &mut h) != 0 {
            return None;
        }
        let mut hallada = None;
        for i in 0.. {
            let (mut b, mut n) = ([0u16; 32], 32u32);
            if RegEnumKeyExW(
                h,
                i,
                b.as_mut_ptr(),
                &mut n,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            ) != 0
            {
                break;
            }
            let c = String::from_utf16_lossy(&b[..n as usize]);
            if valor(&c, "Layout Id").is_some_and(|v| v.eq_ignore_ascii_case(numero)) {
                hallada = Some(c);
                break;
            }
        }
        RegCloseKey(h);
        hallada
    }
}
