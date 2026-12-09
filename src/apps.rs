//! El programa de una ventana (CAE-20): su nombre legible y su icono, sacados del propio .exe.

use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::mem::zeroed;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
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
    pub nombre: String,
    pub icono: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// Los programas ya leidos, por ruta del .exe: leer icono y nombre cuesta, y se repiten mucho.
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
        nombre: descripcion(&ruta).unwrap_or_else(|| nombre_del_archivo(&ruta)),
        icono: icono(&ruta),
    };
    cache.insert(ruta, app.clone());
    Some(app)
}

fn ruta_del_exe(hwnd: HWND) -> Option<String> {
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

/// "msedge.exe" -> "Msedge": para cuando el programa no trae descripcion.
fn nombre_del_archivo(ruta: &str) -> String {
    let base = Path::new(ruta)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut c = base.chars();
    c.next()
        .map(|p| p.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// La descripcion del .exe ("Microsoft Edge"), la misma que muestra el Administrador de tareas.
fn descripcion(ruta: &str) -> Option<String> {
    unsafe {
        let r = anchos(ruta);
        let tam = GetFileVersionInfoSizeW(r.as_ptr(), null_mut());
        if tam == 0 {
            return None;
        }
        let mut datos = vec![0u8; tam as usize];
        if GetFileVersionInfoW(r.as_ptr(), 0, tam, datos.as_mut_ptr().cast()) == 0 {
            return None;
        }
        // Primer idioma que trae el archivo
        let mut p = null_mut();
        let mut largo = 0u32;
        let trad = anchos("\\VarFileInfo\\Translation");
        if VerQueryValueW(datos.as_ptr().cast(), trad.as_ptr(), &mut p, &mut largo) == 0
            || largo < 4
        {
            return None;
        }
        let par = *(p as *const [u16; 2]);
        let clave = anchos(&format!(
            "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
            par[0], par[1]
        ));
        if VerQueryValueW(datos.as_ptr().cast(), clave.as_ptr(), &mut p, &mut largo) == 0
            || largo == 0
        {
            return None;
        }
        let texto = std::slice::from_raw_parts(p as *const u16, largo as usize);
        let s = String::from_utf16_lossy(texto)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        (!s.is_empty()).then_some(s)
    }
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
