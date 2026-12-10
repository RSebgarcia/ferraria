//! Los bordes sensibles (CAE-56): llevar el mouse al centro del borde derecho abre el panel de volumen, y a la
//! esquina de arriba a la derecha, la Vista de tareas. Con algo en pantalla completa no hacen nada.
//!
//! Se mira donde esta el mouse cada 60 ms: cuesta menos que una ventana invisible en cada borde y no le saca
//! clics a nadie. Hay que quedarse un instante, asi no salta al pasar de un monitor al otro.

use crate::config::Bordes;
use crate::monitores::{self, Monitor};
use crate::{ui_osd, ventanas};
use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

/// Lo que mide la esquina, en px logicos, y medio alto de la zona del borde derecho (sin la curva).
const ESQUINA: f32 = 14.0;
const MEDIO_ALTO: f32 = 130.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zona {
    Osd,
    Tareas,
}

impl Zona {
    /// Cuantas miradas seguidas hay que estar ahi. La esquina pide mas: abre algo que tapa todo.
    fn miradas(self) -> u32 {
        match self {
            Zona::Osd => 2,
            Zona::Tareas => 4,
        }
    }
}

/// En que zona cae ese punto del monitor, si en alguna.
fn zona(m: &Monitor, (x, y): (i32, i32), borde: f32, radio: f32) -> Option<Zona> {
    let k = m.escala;
    let de_derecha = (m.x + m.ancho - 1 - x) as f32 / k;
    let de_arriba = (y - m.y) as f32 / k;
    let al_borde = de_derecha < borde;
    if (al_borde && de_arriba < ESQUINA) || (de_arriba < borde && de_derecha < ESQUINA) {
        Some(Zona::Tareas)
    } else if al_borde && (de_arriba - m.alto as f32 / k / 2.0).abs() <= MEDIO_ALTO + radio {
        Some(Zona::Osd)
    } else {
        None
    }
}

pub fn arrancar(mons: Vec<Monitor>, cfg: Bordes, borde: f32, radio: f32) {
    if !cfg.volumen && !cfg.tareas {
        return;
    }
    std::thread::spawn(move || {
        let mut antes = None;
        let mut miradas = 0;
        loop {
            std::thread::sleep(Duration::from_millis(60));
            let p = monitores::mouse();
            let ahora =
                monitores::cual(&mons, p).and_then(|i| Some((i, zona(&mons[i], p, borde, radio)?)));
            if ahora != antes {
                antes = ahora;
                miradas = 0;
            }
            let Some((i, z)) = ahora else { continue };
            // Arrastrando algo hacia el borde no es un pedido
            if unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0 {
                miradas = u32::MAX;
            }
            miradas = miradas.saturating_add(1);
            // Una sola vez: para que vuelva a andar hay que salir de la zona
            if miradas != z.miradas() || monitores::tapado(&mons[i]) {
                continue;
            }
            match z {
                Zona::Osd if cfg.volumen => {
                    let _ = slint::invoke_from_event_loop(move || ui_osd::abrir(i, true));
                }
                Zona::Tareas if cfg.tareas => ventanas::vista_de_tareas(),
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zonas_del_borde_derecho() {
        let m = Monitor {
            x: -1920,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        let z = |x, y| zona(&m, (x, y), 8.0, 25.0);
        assert_eq!(z(-1, 540), Some(Zona::Osd));
        assert_eq!(z(-1, 540 + 155), Some(Zona::Osd));
        assert_eq!(z(-1, 540 + 156), None);
        assert_eq!(z(-9, 540), None);
        assert_eq!(z(-1, 0), Some(Zona::Tareas));
        assert_eq!(z(-14, 3), Some(Zona::Tareas));
        // La X de una ventana maximizada queda afuera: el marco mide 8
        assert_eq!(z(-12, 12), None);
    }
}
