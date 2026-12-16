//! Copiar el texto de una zona de la pantalla (CAE-107): se marca con el mouse y lo lee el lector de Windows, sin
//! internet. Anda igual con o sin ShareX.
//!
//! El velo y el recuadro son dos ventanas simples de Windows que viven en su propio hilo lo que se tarda en marcar.

use crate::portapapeles;
use crate::ui_avisos::{avisar, Tipo};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows_sys::w;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRectRgn, CreateSolidBrush, DeleteDC,
    DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject, SetStretchBltMode, SetWindowRgn,
    StretchBlt, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, RGN_DIFF,
    SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetSystemMetrics, LoadCursorW, RegisterClassW, SetLayeredWindowAttributes, ShowWindow,
    UnregisterClassW, IDC_CROSS, LWA_ALPHA, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNOACTIVATE, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// Cuanto oscurece el velo, de 0 a 255.
const VELO: u8 = 110;
/// Menos que esto, en pixeles, es un clic sin querer.
const MINIMO: i32 = 8;
const GROSOR: i32 = 2;
const ICONO: &str = "\u{e262}";

static ELIGIENDO: AtomicBool = AtomicBool::new(false);

/// `tinta`: el color del recuadro.
pub fn elegir(tinta: slint::Color) {
    if ELIGIENDO.swap(true, Ordering::Relaxed) {
        return;
    }
    let tinta = u32::from_le_bytes([tinta.red(), tinta.green(), tinta.blue(), 0]);
    std::thread::spawn(move || {
        let zona = unsafe { marcar(tinta) };
        ELIGIENDO.store(false, Ordering::Relaxed);
        if let Some(z) = zona {
            // Que la pantalla ya este sin el velo
            unsafe {
                DwmFlush();
                DwmFlush();
            }
            terminar(leer(z));
        }
    });
}

fn terminar(r: windows::core::Result<String>) {
    let _ = slint::invoke_from_event_loop(move || match r {
        Ok(t) if t.is_empty() => avisar(ICONO, "No text found", "Try a larger area", Tipo::Pedido),
        Ok(t) if portapapeles::copiar(&t) => {
            let linea: String = t.lines().next().unwrap_or("").chars().take(80).collect();
            avisar(ICONO, "Text copied", &linea, Tipo::Pedido);
        }
        Ok(_) => {
            let m = "Another program is using the clipboard";
            avisar(ICONO, "Could not copy it", m, Tipo::Alerta);
        }
        Err(_) => {
            let m = "Windows could not read that area";
            avisar(ICONO, "Text from the screen", m, Tipo::Alerta);
        }
    });
}

// --- Marcar la zona ---

/// Entre dos esquinas cualesquiera.
fn entre(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT {
        left: a.0.min(b.0),
        top: a.1.min(b.1),
        right: a.0.max(b.0),
        bottom: a.1.max(b.1),
    }
}

/// La zona, en pixeles de la pantalla. None = se cancelo, con Escape o el boton derecho.
unsafe fn marcar(tinta: u32) -> Option<RECT> {
    let (x, y) = (
        GetSystemMetrics(SM_XVIRTUALSCREEN),
        GetSystemMetrics(SM_YVIRTUALSCREEN),
    );
    let (ancho, alto) = (
        GetSystemMetrics(SM_CXVIRTUALSCREEN),
        GetSystemMetrics(SM_CYVIRTUALSCREEN),
    );
    let modulo = GetModuleHandleW(null());
    let ventana = |nombre: *const u16, color: u32, ex: u32| {
        let mut c: WNDCLASSW = zeroed();
        c.lpfnWndProc = Some(DefWindowProcW);
        c.hInstance = modulo;
        c.hCursor = LoadCursorW(null_mut(), IDC_CROSS);
        // Al sacar la clase, Windows borra el pincel
        c.hbrBackground = CreateSolidBrush(color);
        c.lpszClassName = nombre;
        RegisterClassW(&c);
        let ex = ex | WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let nada = null_mut();
        CreateWindowExW(
            ex,
            nombre,
            nombre,
            WS_POPUP,
            x,
            y,
            ancho,
            alto,
            nada,
            nada,
            modulo,
            null(),
        )
    };
    let (n_velo, n_marco) = (w!("ferraria-texto"), w!("ferraria-texto-marco"));
    let velo = ventana(n_velo, 0, 0);
    let marco = ventana(n_marco, tinta, WS_EX_TRANSPARENT);
    let mut zona = None;
    if !velo.is_null() && !marco.is_null() {
        SetLayeredWindowAttributes(velo, 0, VELO, LWA_ALPHA);
        SetLayeredWindowAttributes(marco, 0, 255, LWA_ALPHA);
        // El velo sale entero; el recuadro, recien al marcar
        recortar(velo, marco, (x, y), (ancho, alto), &zeroed());
        ShowWindow(velo, SW_SHOWNOACTIVATE);
        ShowWindow(marco, SW_SHOWNOACTIVATE);
        zona = esperar(velo, marco, (x, y), (ancho, alto));
    }
    for (h, nombre) in [(marco, n_marco), (velo, n_velo)] {
        if !h.is_null() {
            DestroyWindow(h);
        }
        UnregisterClassW(nombre, modulo);
    }
    zona.filter(|z| z.right - z.left >= MINIMO && z.bottom - z.top >= MINIMO)
}

unsafe fn esperar(velo: HWND, marco: HWND, origen: (i32, i32), medida: (i32, i32)) -> Option<RECT> {
    // Se suelta sola cuando termina el hilo
    RegisterHotKey(null_mut(), 1, 0, VK_ESCAPE as u32);
    let mouse = || {
        let mut p = zeroed();
        GetCursorPos(&mut p);
        (p.x, p.y)
    };
    let mut desde = None;
    let mut m: MSG = zeroed();
    while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
        match m.message {
            WM_HOTKEY | WM_RBUTTONUP => break,
            WM_LBUTTONDOWN => {
                desde = Some(mouse());
                // Para seguir recibiendo el mouse sobre el hueco
                SetCapture(velo);
            }
            WM_MOUSEMOVE => {
                if let Some(d) = desde {
                    recortar(velo, marco, origen, medida, &entre(d, mouse()));
                }
            }
            WM_LBUTTONUP => {
                if let Some(d) = desde {
                    ReleaseCapture();
                    return Some(entre(d, mouse()));
                }
            }
            _ => {
                DispatchMessageW(&m);
            }
        }
    }
    None
}

/// Un hueco en el velo donde esta la zona, y el recuadro alrededor.
unsafe fn recortar(velo: HWND, marco: HWND, o: (i32, i32), medida: (i32, i32), z: &RECT) {
    let caja = |g: i32| {
        if z.right <= z.left {
            return CreateRectRgn(0, 0, 0, 0);
        }
        CreateRectRgn(
            z.left - o.0 - g,
            z.top - o.1 - g,
            z.right - o.0 + g,
            z.bottom - o.1 + g,
        )
    };
    let hueco = caja(0);
    for (h, r) in [
        (velo, CreateRectRgn(0, 0, medida.0, medida.1)),
        (marco, caja(GROSOR)),
    ] {
        CombineRgn(r, r, hueco, RGN_DIFF);
        // Desde aca la region es de la ventana
        SetWindowRgn(h, r, 1);
    }
    DeleteObject(hueco);
}

// --- Leerla ---

/// Cuanto agrandarla: con la letra chica el lector se equivoca menos al doble, sin pasarse de lo que acepta.
fn aumento(ancho: i32, alto: i32, tope: u32) -> f32 {
    (tope as f32 / ancho.max(alto).max(1) as f32).min(2.0)
}

fn leer(z: RECT) -> windows::core::Result<String> {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let lector = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let (ancho, alto) = (z.right - z.left, z.bottom - z.top);
    let k = aumento(ancho, alto, OcrEngine::MaxImageDimension()?);
    let medida = |v: i32| ((v as f32 * k) as i32).max(1);
    let (w, h) = (medida(ancho), medida(alto));
    let px = unsafe { mirar(&z, w, h) }.ok_or_else(windows::core::Error::from_thread)?;
    let datos = DataWriter::new()?;
    datos.WriteBytes(&px)?;
    let imagen = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &datos.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        w,
        h,
        BitmapAlphaMode::Ignore,
    )?;
    let mut lineas = Vec::new();
    for l in lector.RecognizeAsync(&imagen)?.join()?.Lines()? {
        lineas.push(l.Text()?.to_string());
    }
    Ok(lineas.join("\r\n"))
}

/// Los pixeles de esa zona de la pantalla, llevados a w x h.
unsafe fn mirar(z: &RECT, w: i32, h: i32) -> Option<Vec<u8>> {
    let pantalla = GetDC(null_mut());
    let dc = CreateCompatibleDC(pantalla);
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h; // de arriba hacia abajo
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut bits = null_mut();
    let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let mut res = None;
    if !bmp.is_null() && !bits.is_null() {
        let viejo = SelectObject(dc, bmp);
        SetStretchBltMode(dc, HALFTONE);
        let (zw, zh) = (z.right - z.left, z.bottom - z.top);
        let como = SRCCOPY | CAPTUREBLT;
        if StretchBlt(dc, 0, 0, w, h, pantalla, z.left, z.top, zw, zh, como) != 0 {
            GdiFlush();
            let n = w as usize * h as usize * 4;
            res = Some(std::slice::from_raw_parts(bits as *const u8, n).to_vec());
        }
        SelectObject(dc, viejo);
        DeleteObject(bmp);
    }
    DeleteDC(dc);
    ReleaseDC(null_mut(), pantalla);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_zona_y_el_aumento() {
        // Marcar hacia arriba a la izquierda, en un monitor que esta a la izquierda
        let z = entre((-10, 50), (-400, 20));
        assert_eq!((z.left, z.top, z.right, z.bottom), (-400, 20, -10, 50));
        assert_eq!(aumento(300, 40, 10_000), 2.0);
        assert_eq!(aumento(4_000, 100, 2_000), 0.5);
    }
}
