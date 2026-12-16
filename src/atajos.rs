//! Los atajos de teclado que andan desde cualquier programa (CAE-56 a CAE-60).

use crate::{tema, ui_ajustes, ui_color, ui_lanzador, ui_sesion, ui_tablero, ui_utilidades};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_NOREPEAT, MOD_WIN, VK_OEM_PERIOD, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, SetTimer, MSG, WM_HOTKEY, WM_TIMER,
};

const WIN_ALT: HOT_KEY_MODIFIERS = MOD_WIN | MOD_ALT;

/// Se llaman en el hilo de las ventanas. El primero es el del lanzador.
const ATAJOS: [(HOT_KEY_MODIFIERS, u16, fn()); 10] = [
    (MOD_ALT, VK_SPACE, || ui_lanzador::alternar(None, "")),
    (MOD_ALT, b'E' as u16, || {
        ui_lanzador::alternar(None, ui_lanzador::FONDOS)
    }),
    (WIN_ALT, b'V' as u16, || {
        ui_lanzador::alternar(None, ui_lanzador::PORTAPAPELES)
    }),
    (WIN_ALT, VK_OEM_PERIOD, || {
        ui_lanzador::alternar(None, ui_lanzador::EMOJIS)
    }),
    (WIN_ALT, b'K' as u16, || {
        ui_lanzador::alternar(None, ui_lanzador::ATAJOS)
    }),
    (WIN_ALT, b'P' as u16, || ui_sesion::alternar(None)),
    (WIN_ALT, b'A' as u16, || ui_tablero::alternar(None, None)),
    (WIN_ALT, b'U' as u16, || ui_utilidades::alternar(None)),
    (WIN_ALT, b'C' as u16, ui_color::alternar),
    (WIN_ALT, b'S' as u16, ui_ajustes::alternar),
];

static SOLA: AtomicBool = AtomicBool::new(false);

/// Si no esta abierta Stellaria (corre en Zebar), que tambien usa la tecla Win: se abririan los dos lanzadores.
/// Que otro programa tenga Alt+Espacio no importa (CAE-113): RustyFiles lo usa, y la tecla Win no.
pub fn sin_stellaria() -> bool {
    SOLA.load(Ordering::Relaxed)
}

pub fn arrancar() {
    std::thread::spawn(|| unsafe {
        let nadie = std::ptr::null_mut();
        let mut tomados = [false; ATAJOS.len()];
        let prueba = std::env::var_os("FERRARIA_ENSAYO").is_some();
        // Si alguno lo tiene otro programa (Stellaria), se insiste hasta que lo suelte
        let mut tomar = || {
            for (i, (con, tecla, _)) in ATAJOS.iter().enumerate() {
                tomados[i] = tomados[i]
                    || RegisterHotKey(nadie, i as i32, con | MOD_NOREPEAT, *tecla as u32) != 0;
            }
            let sola = tomados[0] || tema::ruta_de_proceso(&["zebar.exe"]).is_none();
            SOLA.store(sola || prueba, Ordering::Relaxed);
        };
        tomar();
        SetTimer(nadie, 0, 10_000, None);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, nadie, 0, 0) > 0 {
            match m.message {
                WM_TIMER => tomar(),
                WM_HOTKEY => {
                    if let Some((_, _, hacer)) = ATAJOS.get(m.wParam) {
                        let _ = slint::invoke_from_event_loop(*hacer);
                    }
                }
                _ => {}
            }
        }
    });
}
