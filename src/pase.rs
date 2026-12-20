//! El pase de un globo a su vecino (CAE-121): con un globo abierto, al pasar al icono de al lado el
//! cajon se desliza y cambia de tamano hasta el lugar nuevo, y el contenido nuevo aparece cuando llega.
//! Desde un icono lejano, o con el globo cerrado, se pone de una, como siempre.
//!
//! Con la barra abajo (CAE-130) es lo mismo, acostado: la franja va de lado a lado y el cajon, pegado a la barra.
//!
//! La ventana del globo no se mueve nunca: ocupa toda la franja al lado de la barra y el cajon va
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

/// Con la barra abajo, el alto con que nace la ventana: casi todos los globos miden menos.
const HONDO: f32 = 480.0;

/// Lo que el pase le pide al panel.
pub trait Panel: ComponentHandle + 'static {
    /// Donde va el cajon dentro de la ventana y si se anima.
    fn caja(&self, desde: f32, ancho: f32, alto: f32, morfar: bool);
    fn entra(&self, v: bool);
    fn animar(&self) -> bool;
    /// Sale de la barra de abajo (CAE-130).
    fn abajo(&self) -> bool;
    /// Lo que cambie de ahora en mas, sin animar.
    fn frenar(&self);
    /// Donde esta el cajon ahora, en px del panel: donde empieza a lo largo de la barra, ancho y alto.
    fn donde(&self) -> (f32, f32, f32);
}

macro_rules! panel {
    ($t:ty) => {
        impl Panel for $t {
            fn caja(&self, desde: f32, ancho: f32, alto: f32, morfar: bool) {
                // Primero si se anima: la animacion toma la duracion al cambiar el valor
                self.set_morfar(morfar);
                self.set_caja_desde(desde);
                self.set_caja_ancho(ancho);
                self.set_caja_alto(alto);
            }
            fn entra(&self, v: bool) {
                self.set_entra(v);
            }
            fn animar(&self) -> bool {
                self.get_animar()
            }
            fn abajo(&self) -> bool {
                self.get_lado() == 3
            }
            fn frenar(&self) {
                self.set_morfar(false);
            }
            fn donde(&self) -> (f32, f32, f32) {
                (
                    self.get_region_desde(),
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
    /// El alto de la ventana con la barra abajo.
    hondo: f32,
}

/// Durante un pase el recorte sigue al cajon con este margen de cada lado: el recorte llega un cuadro
/// tarde y, sin margen, le comeria las curvas que lo unen a la barra. Px del panel.
const MARGEN: f32 = 60.0;

thread_local! {
    static PUESTOS: RefCell<HashMap<String, Puesto>> = RefCell::default();
    /// Mientras dura un pase, de donde a donde va el cajon: el margen no pasa de ahi.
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

fn hondo_de(titulo: &str) -> f32 {
    PUESTOS.with(|p| p.borrow().get(titulo).map_or(HONDO, |p| p.hondo))
}

/// El globo se cerro: el proximo se abre de una.
pub fn olvidar(titulo: &str) {
    PUESTOS.with(|p| p.borrow_mut().remove(titulo));
    recorrido(titulo, None);
}

/// Recorta la ventana a donde esta el cajon ahora (se llama cada vez que se mueve).
pub fn recortar<P: Panel>(titulo: &str, p: &P) {
    let (desde, ancho, alto) = p.donde();
    let hasta = desde + if p.abajo() { ancho } else { alto };
    let (desde, hasta) = match RECORRIDOS.with(|m| m.borrow().get(titulo).copied()) {
        Some((a, b)) => ((desde - MARGEN).max(a), (hasta + MARGEN).min(b)),
        None => (desde, hasta),
    };
    recortar_a(
        titulo,
        p,
        (desde, hasta),
        if p.abajo() { alto } else { ancho },
    );
}

/// La recorta de `desde` a `hasta` a lo largo de la barra, y `grueso` para el otro lado (px del panel), sin
/// esperar a que el cajon llegue.
fn recortar_a<P: Panel>(titulo: &str, p: &P, (desde, hasta): (f32, f32), grueso: f32) {
    let h = monitores::ventana(titulo);
    if h == 0 {
        return;
    }
    let w = p.window();
    let px = |v: f32| (v * w.scale_factor()).round() as i32;
    let (a, b, g) = (px(desde), px(hasta), px(grueso));
    unsafe {
        // Windows se queda con la region: no hay que borrarla
        let r = if p.abajo() {
            // No w.size(): recien cambiada, la ventana todavia contesta el alto de antes
            let pie = px(hondo_de(titulo));
            CreateRectRgn(a, pie - g, b, pie)
        } else {
            CreateRectRgn(0, a, g, b)
        };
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
    let abajo = lugar.abajo;
    // Con la barra abajo, la ventana esta agarrada de su borde de abajo: si cambiara de alto se moveria. Nace
    // con aire de sobra y mientras siga abierta no se achica
    let antes = antes.filter(|_| abierto);
    let hondo = antes.map_or(HONDO, |a| a.hondo).max(nueva.alto);
    PUESTOS.with(|m| {
        m.borrow_mut().insert(
            titulo.to_string(),
            Puesto {
                caja: nueva,
                y,
                serie,
                hondo,
            },
        )
    });
    // El inicio se mide con la escala del monitor y lo demas con la del panel (los popups pueden ir mas
    // chicos): todo se pasa a px del panel, donde se dibuja el cajon.
    let (k, sf) = (lugar.m.escala, p.window().scale_factor());
    let franja = lugar.franja(sf, if abajo { hondo } else { nueva.ancho });
    let tope = (franja.desde * k).round();
    let en_franja = move |c: &Caja| {
        let desde = ((c.desde * k).round() - tope) / sf;
        (desde, desde + if abajo { c.ancho } else { c.alto })
    };
    let grueso = if abajo { nueva.alto } else { nueva.ancho };
    let n = en_franja(&nueva);

    let vieja =
        antes.filter(|a| p.animar() && (a.y - y).abs() <= VECINO && (!abajo || a.hondo == hondo));
    let Some(vieja) = vieja else {
        p.caja(n.0, nueva.ancho, nueva.alto, false);
        mostrar_despues(p);
        // Primero el recorte y despues el tamano: si se achicara antes, Windows mostraria un cuadro
        // con la tira que sobra
        recorrido(titulo, None);
        p.frenar();
        recortar_a(titulo, p, n, grueso);
        lugar.aplicar(p.window(), franja);
        return recortar(titulo, p);
    };
    if (vieja.y - y).abs() > 0.5 {
        p.entra(false);
    }
    // Ya con el ancho nuevo: el ancho del cajon no se anima, y si la ventana es mas ancha que el cajon
    // las esquinas se ven cuadradas. El borde de arriba no se mueve
    lugar.aplicar(p.window(), franja);
    let v = en_franja(&vieja.caja);
    recorrido(titulo, Some((v.0.min(n.0), v.1.max(n.1))));
    p.caja(n.0, nueva.ancho, nueva.alto, true);
    mostrar_despues(p);
    let (w, t) = (p.as_weak(), titulo.to_string());
    slint::Timer::single_shot(Duration::from_millis(DURA), move || {
        if let Some(p) = w.upgrade().filter(|_| serie_de(&t) == Some(serie)) {
            p.frenar();
            recorrido(&t, None);
            recortar_a(&t, &p, n, grueso);
            lugar.aplicar(p.window(), franja);
            recortar(&t, &p);
        }
    });
}
