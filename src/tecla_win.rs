//! La tecla Win sola abre el lanzador (CAE-58) en vez del menu Inicio. Con otra tecla (Win+E) o en pantalla
//! completa hace lo de siempre.
//!
//! Un gancho mira el teclado. Cuando Win se suelta sin haber tocado otra cosa, manda una tecla que no existe:
//! Windows entiende que fue una combinacion y no abre Inicio. Esa combinacion es ademas un atajo nuestro: al
//! recibirlo, Windows deja que el lanzador tome el teclado.
//!
//! El gancho corre en su propio hilo y no hace nada lento (AGENTS.md): si tarda, se traba el teclado entero.

use crate::ajustes::{si, Opcion};
use crate::atajos;
use crate::monitores::{self, Monitor};
use crate::ui_lanzador;
use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, MOD_NOREPEAT, MOD_WIN, VK_LWIN, VK_RWIN,
};
use windows_sys::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_REMOVE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, SetWindowsHookExW, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL,
    WM_HOTKEY, WM_KEYDOWN, WM_SYSKEYDOWN,
};

/// Un codigo que ningun teclado tiene. No es el 0xE8 que usan otros: no hay que confundirse con ellos.
const NADIE: u16 = 0x9F;

#[derive(Default)]
struct Win {
    apretada: bool,
    /// Se toco otra tecla mientras tanto
    otra: bool,
}

impl Win {
    /// true = se solto Win sin haber tocado otra cosa.
    fn tecla(&mut self, vk: u16, baja: bool) -> bool {
        let es = vk == VK_LWIN || vk == VK_RWIN;
        match (es, baja) {
            (true, true) if !self.apretada => {
                *self = Win {
                    apretada: true,
                    otra: false,
                };
            }
            (true, false) => {
                let sola = self.apretada && !self.otra;
                self.apretada = false;
                return sola;
            }
            (false, true) => self.otra = true,
            _ => {}
        }
        false
    }
}

thread_local! {
    static WIN: RefCell<(Win, Vec<Monitor>)> = const {
        RefCell::new((Win { apretada: false, otra: false }, Vec::new()))
    };
}

/// La biblioteca de ventanas pide el teclado "en crudo" y no lo usamos. Con eso, Windows saltea nuestro gancho
/// mientras una ventana de Ferraria esta al frente: Win no cerraba el lanzador y abria Inicio (CAE-60).
fn soltar_el_teclado_crudo() {
    unsafe {
        let teclado = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 6,
            dwFlags: RIDEV_REMOVE,
            hwndTarget: null_mut(),
        };
        RegisterRawInputDevices(&teclado, 1, size_of::<RAWINPUTDEVICE>() as u32);
    }
}

/// El gancho se pone la primera vez que hace falta; despues, apagado, deja pasar la tecla.
pub fn arrancar(mons: Vec<Monitor>) {
    static PUESTO: AtomicBool = AtomicBool::new(false);
    if PUESTO.swap(true, Ordering::Relaxed) {
        return;
    }
    soltar_el_teclado_crudo();
    std::thread::spawn(move || unsafe {
        WIN.with_borrow_mut(|w| w.1 = mons);
        let nadie = null_mut();
        // Sin el atajo, la tecla solo serviria para que Inicio no se abra
        if RegisterHotKey(nadie, 1, MOD_WIN | MOD_NOREPEAT, NADIE as u32) == 0 {
            return;
        }
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(gancho),
            GetModuleHandleW(std::ptr::null()),
            0,
        );
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, nadie, 0, 0) > 0 {
            if m.message == WM_HOTKEY {
                let _ = slint::invoke_from_event_loop(|| ui_lanzador::alternar(None, ""));
            }
        }
    });
}

unsafe extern "system" fn gancho(codigo: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if codigo >= 0 {
        let vk = (*(l as *const KBDLLHOOKSTRUCT)).vkCode as u16;
        let baja = matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Prestado solo un instante: mandar la tecla vuelve a entrar aca
        let abrir = vk != NADIE
            && WIN.with_borrow_mut(|(win, mons)| {
                win.tecla(vk, baja)
                    && si(Opcion::TeclaWin)
                    && atajos::sin_stellaria()
                    // Jugando, la tecla es del juego; con un video en el otro monitor, no
                    && !mons.iter().any(|m| monitores::cubre(crate::ventanas::activa(), m))
            });
        if abrir {
            crate::ventanas::apretar(&[NADIE]);
        }
    }
    CallNextHookEx(null_mut(), codigo, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_si_se_toca_sola() {
        let mut w = Win::default();
        let e = b'E' as u16;
        assert!(!w.tecla(VK_LWIN, true));
        assert!(!w.tecla(VK_LWIN, true)); // repeticion
        assert!(w.tecla(VK_LWIN, false));
        // Win+E
        w.tecla(VK_LWIN, true);
        w.tecla(e, true);
        w.tecla(VK_LWIN, true);
        assert!(!w.tecla(e, false));
        assert!(!w.tecla(VK_LWIN, false));
        // Una tecla de antes no cuenta
        w.tecla(e, true);
        w.tecla(VK_RWIN, true);
        w.tecla(e, false);
        assert!(w.tecla(VK_RWIN, false));
        assert!(!w.tecla(VK_RWIN, false));
    }
}
