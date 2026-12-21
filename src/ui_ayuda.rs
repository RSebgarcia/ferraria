//! La ayuda de los botones (CAE-91): al dejar el mouse sobre un boton que es solo un icono, una ventanita dice que
//! hace. Es una sola para todos los paneles, con el aspecto de la de la bandeja (ui/panel-bandeja.slint).

use crate::monitores::{self, Capa, Monitor};
use crate::{tamano, Ayuda, PanelBandeja};
use slint::{ComponentHandle, Global, PhysicalPosition, Timer, TimerMode, Weak};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const TITULO: &str = "ferraria-ayuda";
/// Cuanto hay que dejar el mouse. Con otra recien vista, al pasar al boton de al lado sale enseguida.
const PAUSA: Duration = Duration::from_millis(450);
const SEGUIDA: Duration = Duration::from_millis(90);

/// Un lugar de la pantalla, en pixeles fisicos.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lugar {
    x: i32,
    y: i32,
    ancho: i32,
    alto: i32,
}

impl Lugar {
    fn tiene(&self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.ancho).contains(&x) && (self.y..self.y + self.alto).contains(&y)
    }
}

struct Globo {
    panel: PanelBandeja,
    mons: Vec<Monitor>,
    /// Sobre que boton esta el mouse, y en que ventana
    boton: Cell<Option<(Lugar, bool, isize)>>,
    visible: Cell<bool>,
    espera: Timer,
    sigue: Timer,
}

thread_local! {
    static GLOBO: RefCell<Option<Rc<Globo>>> = const { RefCell::new(None) };
}

impl Globo {
    fn mostrar(self: &Rc<Self>, texto: &str, l: Lugar, costado: bool) {
        if texto.is_empty() {
            // Al pasar a otro boton puede avisar primero el nuevo y despues el que se deja
            if !(self.boton.get()).is_some_and(|(l, ..)| l.tiene(monitores::mouse())) {
                self.esconder();
            }
            return;
        }
        let pausa = if self.visible.get() { SEGUIDA } else { PAUSA };
        self.boton
            .set(Some((l, costado, monitores::bajo_el_mouse())));
        let (yo, texto) = (self.clone(), texto.to_string());
        self.espera
            .start(TimerMode::SingleShot, pausa, move || yo.aparecer(&texto));
    }

    /// El mouse sigue sobre el boton, y el boton sigue ahi: el panel se pudo cerrar sin que el mouse se mueva.
    fn sigue_ahi(&self) -> bool {
        (self.boton.get()).is_some_and(|(l, _, ventana)| {
            l.tiene(monitores::mouse()) && monitores::bajo_el_mouse() == ventana
        })
    }

    fn aparecer(self: &Rc<Self>, texto: &str) {
        if !self.sigue_ahi() {
            return self.esconder();
        }
        self.panel.set_ayuda(texto.into());
        self.ubicar();
        monitores::mostrar(TITULO, true);
        monitores::al_frente(TITULO);
        self.visible.set(true);
        // El tamano recien es el bueno cuando Slint termina de acomodar el texto nuevo
        let yo = self.clone();
        Timer::single_shot(Duration::from_millis(30), move || yo.ubicar());
        let yo = self.clone();
        self.sigue
            .start(TimerMode::Repeated, Duration::from_millis(100), move || {
                if !yo.sigue_ahi() {
                    yo.esconder();
                }
            });
    }

    fn ubicar(&self) {
        let Some((l, costado, _)) = self.boton.get() else {
            return;
        };
        let medio = (l.x + l.ancho / 2, l.y + l.alto / 2);
        let Some(m) = monitores::cual(&self.mons, medio).map(|i| self.mons[i]) else {
            return;
        };
        let w = self.panel.window();
        // Primero al monitor: si tiene otra escala, el tamano es otro
        let (x, y) = donde(
            l,
            (w.size().width as i32, w.size().height as i32),
            &m,
            costado,
        );
        w.set_position(PhysicalPosition::new(x, y));
        tamano::medir(w, self.panel.get_ancho(), self.panel.get_alto());
        let k = w.scale_factor();
        let mide = |v: f32| (v * k).round() as i32;
        let tam = (mide(self.panel.get_ancho()), mide(self.panel.get_alto()));
        let (x, y) = donde(l, tam, &m, costado);
        w.set_position(PhysicalPosition::new(x, y));
    }

    fn esconder(&self) {
        self.espera.stop();
        self.sigue.stop();
        self.boton.set(None);
        if self.visible.replace(false) {
            monitores::mostrar(TITULO, false);
        }
    }
}

/// Debajo del boton y centrada, o al costado; si no entra, del otro lado. Nunca se sale de la pantalla.
fn donde(l: Lugar, (ancho, alto): (i32, i32), m: &Monitor, costado: bool) -> (i32, i32) {
    let aire = |v: f32| (v * m.escala).round() as i32;
    let borde = aire(6.0);
    let (izquierda, derecha) = (m.x + borde, m.x + m.ancho - borde - ancho);
    let (arriba, abajo) = (m.y + borde, m.y + m.alto - borde - alto);
    let (x, y) = if costado {
        let al_lado = l.x + l.ancho + aire(14.0);
        let del_otro = l.x - aire(14.0) - ancho;
        let x = if al_lado <= derecha {
            al_lado
        } else {
            del_otro
        };
        (x, l.y + (l.alto - alto) / 2)
    } else {
        let debajo = l.y + l.alto + aire(6.0);
        let encima = l.y - aire(6.0) - alto;
        let y = if debajo <= abajo { debajo } else { encima };
        (l.x + (l.ancho - ancho) / 2, y)
    };
    (x.min(derecha).max(izquierda), y.min(abajo).max(arriba))
}

/// La crea; `ubicar` la deja lista cuando ya hay ventanas.
pub fn armar(mons: &[Monitor]) -> Result<Weak<PanelBandeja>, slint::PlatformError> {
    let panel = PanelBandeja::new()?;
    panel.set_nombre(TITULO.into());
    panel.show()?;
    let w = panel.as_weak();
    GLOBO.set(Some(Rc::new(Globo {
        panel,
        mons: mons.to_vec(),
        boton: Cell::new(None),
        visible: Cell::new(false),
        espera: Timer::default(),
        sigue: Timer::default(),
    })));
    Ok(w)
}

pub fn ubicar() {
    monitores::ubicar(TITULO, Capa::Aire);
    monitores::mostrar(TITULO, false);
}

/// Los botones de esa ventana pasan a tener ayuda.
pub fn conectar<T>(v: &Weak<T>)
where
    T: ComponentHandle + 'static,
    for<'a> Ayuda<'a>: Global<'a, T>,
{
    let Some(p) = v.upgrade() else { return };
    let a = p.global::<Ayuda>();
    let w = v.clone();
    a.on_mostrar(move |texto, x, y, ancho, alto, costado| {
        let (Some(p), Some(g)) = (w.upgrade(), GLOBO.with_borrow(|g| g.clone())) else {
            return;
        };
        let (p, k) = (p.window().position(), p.window().scale_factor());
        let px = |v: f32| (v * k).round() as i32;
        let l = Lugar {
            x: p.x + px(x),
            y: p.y + px(y),
            ancho: px(ancho),
            alto: px(alto),
        };
        g.mostrar(&texto, l, costado);
    });
    a.on_callar(|| {
        if let Some(g) = GLOBO.with_borrow(|g| g.clone()) {
            g.esconder();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El ultimo pixel de cada lado esta pintado igual que el primero, en todos los tamanos (CAE-132): al cortar
    /// los decimales quedaba una linea recta. `cargo test los_bordes_quedan_enteros -- --ignored`
    #[test]
    #[ignore]
    fn los_bordes_quedan_enteros() {
        crate::pruebas::motor_de_dibujo();
        let textos = ["Claude", "Microsoft Teams, 3 new", "OneDrive\nUp to date"];
        let mut globos = Vec::new();
        for k in [0.8, 0.9, 0.95, 1.0, 1.1, 1.15, 1.25, 1.3, 1.4] {
            for t in textos {
                let p = PanelBandeja::new().unwrap();
                p.set_ayuda(t.into());
                p.window()
                    .set_position(PhysicalPosition::new(-30000, -30000));
                p.show().unwrap();
                globos.push((k, t, p));
            }
        }
        Timer::single_shot(Duration::from_millis(2500), move || {
            for (k, _, p) in &globos {
                tamano::vestir(p.window(), *k, false);
                tamano::medir(p.window(), p.get_ancho(), p.get_alto());
            }
            Timer::single_shot(Duration::from_millis(2500), move || {
                let mut mal = 0;
                for (k, t, p) in &globos {
                    let f = p.window().take_snapshot().unwrap();
                    let (an, al) = (f.width() as usize, f.height() as usize);
                    let a = |x: usize, y: usize| f.as_slice()[y * an + x].a as i32;
                    let parecidos = |a: i32, b: i32| (a - b).abs() < 60;
                    let bien = parecidos(a(0, al / 2), a(an - 1, al / 2))
                        && parecidos(a(an / 2, 0), a(an / 2, al - 1))
                        && parecidos(a(0, 0), a(an - 1, 0))
                        && parecidos(a(0, 0), a(0, al - 1))
                        && parecidos(a(0, 0), a(an - 1, al - 1));
                    if !bien {
                        mal += 1;
                        let v = [
                            a(0, al / 2),
                            a(an - 1, al / 2),
                            a(an / 2, 0),
                            a(an / 2, al - 1),
                            a(0, 0),
                            a(an - 1, 0),
                            a(an - 1, al - 1),
                        ];
                        println!("{k} {t:?} {an}x{al} {v:?}");
                    }
                }
                assert_eq!(mal, 0, "de {}", globos.len());
                slint::quit_event_loop().unwrap();
            });
        });
        slint::run_event_loop().unwrap();
    }

    #[test]
    fn no_tapa_el_boton_ni_se_sale_de_la_pantalla() {
        let m = Monitor {
            x: -1920,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        let tam = (120, 28);
        for x in [-1920, -1700, -960, -40] {
            for y in [0, 500, 1040] {
                for costado in [false, true] {
                    let l = Lugar {
                        x,
                        y,
                        ancho: 40,
                        alto: 40,
                    };
                    let (a, b) = donde(l, tam, &m, costado);
                    assert!(a >= m.x && a + tam.0 <= m.x + m.ancho, "{l:?} {a}");
                    assert!(b >= m.y && b + tam.1 <= m.y + m.alto, "{l:?} {b}");
                    let pisa = a < x + 40 && x < a + tam.0 && b < y + 40 && y < b + tam.1;
                    assert!(!pisa, "{l:?} {costado} {a} {b}");
                }
            }
        }
    }
}
