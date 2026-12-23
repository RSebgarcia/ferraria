//! Los bordes sensibles (CAE-56): llevar el mouse al borde de donde sale el volumen, el tablero o las utilidades
//! lo abre (CAE-142: cada uno sale de donde se elija); a la esquina de arriba a la derecha, la Vista de tareas. La
//! agenda, en la PC que la tiene (CAE-90), tambien sale de donde se elija; en una esquina, solo desde la punta, asi
//! no se abre al ir a cerrar una ventana. Con algo en pantalla completa no hacen nada.
//!
//! Se mira donde esta el mouse cada 60 ms: cuesta menos que una ventana invisible en cada borde y no le saca
//! clics a nadie. Hay que quedarse un instante, asi no salta al pasar de un monitor al otro.

use crate::ajustes::{self, si, Opcion};
use crate::config::{Lado, Medidas};
use crate::lugares::{self, Panel, Sitio};
use crate::monitores::{self, Monitor};
use crate::{ui_agenda, ui_osd, ui_tablero, ui_utilidades, ventanas};
use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

/// Lo que mide la esquina, en px logicos, y medio alto de la zona de los costados (sin la curva).
const ESQUINA: f32 = 14.0;
const MEDIO_ALTO: f32 = 130.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zona {
    De(Panel),
    Tareas,
}

/// Los que se abren asi, con la llave que lo prende.
const PANELES: [(Panel, Opcion); 3] = [
    (Panel::Tablero, Opcion::Tablero),
    (Panel::Utilidades, Opcion::Utilidades),
    (Panel::Volumen, Opcion::Volumen),
];

/// Lo que se saca de los ajustes en cada mirada.
struct Elegido {
    esquina: bool,
    paneles: Vec<(Panel, Sitio)>,
}

impl Elegido {
    fn leer() -> Elegido {
        let prendidos = PANELES.iter().filter(|p| si(p.1)).map(|p| p.0);
        let agenda = ui_agenda::prendida() && ajustes::agenda().rincon;
        let agenda = agenda.then_some(Panel::Agenda);
        Elegido {
            esquina: si(Opcion::Esquina),
            paneles: (prendidos.chain(agenda))
                .map(|p| (p, ajustes::sitio(p)))
                .collect(),
        }
    }
}

/// Cuantas miradas seguidas hay que estar ahi. La esquina pide mas: abre algo que tapa todo. Por arriba y por abajo se
/// pasa seguido, a la barra de titulo de las ventanas.
fn miradas(z: Zona) -> u32 {
    match z {
        Zona::Tareas | Zona::De(Panel::Agenda) => 4,
        Zona::De(p) if ajustes::sitio(p).lado().acostado() => 3,
        Zona::De(_) => 2,
    }
}

/// Cuanto borde ocupa ese panel, sin la curva.
fn largo(p: Panel, s: Sitio) -> f32 {
    match p {
        _ if !s.lado().acostado() => 2.0 * MEDIO_ALTO,
        Panel::Tablero => 2.0 * ui_tablero::medio_ancho(),
        Panel::Volumen => ui_osd::ANCHO.1,
        Panel::Agenda => ui_agenda::ANCHO,
        _ => ui_utilidades::ANCHO,
    }
}

/// En que zona cae ese punto del monitor, si en alguna.
fn zona(m: &Monitor, (x, y): (i32, i32), med: &Medidas, e: &Elegido) -> Option<Zona> {
    let k = m.escala;
    // Cuanto falta hasta cada borde
    let falta = |l: Lado| {
        (match l {
            Lado::Izquierda => x - m.x,
            Lado::Arriba => y - m.y,
            Lado::Derecha => m.x + m.ancho - 1 - x,
            Lado::Abajo => m.y + m.alto - 1 - y,
        }) as f32
            / k
    };
    let en_la_punta = |s: Sitio| {
        let costado = match s.esquina() {
            0 => return false,
            1 => Lado::Derecha,
            _ => Lado::Izquierda,
        };
        falta(s.lado()) < ESQUINA && falta(costado) < ESQUINA
    };
    // El borde de la barra es de la barra (CAE-130): de ahi, solo la punta de la pantalla
    let de_la_barra = |s: Sitio| s.lado() == med.lado;
    let punta = e
        .paneles
        .iter()
        .find(|p| de_la_barra(p.1) && en_la_punta(p.1));
    if let Some(p) = punta {
        return Some(Zona::De(p.0));
    }
    // La agenda en una esquina: solo la punta, y le gana a la Vista de tareas
    let en_esquina = |p: Panel, s: Sitio| p == Panel::Agenda && s.esquina() != 0;
    let agenda = (e.paneles.iter()).find(|p| en_esquina(p.0, p.1) && en_la_punta(p.1));
    if let Some(p) = agenda {
        return Some(Zona::De(p.0));
    }
    let (arriba, derecha) = (falta(Lado::Arriba), falta(Lado::Derecha));
    let rincon =
        (derecha < med.borde && arriba < ESQUINA) || (arriba < med.borde && derecha < ESQUINA);
    if e.esquina && rincon {
        return Some(Zona::Tareas);
    }
    let adentro = |&&(p, s): &&(Panel, Sitio)| {
        if de_la_barra(s) || falta(s.lado()) >= med.borde || en_esquina(p, s) {
            return false;
        }
        let mide = largo(p, s) + med.cajones;
        let del_costado = |l: Lado| {
            let (d, marco) = (falta(l), med.ocupa(l));
            d < marco + mide && (l != med.lado || d >= marco)
        };
        let centro = lugares::centro(m, med);
        let del_medio = |d: f32| d.abs() / k <= (mide + med.cajones) / 2.0;
        match (s.esquina(), s.lado().acostado()) {
            (1, _) => del_costado(Lado::Derecha),
            (2, _) => del_costado(Lado::Izquierda),
            (_, true) => del_medio(x as f32 - centro.0),
            _ => del_medio(y as f32 - centro.1),
        }
    };
    e.paneles.iter().find(adentro).map(|p| Zona::De(p.0))
}

pub fn arrancar(mons: Vec<Monitor>, med: Medidas) {
    std::thread::spawn(move || {
        let mut antes = None;
        let mut vueltas = 0;
        loop {
            std::thread::sleep(Duration::from_millis(60));
            let p = monitores::mouse();
            let ahora = monitores::cual(&mons, p)
                .and_then(|i| Some((i, zona(&mons[i], p, &med, &Elegido::leer())?)));
            if ahora != antes {
                antes = ahora;
                vueltas = 0;
            }
            let Some((i, z)) = ahora else { continue };
            // Arrastrando algo hacia el borde no es un pedido
            if unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0 {
                vueltas = u32::MAX;
            }
            vueltas = vueltas.saturating_add(1);
            // Una sola vez: para que vuelva a andar hay que salir de la zona
            if vueltas != miradas(z) || monitores::tapado(&mons[i]) {
                continue;
            }
            let p = match z {
                Zona::De(p) => p,
                Zona::Tareas => {
                    ventanas::vista_de_tareas();
                    continue;
                }
            };
            let _ = slint::invoke_from_event_loop(move || match p {
                Panel::Agenda => ui_agenda::asomar(i),
                Panel::Tablero => ui_tablero::asomar(i),
                Panel::Utilidades => ui_utilidades::asomar(i),
                _ => ui_osd::abrir(i, true),
            });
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
            lado: Lado::Izquierda,
        };
        let elegido = |sitios: [Sitio; 3]| Elegido {
            esquina: true,
            paneles: PANELES.iter().map(|p| p.0).zip(sitios).collect(),
        };
        let e = elegido([Sitio::Arriba, Sitio::AbajoDerecha, Sitio::Derecha]);
        let z = |x, y| zona(&m, (x, y), &med, &e);
        // El centro del hueco queda 20 px a la derecha del centro del monitor
        assert_eq!(z(-940, 0), Some(Zona::De(Panel::Tablero)));
        assert_eq!(z(-940 + 454, 7), Some(Zona::De(Panel::Tablero)));
        assert_eq!(z(-940 + 456, 0), None);
        assert_eq!(z(-940, 8), None);
        assert_eq!(z(-1, 540), Some(Zona::De(Panel::Volumen)));
        assert_eq!(z(-1, 540 + 155), Some(Zona::De(Panel::Volumen)));
        assert_eq!(z(-1, 540 + 156), None);
        assert_eq!(z(-9, 540), None);
        assert_eq!(z(-1, 1079), Some(Zona::De(Panel::Utilidades)));
        assert_eq!(z(-433, 1072), Some(Zona::De(Panel::Utilidades)));
        assert_eq!(z(-434, 1079), None);
        assert_eq!(z(-1, 1071), None);
        assert_eq!(z(-1, 0), Some(Zona::Tareas));
        assert_eq!(z(-14, 3), Some(Zona::Tareas));
        // La X de una ventana maximizada queda afuera: el marco mide 8
        assert_eq!(z(-12, 12), None);

        // Con la barra abajo (CAE-130), las utilidades salen solo de la esquina, y el hueco queda centrado
        let de_lado = |lado| Medidas { lado, ..med };
        let abajo = de_lado(Lado::Abajo);
        let z = |x, y| zona(&m, (x, y), &abajo, &e);
        assert_eq!(z(-1, 1079), Some(Zona::De(Panel::Utilidades)));
        assert_eq!(z(-100, 1079), None);
        assert_eq!(z(-960 - 454, 0), Some(Zona::De(Panel::Tablero)));

        // Cada uno en otro lado (CAE-142), con la barra arriba: ahi, solo la punta, y le gana a la Vista de tareas
        let arriba = de_lado(Lado::Arriba);
        let e = elegido([Sitio::Abajo, Sitio::ArribaDerecha, Sitio::Izquierda]);
        let z = |x, y| zona(&m, (x, y), &arriba, &e);
        assert_eq!(z(-1, 0), Some(Zona::De(Panel::Utilidades)));
        assert_eq!(z(-100, 0), None);
        assert_eq!(z(-960, 1079), Some(Zona::De(Panel::Tablero)));
        assert_eq!(z(-1920, 560), Some(Zona::De(Panel::Volumen)));
        // Con la barra a la izquierda, abajo a la izquierda empieza despues de ella
        let e = elegido([Sitio::Arriba, Sitio::AbajoIzquierda, Sitio::Derecha]);
        let z = |x, y| zona(&m, (x, y), &med, &e);
        assert_eq!(z(-1900, 1079), None);
        assert_eq!(z(-1800, 1079), Some(Zona::De(Panel::Utilidades)));

        // La agenda (CAE-90) arriba a la derecha: solo la punta, y le gana a la Vista de tareas
        let mut e = elegido([Sitio::Arriba, Sitio::AbajoDerecha, Sitio::Derecha]);
        e.paneles.push((Panel::Agenda, Sitio::ArribaDerecha));
        let z = |x, y| zona(&m, (x, y), &med, &e);
        assert_eq!(z(-1, 0), Some(Zona::De(Panel::Agenda)));
        assert_eq!(z(-200, 0), None);
        assert_eq!(z(-1, 200), None);
        // En el medio de un costado, como los otros
        e.paneles[3].1 = Sitio::Derecha;
        e.paneles[2].1 = Sitio::Abajo;
        let z = |x, y| zona(&m, (x, y), &med, &e);
        assert_eq!(z(-1, 540), Some(Zona::De(Panel::Agenda)));
        assert_eq!(z(-1, 0), Some(Zona::Tareas));
    }
}
