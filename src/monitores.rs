//! Monitores y ubicacion de ventanas, directo con la API de Windows.
//! Slint no lista monitores ni sabe de "ventana de herramientas", asi que eso se hace aca.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOWNOACTIVATE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

/// Un monitor, en pixeles fisicos.
#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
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

/// Busca la ventana por su titulo, la saca de la barra de tareas y la deja siempre arriba.
/// (La posicion y el tamano los pone Slint: si se los cambia desde aca, Slint los pisa.)
pub fn ubicar(titulo: &str) -> bool {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), t.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        ShowWindow(hwnd, SW_HIDE);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            (ex | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize),
        );
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    true
}
