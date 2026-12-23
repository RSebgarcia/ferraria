//! La miniatura que sigue al mouse mientras se arrastra una tarea de la barra (CAE-75).

use crate::idioma::frase;
use crate::miniatura::Miniatura;
use crate::monitores::{self, Monitor};
use crate::ui_tareas::Grupo;
use crate::{apps, ventanas, PanelArrastre};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};

pub const TITULO: &str = "ferraria-arrastre";
/// Medidas en px logicos; las mismas que ui/panel-arrastre.slint.
const TAMANO: (f32, f32) = (260.0, 214.0);
/// Lo que se separa del mouse, para no tapar donde se va a soltar.
const AIRE: f32 = 18.0;

/// Donde va algo de ese tamano que sigue al mouse: a la derecha y abajo; si ahi no entra, del otro lado.
pub fn al_lado((x, y): (i32, i32), m: &Monitor, t: (f32, f32)) -> slint::PhysicalPosition {
    let (ancho, alto) = (t.0 * m.escala, t.1 * m.escala);
    let aire = (AIRE * m.escala) as i32;
    let lado = |v: i32, mide: i32, fin: i32| {
        if v + aire + mide > fin {
            v - aire - mide
        } else {
            v + aire
        }
    };
    slint::PhysicalPosition::new(
        lado(x, ancho as i32, m.x + m.ancho),
        lado(y, alto as i32, m.y + m.alto),
    )
}

pub struct Flotante {
    panel: PanelArrastre,
    previa: RefCell<Option<Miniatura>>,
    visible: Cell<bool>,
}

impl Flotante {
    pub fn nuevo() -> Result<Flotante, slint::PlatformError> {
        let panel = PanelArrastre::new()?;
        panel.show()?;
        Ok(Flotante {
            panel,
            previa: RefCell::default(),
            visible: Cell::new(false),
        })
    }

    pub fn panel(&self) -> slint::Weak<PanelArrastre> {
        self.panel.as_weak()
    }

    /// La pone al lado del mouse, que esta en el monitor `m`. `destino` es el espacio al que iria.
    pub fn seguir(&self, g: &Grupo, m: &Monitor, destino: Option<String>) {
        let (p, w) = (&self.panel, self.panel.window());
        p.set_destino(destino.unwrap_or_default().into());
        w.set_position(al_lado(monitores::mouse(), m, TAMANO));
        if !self.visible.get() {
            self.visible.set(true);
            self.llenar(g);
            monitores::mostrar(TITULO, true);
        }
        if let Some(v) = &*self.previa.borrow() {
            let k = w.scale_factor();
            // El recuadro de 240 x 150, con 6 px de aire para que se vean sus esquinas redondas
            v.poner((16.0 * k, 16.0 * k, 228.0 * k, 138.0 * k), 1.0);
        }
    }

    fn llenar(&self, g: &Grupo) {
        let Some(v) = g.ventanas.first() else { return };
        self.panel.set_titulo(match g.ventanas.len() {
            1 => v.titulo.as_str().into(),
            n => frase("{} · {} windows", &[&g.nombre, &n]).into(),
        });
        let icono = apps::de_ventana(v.hwnd).and_then(|a| a.icono);
        let p = &self.panel;
        p.set_icono(apps::para(icono.clone(), 24.0, p.window()));
        p.set_icono_grande(apps::para(icono, 48.0, p.window()));
        // De una minimizada Windows no tiene que mostrar
        let previa = (!ventanas::minimizada(v.hwnd))
            .then(|| Miniatura::nueva(monitores::ventana(TITULO), v.hwnd))
            .flatten();
        self.panel.set_con_previa(previa.is_some());
        *self.previa.borrow_mut() = previa;
    }

    pub fn esconder(&self) {
        if self.visible.replace(false) {
            monitores::mostrar(TITULO, false);
            self.previa.borrow_mut().take();
        }
    }
}
