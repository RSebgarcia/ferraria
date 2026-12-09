//! Monitores y ubicacion de ventanas, directo con la API de Windows.
//! Slint no lista monitores ni sabe de "ventana de herramientas", asi que eso se hace aca.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsWindowVisible,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    HWND_BOTTOM, HWND_TOPMOST, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, WINDOWPOS, WM_WINDOWPOSCHANGING, WS_EX_APPWINDOW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// Un monitor, en pixeles fisicos.
#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub ancho: i32,
    pub alto: i32,
    /// 1.0 = 96 ppp
    pub escala: f32,
}

unsafe extern "system" fn agregar(hm: HMONITOR, _: HDC, _: *mut RECT, datos: LPARAM) -> BOOL {
    let lista = &mut *(datos as *mut Vec<Monitor>);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(hm, &mut mi);
    let (mut dx, mut dy) = (96u32, 96u32);
    GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    let r = mi.rcMonitor;
    lista.push(Monitor {
        x: r.left,
        y: r.top,
        ancho: r.right - r.left,
        alto: r.bottom - r.top,
        escala: dx as f32 / 96.0,
    });
    1
}

pub fn lista() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(agregar),
            &mut v as *mut Vec<Monitor> as LPARAM,
        );
    }
    v
}

/// Donde va una ventana respecto de las de los programas.
#[derive(Clone, Copy, PartialEq)]
pub enum Capa {
    /// Siempre arriba (la barra).
    Arriba,
    /// Detras de todas las ventanas y sin atrapar clics (el marco).
    Fondo,
}

/// Busca la ventana por su titulo, la saca de la barra de tareas y la pone en su capa.
/// (La posicion y el tamano los pone Slint: si se los cambia desde aca, Slint los pisa.)
pub fn ubicar(titulo: &str, capa: Capa) -> bool {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), t.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        // Nunca toma el foco: tocar la barra o un panel no le saca el teclado a tu programa
        let mut ex = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
            | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize)
            & !(WS_EX_APPWINDOW as isize);
        if capa == Capa::Fondo {
            // Los clics la atraviesan (si no, tapa el clic derecho del escritorio) y nunca toma el foco
            ex |= (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
        }
        ShowWindow(hwnd, SW_HIDE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if capa == Capa::Fondo {
            // Que nunca suba: cada vez que Windows la quiera mover en la pila, va al fondo
            SetWindowSubclass(hwnd, Some(siempre_al_fondo), 1, 0);
        }
        // Recien con la ventana visible se la manda a su capa: si se la muestra despues, Windows la sube.
        if capa == Capa::Fondo {
            // Una ventana "layered" no se ve hasta que se le da opacidad
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
        SetWindowPos(
            hwnd,
            if capa == Capa::Fondo {
                HWND_BOTTOM
            } else {
                HWND_TOPMOST
            },
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
    true
}

/// Muestra o esconde una ventana sin darle el foco (Slint la sigue dibujando igual).
pub fn mostrar(titulo: &str, visible: bool) {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), t.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

/// Si el puntero esta adentro de esa ventana (y la ventana se ve).
pub fn puntero_adentro(titulo: &str) -> bool {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), t.as_ptr());
        if hwnd.is_null() || IsWindowVisible(hwnd) == 0 {
            return false;
        }
        let mut r: RECT = zeroed();
        let mut p = zeroed();
        GetWindowRect(hwnd, &mut r) != 0
            && GetCursorPos(&mut p) != 0
            && p.x >= r.left
            && p.x < r.right
            && p.y >= r.top
            && p.y < r.bottom
    }
}

/// Ve cada cambio de posicion de la ventana del marco antes de que pase y la deja al fondo.
unsafe extern "system" fn siempre_al_fondo(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        let pos = &mut *(lp as *mut WINDOWPOS);
        pos.hwndInsertAfter = HWND_BOTTOM;
        pos.flags &= !SWP_NOZORDER;
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
