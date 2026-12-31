//! El cartel de los rayos (CAE-189): sale si hay muchos cerca, se pone al dia mientras dura y se va solo cuando pasa.
//! Desde ahi se abre el apagado de Ferraria. Nunca apaga solo: la hora la confirma quien usa la PC.

use crate::config::Medidas;
use crate::monitores::{self, Monitor};
use crate::{avisos, campanita, ui_sesion, PanelRayos};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub const TITULO: &str = "ferraria-rayos";
const ANCHO: f32 = 432.0;
const ALTO: f32 = 128.0;
const MARGEN: f32 = 16.0;
/// Encima de un juego o un video no se queda.
const TAPANDO: Duration = Duration::from_secs(20);

struct Cartel {
    panel: PanelRayos,
    mons: Vec<Monitor>,
    med: Medidas,
    abierto: Cell<bool>,
    cierre: slint::Timer,
}

thread_local! {
    static EL: RefCell<Option<Rc<Cartel>>> = const { RefCell::new(None) };
}

/// `nuevo`: hay que mostrarlo. Si no, solo se pone al dia el que este a la vista.
pub fn poner(nivel: i32, titulo: String, detalle: String, nuevo: bool) {
    let Some(c) = EL.with_borrow(|e| e.clone()) else {
        return;
    };
    if nuevo || c.abierto.get() {
        c.panel.set_nivel(nivel);
        c.panel.set_titulo(titulo.into());
        c.panel.set_detalle(detalle.into());
    }
    if nuevo {
        c.abrir();
    }
}

/// Paso, o se apago en los ajustes.
pub fn sacar() {
    if let Some(c) = EL.with_borrow(|e| e.clone()) {
        c.cerrar();
    }
}

impl Cartel {
    fn abrir(self: &Rc<Self>) {
        let del_mouse = monitores::cual(&self.mons, monitores::mouse()).unwrap_or(0);
        let libre = (self.mons.get(del_mouse).into_iter())
            .chain(&self.mons)
            .find(|m| !monitores::tapado(m));
        let Some(m) = libre.or(self.mons.get(del_mouse)) else {
            return;
        };
        // Arriba a la izquierda: a la derecha salen los de la agenda
        let px = |x: f32| (x * m.escala).round() as i32;
        crate::tamano::medir(self.panel.window(), ANCHO, ALTO);
        self.panel
            .window()
            .set_position(slint::PhysicalPosition::new(
                m.x + px(self.med.izquierda() + MARGEN),
                m.y + px(self.med.arriba() + MARGEN),
            ));
        self.abierto.set(true);
        monitores::mostrar(TITULO, true);
        monitores::al_frente(TITULO);
        if !avisos::no_molestar() {
            campanita::recordatorio();
        }
        self.cierre.stop();
        if libre.is_none() {
            let yo = self.clone();
            self.cierre
                .start(slint::TimerMode::SingleShot, TAPANDO, move || yo.cerrar());
        }
    }

    fn cerrar(&self) {
        self.cierre.stop();
        if self.abierto.replace(false) {
            monitores::mostrar(TITULO, false);
        }
    }
}

pub fn armar(mons: &[Monitor], med: &Medidas) -> Result<(), slint::PlatformError> {
    let panel = PanelRayos::new()?;
    crate::tamano::medir(panel.window(), ANCHO, ALTO);
    panel.show()?;
    let c = Rc::new(Cartel {
        panel,
        mons: mons.to_vec(),
        med: *med,
        abierto: Cell::new(false),
        cierre: slint::Timer::default(),
    });
    let yo = c.clone();
    c.panel.on_cerrar(move || yo.cerrar());
    let yo = c.clone();
    c.panel.on_apagar(move || {
        yo.cerrar();
        ui_sesion::para_apagar();
    });
    EL.set(Some(c));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los dos botones, con el mouse. No abre el apagado de verdad: `cargo test toca_el_cartel -- --ignored`
    #[test]
    #[ignore]
    fn toca_el_cartel() {
        use slint::platform::{PointerEventButton, WindowEvent};
        crate::pruebas::motor_de_dibujo();
        let p = PanelRayos::new().unwrap();
        let toco = Rc::new(RefCell::new(Vec::new()));
        let t = toco.clone();
        p.on_apagar(move || t.borrow_mut().push("apagar"));
        let t = toco.clone();
        p.on_cerrar(move || t.borrow_mut().push("cerrar"));
        let w = p.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(ANCHO, ALTO));
        p.show().unwrap();
        slint::Timer::single_shot(Duration::from_millis(500), move || {
            for x in [110.0, 215.0, 380.0] {
                let position = slint::LogicalPosition::new(x, 94.0);
                let button = PointerEventButton::Left;
                p.window()
                    .dispatch_event(WindowEvent::PointerPressed { position, button });
                p.window()
                    .dispatch_event(WindowEvent::PointerReleased { position, button });
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
        assert_eq!(*toco.borrow(), ["apagar", "cerrar"]);
    }
}
