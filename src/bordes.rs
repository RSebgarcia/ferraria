//! Los bordes sensibles (CAE-56): llevar el mouse al centro del borde derecho abre el panel de volumen; al
//! centro del de arriba, el tablero; a la esquina de arriba a la derecha, la Vista de tareas, y abajo a la
//! derecha, las utilidades (CAE-59). Con algo en pantalla completa no hacen nada.
//!
//! Se mira donde esta el mouse cada 60 ms: cuesta menos que una ventana invisible en cada borde y no le saca
//! clics a nadie. Hay que quedarse un instante, asi no salta al pasar de un monitor al otro.

use crate::ajustes::{si, Opcion};
use crate::config::Medidas;
use crate::monitores::{self, Monitor};
use crate::{ui_osd, ui_tablero, ui_utilidades, ventanas};
use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

/// Lo que mide la esquina, en px logicos, y medio alto de la zona del borde derecho (sin la curva).
const ESQUINA: f32 = 14.0;
const MEDIO_ALTO: f32 = 130.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zona {
    Tablero,
    Osd,
    Tareas,
    Utilidades,
}

impl Zona {
    /// Cuantas miradas seguidas hay que estar ahi. La esquina pide mas: abre algo que tapa todo.
    fn miradas(self) -> u32 {
        match self {
            Zona::Osd => 2,
            // Por arriba se pasa seguido, a la barra de titulo de las ventanas
            Zona::Tablero | Zona::Utilidades => 3,
            Zona::Tareas => 4,
        }
    }
}

/// En que zona cae ese punto del monitor, si en alguna.
fn zona(m: &Monitor, (x, y): (i32, i32), med: &Medidas) -> Option<Zona> {
    let (borde, radio) = (med.borde, med.cajones);
    let k = m.escala;
    let de_derecha = (m.x + m.ancho - 1 - x) as f32 / k;
    let de_arriba = (y - m.y) as f32 / k;
    let de_abajo = (m.y + m.alto - 1 - y) as f32 / k;
    let al_borde = de_derecha < borde;
    if (al_borde && de_arriba < ESQUINA) || (de_arriba < borde && de_derecha < ESQUINA) {
        Some(Zona::Tareas)
    } else if al_borde && (de_arriba - m.alto as f32 / k / 2.0).abs() <= MEDIO_ALTO + radio {
        Some(Zona::Osd)
    } else if if med.abajo {
        // El resto del borde es la barra (CAE-130)
        de_abajo < ESQUINA && de_derecha < ESQUINA
    } else {
        de_abajo < borde && de_derecha < borde + ui_utilidades::ANCHO + radio
    } {
        Some(Zona::Utilidades)
    } else if de_arriba < borde
        && (x as f32 - ui_tablero::centro(m, med.izquierda(), borde)).abs()
            <= (ui_tablero::medio_ancho() + radio) * k
    {
        Some(Zona::Tablero)
    } else {
        None
    }
}

pub fn arrancar(mons: Vec<Monitor>, med: Medidas) {
    std::thread::spawn(move || {
        let mut antes = None;
        let mut miradas = 0;
        loop {
            std::thread::sleep(Duration::from_millis(60));
            let p = monitores::mouse();
            let ahora = monitores::cual(&mons, p).and_then(|i| Some((i, zona(&mons[i], p, &med)?)));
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
                Zona::Osd if si(Opcion::Volumen) => {
                    let _ = slint::invoke_from_event_loop(move || ui_osd::abrir(i, true));
                }
                Zona::Tablero if si(Opcion::Tablero) => {
                    let _ = slint::invoke_from_event_loop(move || ui_tablero::asomar(i));
                }
                Zona::Utilidades if si(Opcion::Utilidades) => {
                    let _ = slint::invoke_from_event_loop(move || ui_utilidades::asomar(i));
                }
                Zona::Tareas if si(Opcion::Esquina) => ventanas::vista_de_tareas(),
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zonas_de_los_bordes() {
        let m = Monitor {
            x: -1920,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        let med = Medidas {
            barra: 48.0,
            borde: 8.0,
            radio: 8.0,
            cajones: 25.0,
            abajo: false,
        };
        let z = |x, y| zona(&m, (x, y), &med);
        // El centro del hueco queda 20 px a la derecha del centro del monitor
        assert_eq!(z(-940, 0), Some(Zona::Tablero));
        assert_eq!(z(-940 + 454, 7), Some(Zona::Tablero));
        assert_eq!(z(-940 + 456, 0), None);
        assert_eq!(z(-940, 8), None);
        assert_eq!(z(-1, 540), Some(Zona::Osd));
        assert_eq!(z(-1, 540 + 155), Some(Zona::Osd));
        assert_eq!(z(-1, 540 + 156), None);
        assert_eq!(z(-9, 540), None);
        assert_eq!(z(-1, 1079), Some(Zona::Utilidades));
        assert_eq!(z(-433, 1072), Some(Zona::Utilidades));
        assert_eq!(z(-434, 1079), None);
        assert_eq!(z(-1, 1071), None);
        assert_eq!(z(-1, 0), Some(Zona::Tareas));
        assert_eq!(z(-14, 3), Some(Zona::Tareas));
        // La X de una ventana maximizada queda afuera: el marco mide 8
        assert_eq!(z(-12, 12), None);

        // Con la barra abajo (CAE-130), las utilidades salen solo de la esquina, y el hueco queda centrado
        let med = Medidas { abajo: true, ..med };
        let z = |x, y| zona(&m, (x, y), &med);
        assert_eq!(z(-1, 1079), Some(Zona::Utilidades));
        assert_eq!(z(-100, 1079), None);
        assert_eq!(z(-960 - 454, 0), Some(Zona::Tablero));
    }
}
