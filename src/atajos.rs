//! Los atajos de teclado que andan desde cualquier programa (CAE-56, CAE-57). Los demas llegan con CAE-60.

use crate::{ui_sesion, ui_tablero};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, MOD_ALT, MOD_NOREPEAT, MOD_WIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, SetTimer, MSG, WM_HOTKEY, WM_TIMER,
};

/// Todos con Win+Alt. Se llaman en el hilo de las ventanas.
const ATAJOS: [(u8, fn()); 2] = [
    (b'P', || ui_sesion::alternar(None)),
    (b'A', || ui_tablero::alternar(None, None)),
];

pub fn arrancar() {
    std::thread::spawn(|| unsafe {
        let nadie = std::ptr::null_mut();
        let mut tomados = [false; ATAJOS.len()];
        // Si alguno lo tiene otro programa (Stellaria), se insiste hasta que lo suelte
        let mut tomar = || {
            for (i, (tecla, _)) in ATAJOS.iter().enumerate() {
                let teclas = MOD_WIN | MOD_ALT | MOD_NOREPEAT;
                tomados[i] =
                    tomados[i] || RegisterHotKey(nadie, i as i32, teclas, *tecla as u32) != 0;
            }
        };
        tomar();
        SetTimer(nadie, 0, 10_000, None);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, nadie, 0, 0) > 0 {
            match m.message {
                WM_TIMER => tomar(),
                WM_HOTKEY => {
                    if let Some((_, hacer)) = ATAJOS.get(m.wParam) {
                        let _ = slint::invoke_from_event_loop(*hacer);
                    }
                }
                _ => {}
            }
        }
    });
}
