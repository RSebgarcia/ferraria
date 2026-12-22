//! /mail (CAE-150): el lanzador se agranda y queda una bandeja para leer y escribir (ui/panel-mails.slint).
//!
//! Por ahora con mails inventados y solo si Ferraria arranca con `FERRARIA_MAILS=1`: es para ver si anda fluido
//! dibujado por el procesador. Las cuentas de verdad son lo que sigue (CAE-98).

use crate::ajustes;
use crate::config::{Config, Medidas};
use crate::lanzador::normal;
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::{ui_lanzador, ventanas, CuentaMail, FilaMail, PanelMails};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

/// En las pruebas, otro: si no, moverian la ventana de la Ferraria abierta.
pub const TITULO: &str = if cfg!(test) {
    "ferraria-mails-prueba"
} else {
    "ferraria-mails"
};
/// Lo que mide como mucho, en px logicos, y el aire que deja en el hueco del monitor.
const TAMANO: (f32, f32) = (1180.0, 720.0);
const AIRE: (f32, f32) = (64.0, 60.0);
/// Una fila y el titulo de su dia: igual que en el .slint.
const ALTO_FILA: f32 = 62.0;
const ALTO_DIA: f32 = 28.0;
/// Cuanto espera antes de mandar, para poder arrepentirse.
const ESPERA: Duration = Duration::from_secs(6);
const TODAS: &str = "all";

struct Mail {
    id: i32,
    de: String,
    correo: String,
    asunto: String,
    cuenta: &'static str,
    dia: &'static str,
    hora: String,
    nueva: bool,
    /// Venia con diseno: se muestra solo el texto
    con_diseno: bool,
    adjuntos: &'static [&'static str],
    texto: String,
}

/// Lo que se esta escribiendo.
#[derive(Clone, Default, PartialEq, Debug)]
struct Borrador {
    desde: String,
    para: String,
    asunto: String,
    texto: String,
}

const CUENTAS: [(&str, &str, &str); 4] = [
    ("ho", "Personal", "\u{e88a}"),
    ("pr", "Projects", "\u{e8f9}"),
    ("ou", "Outlook", "\u{e158}"),
    ("st", "Studio", "\u{e3b7}"),
];

/// Lo que se busca si lo escrito es de /mail: "/mail ventas" -> "ventas".
fn buscado(t: &str) -> Option<&str> {
    let resto = t.get(..5).filter(|p| p.eq_ignore_ascii_case("/mail"))?;
    let resto = &t[resto.len()..];
    (resto.is_empty() || resto.starts_with(' ')).then(|| resto.trim())
}

/// Alcanza para no mandar a una direccion a medio escribir; si existe o no lo dice el correo.
fn direccion(t: &str) -> bool {
    let t = t.trim();
    t.split_once('@').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.contains('@')
            && !t.contains(char::is_whitespace)
            && b.split('.').count() > 1
            && b.split('.').all(|p| !p.is_empty())
    })
}

fn respuesta(m: &Mail) -> Borrador {
    let asunto = if normal(&m.asunto).starts_with("re:") {
        m.asunto.clone()
    } else {
        format!("Re: {}", m.asunto)
    };
    let citado: Vec<_> = m.texto.lines().map(|l| format!("> {l}")).collect();
    Borrador {
        desde: m.cuenta.into(),
        para: m.correo.clone(),
        asunto,
        texto: format!("\n\n{} wrote:\n{}", m.de, citado.join("\n")),
    }
}

struct Bandeja {
    panel: PanelMails,
    med: Medidas,
    mails: RefCell<Vec<Mail>>,
    /// Los que se ven, en orden: el id, donde empieza y lo que mide
    vistos: RefCell<Vec<(i32, f32, f32)>>,
    cuenta: RefCell<String>,
    elegido: Cell<i32>,
    /// Un mail nuevo a medio escribir: vuelve con "Write"
    borrador: RefCell<Option<Borrador>>,
    /// Es una respuesta: al salir no pisa ese borrador
    responde: Cell<bool>,
    /// Lo que esta por salir
    mandando: RefCell<Option<Borrador>>,
    /// La ultima ventana que tuvo el teclado antes que esta
    antes: Cell<isize>,
    cierre: slint::Timer,
    aviso: slint::Timer,
    vigia: slint::Timer,
}

thread_local! {
    static LA_BANDEJA: RefCell<Option<Rc<Bandeja>>> = const { RefCell::new(None) };
}

/// Si lo escrito en el lanzador es para esto. Sin la prueba prendida, nunca.
pub fn es(t: &str) -> bool {
    buscado(t).is_some() && LA_BANDEJA.with_borrow(|b| b.is_some())
}

/// El lanzador, que media `alto`, pasa a ser la bandeja. `antes`: a quien se le devuelve el teclado.
pub fn abrir(m: Monitor, escrito: &str, alto: f32, antes: isize) {
    if let Some(b) = LA_BANDEJA.with_borrow(|b| b.clone()) {
        b.abrir(m, escrito, alto, antes);
    }
}

/// Si esta abierta, la cierra.
pub fn cerrar() -> bool {
    LA_BANDEJA
        .with_borrow(|b| b.clone())
        .is_some_and(|b| b.cerrar(true))
}

fn modelo<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

impl Bandeja {
    fn abrir(self: &Rc<Self>, m: Monitor, escrito: &str, desde: f32, antes: isize) {
        let (p, med) = (&self.panel, &self.med);
        let s = ajustes::sitio(Panel::Lanzador);
        let hueco = (
            m.ancho as f32 / m.escala - med.izquierda() - med.derecha(),
            m.alto as f32 / m.escala - med.arriba() - med.pie(),
        );
        let ancho = TAMANO.0.min(hueco.0 - AIRE.0).round();
        let alto = TAMANO.1.min(hueco.1 - AIRE.1).round();
        p.set_lado(s.lado() as i32);
        p.set_esquina(s.esquina());
        p.set_ancho(ancho);
        p.set_alto(alto);
        p.set_desde_alto(desde.min(alto));
        let t = s.con_curvas((ancho, alto), med.cajones);
        crate::tamano::medir(p.window(), t.0, t.1);
        p.window().set_position(s.donde(&m, med, t));
        self.cierre.stop();
        self.antes.set(antes);
        *self.cuenta.borrow_mut() = TODAS.into();
        self.elegido.set(0);
        p.set_vista(0);
        p.set_aviso("".into());
        p.invoke_poner(escrito.into());
        self.pintar();
        p.invoke_lista_arriba();
        // Aparece de una, tapando al lanzador, y recien ahi crece
        let animar = p.get_animar();
        p.set_animar(false);
        p.set_crecido(false);
        p.set_abierto(true);
        monitores::mostrar(TITULO, true);
        self.teclado();
        p.invoke_enfocar();
        self.vigilar();
        let debil = p.as_weak();
        slint::Timer::single_shot(Duration::from_millis(16), move || {
            if let Some(p) = debil.upgrade() {
                p.set_animar(animar);
                p.set_crecido(true);
            }
        });
    }

    /// Mientras esta abierta: si se vuelve a ella desde otra ventana, las teclas le llegan de nuevo.
    fn vigilar(self: &Rc<Self>) {
        let yo = self.clone();
        let ms = Duration::from_millis(80);
        self.vigia.start(slint::TimerMode::Repeated, ms, move || {
            let activa = ventanas::activa();
            if activa == monitores::ventana(TITULO) {
                if !yo.panel.get_con_teclado() {
                    yo.panel.invoke_retomar();
                }
            } else if activa != 0 && activa != monitores::ventana(ui_lanzador::TITULO) {
                // Al cerrar, el teclado vuelve a la ultima que se uso
                yo.antes.set(activa);
            }
        });
    }

    fn teclado(&self) {
        let mia = monitores::ventana(TITULO);
        unsafe { SetForegroundWindow(mia as HWND) };
        if ventanas::activa() != mia {
            ventanas::activar(mia);
        }
    }

    fn cerrar(self: &Rc<Self>, devolver: bool) -> bool {
        let p = &self.panel;
        if !p.get_abierto() {
            return false;
        }
        self.vigia.stop();
        self.guardar_borrador();
        p.set_abierto(false);
        if devolver && ventanas::activa() == monitores::ventana(TITULO) {
            unsafe { SetForegroundWindow(self.antes.get() as HWND) };
        }
        let yo = self.clone();
        let ms = Duration::from_millis(380);
        self.cierre
            .start(slint::TimerMode::SingleShot, ms, move || {
                monitores::mostrar(TITULO, false);
                // Cerrada no se queda con lo leido
                yo.panel.set_filas(ModelRc::default());
                yo.panel.set_texto("".into());
                yo.panel.set_vista(0);
            });
        true
    }

    fn pintar(&self) {
        let p = &self.panel;
        let (mails, cuenta) = (self.mails.borrow(), self.cuenta.borrow());
        let nuevas = |c: &str| {
            let n = (mails.iter()).filter(|m| m.nueva && (c == TODAS || c == m.cuenta));
            n.count() as i32
        };
        let todas = CuentaMail {
            id: TODAS.into(),
            nombre: "All mail".into(),
            icono: "\u{e156}".into(),
            nuevas: nuevas(TODAS),
            afuera: false,
        };
        let las = CUENTAS.iter().map(|(id, nombre, icono)| CuentaMail {
            id: (*id).into(),
            nombre: (*nombre).into(),
            icono: (*icono).into(),
            nuevas: nuevas(id),
            afuera: false,
        });
        p.set_sin_leer(todas.nuevas);
        p.set_cuentas(modelo(std::iter::once(todas).chain(las).collect()));
        p.set_cuenta(cuenta.as_str().into());

        let consulta = p.invoke_escrito();
        let palabras = normal(buscado(&consulta).unwrap_or_default());
        let (mut filas, mut vistos, mut y, mut dia) = (Vec::new(), Vec::new(), 0.0, "");
        for m in mails.iter() {
            if (*cuenta != TODAS && *cuenta != m.cuenta)
                || !normal(&format!("{} {}", m.de, m.asunto)).contains(&palabras)
            {
                continue;
            }
            let otro = m.dia != dia;
            dia = m.dia;
            let alto = ALTO_FILA + if otro { ALTO_DIA } else { 0.0 };
            let de_cual = CUENTAS.iter().find(|c| *cuenta == TODAS && c.0 == m.cuenta);
            filas.push(FilaMail {
                id: m.id,
                dia: if otro { dia.into() } else { "".into() },
                de: m.de.as_str().into(),
                asunto: m.asunto.as_str().into(),
                hora: m.hora.as_str().into(),
                cuenta: de_cual.map_or("", |c| c.1).into(),
                nueva: m.nueva,
                pos: y,
                alto,
            });
            vistos.push((m.id, y, alto));
            y += alto;
        }
        p.set_largo(y);
        p.set_filas(modelo(filas));
        p.set_elegido(self.elegido.get());
        *self.vistos.borrow_mut() = vistos;
    }

    fn elegir(&self, id: i32) {
        self.guardar_borrador();
        {
            let mut mails = self.mails.borrow_mut();
            let Some(m) = mails.iter_mut().find(|m| m.id == id) else {
                return;
            };
            m.nueva = false;
            let p = &self.panel;
            p.set_de(m.de.as_str().into());
            p.set_inicial(m.de.chars().take(1).collect::<String>().into());
            p.set_correo(m.correo.as_str().into());
            p.set_asunto(m.asunto.as_str().into());
            p.set_cuando(
                match m.dia {
                    "Today" => m.hora.clone(),
                    d => format!("{d}, {}", m.hora),
                }
                .into(),
            );
            let cual = CUENTAS.iter().find(|c| c.0 == m.cuenta);
            p.set_para(cual.map_or("", |c| c.1).into());
            p.set_texto(m.texto.as_str().into());
            p.set_con_diseno(m.con_diseno);
            p.set_adjuntos(modelo(
                m.adjuntos.iter().map(|a| SharedString::from(*a)).collect(),
            ));
            p.set_vista(1);
            p.invoke_lectura_arriba();
        }
        self.elegido.set(id);
        self.pintar();
    }

    fn mover(&self, d: i32) {
        let cual = {
            let v = self.vistos.borrow();
            let ultimo = v.len() as i32 - 1;
            if ultimo < 0 {
                return;
            }
            let i = match v.iter().position(|f| f.0 == self.elegido.get()) {
                Some(i) => (i as i32 + d).clamp(0, ultimo),
                None => 0,
            };
            v[i as usize]
        };
        self.elegir(cual.0);
        self.panel.invoke_ver(cual.1, cual.2);
    }

    /// Enter: lee el primero si no habia ninguno; si no, contesta.
    fn enter(&self) {
        let id = self.elegido.get();
        if self.panel.get_vista() == 1 && self.vistos.borrow().iter().any(|f| f.0 == id) {
            self.responder();
        } else {
            self.elegido.set(0);
            self.mover(0);
        }
    }

    fn otra_cuenta(&self, d: i32) {
        let ids: Vec<&str> = std::iter::once(TODAS)
            .chain(CUENTAS.iter().map(|c| c.0))
            .collect();
        let i = ids.iter().position(|c| *c == *self.cuenta.borrow());
        let i = (i.unwrap_or(0) as i32 + d).rem_euclid(ids.len() as i32);
        self.ver_cuenta(ids[i as usize]);
    }

    fn ver_cuenta(&self, id: &str) {
        *self.cuenta.borrow_mut() = id.into();
        self.pintar();
        self.panel.invoke_lista_arriba();
        self.panel.invoke_enfocar();
    }

    fn abrir_hoja(&self, b: &Borrador) {
        let p = &self.panel;
        p.set_desde(modelo(
            CUENTAS
                .iter()
                .map(|(id, nombre, _)| CuentaMail {
                    id: (*id).into(),
                    nombre: (*nombre).into(),
                    ..Default::default()
                })
                .collect(),
        ));
        p.set_w_desde(b.desde.as_str().into());
        p.set_w_para(b.para.as_str().into());
        p.set_w_asunto(b.asunto.as_str().into());
        p.set_w_texto(b.texto.as_str().into());
        p.set_w_error("".into());
        p.set_vista(2);
    }

    fn en_la_hoja(&self) -> Borrador {
        let p = &self.panel;
        Borrador {
            desde: p.get_w_desde().into(),
            para: p.get_w_para().into(),
            asunto: p.get_w_asunto().into(),
            texto: p.get_w_texto().into(),
        }
    }

    fn nuevo(&self) {
        if self.panel.get_vista() == 2 && !self.responde.get() {
            return self.panel.invoke_enfocar_para();
        }
        let b = self.borrador.borrow().clone().unwrap_or_else(|| {
            let c = self.cuenta.borrow();
            let desde = if *c == TODAS {
                CUENTAS[0].0
            } else {
                c.as_str()
            };
            Borrador {
                desde: desde.into(),
                ..Default::default()
            }
        });
        self.responde.set(false);
        self.abrir_hoja(&b);
        self.panel.invoke_enfocar_para();
    }

    fn responder(&self) {
        let id = self.elegido.get();
        let b = self
            .mails
            .borrow()
            .iter()
            .find(|m| m.id == id)
            .map(respuesta);
        if let Some(b) = b {
            self.responde.set(true);
            self.abrir_hoja(&b);
            self.panel.invoke_enfocar_texto();
        }
    }

    /// Si se estaba escribiendo uno nuevo, queda para despues.
    fn guardar_borrador(&self) {
        if self.panel.get_vista() == 2 && !self.responde.get() {
            let b = self.en_la_hoja();
            let algo = [&b.para, &b.asunto, &b.texto].iter().any(|t| !t.is_empty());
            *self.borrador.borrow_mut() = algo.then_some(b);
        }
    }

    /// Deja de escribir y vuelve a lo que se estaba leyendo.
    fn volver(&self) {
        let hay = self.elegido.get() != 0;
        self.panel.set_vista(hay as i32);
        self.panel.invoke_enfocar();
    }

    fn escapar(self: &Rc<Self>) {
        if self.panel.get_vista() == 2 {
            self.guardar_borrador();
            self.volver();
        } else {
            self.cerrar(true);
        }
    }

    fn enviar(self: &Rc<Self>) {
        let b = self.en_la_hoja();
        if !direccion(&b.para) {
            self.panel.set_w_error("Check the address".into());
            return self.panel.invoke_enfocar_para();
        }
        let cual = CUENTAS.iter().find(|c| c.0 == b.desde);
        let texto = format!("Sending from {}", cual.map_or("", |c| c.1));
        *self.mandando.borrow_mut() = Some(b);
        if !self.responde.get() {
            *self.borrador.borrow_mut() = None;
        }
        self.volver();
        // De prueba no sale nada
        self.decir(&texto, true, ESPERA);
    }

    fn deshacer(self: &Rc<Self>) {
        let b = self.mandando.borrow_mut().take();
        self.panel.set_aviso("".into());
        if let Some(b) = b {
            self.abrir_hoja(&b);
            self.panel.invoke_enfocar_texto();
        }
    }

    fn decir(self: &Rc<Self>, t: &str, deshacer: bool, cuanto: Duration) {
        self.panel.set_aviso(t.into());
        self.panel.set_aviso_deshacer(deshacer);
        let yo = self.clone();
        self.aviso
            .start(slint::TimerMode::SingleShot, cuanto, move || {
                yo.panel.set_aviso("".into());
                *yo.mandando.borrow_mut() = None;
            });
    }

    fn descartar(&self) {
        if !self.responde.get() {
            *self.borrador.borrow_mut() = None;
        }
        self.volver();
    }

    fn sin_leer(&self) {
        let id = self.elegido.replace(0);
        if let Some(m) = self.mails.borrow_mut().iter_mut().find(|m| m.id == id) {
            m.nueva = true;
        }
        self.panel.set_vista(0);
        self.pintar();
        self.panel.invoke_enfocar();
    }

    /// Lo escrito cambio; si dejo de ser "/mail", vuelve el lanzador con eso.
    fn buscar(self: &Rc<Self>, t: &str) {
        if buscado(t).is_some() {
            self.pintar();
            self.panel.invoke_lista_arriba();
            return;
        }
        let antes = self.antes.get();
        ui_lanzador::volver(t, antes);
        self.cerrar(false);
        monitores::mostrar(TITULO, false);
    }
}

/// Arma la ventana solo para la prueba; si no, el Weak queda vacio y /mail no hace nada.
pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelMails>, slint::PlatformError> {
    if mons.is_empty() || std::env::var_os("FERRARIA_MAILS").is_none() {
        return Ok(slint::Weak::default());
    }
    let b = nueva(cfg.medidas)?;
    b.panel.show()?;
    let debil = b.panel.as_weak();
    LA_BANDEJA.set(Some(b));
    Ok(debil)
}

fn nueva(med: Medidas) -> Result<Rc<Bandeja>, slint::PlatformError> {
    let panel = PanelMails::new()?;
    panel.set_titulo(TITULO.into());
    panel.set_radio(med.cajones);
    let b = Rc::new(Bandeja {
        panel,
        med,
        mails: RefCell::new(inventados()),
        vistos: RefCell::default(),
        cuenta: RefCell::new(TODAS.into()),
        elegido: Cell::new(0),
        borrador: RefCell::default(),
        responde: Cell::new(false),
        mandando: RefCell::default(),
        antes: Cell::new(0),
        cierre: slint::Timer::default(),
        aviso: slint::Timer::default(),
        vigia: slint::Timer::default(),
    });
    let p = &b.panel;
    let yo = b.clone();
    p.on_buscar(move |t| yo.buscar(&t));
    let yo = b.clone();
    p.on_elegir(move |id| {
        yo.elegir(id);
        yo.panel.invoke_enfocar();
    });
    let yo = b.clone();
    p.on_mover(move |d| yo.mover(d));
    let yo = b.clone();
    p.on_enter(move || yo.enter());
    let yo = b.clone();
    p.on_elegir_cuenta(move |c| yo.ver_cuenta(&c));
    let yo = b.clone();
    p.on_otra_cuenta(move |d| yo.otra_cuenta(d));
    let yo = b.clone();
    p.on_escribir(move || yo.nuevo());
    let yo = b.clone();
    p.on_responder(move || yo.responder());
    let yo = b.clone();
    p.on_sin_leer_otra_vez(move || yo.sin_leer());
    let yo = b.clone();
    p.on_elegir_desde(move |c| yo.panel.set_w_desde(c));
    let yo = b.clone();
    p.on_cambio_para(move || yo.panel.set_w_error("".into()));
    let yo = b.clone();
    p.on_enviar(move || yo.enviar());
    let yo = b.clone();
    p.on_descartar(move || yo.descartar());
    let yo = b.clone();
    p.on_deshacer(move || yo.deshacer());
    let yo = b.clone();
    p.on_escapar(move || yo.escapar());
    // Lo que necesita una cuenta de verdad
    let corto = Duration::from_secs(3);
    let yo = b.clone();
    p.on_navegador(move || yo.decir("Test mail: nothing to open", false, corto));
    let yo = b.clone();
    p.on_adjuntar(move || yo.decir("Test mail: nothing to attach", false, corto));
    Ok(b)
}

/// Los mails de prueba: los de la maqueta y varios cientos mas viejos, para que la lista tenga por donde correr.
fn inventados() -> Vec<Mail> {
    type Uno = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        bool,
        &'static [&'static str],
        &'static str,
    );
    let hoy: [Uno; 5] = [
        ("Lucía Ferreyra", "lucia@ferreyra.example", "Quote for the website", "st", "13:28", true,
         &["Brief.pdf", "Photos.zip"],
         "Hi!\n\nThanks for the call on Friday. I'm attaching the brief and the photos of the workshop.\n\nWe need four pages: home, services, gallery and contact. The gallery is the one that matters most to us, because that's where people decide.\n\nCould you send me a quote with and without monthly maintenance? If we can start in the second week of January, even better.\n\nLucía"),
        ("Marina Quiroga", "marina@quiroga.example", "Photos from Saturday", "ho", "12:51", true, &[],
         "I finally picked the good ones. There are 48, the rest came out blurry.\n\nDo you want them all or should I put together an album?"),
        ("Iván Pereda", "ivan@pereda.example", "Changes to the sales report", "pr", "11:40", true, &[],
         "Three things from this morning's meeting:\n\n1. Split the total by branch.\n2. Add last year next to each month.\n3. Take out returns, they have their own sheet.\n\nThe first one is urgent, the other two can wait until next week."),
        ("Water company", "bills@water.example", "December bill available", "ou", "10:05", true, &[],
         "Your December bill is ready.\n\nDue date: January 8\n\nYou can see it and pay it from your account on our website."),
        ("Taller Belgrano", "hola@tallerbelgrano.example", "Your bike is ready to pick up", "ho", "09:17", false, &[],
         "Good morning. We changed the chain and adjusted the brakes. You can pick it up until 7 pm."),
    ];
    let ayer: [Uno; 2] = [
        ("Biblioteca del Sur", "avisos@bibliotecasur.example", "Your book is due on Thursday", "ou", "18:22", true, &[],
         "The book you borrowed is due on Thursday. You can renew it once if nobody else is waiting for it."),
        ("Nadia Roldán", "nadia@roldan.example", "Meeting notes and next steps", "pr", "16:05", false, &["Notes.docx"],
         "I'm sending the notes. My part is done, I only need you to check the second page."),
    ];
    let mail = |dia, (de, correo, asunto, cuenta, hora, nueva, adjuntos, texto): Uno| Mail {
        id: 0,
        de: de.into(),
        correo: correo.into(),
        asunto: asunto.into(),
        cuenta,
        dia,
        hora: hora.into(),
        nueva,
        con_diseno: cuenta == "ou",
        adjuntos,
        texto: texto.into(),
    };
    let mut v: Vec<Mail> = (hoy.map(|m| mail("Today", m)).into_iter())
        .chain(ayer.map(|m| mail("Yesterday", m)))
        .collect();
    let gente = v.len();
    // Uno largo cada tanto, para probar la lectura
    let parrafo = "The gallery opens at nine and the first group arrives at half past. We still have to choose the lights for the back wall, confirm the caterer and print the labels, so I split the work in three and wrote down who does what. Tell me if something does not add up.";
    for i in 0..400 {
        let m = &v[i % gente];
        let texto = if i % 3 == 0 {
            vec![parrafo; 14].join("\n\n")
        } else {
            m.texto.clone()
        };
        v.push(Mail {
            id: 0,
            de: m.de.clone(),
            correo: m.correo.clone(),
            asunto: format!("{} ({})", m.asunto, i + 2),
            cuenta: m.cuenta,
            dia: if i < 60 { "This month" } else { "Older" },
            hora: format!("Dec {}", 20 - i.min(399) / 21),
            nueva: false,
            con_diseno: m.con_diseno,
            adjuntos: m.adjuntos,
            texto,
        });
    }
    v.iter_mut().zip(1..).for_each(|(m, i)| m.id = i);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    #[test]
    fn reconoce_lo_escrito() {
        assert_eq!(buscado("/mail"), Some(""));
        assert_eq!(buscado("/MAIL  Lucía "), Some("Lucía"));
        assert_eq!(buscado("/mai"), None);
        assert_eq!(buscado("/mails"), None);
        assert_eq!(buscado("/maí"), None, "una letra de dos bytes en el medio");
    }

    #[test]
    fn mira_la_direccion() {
        for t in ["a@b.co", " lucia@mail.ferreyra.example "] {
            assert!(direccion(t), "{t}");
        }
        for t in ["", "a", "a@b", "@b.co", "a@b.", "a b@c.co", "a@b@c.co"] {
            assert!(!direccion(t), "{t}");
        }
    }

    #[test]
    fn responde_desde_la_cuenta_que_lo_recibio() {
        let v = inventados();
        let b = respuesta(&v[2]);
        assert_eq!(
            (b.desde.as_str(), b.para.as_str()),
            ("pr", "ivan@pereda.example")
        );
        assert_eq!(b.asunto, "Re: Changes to the sales report");
        assert!(b.texto.contains("\n> 1. Split the total by branch.\n"));
    }

    fn a_la_vista(b: &Bandeja, x: i32) {
        let p = &b.panel;
        p.set_ancho(TAMANO.0);
        p.set_alto(TAMANO.1);
        b.pintar();
        p.set_crecido(true);
        p.set_abierto(true);
        p.window()
            .set_position(slint::PhysicalPosition::new(x, 200));
        crate::tamano::medir(p.window(), TAMANO.0 + 2.0 * b.med.cajones, TAMANO.1);
        p.show().unwrap();
    }

    /// Dibuja la bandeja de cada forma: `FERRARIA_VOLCAR=carpeta cargo test dibuja_los_mails -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_mails() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let hojas: Vec<_> = [
            "nada",
            "leer",
            "diseno",
            "largo",
            "responder",
            "error",
            "busca",
            "vacio",
        ]
        .into_iter()
        .map(|n| {
            let b = nueva(crate::config::interna().medidas).unwrap();
            b.panel.set_animar(false);
            a_la_vista(&b, -30000);
            match n {
                "leer" => b.elegir(1),
                "diseno" => b.elegir(4),
                "largo" => b.elegir(8),
                "responder" => {
                    b.elegir(3);
                    b.responder();
                }
                "error" => {
                    b.nuevo();
                    b.panel.set_w_para("lucia@".into());
                    b.enviar();
                }
                "busca" => {
                    b.panel.invoke_poner("/mail marina".into());
                    b.pintar();
                    b.decir("Sending from Studio", true, ESPERA);
                }
                "vacio" => {
                    b.panel.invoke_poner("/mail zzz".into());
                    b.mails
                        .borrow_mut()
                        .iter_mut()
                        .for_each(|m| m.nueva = false);
                    b.pintar();
                }
                _ => {}
            }
            (n, b)
        })
        .collect();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            for (n, b) in &hojas {
                let f = b.panel.window().take_snapshot().unwrap();
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/mails-{n}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    /// Queda abierta medio minuto en el monitor 1 y cuenta lo que recibe, para probarla con clics y teclas de verdad.
    #[test]
    #[ignore]
    fn recibe_teclas() {
        crate::pruebas::motor_de_dibujo();
        let b = nueva(crate::config::interna().medidas).unwrap();
        a_la_vista(&b, -1700);
        // La ventana recien existe con el programa andando
        slint::Timer::single_shot(Duration::from_millis(300), || {
            assert!(monitores::ubicar(TITULO, monitores::Capa::Escrita));
        });
        b.vigilar();
        let yo = b.clone();
        (b.panel).on_otra_cuenta(move |d| {
            yo.otra_cuenta(d);
            println!("cuenta {}", yo.cuenta.borrow());
        });
        let yo = b.clone();
        b.panel.on_escapar(move || {
            println!("escape con vista {}", yo.panel.get_vista());
            if yo.panel.get_vista() == 2 {
                yo.escapar();
            }
        });
        slint::Timer::single_shot(Duration::from_secs(30), || {
            slint::quit_event_loop().unwrap()
        });
        slint::run_event_loop().unwrap();
    }

    /// Para ver cuanta memoria suma: abre dos y, entre una y otra, espera a que se la mire desde afuera.
    #[test]
    #[ignore]
    fn pesan_los_mails() {
        crate::pruebas::motor_de_dibujo();
        let hechas: Rc<RefCell<Vec<Rc<Bandeja>>>> = Rc::default();
        let reloj = slint::Timer::default();
        reloj.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(4),
            move || {
                println!("listas {}", hechas.borrow().len());
                if hechas.borrow().len() == 2 {
                    return slint::quit_event_loop().unwrap();
                }
                let b = nueva(crate::config::interna().medidas).unwrap();
                a_la_vista(&b, -30000);
                b.elegir(8);
                hechas.borrow_mut().push(b);
            },
        );
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Lo que uso el procesador hasta ahora, en ms.
    fn procesador() -> f64 {
        let mut t = [FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        }; 4];
        let [a, b, c, d] = &mut t;
        unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) };
        (t[2..].iter())
            .map(|t| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e4)
            .sum()
    }

    /// Mide, en el monitor 1 y sin pedir el teclado, cuanto pasa entre una vuelta y otra del programa: si dibujar
    /// tardara mas que un cuadro, se veria aca. Los dibujos de verdad por segundo los cuenta Slint, con
    /// `SLINT_DEBUG_PERFORMANCE=refresh_lazy,console`. Con --release, que es como
    /// se usa: `cargo test --release mide_los_mails -- --ignored --nocapture`. En FERRARIA_X, donde empieza.
    #[test]
    #[ignore]
    fn mide_los_mails() {
        crate::pruebas::motor_de_dibujo();
        let x = std::env::var("FERRARIA_X").map_or(-1700, |v| v.parse().unwrap());
        let b = nueva(crate::config::interna().medidas).unwrap();
        a_la_vista(&b, x);
        monitores::ubicar(TITULO, monitores::Capa::Arriba);
        let cuadros: Rc<RefCell<Vec<Instant>>> = Rc::default();
        let c = cuadros.clone();
        b.panel
            .on_cuadro(move || c.borrow_mut().push(Instant::now()));
        let antes: Rc<Cell<f64>> = Rc::default();
        // Cada parte: su nombre, cuanto dura y lo que hace en cada paso (0 a 1)
        type Paso = Box<dyn Fn(&Rc<Bandeja>, f32)>;
        let partes: Vec<(&str, u64, Paso)> = vec![
            ("quieta", 1500, Box::new(|_, _| {})),
            (
                "agrandarse",
                450,
                Box::new(|b, v| {
                    if v == 0.0 {
                        b.panel.set_crecido(false);
                        let d = b.panel.as_weak();
                        slint::Timer::single_shot(Duration::from_millis(16), move || {
                            d.unwrap().set_crecido(true)
                        });
                    }
                }),
            ),
            (
                "correr la lista",
                2000,
                Box::new(|b, v| b.panel.invoke_correr(v * 6000.0)),
            ),
            (
                "leer uno largo",
                1000,
                Box::new(|b, v| {
                    if v == 0.0 {
                        b.elegir(8);
                    }
                }),
            ),
            (
                "correr con uno largo al lado",
                2000,
                Box::new(|b, v| b.panel.invoke_correr(v * 6000.0)),
            ),
            (
                "escribir",
                1500,
                Box::new(|b, v| {
                    if v == 0.0 {
                        b.responder();
                    }
                    let t = b.panel.get_w_texto();
                    b.panel.set_w_texto(format!("a{t}").into());
                }),
            ),
            (
                "cerrar",
                400,
                Box::new(|b, v| {
                    if v == 0.0 {
                        b.panel.set_abierto(false);
                    }
                }),
            ),
        ];
        let (i, desde) = (Cell::new(0), Cell::new(Instant::now()));
        let reloj = slint::Timer::default();
        let entrada = Cell::new(false);
        reloj.start(slint::TimerMode::Repeated, Duration::from_millis(8), move || {
            let Some((nombre, dura, paso)) = partes.get(i.get()) else {
                return slint::quit_event_loop().unwrap();
            };
            if !entrada.replace(true) {
                b.panel.set_midiendo(true);
                desde.set(Instant::now());
                antes.set(procesador());
                cuadros.borrow_mut().clear();
                return paso(&b, 0.0);
            }
            let pasado = desde.get().elapsed();
            if pasado < Duration::from_millis(*dura) {
                return paso(&b, pasado.as_millis() as f32 / *dura as f32);
            }
            let v = cuadros.borrow();
            let mut ms: Vec<f64> = (v.windows(2))
                .map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0)
                .collect();
            ms.sort_by(f64::total_cmp);
            let en = |q: f64| ms.get(((ms.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(0.0);
            let gasto = (procesador() - antes.get()) / pasado.as_secs_f64() / 10.0;
            println!(
                "{nombre}: {} vueltas, {:.0} por segundo; entre uno y otro: tipico {:.1} ms, 95 % {:.1}, peor {:.1}; procesador {gasto:.0} % de un nucleo",
                v.len(),
                v.len() as f64 / pasado.as_secs_f64(),
                en(0.5),
                en(0.95),
                en(1.0),
            );
            entrada.set(false);
            i.set(i.get() + 1);
        });
        slint::run_event_loop().unwrap();
    }
}
