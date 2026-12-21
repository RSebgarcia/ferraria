//! Un solo aviso por mensaje (CAE-118): si la isla va a mostrar la notificacion, se esconde el cartel de Windows
//! apenas aparece. La notificacion sigue en el historial de Windows y en el nuestro.
//!
//! Windows no deja sacarle el cartel a un programa desde afuera (su opcion del registro recien vale al reiniciar),
//! asi que se esconde la ventana. Si al final la isla no lo muestra, el cartel vuelve.

use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClassNameW, GetMessageW, GetWindowTextW, IsWindow, ShowWindow,
    EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, OBJID_WINDOW, SW_HIDE, SW_SHOWNA,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

/// Lo que espera el cartel escondido a que la isla lo tome; despues vuelve.
const ESPERA: Duration = Duration::from_secs(3);

static CALLAR: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();
/// El cartel escondido y cuando.
static ESCONDIDO: Mutex<Option<(isize, Instant)>> = Mutex::new(None);
/// Cuando se lo devolvio: mostrarlo avisa de nuevo, y no hay que volver a esconderlo.
static DEVUELTO: Mutex<Option<Instant>> = Mutex::new(None);

/// `callar` dice si la isla mostraria ahora una notificacion.
pub fn arrancar(callar: impl Fn() -> bool + Send + Sync + 'static) {
    if CALLAR.set(Box::new(callar)).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        // Windows tiene el cartel siempre abierto y lo destapa con cada notificacion; si se lo escondio, lo muestra
        for e in [EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_SHOW] {
            SetWinEventHook(
                e,
                e,
                null_mut(),
                Some(aparece),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
        }
        let mut m = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    });
}

unsafe extern "system" fn aparece(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    objeto: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // Windows avisa de cada ventana que se muestra: lo barato primero
    if objeto != OBJID_WINDOW || !es_cartel(hwnd) {
        return;
    }
    let recien = |t: Instant| t.elapsed() < Duration::from_secs(1);
    if DEVUELTO.lock().ok().and_then(|d| *d).is_some_and(recien) {
        return;
    }
    if !CALLAR.get().is_some_and(|f| f()) {
        return;
    }
    ShowWindow(hwnd, SW_HIDE);
    let cuando = Instant::now();
    if let Ok(mut e) = ESCONDIDO.lock() {
        *e = Some((hwnd as isize, cuando));
    }
    std::thread::spawn(move || {
        std::thread::sleep(ESPERA);
        devolver_si(|t| t == cuando);
    });
}

/// La ventana del cartel: "Notificación nueva", de la experiencia del shell.
fn es_cartel(h: HWND) -> bool {
    let texto = |f: unsafe extern "system" fn(HWND, *mut u16, i32) -> i32| {
        let mut b = [0u16; 64];
        let n = unsafe { f(h, b.as_mut_ptr(), b.len() as i32) };
        String::from_utf16_lossy(&b[..n.max(0) as usize])
    };
    texto(GetClassNameW) == "Windows.UI.Core.CoreWindow"
        && texto(GetWindowTextW).to_lowercase().contains("notif")
        && crate::apps::ruta_del_exe(h)
            .is_some_and(|r| r.to_lowercase().ends_with(r"\shellexperiencehost.exe"))
}

/// La isla lo mostro: el cartel se queda escondido.
pub fn atendido() {
    if let Ok(mut e) = ESCONDIDO.lock() {
        *e = None;
    }
}

/// La isla no lo va a mostrar: vuelve el de Windows.
pub fn devolver() {
    devolver_si(|_| true);
}

fn devolver_si(cual: impl Fn(Instant) -> bool) {
    let Some((h, t)) = ESCONDIDO.lock().ok().and_then(|e| *e) else {
        return;
    };
    // Uno viejo ya se habria ido solo
    if !cual(t) || t.elapsed() > ESPERA + Duration::from_secs(1) {
        return;
    }
    atendido();
    if let Ok(mut d) = DEVUELTO.lock() {
        *d = Some(Instant::now());
    }
    unsafe {
        if IsWindow(h as HWND) != 0 {
            ShowWindow(h as HWND, SW_SHOWNA);
        }
    }
}
