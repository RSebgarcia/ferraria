//! Con un juego o un video en pantalla completa, en ese monitor no se ve nada de Ferraria (CAE-61). Una ventana
//! maximizada no cuenta: esa respeta la barra.
//!
//! Vale aunque se este usando el otro monitor: el video sigue tapando el suyo hasta que se va, se minimiza o se
//! trae otra ventana adelante.

use crate::monitores::{self, Monitor};
use crate::{ui_avisos, ui_mini, ventanas};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// Un bit por monitor, en el orden de MONITORES.
static TAPADOS: AtomicU32 = AtomicU32::new(0);
static MONITORES: OnceLock<Vec<Monitor>> = OnceLock::new();

/// Aunque la ventana activa sea otra; lo de este instante lo sabe `monitores::tapado`.
pub fn tapado(m: &Monitor) -> bool {
    let i = MONITORES
        .get()
        .and_then(|v| v.iter().position(|n| (n.x, n.y) == (m.x, m.y)));
    i.is_some_and(|i| TAPADOS.load(Ordering::Relaxed) >> i & 1 == 1)
}

pub fn arrancar(mons: Vec<Monitor>) {
    let _ = MONITORES.set(mons.clone());
    std::thread::spawn(move || {
        let mut cubren = vec![0isize; mons.len()];
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let activa = ventanas::activa();
            let suyo = ventanas::centro(activa).and_then(|p| monitores::cual(&mons, p));
            for (i, m) in mons.iter().enumerate() {
                let tapa = |h: isize| monitores::cubre(h, m) && ventanas::es_de_app(h);
                if tapa(activa) {
                    cubren[i] = activa;
                } else if !tapa(cubren[i]) || (suyo == Some(i) && ventanas::es_de_app(activa)) {
                    cubren[i] = 0;
                }
            }
            let bits = (cubren.iter().enumerate())
                .filter(|(_, &h)| h != 0)
                .fold(0, |b, (i, _)| b | 1 << i);
            let antes = TAPADOS.swap(bits, Ordering::Relaxed);
            for (i, &m) in mons.iter().enumerate() {
                if (antes ^ bits) >> i & 1 == 1 {
                    let tapado = bits >> i & 1 == 1;
                    let _ = slint::invoke_from_event_loop(move || cambiar(i, &m, tapado));
                }
            }
        }
    });
}

/// Los paneles grandes miran solos si su monitor esta tapado.
fn cambiar(i: usize, m: &Monitor, tapado: bool) {
    monitores::mostrar(&format!("ferraria-barra-{i}"), !tapado);
    // Arriba de las ventanas, taparia el juego o el video (CAE-83)
    monitores::mostrar(&format!("ferraria-marco-{i}"), !tapado);
    if !tapado {
        return;
    }
    for t in ["modo", "bandeja", "tareas"] {
        monitores::mostrar(&format!("ferraria-{t}-{i}"), false);
    }
    monitores::mostrar(&ui_mini::titulo(i), false);
    for t in [ui_avisos::ISLA, ui_avisos::AVISOS] {
        let donde = ventanas::centro(monitores::ventana(t));
        if donde.is_some_and(|p| monitores::cual(&[*m], p).is_some()) {
            monitores::mostrar(t, false);
        }
    }
}
