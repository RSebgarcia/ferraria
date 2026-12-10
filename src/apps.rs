//! El programa de una ventana (CAE-20): su icono, sacado del propio .exe.

use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, GetWindowThreadProcessId, DI_NORMAL, HICON,
};

/// Lado del icono en pixeles (se dibuja a 22 px logicos en la barra).
const LADO: u32 = 32;

#[derive(Clone)]
pub struct App {
    pub icono: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// Los programas ya leidos, por ruta del .exe: leer el icono cuesta, y se repiten mucho.
static CACHE: Mutex<Option<HashMap<String, App>>> = Mutex::new(None);

/// El programa dueno de la ventana. None si no se puede saber (por ejemplo, uno con mas permisos).
pub fn de_ventana(hwnd: isize) -> Option<App> {
    let ruta = ruta_del_exe(hwnd as HWND)?;
    let mut cache = CACHE.lock().ok()?;
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(a) = cache.get(&ruta) {
        return Some(a.clone());
    }
    let app = App {
        icono: icono(&ruta),
    };
    cache.insert(ruta, app.clone());
    Some(app)
}

/// La ruta del .exe del programa dueno de la ventana.
pub fn ruta_del_exe(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut largo = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut largo);
        CloseHandle(proc);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..largo as usize]))
    }
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// El icono grande del .exe, como pixeles RGBA de LADO x LADO.
fn icono(ruta: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    unsafe {
        let r = anchos(ruta);
        let mut grande: HICON = null_mut();
        if ExtractIconExW(r.as_ptr(), 0, &mut grande, null_mut(), 1) == 0 || grande.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = LADO as i32;
        info.bmiHeader.biHeight = -(LADO as i32); // de arriba hacia abajo
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut res = None;
        if !bmp.is_null() && !bits.is_null() {
            let viejo = SelectObject(dc, bmp);
            DrawIconEx(
                dc,
                0,
                0,
                grande,
                LADO as i32,
                LADO as i32,
                0,
                null_mut(),
                DI_NORMAL,
            );
            SelectObject(dc, viejo);
            let px = std::slice::from_raw_parts(bits as *const u8, (LADO * LADO * 4) as usize);
            // Los iconos viejos no traen transparencia: lo dibujado pasa a opaco
            let sin_alfa = px.chunks(4).all(|c| c[3] == 0);
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(LADO, LADO);
            for (d, c) in buf.make_mut_slice().iter_mut().zip(px.chunks(4)) {
                let a = if sin_alfa {
                    if c[0] | c[1] | c[2] != 0 {
                        255
                    } else {
                        0
                    }
                } else {
                    c[3]
                };
                // Windows guarda BGRA premultiplicado; Slint quiere RGBA comun
                let des = |v: u8| {
                    if a == 0 || sin_alfa {
                        v
                    } else {
                        ((v as u32 * 255) / a as u32).min(255) as u8
                    }
                };
                *d = Rgba8Pixel {
                    r: des(c[2]),
                    g: des(c[1]),
                    b: des(c[0]),
                    a,
                };
            }
            res = Some(buf);
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        DestroyIcon(grande);
        res
    }
}
