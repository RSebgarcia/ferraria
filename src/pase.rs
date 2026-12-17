//! El pase de un globo a su vecino (CAE-121): con un globo abierto, al pasar al icono de al lado el
//! cajon se desliza y cambia de tamano hasta el lugar nuevo, y el contenido nuevo aparece cuando llega.
//! Desde un icono lejano, o con el globo cerrado, se pone de una, como siempre.
//!
//! La ventana del globo no se mueve nunca: ocupa toda la columna al lado de la barra y el cajon va
//! adentro, donde toca. Windows la recorta a la forma del cajon (`recortar`), asi lo de afuera ni se ve
//! ni ataja el mouse. Mientras pasa, el recorte abarca el lugar viejo y el nuevo: si siguiera al cajon
//! cuadro a cuadro llegaria tarde y le comeria las curvas que lo unen a la barra. Si la ventana se moviera, Windows mostraria un cuadro la imagen vieja en el lugar
//! nuevo: un pedazo del globo anterior flotando.

use crate::ui_tareas::{Caja, Lugar};
use crate::{monitores, PanelMini, PanelTareas};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;
use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};

/// Lo que dura el pase en ui/cajon.slint, con un poco de aire.
const DURA: u64 = 260;
/// Hasta donde es "pegado": el icono de al lado (34 px entre tareas, 30 entre los del estado).
const VECINO: f32 = 45.0;

/// Lo que el pase le pide al panel.
pub trait Panel: ComponentHandle + 'static {
    /// Donde va el cajon dentro de la ventana y si se anima.
    fn caja(&self, y: f32, ancho: f32, alto: f32, morfar: bool);
    fn entra(&self, v: bool);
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

/// Recorta la ventana a ese rectangulo, en px del panel: arriba, abajo y ancho.
fn recortar(titulo: &str, sf: f32, (y, abajo, ancho): (f32, f32, f32)) {
    let h = monitores::ventana(titulo);
    if h == 0 {
        return;
    }
    let px = |v: f32| (v * sf).round() as i32;
    unsafe {
        // Windows se queda con la region: no hay que borrarla
        let r = CreateRectRgn(0, px(y), px(ancho), px(abajo));
        SetWindowRgn(h as _, r, 1);
    }
}

/// El contenido aparece un cuadro despues: si se escondiera y mostrara en el mismo momento, Slint no
/// veria el cambio y no esperaria a que llegue el cajon.
fn mostrar_despues<P: Panel>(p: &P) {
    let w = p.as_weak();
    slint::Timer::single_shot(Duration::from_millis(16), move || {
        if let Some(p) = w.upgrade() {
            p.entra(true);
        }
    });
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
    // El borde de arriba se mide con la escala del monitor y lo demas con la del panel (los popups
    // pueden ir mas chicos): todo se pasa a px del panel, donde se dibuja el cajon.
    let (k, sf) = (lugar.m.escala, p.window().scale_factor());
    let columna = lugar.columna(sf);
    let tope = (columna.arriba * k).round();
    let en_columna = |c: &Caja| ((c.arriba * k).round() - tope) / sf;
    let ventana = move |ancho: f32| Caja { ancho, ..columna };
    let rect = |c: &Caja| (en_columna(c), en_columna(c) + c.alto, c.ancho);

    let vieja = antes.filter(|a| abierto && p.animar() && (a.y - y).abs() <= VECINO);
    let Some(vieja) = vieja else {
        p.caja(en_columna(&nueva), nueva.ancho, nueva.alto, false);
        mostrar_despues(p);
        lugar.aplicar(p.window(), ventana(nueva.ancho));
        return recortar(titulo, sf, rect(&nueva));
    };
    if (vieja.y - y).abs() > 0.5 {
        p.entra(false);
    }
    // Solo se ensancha si hace falta; el borde de arriba no se mueve
    lugar.aplicar(p.window(), ventana(vieja.caja.ancho.max(nueva.ancho)));
    let (a, b) = (rect(&vieja.caja), rect(&nueva));
    recortar(titulo, sf, (a.0.min(b.0), a.1.max(b.1), a.2.max(b.2)));
    let fin = rect(&nueva);
    p.caja(en_columna(&nueva), nueva.ancho, nueva.alto, true);
    mostrar_despues(p);
    let (w, t) = (p.as_weak(), titulo.to_string());
    slint::Timer::single_shot(Duration::from_millis(DURA), move || {
        if let Some(p) = w.upgrade().filter(|_| serie_de(&t) == Some(serie)) {
            p.frenar();
            lugar.aplicar(p.window(), ventana(nueva.ancho));
            recortar(&t, sf, fin);
        }
    });
}
