//! El aviso de que llego un mail (CAE-155): sale de donde salen los avisos, con lo que se puede hacer sin abrir la
//! bandeja. Los datos los junta `ui_mails`. Con No molestar, o un juego en pantalla completa, no sale.

use crate::ajustes;
use crate::config::{Config, Medidas};
use crate::idioma::frase;
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::{avisos, portapapeles, ui_avisos, ui_mails, PanelCorreo};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub const TITULO: &str = "ferraria-correo";
/// Lo que mide, en px logicos, y lo que queda a la vista.
const TAMANO: (f32, f32) = (404.0, 146.0);
const DURA: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq)]
pub struct Nuevo {
    pub id: i32,
    pub de: String,
    pub asunto: String,
    pub resumen: String,
    /// De que cuenta, si hay mas de una
    pub cuenta: String,
    pub codigo: Option<String>,
}

struct Aviso {
    panel: PanelCorreo,
    mons: Vec<Monitor>,
    med: Medidas,
    /// Los que muestra
    nuevos: RefCell<Vec<Nuevo>>,
    encima: Cell<bool>,
    espera: slint::Timer,
}

thread_local! {
    static EL_AVISO: RefCell<Option<Rc<Aviso>>> = const { RefCell::new(None) };
}

fn el_aviso() -> Option<Rc<Aviso>> {
    EL_AVISO.with_borrow(|a| a.clone())
}

/// Si todavia estaba el de antes, los junta.
pub fn mostrar(nuevos: Vec<Nuevo>) {
    if let Some(a) = el_aviso().filter(|_| !nuevos.is_empty() && !avisos::no_molestar()) {
        a.mostrar(nuevos);
    }
}

/// El codigo de ese mail aparecio despues, al leerlo entero.
pub fn con_codigo(id: i32, codigo: String) {
    let Some(a) = el_aviso() else { return };
    let mut v = a.nuevos.borrow_mut();
    if let Some(n) = v.iter_mut().find(|n| n.id == id) {
        n.codigo = Some(codigo);
    }
    drop(v);
    a.pintar();
}

/// "Marina, Ivan and 2 more"
fn quienes(v: &[Nuevo]) -> String {
    let mut de: Vec<&str> = Vec::new();
    for n in v {
        if !de.contains(&n.de.as_str()) {
            de.push(&n.de);
        }
    }
    match &de[..] {
        [] => String::new(),
        [a] => a.to_string(),
        [a, b] => frase("{} and {}", &[&a, &b]),
        [a, b, resto @ ..] => frase("{}, {} and {} more", &[&a, &b, &resto.len()]),
    }
}

impl Aviso {
    fn mostrar(self: &Rc<Self>, nuevos: Vec<Nuevo>) {
        let p = &self.panel;
        if !p.get_abierto() {
            let Some(m) = ui_avisos::monitor_libre(&self.mons) else {
                return;
            };
            self.nuevos.borrow_mut().clear();
            let s = ajustes::sitio(Panel::Avisos);
            p.set_lado(s.lado() as i32);
            p.set_esquina(s.esquina());
            let t = s.con_curvas(TAMANO, self.med.cajones);
            crate::tamano::medir(p.window(), t.0, t.1);
            p.window().set_position(s.donde(&m, &self.med, t));
            monitores::mostrar(TITULO, true);
        }
        self.nuevos.borrow_mut().extend(nuevos);
        self.pintar();
        p.set_abierto(true);
        if !self.encima.get() {
            self.cerrar_en(DURA);
        }
    }

    fn pintar(&self) {
        let (p, v) = (&self.panel, self.nuevos.borrow());
        let uno = match &v[..] {
            [] => return,
            [n] => Some(n),
            _ => None,
        };
        p.set_uno(uno.is_some());
        p.set_inicial(
            uno.map_or_else(String::new, |n| ui_mails::inicial(&n.de))
                .into(),
        );
        p.set_titulo(
            uno.map_or_else(|| frase("{} new mails", &[&v.len()]), |n| n.de.clone())
                .into(),
        );
        p.set_cuenta(uno.map_or("", |n| n.cuenta.as_str()).into());
        p.set_asunto(uno.map_or_else(|| quienes(&v), |n| n.asunto.clone()).into());
        p.set_resumen(uno.map_or("", |n| n.resumen.as_str()).into());
        let codigo = uno.and_then(|n| n.codigo.clone()).unwrap_or_default();
        p.set_codigo(codigo.into());
        p.set_copiado(false);
    }

    fn cerrar_en(self: &Rc<Self>, cuanto: Duration) {
        let yo = self.clone();
        let una = slint::TimerMode::SingleShot;
        self.espera.start(una, cuanto, move || yo.cerrar());
    }

    fn cerrar(self: &Rc<Self>) {
        self.panel.set_abierto(false);
        self.encima.set(false);
        // El cajon tarda 350 ms en esconderse; recien ahi se va la ventana
        let yo = self.clone();
        let ms = Duration::from_millis(380);
        self.espera
            .start(slint::TimerMode::SingleShot, ms, move || {
                monitores::mostrar(TITULO, false);
                // No se queda con lo que decian
                yo.nuevos.borrow_mut().clear();
                yo.panel.set_resumen("".into());
                yo.panel.set_codigo("".into());
            });
    }

    fn sobre(self: &Rc<Self>, v: bool) {
        if !self.panel.get_abierto() {
            return;
        }
        self.encima.set(v);
        if v {
            self.espera.stop();
        } else {
            self.cerrar_en(Duration::from_millis(1500));
        }
    }

    fn hacer(self: &Rc<Self>, que: &str) {
        let uno = match &self.nuevos.borrow()[..] {
            [n] => Some(n.clone()),
            _ => None,
        };
        match (que, uno) {
            ("copiar", Some(n)) => {
                if n.codigo.is_some_and(|c| portapapeles::copiar(&c)) {
                    self.panel.set_copiado(true);
                }
                return;
            }
            ("archivar", Some(n)) => ui_mails::archivar(n.id),
            ("abrir", n) => ui_mails::mostrar(n.map(|n| n.id)),
            _ => {}
        }
        self.cerrar();
    }
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelCorreo>, slint::PlatformError> {
    // Sin mails no hace falta la ventana
    if !ui_mails::hay() {
        return Ok(slint::Weak::default());
    }
    let a = nuevo(mons, cfg)?;
    a.panel.show()?;
    let debil = a.panel.as_weak();
    EL_AVISO.set(Some(a));
    Ok(debil)
}

fn nuevo(mons: &[Monitor], cfg: &Config) -> Result<Rc<Aviso>, slint::PlatformError> {
    let panel = PanelCorreo::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    let a = Rc::new(Aviso {
        panel,
        mons: mons.to_vec(),
        med: cfg.medidas,
        nuevos: RefCell::default(),
        encima: Cell::new(false),
        espera: slint::Timer::default(),
    });
    let yo = a.clone();
    a.panel.on_encima(move |v| yo.sobre(v));
    let yo = a.clone();
    a.panel.on_hacer(move |que| yo.hacer(&que));
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn de(quien: &str) -> Nuevo {
        Nuevo {
            id: 1,
            de: quien.into(),
            asunto: "Your verification code".into(),
            resumen: "Use 482 913 to finish signing in. It expires in ten minutes, so do not wait too long before using it.".into(),
            cuenta: "Studio".into(),
            codigo: None,
        }
    }

    #[test]
    fn dice_quienes() {
        let v = ["Marina", "Ivan", "Marina", "Lucia", "Nadia"].map(de);
        assert_eq!(quienes(&v[..1]), "Marina");
        assert_eq!(quienes(&v[..3]), "Marina and Ivan");
        assert_eq!(quienes(&v), "Marina, Ivan and 2 more");
    }

    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_el_aviso_de_mail -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_el_aviso_de_mail() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let hojas: Vec<_> = ["codigo", "copiado", "uno", "varios"]
            .into_iter()
            .map(|n| {
                let a = nuevo(&[], &crate::config::interna()).unwrap();
                let p = &a.panel;
                p.set_animar(false);
                p.set_lado(3);
                p.set_esquina(1);
                let mut v = vec![de("Banco del Sur")];
                match n {
                    "varios" => v.extend(["Marina Quiroga", "Lucia", "Ivan"].map(de)),
                    "uno" => v[0].de = "Un remitente con un nombre bastante largo de verdad".into(),
                    _ => v[0].codigo = Some("482913".into()),
                }
                *a.nuevos.borrow_mut() = v;
                a.pintar();
                p.set_copiado(n == "copiado");
                p.set_abierto(true);
                let w = p.window();
                w.set_position(slint::PhysicalPosition::new(-30000, 200));
                let r = a.med.cajones;
                crate::tamano::medir(w, TAMANO.0 + r, TAMANO.1 + r);
                p.show().unwrap();
                (n, a)
            })
            .collect();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            for (n, a) in &hojas {
                let f = a.panel.window().take_snapshot().unwrap();
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/correo-{n}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }
}
