//! El pase de un globo a su vecino (CAE-121): con un globo abierto, al pasar al icono de al lado el
//! cajon se desliza y cambia de tamano hasta el lugar nuevo, y el contenido nuevo aparece fundiendose.
//! Mientras dura, la ventana abarca los dos lugares y el cajon va de uno al otro adentro (ui/cajon.slint).
//! Desde un icono lejano, o con el globo cerrado, se pone de una, como siempre.

use crate::ui_tareas::{Caja, Lugar};
use crate::{PanelMini, PanelTareas};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

/// Lo que dura el pase en ui/cajon.slint, con un poco de aire.
const DURA: u64 = 260;
/// Hasta donde es "pegado": el icono de al lado (34 px entre tareas, 30 entre los del estado).
const VECINO: f32 = 45.0;

/// Lo que el pase le pide al panel.
pub trait Panel: ComponentHandle + 'static {
    /// Donde va el cajon dentro de la ventana (medidas negativas: la llena) y si se anima.
    fn caja(&self, y: f32, ancho: f32, alto: f32, morfar: bool);
    fn entra(&self, v: bool);
    /// La medida final de la ventana: cuando la tenga, el cajon la llena (sin medida: -1).
    fn meta(&self, ancho: f32, alto: f32);
    fn animar(&self) -> bool;
    /// Lo que cambie de ahora en mas, sin animar.
    fn frenar(&self);
}

macro_rules! panel {
    ($t:ty) => {
        impl Panel for $t {
            fn caja(&self, y: f32, ancho: f32, alto: f32, morfar: bool) {
                // Primero si se anima: la animacion toma la duracion al cambiar el valor
                self.set_morfar(morfar);
                self.set_caja_y(y);
                self.set_caja_ancho(ancho);
                self.set_caja_alto(alto);
            }
            fn entra(&self, v: bool) {
                self.set_entra(v);
            }
            fn meta(&self, ancho: f32, alto: f32) {
                self.set_meta_ancho(ancho);
                self.set_meta_alto(alto);
            }
            fn animar(&self) -> bool {
                self.get_animar()
            }
            fn frenar(&self) {
                self.set_morfar(false);
            }
        }
    };
}
panel!(PanelTareas);
panel!(PanelMini);

/// Lo ultimo que se puso en cada ventana (por su titulo): donde, desde que icono, y el numero de pase.
#[derive(Clone, Copy)]
struct Puesto {
    caja: Caja,
    y: f32,
    serie: u32,
}

thread_local! {
    static PUESTOS: RefCell<HashMap<String, Puesto>> = RefCell::default();
}

fn serie_de(titulo: &str) -> Option<u32> {
    PUESTOS.with(|p| p.borrow().get(titulo).map(|p| p.serie))
}

/// El globo se cerro: el proximo se abre de una.
pub fn olvidar(titulo: &str) {
    PUESTOS.with(|p| p.borrow_mut().remove(titulo));
}

/// Pone el globo en `nueva`, la de su icono a la altura `y`. Si estaba `abierto` en el icono de al
/// lado, pasa animado; en el mismo icono solo acompana el cambio de tamano, sin fundido.
pub fn ir<P: Panel>(titulo: &str, p: &P, lugar: Lugar, nueva: Caja, y: f32, abierto: bool) {
    let antes = PUESTOS.with(|m| m.borrow().get(titulo).copied());
    // Ya esta ahi o yendo (el contenido avisa dos veces que cambio): no se corta el pase en curso
    if abierto && antes.is_some_and(|a| a.caja == nueva && (a.y - y).abs() <= 0.5) {
        return;
    }
    let serie = antes.map_or(0, |a| a.serie.wrapping_add(1));
    PUESTOS.with(|m| {
        m.borrow_mut().insert(
            titulo.to_string(),
            Puesto {
                caja: nueva,
                y,
                serie,
            },
        )
    });
    let vieja = antes.filter(|a| abierto && p.animar() && (a.y - y).abs() <= VECINO);
    let Some(vieja) = vieja else {
        p.meta(-1.0, -1.0);
        p.caja(0.0, -1.0, -1.0, false);
        p.entra(true);
        return lugar.aplicar(p.window(), nueva);
    };
    let otro = (vieja.y - y).abs() > 0.5;
    let v = vieja.caja;
    // El borde de arriba se mide con la escala del monitor y lo demas con la del panel (los popups
    // pueden ir mas chicos): todo se pasa a px del panel, donde se dibuja el cajon.
    let (k, sf) = (lugar.m.escala, p.window().scale_factor());
    let tope = |c: &Caja| (c.arriba * k).round() / sf;
    let arriba = tope(&v).min(tope(&nueva));
    let ambas = Caja {
        ancho: v.ancho.max(nueva.ancho),
        arriba: arriba * sf / k,
        alto: (tope(&v) + v.alto).max(tope(&nueva) + nueva.alto) - arriba,
    };
    let (desde, hasta) = (tope(&v) - arriba, tope(&nueva) - arriba);
    if otro {
        p.entra(false);
    }
    p.meta(-1.0, -1.0);
    p.caja(desde, v.ancho, v.alto, false);
    lugar.aplicar(p.window(), ambas);
    let (w, t) = (p.as_weak(), titulo.to_string());
    // Un cuadro despues, ya con la ventana grande, sale hacia el lugar nuevo
    slint::Timer::single_shot(Duration::from_millis(16), move || {
        let Some(p) = w.upgrade().filter(|_| serie_de(&t) == Some(serie)) else {
            return;
        };
        p.caja(hasta, nueva.ancho, nueva.alto, true);
        p.entra(true);
        // Al llegar, la ventana vuelve a medir solo el globo
        slint::Timer::single_shot(Duration::from_millis(DURA), move || {
            if let Some(p) = w.upgrade().filter(|_| serie_de(&t) == Some(serie)) {
                // El cajon queda donde esta hasta que la ventana mide lo justo; ahi la llena solo
                p.frenar();
                p.meta(nueva.ancho, nueva.alto);
                lugar.aplicar(p.window(), nueva);
            }
        });
    });
}
