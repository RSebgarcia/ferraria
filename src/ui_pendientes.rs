//! La tarjeta de pendientes de las utilidades y los avisos de los que tienen hora (CAE-102).

use crate::agenda::{self, Agenda, Proyecto, Tarea};
use crate::idioma::{frase, tr};
use crate::pendientes::{self, Lista, Pendiente};
use crate::ui_avisos::{self, avisar, Tipo};
use crate::{ajustes, config, ui_agenda, ui_agenda_completa, ui_inicio, ui_utilidades};
use crate::{PanelUtilidades, PendienteFila};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Sin tocar la PC tanto tiempo, puede que no haya nadie: se vuelve a avisar cuando vuelva.
const AUSENTE: u32 = 60_000;

struct Pendientes {
    panel: slint::Weak<PanelUtilidades>,
    lista: RefCell<Lista>,
    /// La hora de los botones rapidos. Si se escribe una, gana esa
    elegida: Cell<Option<i64>>,
    texto: RefCell<String>,
    /// Las tareas de la agenda que se muestran: la fila -1 es la primera (CAE-166)
    de_agenda: RefCell<Vec<String>>,
    /// Los que ya salieron sin nadie delante
    salidos: RefCell<Vec<u64>>,
    /// Solo mientras alguno espera su hora
    reloj: slint::Timer,
}

fn ahora() -> i64 {
    unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        pendientes::momento(
            t.wYear.into(),
            t.wMonth.into(),
            t.wDay.into(),
            t.wHour.into(),
            t.wMinute.into(),
        )
    }
}

fn hay_alguien() -> bool {
    unsafe {
        let mut l = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        GetLastInputInfo(&mut l) == 0 || GetTickCount().wrapping_sub(l.dwTime) < AUSENTE
    }
}

/// Un renglon de la lista, sea de aca o de la agenda.
struct Fila {
    texto: String,
    hecho: bool,
    /// Para ordenarlos: minutos desde 1970
    momento: Option<i64>,
    vencido: bool,
    /// Lo que dice abajo
    cuando: String,
    id: Cual,
}

enum Cual {
    Propio(u64),
    DeLaAgenda(String),
}

fn propia(p: Pendiente, ahora: i64) -> Fila {
    Fila {
        hecho: p.hecho,
        momento: p.hora,
        vencido: p.vencido(ahora),
        cuando: (p.hora.map(|h| pendientes::decir(h, ahora))).unwrap_or_default(),
        id: Cual::Propio(p.id),
        texto: p.texto,
    }
}

/// Lo de hoy de la agenda y lo que quedo de antes; lo tildado hoy sigue a la vista, por si fue sin querer.
fn de_la_agenda(a: &Agenda, hoy: &str, ahora: i64) -> Vec<Fila> {
    let hechas = a.tareas.iter().filter(|t| {
        let de_hoy = t.fecha.as_deref().is_some_and(|f| f <= hoy);
        t.hecha && de_hoy && t.hecha_el.as_deref() == Some(hoy) && a.a_la_vista(t)
    });
    let fila = |t: &Tarea| {
        let fecha = t.fecha.as_deref().unwrap_or(hoy);
        let hora = t.hora.as_deref();
        let minutos = hora.and_then(|h| {
            let (h, m) = h.split_once(':')?;
            Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
        });
        let atrasada = fecha < hoy;
        let momento = (minutos.is_some() || atrasada)
            .then(|| agenda::dia_de(fecha))
            .flatten()
            .map(|d| d * 1440 + minutos.unwrap_or(0));
        let cuando = match hora {
            _ if atrasada => agenda::decir_fecha(fecha, hora, hoy),
            Some(h) => h.into(),
            None => String::new(),
        };
        let de = a.nombre_de(&t.proyecto).unwrap_or(tr("Agenda"));
        Fila {
            texto: t.titulo.clone(),
            hecho: t.hecha,
            vencido: !t.hecha && momento.is_some_and(|m| m <= ahora),
            momento,
            cuando: match cuando.as_str() {
                "" => de.into(),
                c => format!("{de} · {c}"),
            },
            id: Cual::DeLaAgenda(t.id.clone()),
        }
    };
    a.de_hoy(hoy).into_iter().chain(hechas).map(fila).collect()
}

/// Con que empieza el id de uno de aca cuando se lo muestra en la agenda.
const DE_ACA: &str = "pendiente:";

/// Si las dos listas se ven juntas (CAE-166). Es una opcion, apagada de fabrica.
fn juntas() -> bool {
    let o = ajustes::agenda();
    o.prendida && o.en_pendientes && ui_agenda::hay_archivo()
}

/// La agenda con los pendientes sin hacer sumados, para dibujarla: no se guardan ahi. El que no tiene hora va en hoy,
/// que es donde se ve en su lista.
pub fn con_pendientes<'a>(a: Cow<'a, Agenda>, hoy: &str) -> Cow<'a, Agenda> {
    match ELLOS.with_borrow(|p| p.clone()) {
        Some(p) if juntas() => sumados(a, p.lista.borrow().ver(), hoy),
        _ => a,
    }
}

fn sumados<'a>(a: Cow<'a, Agenda>, v: Vec<Pendiente>, hoy: &str) -> Cow<'a, Agenda> {
    let v: Vec<_> = v.into_iter().filter(|p| !p.hecho).collect();
    if v.is_empty() {
        return a;
    }
    let mut a = a.into_owned();
    a.proyectos.push(Proyecto {
        id: DE_ACA.into(),
        nombre: tr("To-do").into(),
        color: "#9aa5b1".into(),
        pos: f64::MAX,
        ..Default::default()
    });
    a.tareas.extend(v.into_iter().map(|p| {
        let min = p.hora.map(|h| h.rem_euclid(1440));
        Tarea {
            id: format!("{DE_ACA}{}", p.id),
            titulo: p.texto,
            proyecto: DE_ACA.into(),
            fecha: Some(match p.hora {
                Some(h) => agenda::fecha(h.div_euclid(1440)),
                None => hoy.into(),
            }),
            hora: min.map(|m| format!("{:02}:{:02}", m / 60, m % 60)),
            ..Default::default()
        }
    }));
    Cow::Owned(a)
}

/// Lo que se puede hacer desde la agenda con uno de aca.
#[derive(Clone, Copy)]
pub enum Que {
    Tildar,
    Borrar,
    Abrir,
}

/// Si es uno de aca lo hace; si es de la agenda, false.
pub fn hacer(id: &str, que: Que) -> bool {
    let Some(id) = id.strip_prefix(DE_ACA) else {
        return false;
    };
    let (Ok(id), Some(p)) = (id.parse(), ELLOS.with_borrow(|p| p.clone())) else {
        return true;
    };
    let bien = match que {
        Que::Tildar => p.lista.borrow_mut().tildar(id),
        Que::Borrar => p.lista.borrow_mut().borrar(id),
        // Se cambia en su lista
        Que::Abrir => {
            if !ui_utilidades::abierto() {
                ui_utilidades::alternar(None);
            }
            return true;
        }
    };
    p.cambio(bien);
    true
}

/// Todo lo que hay que mostrar, en orden: lo que tiene hora, lo demas, y al final lo hecho.
fn todas(lista: &Lista) -> Vec<Fila> {
    let ahora = ahora();
    let mut v: Vec<Fila> = (lista.ver().into_iter())
        .map(|p| propia(p, ahora))
        .collect();
    if juntas() {
        v.extend(de_la_agenda(&ui_agenda::leer(), &ui_agenda::hoy(), ahora));
        v.sort_by_key(|f| (f.hecho, f.momento.is_none(), f.momento));
    }
    v
}

impl Pendientes {
    /// Despues de cada cambio. `bien`: si se pudo guardar.
    fn cambio(self: &Rc<Self>, bien: bool) {
        if !bien {
            let que = "It could not be saved on this PC";
            avisar("\u{e6b1}", "To-do", que, Tipo::Alerta);
        }
        self.pintar();
        if juntas() {
            repintar_agenda();
        }
        if !self.lista.borrow().esperando() {
            return self.reloj.stop();
        }
        if !self.reloj.running() {
            let yo = self.clone();
            let ms = Duration::from_secs(5);
            self.reloj
                .start(slint::TimerMode::Repeated, ms, move || yo.mirar());
        }
    }

    fn pintar(&self) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        let v = todas(&self.lista.borrow());
        p.set_pendientes_faltan(v.iter().filter(|f| !f.hecho).count() as i32);
        // Los que se pueden limpiar: lo de la agenda queda en la agenda
        let propio = |f: &&Fila| f.hecho && matches!(f.id, Cual::Propio(_));
        p.set_pendientes_hechos(v.iter().filter(propio).count() as i32);
        let mut suyas = self.de_agenda.borrow_mut();
        suyas.clear();
        let fila = |f: Fila| PendienteFila {
            de_agenda: matches!(f.id, Cual::DeLaAgenda(_)),
            id: match f.id {
                Cual::Propio(id) => id as i32,
                Cual::DeLaAgenda(id) => {
                    suyas.push(id);
                    -(suyas.len() as i32)
                }
            },
            vencido: f.vencido,
            hora: f.cuando.into(),
            texto: f.texto.into(),
            hecho: f.hecho,
        };
        let v: Vec<_> = v.into_iter().map(fila).collect();
        p.set_pendientes(ModelRc::new(VecModel::from(v)));
        // Despues: todavia puede estar armandose
        let ya = std::time::Duration::ZERO;
        slint::Timer::single_shot(ya, ui_utilidades::repasar_cabecera);
        self.pintar_hora();
    }

    /// La hora que va a tener lo que se esta escribiendo.
    fn pintar_hora(&self) {
        let ahora = ahora();
        let hora = pendientes::entender(&self.texto.borrow(), ahora).1;
        if let Some(p) = self.panel.upgrade() {
            let hora = hora.or(self.elegida.get());
            let dicha = hora
                .map(|h| pendientes::decir(h, ahora))
                .unwrap_or_default();
            p.set_pendiente_hora(dicha.into());
        }
    }

    fn anotar(self: &Rc<Self>, texto: &str) {
        let (texto, hora) = pendientes::entender(texto, ahora());
        let hora = hora.or(self.elegida.take());
        self.texto.borrow_mut().clear();
        let bien = self.lista.borrow_mut().anotar(&texto, hora);
        self.cambio(bien);
    }

    fn tildar(self: &Rc<Self>, id: i32) {
        if id > 0 {
            let bien = self.lista.borrow_mut().tildar(id as u64);
            return self.cambio(bien);
        }
        let cual = self.de_agenda.borrow().get((-id - 1) as usize).cloned();
        let Some(cual) = cual else { return };
        ui_agenda::cambiar(|a, hoy| {
            let hecha = a.tarea(&cual)?.hecha;
            a.tildar(&cual, !hecha, hoy).map(|_| ())
        });
        self.pintar();
    }

    fn mirar(self: &Rc<Self>) {
        let mut v = self.lista.borrow().por_avisar(ahora());
        // Con todas las pantallas tapadas por un juego o un video no se veria: espera
        if v.is_empty() || !ui_avisos::se_ve() {
            return;
        }
        let alguien = hay_alguien();
        if !alguien {
            v.retain(|p| !self.salidos.borrow().contains(&p.id));
        }
        if v.is_empty() {
            return;
        }
        if let [uno] = &v[..] {
            let cuando = pendientes::decir(uno.hora.unwrap_or_default(), ahora());
            avisar("\u{e855}", &uno.texto, &cuando, Tipo::Pedido);
        } else {
            let textos: Vec<&str> = v.iter().map(|p| p.texto.as_str()).collect();
            let titulo = frase("{} reminders", &[&v.len()]);
            avisar("\u{e855}", &titulo, &textos.join(" · "), Tipo::Pedido);
        }
        let ids: Vec<u64> = v.iter().map(|p| p.id).collect();
        if alguien {
            let bien = self.lista.borrow_mut().avisados(&ids);
            self.cambio(bien);
        } else {
            self.salidos.borrow_mut().extend(ids);
            self.pintar();
        }
    }
}

thread_local! {
    static ELLOS: RefCell<Option<Rc<Pendientes>>> = const { RefCell::new(None) };
}

fn repintar_agenda() {
    ui_agenda::repintar();
    ui_agenda_completa::repintar();
    ui_inicio::repasar();
}

/// Se prendio o se apago que se vean juntas.
pub fn cambio_de_juntas() {
    repasar();
    repintar_agenda();
}

/// Al abrir el panel: "Today" pudo pasar a "Yesterday".
pub fn repasar() {
    if let Some(p) = ELLOS.with_borrow(|p| p.clone()) {
        p.pintar();
    }
}

/// El que sigue: que es y para cuando (vacio = sin hora). Es para la pantalla de inactividad (CAE-62).
pub fn proximo() -> Option<(String, String)> {
    let p = ELLOS.with_borrow(|p| p.clone())?;
    let v = todas(&p.lista.borrow());
    let f = v.into_iter().find(|f| !f.hecho)?;
    Some((f.texto, f.cuando))
}

pub fn armar(panel: &PanelUtilidades) {
    armar_en(panel, &config::carpeta().join("ferraria-pendientes.json"));
}

fn armar_en(panel: &PanelUtilidades, ruta: &std::path::Path) {
    let yo = Rc::new(Pendientes {
        panel: panel.as_weak(),
        lista: RefCell::new(Lista::abrir(ruta)),
        elegida: Cell::new(None),
        texto: RefCell::default(),
        de_agenda: RefCell::default(),
        salidos: RefCell::default(),
        reloj: slint::Timer::default(),
    });
    let p = yo.clone();
    panel.on_pendiente_anotar(move |t| p.anotar(&t));
    let p = yo.clone();
    panel.on_pendiente_tildar(move |id| p.tildar(id));
    let p = yo.clone();
    panel.on_pendiente_borrar(move |id| {
        let bien = p.lista.borrow_mut().borrar(id as u64);
        p.cambio(bien);
    });
    let p = yo.clone();
    panel.on_pendientes_limpiar(move || {
        let bien = p.lista.borrow_mut().borrar_hechos();
        p.cambio(bien);
    });
    let p = yo.clone();
    panel.on_pendiente_escribe(move |t| {
        p.texto.replace(t.into());
        p.pintar_hora();
    });
    let p = yo.clone();
    panel.on_pendiente_rapida(move |cual| {
        p.elegida.set(match cual {
            0 => Some(ahora() + 15),
            1 => Some(ahora() + 60),
            2 => Some(pendientes::manana(ahora())),
            _ => None,
        });
        p.pintar_hora();
    });
    yo.cambio(true);
    ELLOS.set(Some(yo));
}

/// Unos inventados, con las dos listas juntas, para dibujarlas.
#[cfg(test)]
pub fn de_prueba() -> PanelUtilidades {
    let panel = PanelUtilidades::new().unwrap();
    let ruta = std::env::temp_dir().join(format!("ferraria-pend-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&ruta);
    armar_en(&panel, &ruta);
    ajustes::agenda_de_prueba(|a| (a.prendida, a.en_pendientes) = (true, true));
    ELLOS.with_borrow(|p| {
        let mut l = p.as_ref().unwrap().lista.borrow_mut();
        l.anotar("comprar pilas", None);
        l.anotar("llamar al banco", Some(pendientes::manana(ahora())));
    });
    let _ = std::fs::remove_file(&ruta);
    panel
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agenda::Nueva;

    #[test]
    fn suma_lo_de_hoy_de_la_agenda() {
        let hoy = "2026-12-15";
        let ahora = pendientes::momento(2026, 12, 15, 17, 0);
        let mut a = Agenda::default();
        for (titulo, fecha, hora) in [
            ("sin hora", Some(hoy), None),
            ("a las seis", Some(hoy), Some("18:00")),
            ("a las nueve", Some(hoy), Some("09:00")),
            ("de ayer", Some("2026-12-14"), None),
            ("de mañana", Some("2026-12-16"), None),
            ("algun dia", None, None),
        ] {
            let n = Nueva {
                titulo: titulo.into(),
                fecha: fecha.map(String::from),
                hora: hora.map(String::from),
                ..Nueva::default()
            };
            a.anotar(n, hoy).unwrap();
        }
        let ver = |a: &Agenda| {
            let mut v = de_la_agenda(a, hoy, ahora);
            v.sort_by_key(|f| (f.hecho, f.momento.is_none(), f.momento));
            v
        };
        let v = ver(&a);
        let textos: Vec<&str> = v.iter().map(|f| f.texto.as_str()).collect();
        assert_eq!(textos, ["de ayer", "a las nueve", "a las seis", "sin hora"]);
        let vencidos: Vec<bool> = v.iter().map(|f| f.vencido).collect();
        assert_eq!(vencidos, [true, true, false, false]);
        assert_eq!(v[2].cuando, "Agenda · 18:00");
        assert_eq!(v[3].cuando, "Agenda");
        // Tildada, queda al final hasta mañana
        let Cual::DeLaAgenda(id) = &v[2].id else {
            panic!()
        };
        a.tildar(id, true, hoy).unwrap();
        let v = ver(&a);
        assert_eq!((v.len(), v[3].texto.as_str()), (4, "a las seis"));
        assert!(v[3].hecho && !v[3].vencido);
        assert_eq!(de_la_agenda(&a, "2026-12-16", ahora + 1440).len(), 4);
    }

    #[test]
    fn se_suman_a_la_agenda() {
        let hoy = "2026-12-15";
        let p = |id, texto: &str, hecho, hora| Pendiente {
            id,
            texto: texto.into(),
            hecho,
            hora,
            avisado: false,
        };
        let a = Agenda::default();
        let hora = |d, h| Some(pendientes::momento(2026, 12, d, h, 5));
        let v = vec![
            p(1, "sin hora", false, None),
            p(2, "ya hecho", true, None),
            p(3, "a las seis", false, hora(15, 18)),
            p(4, "de ayer", false, hora(14, 9)),
            p(5, "del jueves", false, hora(17, 9)),
        ];
        let con = sumados(Cow::Borrowed(&a), v, hoy);
        let textos = |v: Vec<&Tarea>| v.iter().map(|t| t.titulo.clone()).collect::<Vec<_>>();
        assert_eq!(
            textos(con.de_hoy(hoy)),
            ["a las seis", "sin hora", "de ayer"]
        );
        assert_eq!(textos(con.proximos(hoy, 7)), ["del jueves"]);
        let t = con.de_hoy(hoy)[0];
        assert_eq!(
            (t.id.as_str(), t.hora.as_deref()),
            ("pendiente:3", Some("18:05"))
        );
        assert_eq!(con.nombre_de(&t.proyecto), Some("To-do"));
        // La de verdad queda como estaba, y sin pendientes no se copia nada
        assert!(a.tareas.is_empty() && a.proyectos.is_empty());
        assert!(matches!(
            sumados(Cow::Borrowed(&a), vec![], hoy),
            Cow::Borrowed(_)
        ));
        assert!(!hacer("google:x", Que::Tildar) && hacer("pendiente:3", Que::Tildar));
    }

    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_los_pendientes -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_pendientes() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let p = PanelUtilidades::new().unwrap();
        let e = Default::default();
        let (sitios, ancho, alto) = crate::widgets::utiles(&["pendientes".to_string()], 1000.0, &e);
        p.set_lugares(ModelRc::new(VecModel::from(sitios.to_vec())));
        p.set_ancho(ancho);
        let fila = |id, texto: &str, hora: &str, vencido, hecho| PendienteFila {
            id,
            texto: texto.into(),
            hora: hora.into(),
            vencido,
            hecho,
            de_agenda: id < 0,
        };
        p.set_pendientes_faltan(3);
        p.set_pendientes(ModelRc::new(VecModel::from(vec![
            fila(-1, "Llamar al plomero", "Casa · de ayer", true, false),
            fila(1, "Mandar el informe", "Hoy 18:30", false, false),
            fila(-2, "Regar las plantas", "Agenda", false, false),
        ])));
        p.set_animar(false);
        p.set_abierto(true);
        let w = p.window();
        w.set_position(slint::PhysicalPosition::new(-30000, 200));
        w.set_size(slint::LogicalSize::new(ancho + 25.0, alto + 25.0));
        p.show().unwrap();
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            let f = p.window().take_snapshot().unwrap();
            let color = image::ColorType::Rgba8;
            let ruta = format!("{carpeta}/pendientes.png");
            image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }
}
