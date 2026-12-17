//! El pase de un globo a su vecino (CAE-121): con un globo abierto, al pasar al icono de al lado el
//! cajon se desliza y cambia de tamano hasta el lugar nuevo, y el contenido nuevo aparece cuando llega.
//! Desde un icono lejano, o con el globo cerrado, se pone de una, como siempre.
//!
//! La ventana del globo no se mueve nunca: ocupa toda la columna al lado de la barra y el cajon va
//! adentro, donde toca. Windows la recorta a la forma del cajon (`recortar`), asi lo de afuera ni se ve
//! ni ataja el mouse. Si la ventana se moviera, Windows mostraria un cuadro la imagen vieja en el lugar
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
    /// Donde esta el cajon ahora, en px del panel: arriba, ancho y alto.
    fn donde(&self) -> (f32, f32, f32);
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
            fn donde(&self) -> (f32, f32, f32) {
                (
                    self.get_region_y(),
                    self.get_region_ancho(),
                    self.get_region_alto(),
                )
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

/// Durante un pase el recorte sigue al cajon con este margen arriba y abajo: el recorte llega un cuadro
/// tarde y, sin margen, le comeria las curvas que lo unen a la barra. Px del panel.
const MARGEN: f32 = 60.0;

thread_local! {
    static PUESTOS: RefCell<HashMap<String, Puesto>> = RefCell::default();
    /// Mientras dura un pase, de donde a donde va el cajon (arriba y abajo): el margen no pasa de ahi.
    static RECORRIDOS: RefCell<HashMap<String, (f32, f32)>> = RefCell::default();
}

fn recorrido(titulo: &str, r: Option<(f32, f32)>) {
    RECORRIDOS.with(|m| match r {
        Some(r) => m.borrow_mut().insert(titulo.to_string(), r),
        None => m.borrow_mut().remove(titulo),
    });
}

fn serie_de(titulo: &str) -> Option<u32> {
    PUESTOS.with(|p| p.borrow().get(titulo).map(|p| p.serie))
}

/// El globo se cerro: el proximo se abre de una.
pub fn olvidar(titulo: &str) {
    PUESTOS.with(|p| p.borrow_mut().remove(titulo));
    recorrido(titulo, None);
}

/// Recorta la ventana a donde esta el cajon ahora (se llama cada vez que se mueve).
pub fn recortar<P: Panel>(titulo: &str, p: &P) {
    let h = monitores::ventana(titulo);
    if h == 0 {
        return;
    }
    let sf = p.window().scale_factor();
    let (y, ancho, alto) = p.donde();
    let (arriba, abajo) = match RECORRIDOS.with(|m| m.borrow().get(titulo).copied()) {
        Some((desde, hasta)) => ((y - MARGEN).max(desde), (y + alto + MARGEN).min(hasta)),
        None => (y, y + alto),
    };
    let px = |v: f32| (v * sf).round() as i32;
    unsafe {
        // Windows se queda con la region: no hay que borrarla
        let r = CreateRectRgn(0, px(arriba), px(ancho), px(abajo));
        SetWindowRgn(h as _, r, 1);
    }
}

/// Recorta la ventana a un rectangulo dado (px del panel), sin esperar a que el cajon llegue.
fn recortar_a(titulo: &str, sf: f32, y: f32, ancho: f32, alto: f32) {
    let h = monitores::ventana(titulo);
    if h == 0 {
        return;
    }
    let px = |v: f32| (v * sf).round() as i32;
    unsafe {
        let r = CreateRectRgn(0, px(y), px(ancho), px(y + alto));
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
    let en_columna = move |c: &Caja| ((c.arriba * k).round() - tope) / sf;
    let ventana = move |ancho: f32| Caja { ancho, ..columna };

    let vieja = antes.filter(|a| abierto && p.animar() && (a.y - y).abs() <= VECINO);
    let Some(vieja) = vieja else {
        p.caja(en_columna(&nueva), nueva.ancho, nueva.alto, false);
        mostrar_despues(p);
        // Primero el recorte y despues el tamano: si se achicara antes, Windows mostraria un cuadro
        // con la tira que sobra
        recorrido(titulo, None);
        p.frenar();
        recortar_a(titulo, sf, en_columna(&nueva), nueva.ancho, nueva.alto);
        lugar.aplicar(p.window(), ventana(nueva.ancho));
        return recortar(titulo, p);
    };
    if (vieja.y - y).abs() > 0.5 {
        p.entra(false);
    }
    // Ya con el ancho nuevo: el ancho del cajon no se anima, y si la ventana es mas ancha que el cajon
    // las esquinas se ven cuadradas. El borde de arriba no se mueve
    lugar.aplicar(p.window(), ventana(nueva.ancho));
    let (v, n) = (en_columna(&vieja.caja), en_columna(&nueva));
    recorrido(
        titulo,
        Some((v.min(n), (v + vieja.caja.alto).max(n + nueva.alto))),
    );
    p.caja(en_columna(&nueva), nueva.ancho, nueva.alto, true);
    mostrar_despues(p);
    let (w, t) = (p.as_weak(), titulo.to_string());
    slint::Timer::single_shot(Duration::from_millis(DURA), move || {
        if let Some(p) = w.upgrade().filter(|_| serie_de(&t) == Some(serie)) {
            p.frenar();
            recorrido(&t, None);
            recortar_a(&t, sf, en_columna(&nueva), nueva.ancho, nueva.alto);
            lugar.aplicar(p.window(), ventana(nueva.ancho));
            recortar(&t, &p);
        }
    });
}
