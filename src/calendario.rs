//! Google Calendar en la agenda, solo para mirar (CAE-140). Quien no lo conecta no ve nada distinto.
//!
//! - Entra aparte de los mails, con un permiso que solo lee calendarios: conectar uno no toca lo del otro.
//! - Los eventos quedan en memoria mientras Ferraria esta abierta: ni en el archivo de la agenda ni en otro lado.
//!   Asi lo dice la politica de privacidad (sitio/privacy.html).
//! - Para mostrarlos se suman a una copia de la agenda (`con_eventos`), que nunca se guarda.

use crate::agenda::{self, Agenda, Proyecto, Tarea};
use crate::correo::{Correo, Fallo};
use crate::ui_avisos::{avisar, Tipo};
use crate::{ui_agenda, ui_agenda_completa, ui_ajustes, ui_inicio};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Cada cuanto se le pregunta a Google, y al abrir la agenda si lo que hay tiene mas de `VIEJO`.
const CADA: Duration = Duration::from_secs(10 * 60);
const VIEJO: Duration = Duration::from_secs(2 * 60);
/// Los dias que se traen, para atras y para adelante.
const RANGO: (i64, i64) = (62, 366);
/// Con que empieza el id de lo que viene de Google.
const DE_GOOGLE: &str = "google:";

#[derive(Clone, Debug, PartialEq)]
struct Evento {
    /// AAAA-MM-DD; uno de varios dias esta una vez por dia
    dia: String,
    /// HH:MM, de aca; None = todo el dia
    hora: Option<String>,
    titulo: String,
    enlace: String,
    calendario: String,
    color: String,
    /// El id de su calendario, igual en todas las cuentas que lo tienen
    origen: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuenta {
    pub correo: String,
    /// Google pide entrar de nuevo
    pub afuera: bool,
}

#[derive(Default)]
struct Estado {
    /// Lo de cada cuenta, en el orden en que se conectaron
    cuentas: Vec<(Cuenta, Vec<Evento>)>,
    entrando: bool,
    trayendo: bool,
    cuando: Option<Instant>,
}

static ESTADO: Mutex<Estado> = Mutex::new(Estado {
    cuentas: Vec::new(),
    entrando: false,
    trayendo: false,
    cuando: None,
});

fn estado() -> MutexGuard<'static, Estado> {
    ESTADO.lock().unwrap_or_else(PoisonError::into_inner)
}

fn google() -> Option<&'static Correo> {
    static EL: OnceLock<Option<Correo>> = OnceLock::new();
    EL.get_or_init(|| {
        // Las pruebas no miran las cuentas de nadie
        (!cfg!(test)).then(|| Correo::del_calendario(&crate::config::carpeta()))?
    })
    .as_ref()
}

/// Si esta Ferraria puede conectarse con Google.
pub fn hay() -> bool {
    cfg!(test) || google().is_some()
}

pub fn cuentas() -> Vec<Cuenta> {
    estado().cuentas.iter().map(|c| c.0.clone()).collect()
}

pub fn entrando() -> bool {
    estado().entrando
}

// --- Mostrarlos ---

/// El idioma y el pais de un calendario de feriados de Google ("es.ar#holiday@…", "en.ar.official#holiday@…", o los
/// viejos, "ar__es@holiday.calendar.google.com"). None = es otro calendario.
fn feriados(id: &str) -> Option<(&str, &str)> {
    if let Some((antes, _)) = id.split_once("#holiday@") {
        let mut partes = antes.split('.');
        let idioma = partes.next()?;
        return Some((idioma, partes.next().unwrap_or(idioma)));
    }
    let (pais, idioma) = id.split_once("@holiday.calendar.")?.0.split_once("__")?;
    Some((idioma, pais))
}

/// Si dos calendarios de feriados son del mismo pais. Google a veces no pone el codigo sino un nombre
/// ("en.usa#holiday@…"): ahi lo dicen los dias.
fn mismo_pais(a: (&str, &HashSet<&str>), b: (&str, &HashSet<&str>)) -> bool {
    if a.0 == b.0 || (a.0.len() == 2 && b.0.len() == 2) {
        return a.0 == b.0;
    }
    let menos = a.1.len().min(b.1.len());
    menos >= 5 && a.1.intersection(b.1).count() * 5 >= menos * 4
}

/// Lo que se muestra, una sola vez (CAE-191). Un calendario puede estar en varias cuentas: de cada dia vale lo de la
/// primera que lo tenga. Y los feriados de un pais pueden estar en dos idiomas, en cuentas distintas o en la misma:
/// de cada dia valen los del calendario en `idioma`, si hay.
fn sin_repetir<'a>(cuentas: &[&'a [Evento]], idioma: &str) -> Vec<&'a Evento> {
    // Los calendarios de feriados: cuenta, id y dias
    let mut fiestas: Vec<(usize, &str, HashSet<&str>)> = Vec::new();
    for (n, c) in cuentas.iter().enumerate() {
        for e in c.iter().filter(|e| feriados(&e.origen).is_some()) {
            match fiestas.iter_mut().find(|f| (f.0, f.1) == (n, &e.origen)) {
                Some(f) => _ = f.2.insert(&e.dia),
                None => fiestas.push((n, &e.origen, HashSet::from([e.dia.as_str()]))),
            }
        }
    }
    let pais = |id| feriados(id).map_or("", |f| f.1);
    fiestas.sort_by_key(|f| feriados(f.1).is_none_or(|x| x.0 != idioma));
    // Si a ese dia ya lo dice un calendario de antes en la lista
    let ya_esta = |n: usize, e: &Evento| {
        let Some(i) = fiestas.iter().position(|f| (f.0, f.1) == (n, &e.origen)) else {
            return false;
        };
        let este = (pais(fiestas[i].1), &fiestas[i].2);
        (fiestas[..i].iter())
            .any(|f| f.2.contains(e.dia.as_str()) && mismo_pais((pais(f.1), &f.2), este))
    };
    let clave = |e: &'a Evento| (&e.origen, &e.dia, &e.hora, &e.titulo);
    let mut vistos = HashSet::new();
    let mut quedan = Vec::new();
    for (n, c) in cuentas.iter().enumerate() {
        // Contra las cuentas de antes, no contra si misma: dos iguales el mismo dia son dos
        let nuevos: Vec<_> = (c.iter())
            .filter(|e| match feriados(&e.origen) {
                Some(_) => !ya_esta(n, e),
                None => !vistos.contains(&clave(e)),
            })
            .collect();
        vistos.extend(nuevos.iter().map(|e| clave(e)));
        quedan.extend(nuevos);
    }
    quedan
}

/// La agenda con los eventos de Google desde ese dia (vacio = todos), para dibujarla.
pub fn con_eventos<'a>(a: &'a Agenda, desde: &str) -> Cow<'a, Agenda> {
    let e = estado();
    let cuentas: Vec<_> = e.cuentas.iter().map(|c| c.1.as_slice()).collect();
    let mut v = (sin_repetir(&cuentas, crate::idioma::actual()).into_iter())
        .filter(|e| e.dia.as_str() >= desde)
        .peekable();
    if v.peek().is_none() {
        return Cow::Borrowed(a);
    }
    let mut a = a.clone();
    for e in v {
        let id = format!("{DE_GOOGLE}{}", e.calendario);
        if !a.proyectos.iter().any(|p| p.id == id) {
            a.proyectos.push(Proyecto {
                id: id.clone(),
                nombre: e.calendario.clone(),
                color: e.color.clone(),
                pos: f64::MAX,
                ..Proyecto::default()
            });
        }
        a.tareas.push(Tarea {
            id: format!("{DE_GOOGLE}{}", e.enlace),
            titulo: e.titulo.clone(),
            proyecto: id,
            fecha: Some(e.dia.clone()),
            hora: e.hora.clone(),
            ..Tarea::default()
        });
    }
    Cow::Owned(a)
}

/// Si es de Google: se mira, no se tilda ni se cambia.
pub fn es(id: &str) -> bool {
    id.starts_with(DE_GOOGLE)
}

/// Si es de Google lo abre en el navegador, que es donde se cambia.
pub fn abrir(id: &str) -> bool {
    let Some(enlace) = id.strip_prefix(DE_GOOGLE) else {
        return false;
    };
    // Lo que manda Google, y nada mas que eso
    if [
        "https://www.google.com/calendar/",
        "https://calendar.google.com/",
    ]
    .iter()
    .any(|s| enlace.starts_with(s))
    {
        crate::sistema::abrir(enlace);
    }
    true
}

// --- Entrar y salir ---

/// En el navegador; "" = una cuenta nueva.
pub fn entrar(cuenta: &str) {
    let Some(g) = google() else { return };
    if std::mem::replace(&mut estado().entrando, true) {
        return;
    }
    let cuenta = cuenta.to_string();
    std::thread::spawn(move || {
        let r = g.entrar(&cuenta);
        estado().entrando = false;
        match r {
            Ok(c) => {
                {
                    let mut e = estado();
                    match e.cuentas.iter_mut().find(|x| x.0.correo == c) {
                        Some(x) => x.0.afuera = false,
                        None => e.cuentas.push((
                            Cuenta {
                                correo: c,
                                afuera: false,
                            },
                            Vec::new(),
                        )),
                    }
                }
                traer();
            }
            Err(Fallo::Cancelado) => {}
            Err(f) => {
                crate::registro::anotar(&format!("calendario: no entro, {f:?}"));
                no_se_pudo(f)
            }
        }
        repintar();
    });
    ui_ajustes::repasar();
}

fn no_se_pudo(f: Fallo) {
    let que = match f {
        Fallo::SinRed => "No connection with Google",
        Fallo::SinPermiso => "Google did not give permission to see the calendar",
        _ => "Google did not let Ferraria in. Try again",
    };
    let _ = slint::invoke_from_event_loop(move || {
        let t = "Google Calendar was not connected";
        avisar("\u{e878}", t, que, Tipo::Urgente);
    });
}

pub fn cancelar() {
    if let Some(g) = google() {
        g.cancelar();
    }
}

/// Borra el permiso de esta PC, y con el se van sus eventos.
pub fn soltar(cuenta: &str) {
    if let Some(g) = google() {
        g.olvidar(cuenta);
    }
    estado().cuentas.retain(|c| c.0.correo != cuenta);
    repintar();
}

/// Al arrancar, con la agenda prendida: si hay una cuenta conectada, trae lo suyo y sigue mirando.
pub fn armar() {
    let Some(g) = google() else { return };
    estado().cuentas = (g.cuentas().into_iter())
        .map(|(correo, _)| {
            let c = Cuenta {
                correo,
                afuera: false,
            };
            (c, Vec::new())
        })
        .collect();
    thread_local! {
        static RELOJ: slint::Timer = slint::Timer::default();
    }
    let mira = || repasar(Duration::ZERO);
    RELOJ.with(|r| r.start(slint::TimerMode::Repeated, CADA, mira));
    slint::Timer::single_shot(Duration::from_secs(6), mira);
}

/// Se abrio la agenda: si lo que hay es de hace rato, lo trae de nuevo.
pub fn mirar() {
    repasar(VIEJO);
}

fn repasar(viejo: Duration) {
    {
        let e = estado();
        let fresco = e.cuando.is_some_and(|c| c.elapsed() < viejo);
        if fresco || e.trayendo || e.cuentas.is_empty() {
            return;
        }
    }
    std::thread::spawn(|| {
        if traer() {
            repintar();
        }
    });
}

/// Trae lo de todas las cuentas. Sin conexion queda lo que habia. Devuelve si cambio algo.
fn traer() -> bool {
    let Some(g) = google() else { return false };
    let cuentas = {
        let mut e = estado();
        if std::mem::replace(&mut e.trayendo, true) {
            return false;
        }
        e.cuentas.iter().map(|c| c.0.clone()).collect::<Vec<_>>()
    };
    let hoy = agenda::dia_de(&ui_agenda::hoy()).unwrap_or_default();
    let mut cambio = false;
    for c in &cuentas {
        let r = de_la_cuenta(g, &c.correo, cuentas.len() > 1, hoy);
        let mut e = estado();
        // Pudo soltarse mientras tanto
        let Some(x) = e.cuentas.iter_mut().find(|x| x.0.correo == c.correo) else {
            continue;
        };
        let antes = x.clone();
        match r {
            Ok(v) => {
                *x = (
                    Cuenta {
                        afuera: false,
                        ..x.0.clone()
                    },
                    v,
                )
            }
            Err(Fallo::Afuera | Fallo::SinPermiso) => x.0.afuera = true,
            Err(Fallo::SinRed) => {}
            // Sin nada de la cuenta: solo que contesto Google
            Err(f) => crate::registro::anotar(&format!("calendario: {f:?}")),
        }
        cambio |= *x != antes;
    }
    let mut e = estado();
    (e.trayendo, e.cuando) = (false, Some(Instant::now()));
    cambio
}

fn repintar() {
    let _ = slint::invoke_from_event_loop(|| {
        ui_agenda::repintar();
        ui_agenda_completa::repintar();
        ui_inicio::repasar();
        ui_ajustes::repasar();
    });
}

// --- Lo que dice Google ---

struct Calendario {
    id: String,
    nombre: String,
    color: String,
}

/// Los que estan tildados en la pagina de Google Calendar, y el principal.
fn calendarios(v: &Value, correo: &str, varias: bool) -> Vec<Calendario> {
    let texto = |c: &Value, n: &str| c[n].as_str().unwrap_or_default().to_string();
    (v["items"].as_array().into_iter().flatten())
        .filter(|c| c["selected"] == true || c["primary"] == true)
        .map(|c| Calendario {
            id: texto(c, "id"),
            nombre: match (c["summaryOverride"].as_str(), c["primary"] == true) {
                (Some(n), _) => n.into(),
                // El principal se llama como el mail: con una sola cuenta no dice nada
                (None, true) if !varias && texto(c, "summary") == correo => "Google".into(),
                _ => texto(c, "summary"),
            },
            color: texto(c, "backgroundColor"),
        })
        .filter(|c| !c.id.is_empty())
        .collect()
}

fn de_la_cuenta(g: &Correo, correo: &str, varias: bool, hoy: i64) -> Result<Vec<Evento>, Fallo> {
    let v = g.del_servidor(correo, "/calendar/v3/users/me/calendarList?maxResults=250&fields=items(id,summary,summaryOverride,backgroundColor,selected,primary)")?;
    let mut todos = Vec::new();
    for c in calendarios(&v, correo, varias) {
        let mut pagina = String::new();
        loop {
            let ruta = format!(
                "/calendar/v3/calendars/{}/events?singleEvents=true&orderBy=startTime&maxResults=2500&timeMin={}T00:00:00Z&timeMax={}T00:00:00Z&fields=nextPageToken,items(summary,htmlLink,start,end,eventType,attendees(self,responseStatus)){pagina}",
                crate::web::escapar(&c.id),
                agenda::fecha(hoy - RANGO.0),
                agenda::fecha(hoy + RANGO.1),
            );
            let v = match g.del_servidor(correo, &ruta) {
                Ok(v) => v,
                // Uno al que ya no se puede entrar no deja sin los demas
                Err(Fallo::Otro(403 | 404)) => break,
                Err(f) => return Err(f),
            };
            todos.extend(eventos(&v, &c));
            let Some(p) = v["nextPageToken"].as_str() else {
                break;
            };
            pagina = format!("&pageToken={}", crate::web::escapar(p));
        }
    }
    Ok(todos)
}

fn eventos(v: &Value, c: &Calendario) -> Vec<Evento> {
    let mut todos = Vec::new();
    for e in v["items"].as_array().into_iter().flatten() {
        let dije_que_no = (e["attendees"].as_array().into_iter().flatten())
            .any(|a| a["self"] == true && a["responseStatus"] == "declined");
        // Desde donde se trabaja no es algo para hacer
        if dije_que_no || e["eventType"] == "workingLocation" {
            continue;
        }
        let (Some((desde, hora)), Some((hasta, fin))) = (punto(&e["start"]), punto(&e["end"]))
        else {
            continue;
        };
        // El final no cuenta: hasta el dia 5 es hasta el 4, y uno que cruza la medianoche es del dia que empieza
        let largo = match (hora, fin) {
            (Some(h), Some(f)) => ((hasta - desde) * 1440 + f - h - 1).div_euclid(1440),
            _ => hasta - desde - 1,
        };
        let titulo = e["summary"].as_str().unwrap_or_default().trim();
        for n in 0..=largo.clamp(0, 61) {
            todos.push(Evento {
                dia: agenda::fecha(desde + n),
                hora: (hora.filter(|_| n == 0)).map(|h| format!("{:02}:{:02}", h / 60, h % 60)),
                titulo: match titulo {
                    "" => crate::idioma::tr("Busy").into(),
                    t => t.into(),
                },
                enlace: e["htmlLink"].as_str().unwrap_or_default().into(),
                calendario: c.nombre.clone(),
                color: c.color.clone(),
                origen: c.id.clone(),
            });
        }
    }
    todos
}

/// El dia (desde 1970) y la hora en minutos, los dos de aca. Sin hora si es de todo el dia.
fn punto(p: &Value) -> Option<(i64, Option<i64>)> {
    if let Some(d) = p["date"].as_str() {
        return Some((agenda::dia_de(d)?, None));
    }
    let l = crate::ui_mails::en_hora_de_aca(milis(p["dateTime"].as_str()?)?);
    let dia = agenda::dia_civil(l.wYear.into(), l.wMonth.into(), l.wDay.into());
    Some((dia, Some(i64::from(l.wHour) * 60 + i64::from(l.wMinute))))
}

/// "2026-12-23T15:00:00-03:00" en ms desde 1970.
fn milis(t: &str) -> Option<i64> {
    let dia = agenda::dia_de(t.get(..10)?)?;
    let num = |d: &str| d.parse::<i64>().ok();
    let min = num(t.get(11..13)?)? * 60 + num(t.get(14..16)?)?;
    let zona = t
        .get(19..)?
        .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let corrida = match zona.split_at_checked(1)? {
        ("Z", "") => 0,
        (signo @ ("+" | "-"), r) => {
            let (h, m) = r.split_once(':')?;
            let n = num(h)? * 60 + num(m)?;
            if signo == "-" {
                -n
            } else {
                n
            }
        }
        _ => return None,
    };
    Some((dia * 1440 + min - corrida) * 60_000)
}

/// Una cuenta inventada, para las pruebas y los dibujos.
#[cfg(test)]
pub fn de_prueba(hoy: &str) {
    let ev = |n: i64, hora: Option<&str>, titulo: &str| Evento {
        dia: agenda::sumar(hoy, n),
        hora: hora.map(String::from),
        titulo: titulo.into(),
        enlace: "https://www.google.com/calendar/event?eid=x".into(),
        calendario: "Google".into(),
        color: "#7986cb".into(),
        origen: "marina".into(),
    };
    let c = Cuenta {
        correo: "marina@quiroga.example".into(),
        afuera: false,
    };
    let v = vec![
        ev(-1, Some("10:00"), "turno de ayer"),
        ev(0, Some("16:30"), "reunión de equipo"),
        ev(1, None, "cumpleaños de Lucía"),
        ev(3, Some("11:00"), "dentista"),
    ];
    estado().cuentas = vec![(c, v)];
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cal() -> Calendario {
        Calendario {
            id: "x".into(),
            nombre: "Casa".into(),
            color: "#123456".into(),
        }
    }

    #[test]
    fn lee_la_hora_de_google() {
        let cero = milis("1970-01-01T00:00:00Z");
        assert_eq!(cero, Some(0));
        assert_eq!(milis("1970-01-01T00:00:00-03:00"), Some(3 * 3_600_000));
        assert_eq!(milis("1970-01-02T05:30:00.000+05:30"), Some(86_400_000));
        assert_eq!(milis("1970-01-02"), None);
        assert_eq!(milis("1970-01-02T05:30:00"), None);
    }

    #[test]
    fn los_calendarios_que_se_ven() {
        let v = json!({ "items": [
            { "id": "a@x.example", "summary": "a@x.example", "primary": true, "backgroundColor": "#111111" },
            { "id": "b", "summary": "Familia", "selected": true },
            { "id": "c", "summary": "Feriados" },
            { "id": "d", "summary": "Largo", "summaryOverride": "Corto", "selected": true },
        ] });
        let nombres = |varias| {
            let v = calendarios(&v, "a@x.example", varias).into_iter();
            v.map(|c| c.nombre).collect::<Vec<_>>()
        };
        assert_eq!(nombres(false), ["Google", "Familia", "Corto"]);
        assert_eq!(nombres(true)[0], "a@x.example");
    }

    #[test]
    fn reparte_los_eventos_por_dia() {
        let v = json!({ "items": [
            { "summary": "Viaje", "htmlLink": "h", "start": { "date": "2026-12-30" }, "end": { "date": "2027-01-02" } },
            { "summary": "No voy", "start": { "date": "2026-12-30" }, "end": { "date": "2026-12-31" },
              "attendees": [{ "self": true, "responseStatus": "declined" }] },
            { "eventType": "workingLocation", "start": { "date": "2026-12-30" }, "end": { "date": "2026-12-31" } },
            { "start": { "dateTime": "2026-12-30T12:00:00Z" }, "end": { "dateTime": "2026-12-30T13:00:00Z" } },
            { "summary": "Roto", "start": {}, "end": {} },
        ] });
        let v = eventos(&v, &cal());
        let dias: Vec<_> = (v.iter())
            .filter(|e| e.titulo == "Viaje")
            .map(|e| (e.dia.as_str(), e.hora.is_some()))
            .collect();
        let va = [
            ("2026-12-30", false),
            ("2026-12-31", false),
            ("2027-01-01", false),
        ];
        assert_eq!(dias, va);
        assert_eq!(v.len(), 4);
        // Sin titulo (un calendario ajeno que solo muestra si esta ocupado), con su hora
        assert_eq!(v[3].titulo, "Busy");
        assert!(v[3].hora.is_some());
    }

    #[test]
    fn las_fiestas_salen_una_vez() {
        let e = |origen_de: &str, dia: &str, titulo: &str| Evento {
            dia: dia.into(),
            hora: None,
            titulo: titulo.into(),
            enlace: String::new(),
            calendario: String::new(),
            color: String::new(),
            origen: origen_de.into(),
        };
        let (es, en) = (
            "es.ar#holiday@group.v.calendar.google.com",
            "en.ar.official#holiday@group.v.calendar.google.com",
        );
        let una = [
            e(es, "2026-12-25", "Navidad"),
            e(es, "2026-12-31", "Fin de año"),
            e(es, "2026-12-31", "Feriado puente"),
            e("yo@x.example", "2026-12-25", "Cena"),
            e("casa", "2026-12-25", "Regalos"),
        ];
        let otra = [
            e(en, "2026-12-25", "Christmas Day"),
            e(en, "2027-01-01", "New Year"),
            e(
                "es.uy#holiday@group.v.calendar.google.com",
                "2026-12-25",
                "Día de la Familia",
            ),
            e("otro@x.example", "2026-12-25", "Cena"),
            e("casa", "2026-12-25", "Regalos"),
            e("casa", "2026-12-25", "Brindis"),
        ];
        let v = sin_repetir(&[&una, &otra], "es");
        let titulos: Vec<_> = v.iter().map(|e| e.titulo.as_str()).collect();
        let van = [
            "Navidad",
            "Fin de año",
            "Feriado puente",
            "Cena",
            "Regalos",
            "New Year",
            "Día de la Familia",
            "Cena",
            "Brindis",
        ];
        assert_eq!(titulos, van);

        // Los dos en la misma cuenta: queda el del idioma de Ferraria
        let titulos = |v: &[Evento], idioma: &str| -> Vec<String> {
            let v = sin_repetir(&[v], idioma).into_iter();
            v.map(|e| e.titulo.clone()).collect()
        };
        let dias = ["12-08", "12-24", "12-25", "12-31", "01-01", "05-01"];
        let todos = |id: &str| dias.map(|d| e(id, d, id));
        for otro in [
            "en.ar#holiday@group.v.calendar.google.com",
            "en.argentinian#holiday@group.v.calendar.google.com",
            "ar__en@holiday.calendar.google.com",
        ] {
            let juntos = [todos(es), todos(otro)].concat();
            assert_eq!(titulos(&juntos, "en"), [otro; 6]);
            assert_eq!(titulos(&juntos, "es"), [es; 6]);
        }
        // De otro pais no se saca nada, aunque comparta los dias
        let uy = "en.uy#holiday@group.v.calendar.google.com";
        assert_eq!(titulos(&[todos(es), todos(uy)].concat(), "en").len(), 12);
        let usa = [
            e("en.usa#holiday@x", "12-25", "Christmas"),
            e("en.usa#holiday@x", "07-04", "Independence Day"),
        ];
        assert_eq!(titulos(&[&todos(es)[..], &usa].concat(), "es").len(), 8);
    }

    #[test]
    fn uno_que_cruza_la_medianoche_es_de_un_dia() {
        let e = |a: &str, b: &str| {
            let v = json!({ "items": [{ "start": { "dateTime": a }, "end": { "dateTime": b } }] });
            eventos(&v, &cal()).len()
        };
        assert_eq!(e("2026-12-30T23:00:00Z", "2026-12-31T06:00:00Z"), 1);
        assert_eq!(e("2026-12-30T12:00:00Z", "2026-12-31T12:00:00Z"), 1);
        assert_eq!(e("2026-12-30T12:00:00Z", "2027-01-01T13:00:00Z"), 3);
    }

    #[test]
    fn se_suman_sin_tocar_la_agenda() {
        let hoy = "2026-12-21";
        let mut a = Agenda::default();
        let n = agenda::Nueva {
            titulo: "mia".into(),
            fecha: Some(hoy.into()),
            ..Default::default()
        };
        a.anotar(n, hoy).unwrap();
        de_prueba(hoy);
        let v = con_eventos(&a, hoy);
        // Lo de ayer no aparece como atrasado
        let titulos: Vec<_> = v.de_hoy(hoy).iter().map(|t| t.titulo.clone()).collect();
        assert_eq!(titulos, ["reunión de equipo", "mia"]);
        assert_eq!(v.proximos(hoy, 7).len(), 2);
        assert!(es(&v.de_hoy(hoy)[0].id) && !es(&a.tareas[0].id));
        assert_eq!(
            con_eventos(&a, "")
                .calendario("2026-12-20", "2026-12-20")
                .len(),
            1
        );
        assert_eq!((a.tareas.len(), a.proyectos.len()), (1, 0));
        // Solo abre lo de Google
        assert!(!abrir("t1") && abrir("google:file:///c:/x"));
        estado().cuentas.clear();
        assert!(matches!(con_eventos(&a, ""), Cow::Borrowed(_)));
    }
}
