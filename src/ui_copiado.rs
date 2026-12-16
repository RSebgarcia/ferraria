//! La tarjeta de las utilidades con lo ultimo que se copio (CAE-103). Se lee del historial de Windows solo con el
//! panel abierto, y solo si se copio algo desde la ultima vez. No se guarda en el disco.
//!
//! Windows le contesta solo a la ventana que tiene el teclado, y el mouse abre el panel sin sacarselo a nadie: se lo
//! pide prestado lo que tarda en leer, y lo devuelve.

use crate::portapapeles::{self, Clase, Copiado};
use crate::ui_avisos::{avisar, Tipo};
use crate::{ajustes, avisos, sistema, ui_color, ui_utilidades, CopiadoFila, PanelUtilidades};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Como en ui/tarjeta-copiado.slint.
const HAY: i32 = 0;
const APAGADO: i32 = 1;
const PIDE_CLIC: i32 = 2;
/// Cuantas veces se insiste: el teclado tarda un momento en llegar.
const INTENTOS: u32 = 6;

struct Tarjeta {
    panel: slint::Weak<PanelUtilidades>,
    copiado: RefCell<Vec<Copiado>>,
    /// Como estaba el portapapeles al leerlo. None = hay que leerlo
    leido: Cell<Option<u32>>,
    leyendo: Cell<bool>,
}

thread_local! {
    static ELLA: RefCell<Option<Rc<Tarjeta>>> = const { RefCell::new(None) };
}

/// Se abrio el panel.
pub fn repasar() {
    let Some(t) = ELLA.with_borrow(|t| t.clone()) else {
        return;
    };
    if !ajustes::en_utiles("copiado") {
        // Escondida no se queda con nada
        t.copiado.borrow_mut().clear();
        return t.leido.set(None);
    }
    if !portapapeles::prendido() {
        return t.mostrar(APAGADO, Vec::new());
    }
    if t.leido.get() != Some(portapapeles::cambio()) {
        // Con un boton apretado se esta arrastrando algo: el teclado no se toca
        if ui_utilidades::boton_apretado() {
            return t.mostrar(PIDE_CLIC, Vec::new());
        }
        return t.leer(0);
    }
    // Lo mismo de antes, con la hora al dia
    t.pintar(None);
}

impl Tarjeta {
    fn mostrar(&self, estado: i32, v: Vec<Copiado>) {
        *self.copiado.borrow_mut() = v;
        self.leido.set(None);
        if let Some(p) = self.panel.upgrade() {
            p.set_copiado_estado(estado);
        }
        self.pintar(None);
    }

    /// `puesto`: el que se acaba de volver a copiar.
    fn pintar(&self, puesto: Option<usize>) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        let ahora = avisos::ahora();
        let filas = self.copiado.borrow();
        let filas = filas.iter().enumerate().map(|(i, c)| {
            let (icono, texto) = c.decir();
            let color = ui_color::leer(&c.texto);
            CopiadoFila {
                icono: icono.into(),
                texto: texto.into(),
                hace: avisos::hace(c.hora, ahora).into(),
                puesto: puesto == Some(i),
                es_color: color.is_some(),
                tono: color.unwrap_or_default(),
            }
        });
        p.set_copiado(ModelRc::new(VecModel::from(filas.collect::<Vec<_>>())));
    }

    fn leer(self: &Rc<Self>, intento: u32) {
        if intento == 0 && self.leyendo.replace(true) {
            return;
        }
        ui_utilidades::pedir_teclado();
        let yo = self.clone();
        let _ = slint::spawn_local(async move {
            let cambio = portapapeles::cambio();
            let r = portapapeles::leer().await;
            let abierto = ui_utilidades::abierto();
            if r.is_err() && abierto && intento < INTENTOS {
                let ms = Duration::from_millis(40);
                return slint::Timer::single_shot(ms, move || yo.leer(intento + 1));
            }
            yo.leyendo.set(false);
            ui_utilidades::devolver_teclado();
            match r {
                // Se cerro antes: queda para la proxima
                _ if !abierto => {}
                Ok(Some(v)) => {
                    yo.mostrar(HAY, v);
                    yo.leido.set(Some(cambio));
                }
                Ok(None) => yo.mostrar(APAGADO, Vec::new()),
                Err(_) => yo.mostrar(PIDE_CLIC, Vec::new()),
            }
        });
    }

    fn poner(self: &Rc<Self>, i: usize, intento: u32) {
        let Some(c) = self.copiado.borrow().get(i).cloned() else {
            return;
        };
        ui_utilidades::pedir_teclado();
        let mut bien = c.poner();
        if !bien && intento < INTENTOS {
            let yo = self.clone();
            let ms = Duration::from_millis(40);
            return slint::Timer::single_shot(ms, move || yo.poner(i, intento + 1));
        }
        ui_utilidades::devolver_teclado();
        if !bien && c.clase == Clase::Texto {
            // Como texto nuevo no hace falta el teclado
            bien = portapapeles::copiar(&c.texto);
        }
        if bien {
            // Queda en su lugar hasta la proxima vez, que no se mueva debajo del mouse
            self.pintar(Some(i));
        } else {
            let m = "It could not be copied again";
            avisar("\u{e4f8}", "Clipboard", m, Tipo::Alerta);
        }
    }
}

pub fn armar(p: &PanelUtilidades) {
    let t = Rc::new(Tarjeta {
        panel: p.as_weak(),
        copiado: RefCell::default(),
        leido: Cell::new(None),
        leyendo: Cell::new(false),
    });
    portapapeles::mirar();
    let yo = t.clone();
    p.on_copiado_poner(move |i| yo.poner(i as usize, 0));
    let yo = t.clone();
    p.on_copiado_leer(move || yo.leer(0));
    p.on_copiado_prender(|| {
        ui_utilidades::irse();
        sistema::abrir("ms-settings:clipboard");
    });
    ELLA.set(Some(t));
}
