//! El tamano de la interfaz y el de los popups (CAE-92), en dos perillas que no se tocan.
//!
//! La interfaz: la barra, el marco, el reloj, los avisos y los ajustes. Los popups: lo que se despliega (lanzador,
//! tablero, minipaneles, utilidades, tareas, volumen y sesion). Cada ventana de Slint tiene su escala: cambiandola
//! crece todo junto, textos, iconos y espacios. Lo de afuera de Slint ya sale de `Monitor::escala`.

use crate::config::{Medidas, Tamano};
use crate::monitores::Monitor;
use slint::platform::WindowEvent;
use slint::winit_030::{winit, EventResult, WinitWindowAccessor};

pub const MINIMO: f32 = 80.0;
pub const MAXIMO: f32 = 140.0;
/// Lo que ocupa lo mas grande de cada grupo, en px logicos: la ventana de ajustes; y las utilidades de alto y el
/// tablero de ancho.
const INTERFAZ: (f32, f32) = (1000.0, 745.0);
const POPUPS: (f32, f32) = (1090.0, 735.0);

fn tope(mons: &[Monitor], saca: (f32, f32), mide: (f32, f32)) -> f32 {
    mons.iter()
        .map(|m| {
            let (ancho, alto) = (m.ancho as f32 / m.escala, m.alto as f32 / m.escala);
            ((ancho - saca.0) / mide.0).min((alto - saca.1) / mide.1) * 100.0
        })
        // De a 5, como la perilla
        .fold(MAXIMO, |a, b| a.min((b / 5.0).floor() * 5.0))
        .max(MINIMO)
}

/// Hasta donde puede llegar cada perilla sin que nada se salga de la pantalla: (interfaz, popups).
pub fn topes(mons: &[Monitor], med: &Medidas, interfaz: f32) -> (f32, f32) {
    let general = tope(mons, (0.0, 0.0), INTERFAZ);
    let g = interfaz.clamp(MINIMO, general) / 100.0;
    let saca = (
        (med.izquierda() + med.derecha()) * g,
        (med.arriba() + med.pie()) * g,
    );
    (general, tope(mons, saca, POPUPS))
}

/// Un grupo de ventanas: cuanto se agranda, y los monitores y las medidas vistos con esa escala.
pub struct Grupo {
    pub k: f32,
    pub mons: Vec<Monitor>,
    pub medidas: Medidas,
}

/// La interfaz y los popups. La barra y el marco son de la interfaz: para los popups miden lo que se ve.
pub fn grupos(mons: &[Monitor], med: Medidas, t: Tamano) -> (Grupo, Grupo) {
    let (a, b) = topes(mons, &med, t.interfaz);
    let g = t.interfaz.clamp(MINIMO, a) / 100.0;
    let p = t.popups.clamp(MINIMO, b) / 100.0;
    let vistos = |k: f32| {
        let m = |m: &Monitor| Monitor {
            escala: m.escala * k,
            ..*m
        };
        mons.iter().map(m).collect()
    };
    let interfaz = Grupo {
        k: g,
        mons: vistos(g),
        medidas: med,
    };
    let popups = Grupo {
        k: p,
        mons: vistos(p),
        medidas: Medidas {
            barra: med.barra * g / p,
            borde: med.borde * g / p,
            radio: med.radio * g / p,
            ..med
        },
    };
    (interfaz, popups)
}

/// Le da su escala a una ventana ya creada. `fija`: su tamano se puso en pixeles y no cambia.
pub fn vestir(w: &slint::Window, k: f32, fija: bool) {
    let Some(base) = w.with_winit_window(|v| v.scale_factor() as f32) else {
        return;
    };
    if k == 1.0 {
        return;
    }
    // Al pasar a un monitor con otra escala, Slint le pondria la de Windows
    w.on_winit_window_event(move |w, e| match e {
        winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            let scale_factor = *scale_factor as f32 * k;
            w.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
            EventResult::PreventDefault
        }
        _ => EventResult::Propagate,
    });
    let (pixeles, logico) = (w.size(), w.size().to_logical(w.scale_factor()));
    let scale_factor = base * k;
    w.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
    if fija {
        let size = pixeles.to_logical(scale_factor);
        w.dispatch_event(WindowEvent::Resized { size });
    } else {
        medir(w, logico.width, logico.height);
    }
}

/// Los pixeles que se ven enteros. Slint los divide por la escala y los vuelve a multiplicar para saber hasta donde
/// dibujar: con algunos da 57,99999 y no pinta el ultimo, y ese lado queda sin sus esquinas redondas (CAE-132).
fn enteros(v: f32, k: f32) -> u32 {
    let p = (v * k) as u32;
    (p..p + 8)
        .find(|&p| (p as f32 / k * k) as u32 == p)
        .unwrap_or(p)
}

/// Le pone el tamano a una ventana, en px logicos. Si se lo da asi a Slint, usa la escala de Windows y no la suya.
pub fn medir(w: &slint::Window, ancho: f32, alto: f32) {
    let t = slint::LogicalSize::new(ancho, alto);
    if w.has_winit_window() {
        let k = w.scale_factor();
        w.set_size(slint::PhysicalSize::new(
            enteros(ancho, k),
            enteros(alto, k),
        ));
    } else {
        w.set_size(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MED: Medidas = Medidas {
        barra: 48.0,
        borde: 8.0,
        radio: 8.0,
        cajones: 25.0,
        lado: crate::config::Lado::Izquierda,
    };

    fn pantalla(ancho: i32, alto: i32, escala: f32) -> Vec<Monitor> {
        let (x, y) = (0, 0);
        vec![Monitor {
            x,
            y,
            ancho,
            alto,
            escala,
        }]
    }

    #[test]
    fn para_los_popups_la_barra_mide_lo_que_se_ve() {
        let t = Tamano {
            interfaz: 80.0,
            popups: 125.0,
        };
        let (i, p) = grupos(&pantalla(1920, 1080, 1.0), MED, t);
        assert_eq!((i.k, p.k), (0.8, 1.25));
        let en = |g: &Grupo| g.medidas.barra * g.mons[0].escala;
        assert!((en(&i) - 38.4).abs() < 0.01 && (en(&p) - 38.4).abs() < 0.01);
        assert_eq!(p.medidas.cajones, 25.0);
    }

    #[test]
    fn todos_los_pixeles_se_pintan() {
        // Los que fallaban
        assert_eq!((enteros(65.0, 0.9), enteros(64.4, 1.15)), (59, 75));
        for k in (80..=140).step_by(5).map(|k| k as f32 / 100.0) {
            for v in 10..1500 {
                let (v, p) = (v as f32, enteros(v as f32, k));
                assert_eq!((p as f32 / k * k) as u32, p, "{v} {k}");
                assert!(p <= (v * k) as u32 + 3, "{v} {k}");
            }
        }
    }

    #[test]
    fn nada_se_sale_de_la_pantalla() {
        assert_eq!(
            topes(&pantalla(1920, 1080, 1.0), &MED, 100.0),
            (140.0, 140.0)
        );
        // Una notebook con Windows al 125 %
        assert_eq!(
            topes(&pantalla(1920, 1080, 1.25), &MED, 100.0),
            (115.0, 115.0)
        );
        // No entra ni al minimo: se queda en el
        assert_eq!(topes(&pantalla(800, 600, 1.5), &MED, 100.0), (80.0, 80.0));
    }
}
