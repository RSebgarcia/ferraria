//! Reserva el lugar de la barra y del marco, como hace la barra de tareas (CAE-36): una ventana maximizada ocupa
//! todo el resto y no queda debajo de Ferraria.
//!
//! Windows suma lo que reserva cada programa. Por eso se pide solo lo que falta: si otro (Stellaria, la barra de
//! Windows) ya ocupa ese borde, nada; cuando se va, se toma su lugar, pero con calma: si solo se esta reiniciando
//! y al volver lo encuentra ocupado, queda corrido al lado de Ferraria.

use crate::config::Medidas;
use crate::monitores::Monitor;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE,
    ABM_SETPOS, APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, MSG, PM_REMOVE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// Cuanto tiene que faltar un lugar para tomarlo. Stellaria tarda unos 4 s en reiniciarse.
const CALMA: Duration = Duration::from_secs(10);

const LADOS: [u32; 4] = [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM];

/// Las reservas hechas, para soltarlas al salir.
static HECHAS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// Un borde de un monitor. La ventana nunca se muestra: Windows pide una por cada reserva.
struct Borde {
    m: Monitor,
    lado: u32,
    /// Lo que ocupa Ferraria ahi.
    falta: i32,
    hwnd: HWND,
    mio: i32,
    /// Lo que hay que pedir y no es lo que esta pedido, y desde cuando.
    visto: Option<(i32, Instant)>,
}

/// Cuanto hay que reservar, si en ese borde hay `total` px ocupados y `mio` son de Ferraria.
/// Menos de lo propio es que Windows la perdio (se reinicio el Explorador): hay que pedir todo de nuevo.
fn pedir(falta: i32, total: i32, mio: i32) -> i32 {
    (falta - (total - mio).max(0)).max(0)
}

/// Le pide algo al Explorador sin pasar por la ventana con la que Ferraria espia la bandeja.
pub fn al_explorador(mensaje: u32, d: &mut APPBARDATA) -> usize {
    systray_util::explorer_first(|| unsafe { SHAppBarMessage(mensaje, d) })
}

fn datos(hwnd: HWND) -> APPBARDATA {
    let mut d: APPBARDATA = unsafe { zeroed() };
    d.cbSize = size_of::<APPBARDATA>() as u32;
    d.hWnd = hwnd;
    d
}

/// Cuantos px de ese borde no puede usar una ventana maximizada.
fn ocupado(m: &Monitor, lado: u32) -> Option<i32> {
    unsafe {
        let centro = POINT {
            x: m.x + m.ancho / 2,
            y: m.y + m.alto / 2,
        };
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromPoint(centro, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
            return None;
        }
        let (t, w) = (mi.rcMonitor, mi.rcWork);
        Some(match lado {
            ABE_LEFT => w.left - t.left,
            ABE_TOP => w.top - t.top,
            ABE_RIGHT => t.right - w.right,
            _ => t.bottom - w.bottom,
        })
    }
}

impl Borde {
    fn reservar(&mut self, px: i32) {
        self.soltar();
        if px == 0 {
            return;
        }
        let m = &self.m;
        unsafe {
            self.hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                null(),
                WS_POPUP,
                m.x,
                m.y,
                1,
                1,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            let mut d = datos(self.hwnd);
            if self.hwnd.is_null() || al_explorador(ABM_NEW, &mut d) == 0 {
                return self.soltar();
            }
            d.uEdge = self.lado;
            d.rc = RECT {
                left: m.x,
                top: m.y,
                right: m.x + m.ancho,
                bottom: m.y + m.alto,
            };
            // Windows la corre si en ese borde ya hay otra
            al_explorador(ABM_QUERYPOS, &mut d);
            match self.lado {
                ABE_LEFT => d.rc.right = d.rc.left + px,
                ABE_TOP => d.rc.bottom = d.rc.top + px,
                ABE_RIGHT => d.rc.left = d.rc.right - px,
                _ => d.rc.top = d.rc.bottom - px,
            }
            al_explorador(ABM_SETPOS, &mut d);
        }
        self.mio = px;
        if let Ok(mut h) = HECHAS.lock() {
            h.push(self.hwnd as isize);
        }
    }

    fn soltar(&mut self) {
        if !self.hwnd.is_null() {
            if let Ok(mut h) = HECHAS.lock() {
                h.retain(|&h| h != self.hwnd as isize);
            }
            unsafe {
                al_explorador(ABM_REMOVE, &mut datos(self.hwnd));
                DestroyWindow(self.hwnd);
            }
        }
        (self.hwnd, self.mio) = (null_mut(), 0);
    }

    fn revisar(&mut self, primera: bool) {
        let Some(total) = ocupado(&self.m, self.lado) else {
            return;
        };
        let px = pedir(self.falta, total, self.mio);
        if px == self.mio && total >= self.mio {
            self.visto = None;
            return;
        }
        let desde = match self.visto {
            Some((p, t)) if p == px => t,
            _ => Instant::now(),
        };
        // De a poco solo para ocupar mas; si sobra, se suelta apenas Windows termina de acomodar
        let espera = if px < self.mio {
            Duration::from_millis(400)
        } else {
            CALMA
        };
        if primera || desde.elapsed() >= espera {
            self.reservar(px);
            self.visto = None;
        } else {
            self.visto = Some((px, desde));
        }
    }
}

/// Va antes de mostrar las ventanas: si se reserva despues, Windows puede correrlas.
pub fn arrancar(mons: &[Monitor], med: Medidas) {
    let mons = mons.to_vec();
    let (listo, espera) = channel();
    std::thread::spawn(move || {
        let mut bordes: Vec<Borde> = (mons.iter())
            .flat_map(|&m| LADOS.map(|lado| (m, lado)))
            .map(|(m, lado)| Borde {
                m,
                lado,
                falta: (match lado {
                    ABE_LEFT => med.izquierda(),
                    ABE_TOP => med.arriba(),
                    ABE_RIGHT => med.derecha(),
                    _ => med.pie(),
                } * m.escala)
                    .round() as i32,
                hwnd: null_mut(),
                mio: 0,
                visto: None,
            })
            .collect();
        bordes.iter_mut().for_each(|b| b.revisar(true));
        let _ = listo.send(());
        loop {
            std::thread::sleep(Duration::from_millis(500));
            // Windows les avisa cosas a estas ventanas: hay que atenderlo aunque no interese
            unsafe {
                let mut msg: MSG = zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            }
            bordes.iter_mut().for_each(|b| b.revisar(false));
        }
    });
    // Con el Explorador colgado no contesta: Ferraria abre igual
    let _ = espera.recv_timeout(Duration::from_secs(1));
}

/// Al salir, para que el lugar quede libre en el momento.
pub fn soltar() {
    let hechas = HECHAS.lock().map(|h| h.clone()).unwrap_or_default();
    for h in hechas {
        al_explorador(ABM_REMOVE, &mut datos(h as HWND));
    }
}

#[cfg(test)]
mod pruebas {
    use super::pedir;

    #[test]
    fn se_pide_solo_lo_que_falta() {
        assert_eq!(pedir(48, 0, 0), 48, "sola");
        assert_eq!(pedir(48, 48, 48), 48, "ya esta");
        assert_eq!(pedir(48, 48, 0), 0, "lo reserva otro");
        assert_eq!(pedir(48, 96, 48), 0, "llego otro que ocupa lo mismo");
        assert_eq!(pedir(48, 30, 0), 18, "otro mas angosto");
        assert_eq!(pedir(48, 0, 48), 48, "se reinicio el Explorador");
    }
}
