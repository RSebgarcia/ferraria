//! Los carteles de la agenda (CAE-90), como los de la "Mesa de trabajo": cuando llega la hora de un recordatorio suena
//! una campanita y sale un cartel con Hecho, En una hora y Cerrar; a las 20, si algo de "Hoy" quedo sin hacer, otro
//! ofrece pasarlo a mañana. Quedan hasta que se los atiende, y lo atendido se guarda al lado de la agenda: si la PC se
//! reinicia, lo que faltaba atender vuelve a salir.
//!
//! Lo que se ve sale siempre de la agenda: si Claude o el Inicio la cambian, el cartel se pone al dia o se va.

use crate::agenda::{self, Agenda, Cambios, Tarea};
use crate::ajustes::{self, DeAgenda};
use crate::config::Medidas;
use crate::idioma::{frase, tr};
use crate::monitores::{self, Monitor};
use crate::ui_agenda::{self, ahora, hoy};
use crate::ui_avisos::{avisar, Tipo};
use crate::{avisos, campanita, CartelAgenda, PanelAgendaAvisos};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

pub const TITULO: &str = "ferraria-agenda-avisos";
const ANCHO: f32 = 432.0;
/// Un cartel con el espacio hasta el que sigue, y ese espacio.
const PASO: f32 = 144.0;
const ESPACIO: f32 = 10.0;
/// Cuantos se ven a la vez; los demas esperan su turno.
const MAXIMO: usize = 3;
const MARGEN: f32 = 16.0;

/// Lo que ya se atendio hoy.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Atendidos {
    dia: String,
    claves: Vec<String>,
}

impl Atendidos {
    /// Los de ese dia: los de antes ya no importan.
    fn de(self, dia: &str) -> Self {
        if self.dia == dia {
            return self;
        }
        Atendidos {
            dia: dia.into(),
            claves: Vec::new(),
        }
    }

    fn esta(&self, clave: &str) -> bool {
        self.claves.iter().any(|c| c == clave)
    }
}

const CLAVE_CIERRE: &str = "cierre";

/// Con la hora adentro: si se la cambia, vuelve a avisar.
fn clave(t: &Tarea) -> String {
    format!("{} {}", t.id, t.hora.as_deref().unwrap_or_default())
}

/// Los recordatorios de hoy a los que ya les llego la hora y nadie atendio.
fn por_avisar<'a>(a: &'a Agenda, hoy: &str, hm: &str, ya: &Atendidos) -> Vec<&'a Tarea> {
    (a.de_hoy(hoy).into_iter())
        .filter(|t| t.fecha.as_deref() == Some(hoy))
        .filter(|t| t.hora.as_deref().is_some_and(|h| h <= hm))
        .filter(|t| !ya.esta(&clave(t)))
        .collect()
}

/// Lo de "Hoy" que quedo sin hacer, si ya es la hora del `cierre` (vacia = nunca). Lo que tiene una hora mas tarde todavia no cuenta.
fn por_cerrar<'a>(
    a: &'a Agenda,
    hoy: &str,
    hm: &str,
    cierre: &str,
    ya: &Atendidos,
) -> Vec<&'a Tarea> {
    if cierre.is_empty() || hm < cierre || ya.esta(CLAVE_CIERRE) {
        return Vec::new();
    }
    let falta =
        |t: &&Tarea| t.fecha.as_deref() == Some(hoy) && t.hora.as_deref().is_some_and(|h| h > hm);
    a.de_hoy(hoy).into_iter().filter(|t| !falta(t)).collect()
}

/// Una hora despues; None si ya seria mañana.
fn en_una_hora(hm: &str) -> Option<String> {
    let h: u32 = hm.get(..2)?.parse().ok()?;
    (h < 23).then(|| format!("{:02}{}", h + 1, &hm[2..]))
}

fn carteles(a: &Agenda, hoy: &str, hm: &str, op: &DeAgenda, ya: &Atendidos) -> Vec<CartelAgenda> {
    let mut v: Vec<_> = (por_avisar(a, hoy, hm, ya).into_iter())
        .filter(|_| op.avisos)
        .map(|t| CartelAgenda {
            clave: clave(t).into(),
            cierre: false,
            cuando: match a.nombre_de(&t.proyecto) {
                Some(p) => format!("{} · {p}", t.hora.as_deref().unwrap_or_default()),
                None => format!(
                    "{} · {}",
                    t.hora.as_deref().unwrap_or_default(),
                    tr("Reminder")
                ),
            }
            .into(),
            titulo: t.titulo.as_str().into(),
            una_hora: en_una_hora(hm).is_some(),
            sin_fecha: false,
        })
        .collect();
    let quedan = por_cerrar(a, hoy, hm, &op.cierre, ya);
    if !quedan.is_empty() {
        v.push(CartelAgenda {
            clave: CLAVE_CIERRE.into(),
            cierre: true,
            cuando: tr("End of the day").into(),
            titulo: match quedan[..] {
                [t] => frase("Left undone: {}", &[&t.titulo]),
                _ => frase("{} things from Today were left undone", &[&quedan.len()]),
            }
            .into(),
            una_hora: false,
            sin_fecha: quedan.iter().any(|t| t.repetir == 0),
        });
    }
    v
}

/// Lo que quedo pasa a mañana. Con `sin_fecha`, eso queda para hacer sin dia, salvo lo que se repite, que siempre
/// tiene uno. Devuelve cuantas pasaron a mañana y cuantas quedaron sin fecha.
fn cerrar_el_dia(
    a: &mut Agenda,
    hoy: &str,
    hm: &str,
    sin_fecha: bool,
) -> Result<(usize, usize), String> {
    let quedan: Vec<_> = (por_cerrar(a, hoy, hm, "00:00", &Atendidos::default()).iter())
        .map(|t| (t.id.clone(), sin_fecha && t.repetir == 0))
        .collect();
    let sueltas = quedan.iter().filter(|q| q.1).count();
    for (id, suelta) in &quedan {
        let fecha = Some((!suelta).then(|| agenda::sumar(hoy, 1)));
        let c = Cambios {
            fecha,
            ..Cambios::default()
        };
        a.editar(id, c, hoy)?;
    }
    Ok((quedan.len() - sueltas, sueltas))
}

fn decir_cierre((manana, sueltas): (usize, usize)) -> String {
    let n = |n: usize| {
        if n == 1 {
            tr("1 thing").into()
        } else {
            frase("{} things", &[&n])
        }
    };
    match (manana, sueltas) {
        (m, 0) => frase("{} for tomorrow", &[&n(m)]),
        (0, s) => frase("{} without a date, in To do", &[&n(s)]),
        (m, s) => frase(
            "{} without a date; {} repeats and goes tomorrow",
            &[&n(s), &n(m)],
        ),
    }
}

struct Avisos {
    panel: PanelAgendaAvisos,
    ruta: PathBuf,
    ruta_atendidos: PathBuf,
    mons: Vec<Monitor>,
    med: Medidas,
    atendidos: RefCell<Atendidos>,
    vistos: RefCell<Vec<CartelAgenda>>,
    reloj: slint::Timer,
}

thread_local! {
    static ELLOS: RefCell<Option<Rc<Avisos>>> = const { RefCell::new(None) };
}

impl Avisos {
    fn repasar(&self) {
        // Si no se entiende, queda lo de antes: el error ya lo dice el panel express
        let Ok(a) = agenda::leer(&self.ruta) else {
            return;
        };
        let hoy = hoy();
        let ya = self.atendidos.take().de(&hoy);
        let mut v = carteles(&a, &hoy, &ahora(), &ajustes::agenda(), &ya);
        self.atendidos.replace(ya);
        v.truncate(MAXIMO);
        let antes = self.vistos.borrow().clone();
        if v == antes {
            return;
        }
        let nuevo = (v.iter()).any(|c| !antes.iter().any(|x| x.clave == c.clave));
        // Con un juego o un video en todas las pantallas no se veria: espera
        let Some(m) = self.donde().or((!nuevo).then(|| self.mons[0])) else {
            return;
        };
        self.panel
            .set_carteles(ModelRc::new(VecModel::from(v.clone())));
        if v.is_empty() {
            monitores::mostrar(TITULO, false);
        } else {
            let w = self.panel.window();
            crate::tamano::medir(w, ANCHO, v.len() as f32 * PASO - ESPACIO);
            if antes.is_empty() {
                let px = |x: f32| (x * m.escala).round() as i32;
                w.set_position(slint::PhysicalPosition::new(
                    m.x + m.ancho - px(ANCHO + self.med.derecha() + MARGEN),
                    m.y + px(self.med.arriba() + MARGEN),
                ));
                monitores::mostrar(TITULO, true);
            }
            if nuevo {
                monitores::al_frente(TITULO);
                if !avisos::no_molestar() {
                    campanita::recordatorio();
                }
            }
        }
        self.vistos.replace(v);
    }

    /// El monitor del mouse o, si algo lo tapa entero, el otro.
    fn donde(&self) -> Option<Monitor> {
        let del_mouse = monitores::cual(&self.mons, monitores::mouse()).map(|i| self.mons[i]);
        (del_mouse.into_iter())
            .chain(self.mons.iter().copied())
            .find(|m| !monitores::tapado(m))
    }

    fn atender(&self, clave: &str) {
        let a = {
            let mut a = self.atendidos.borrow_mut();
            if !a.esta(clave) {
                a.claves.push(clave.into());
            }
            a.clone()
        };
        let bien = serde_json::to_string(&a)
            .is_ok_and(|t| std::fs::write(&self.ruta_atendidos, t).is_ok());
        if !bien {
            crate::registro::anotar("agenda: no se pudo guardar lo atendido");
        }
    }

    fn tocar(&self, clave: &str, que: &str) {
        let (hoy, hm) = (hoy(), ahora());
        let id = clave.split(' ').next().unwrap_or_default();
        let r = match que {
            "hecho" => agenda::cambiar(&self.ruta, |a| a.tildar(id, true, &hoy)).map(|_| None),
            "hora" => agenda::cambiar(&self.ruta, |a| {
                let hora = en_una_hora(&hm).ok_or(tr("In an hour it is already tomorrow."))?;
                let c = Cambios {
                    hora: Some(Some(hora.clone())),
                    ..Cambios::default()
                };
                a.editar(id, c, &hoy)?;
                Ok(frase("I'll remind you at {}", &[&hora]))
            })
            .map(Some),
            "manana" | "sin-fecha" => agenda::cambiar(&self.ruta, |a| {
                cerrar_el_dia(a, &hoy, &hm, que == "sin-fecha").map(decir_cierre)
            })
            .map(Some),
            _ => Ok(None),
        };
        match r {
            Ok(dicho) => {
                self.atender(clave);
                if let Some(d) = dicho {
                    avisar("\u{e5ca}", "Agenda", &d, Tipo::Comun);
                }
            }
            Err(e) => avisar("\u{e000}", "Agenda", &e, Tipo::Pedido),
        }
        self.repasar();
    }
}

/// Los arma si esta PC tiene agenda. Si no, el Weak queda vacio.
pub fn armar(
    mons: &[Monitor],
    med: &Medidas,
) -> Result<slint::Weak<PanelAgendaAvisos>, slint::PlatformError> {
    let (Some(c), true) = (agenda::carpeta_personal(), ui_agenda::prendida()) else {
        return Ok(slint::Weak::default());
    };
    let ruta_atendidos = c.join("ferraria-agenda-avisos.json");
    let atendidos = (std::fs::read_to_string(&ruta_atendidos).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let panel = PanelAgendaAvisos::new()?;
    crate::tamano::medir(panel.window(), ANCHO, PASO - ESPACIO);
    panel.show()?;
    let debil = panel.as_weak();
    let s = Rc::new(Avisos {
        panel,
        ruta: agenda::ruta(&c),
        ruta_atendidos,
        mons: mons.to_vec(),
        med: *med,
        atendidos: RefCell::new(atendidos),
        vistos: RefCell::default(),
        reloj: slint::Timer::default(),
    });
    let yo = s.clone();
    s.panel.on_tocar(move |clave, que| {
        // Despues del clic: el boton que se toco puede dejar de existir
        let yo = yo.clone();
        slint::Timer::single_shot(Duration::ZERO, move || yo.tocar(&clave, &que));
    });
    let yo = s.clone();
    let cada = Duration::from_secs(5);
    s.reloj
        .start(slint::TimerMode::Repeated, cada, move || yo.repasar());
    ELLOS.set(Some(s));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agenda::Nueva;

    const HOY: &str = "2026-12-22";

    fn anotar(a: &mut Agenda, titulo: &str, fecha: &str, hora: &str, repetir: u32) -> String {
        let n = Nueva {
            titulo: titulo.into(),
            fecha: Some(fecha.into()),
            hora: Some(hora.into()),
            repetir,
            ..Nueva::default()
        };
        a.anotar(n, HOY).unwrap()
    }

    #[test]
    fn avisa_a_la_hora_y_una_vez() {
        let mut a = Agenda::default();
        let id = anotar(&mut a, "Llamar", HOY, "15:00", 0);
        anotar(&mut a, "De ayer", "2026-12-21", "09:00", 0);
        anotar(&mut a, "Sin hora", HOY, "", 0);
        let mut ya = Atendidos::default().de(HOY);
        assert!(por_avisar(&a, HOY, "14:59", &ya).is_empty());
        assert_eq!(por_avisar(&a, HOY, "15:00", &ya).len(), 1);
        // Tambien si la PC se prendio mas tarde
        assert_eq!(por_avisar(&a, HOY, "18:00", &ya)[0].id, id);
        ya.claves.push(clave(a.tarea(&id).unwrap()));
        assert!(por_avisar(&a, HOY, "18:00", &ya).is_empty());
        // Con otra hora vuelve a avisar, y al otro dia se empieza de cero
        let c = Cambios {
            hora: Some(Some("19:00".into())),
            ..Cambios::default()
        };
        a.editar(&id, c, HOY).unwrap();
        assert!(por_avisar(&a, HOY, "18:00", &ya).is_empty());
        assert_eq!(por_avisar(&a, HOY, "19:00", &ya).len(), 1);
        assert!(ya.de("2026-12-23").claves.is_empty());
    }

    #[test]
    fn una_hora_despues() {
        assert_eq!(en_una_hora("09:05").as_deref(), Some("10:05"));
        assert_eq!(en_una_hora("22:59").as_deref(), Some("23:59"));
        assert_eq!(en_una_hora("23:00"), None);
    }

    #[test]
    fn cierra_el_dia() {
        let mut a = Agenda::default();
        let suelta = anotar(&mut a, "Suelta", HOY, "", 0);
        let vuelve = anotar(&mut a, "Vuelve", "2026-12-20", "", 7);
        let noche = anotar(&mut a, "De noche", HOY, "21:30", 0);
        let ya = Atendidos::default();
        assert!(por_cerrar(&a, HOY, "19:59", "20:00", &ya).is_empty());
        assert_eq!(por_cerrar(&a, HOY, "20:00", "20:00", &ya).len(), 2);
        assert!(por_cerrar(&a, HOY, "23:59", "", &ya).is_empty());
        // Con los avisos apagados queda solo el cierre
        let sin = DeAgenda {
            avisos: false,
            ..DeAgenda::default()
        };
        assert_eq!(
            carteles(&a, HOY, "22:00", &DeAgenda::default(), &ya).len(),
            2
        );
        let v = carteles(&a, HOY, "22:00", &sin, &ya);
        assert!(v.len() == 1 && v[0].cierre);
        let mut b = a.clone();
        assert_eq!(cerrar_el_dia(&mut b, HOY, "20:00", false), Ok((2, 0)));
        let fecha = |a: &Agenda, id: &str| a.tarea(id).unwrap().fecha.clone();
        for id in [&suelta, &vuelve] {
            assert_eq!(fecha(&b, id).as_deref(), Some("2026-12-23"));
        }
        assert_eq!(fecha(&b, &noche).as_deref(), Some(HOY));
        // Sin fecha: lo que se repite va a mañana igual
        assert_eq!(cerrar_el_dia(&mut a, HOY, "20:00", true), Ok((1, 1)));
        assert_eq!(fecha(&a, &suelta), None);
        assert_eq!(fecha(&a, &vuelve).as_deref(), Some("2026-12-23"));
        assert!(por_cerrar(&a, HOY, "20:00", "20:00", &ya).is_empty());
    }

    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_los_carteles -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_carteles() {
        crate::pruebas::motor_de_dibujo();
        let mut a = Agenda::default();
        let largo = "Mandar el presupuesto de la tienda y preguntar si hace falta cambiar algo de las fotos";
        anotar(&mut a, "Llamar al banco", HOY, "15:00", 0);
        anotar(&mut a, largo, HOY, "18:30", 0);
        let v = carteles(
            &a,
            HOY,
            "20:00",
            &DeAgenda::default(),
            &Atendidos::default(),
        );
        assert_eq!(v.len(), 3);
        let p = PanelAgendaAvisos::new().unwrap();
        let w = p.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(ANCHO, 3.0 * PASO - ESPACIO));
        p.set_carteles(ModelRc::new(VecModel::from(v)));
        p.show().unwrap();
        slint::Timer::single_shot(Duration::from_millis(800), move || {
            let f = p.window().take_snapshot().unwrap();
            if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                let (r, t) = (format!("{c}/carteles.png"), image::ColorType::Rgba8);
                image::save_buffer(r, f.as_bytes(), f.width(), f.height(), t).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
