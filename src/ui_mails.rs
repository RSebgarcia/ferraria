//! /mail (CAE-150): el lanzador se agranda y queda una bandeja para leer y escribir (ui/panel-mails.slint).
//!
//! Con cuentas de Gmail (CAE-152, `correo`) por ahora se lee y nada mas. Aparece solo si esta PC tiene el registro de
//! Google. Con `FERRARIA_MAILS=1`, los mails son inventados y tambien se escribe: es la prueba de como va a quedar.

use crate::ajustes;
use crate::config::{Config, Medidas};
use crate::correo::{self, Correo, Cuerpo, Fallo, Llegado, Tanda};
use crate::lanzador::normal;
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::{ui_lanzador, ventanas, CuentaMail, FilaMail, PanelMails};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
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
/// Cada cuanto se fija si llego algo, con la bandeja abierta.
const REFRESCO: Duration = Duration::from_secs(120);
/// Lo que espera despues de la ultima tecla para buscar en Gmail, y para traer el mail elegido con las flechas.
const PAUSA: Duration = Duration::from_millis(350);
const PAUSA_LEER: Duration = Duration::from_millis(120);

#[derive(Default)]
struct Mail {
    id: i32,
    /// Los de Gmail: su clave, la de su conversacion, cuando llego (ms) y como empieza. Vacios en los inventados
    clave: String,
    hilo: String,
    cuando: i64,
    resumen: String,
    /// false = lo encontro una busqueda, o ya no esta en la bandeja
    en_bandeja: bool,
    /// Ya se trajo entero
    entero: bool,
    de: String,
    correo: String,
    asunto: String,
    cuenta: String,
    dia: &'static str,
    hora: String,
    nueva: bool,
    /// Venia con diseno: se muestra solo el texto
    con_diseno: bool,
    adjuntos: Vec<String>,
    texto: String,
}

/// Una cuenta de la columna.
#[derive(Default)]
struct Casilla {
    id: String,
    nombre: String,
    icono: &'static str,
    /// Las sin leer que dice Gmail. None = se cuentan las que hay
    nuevas: Option<i32>,
    /// Pide entrar de nuevo
    afuera: bool,
    trayendo: bool,
    /// Cuando se trajo por ultima vez
    traida: Option<Instant>,
    /// Cuantas tandas se trajeron, con que se piden las que siguen y hasta que mail se llego
    tandas: u32,
    sigue: Option<String>,
    hasta: i64,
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
        desde: m.cuenta.clone(),
        para: m.correo.clone(),
        asunto,
        texto: format!("\n\n{} wrote:\n{}", m.de, citado.join("\n")),
    }
}

struct Bandeja {
    panel: PanelMails,
    med: Medidas,
    /// None = de prueba
    correo: Option<Arc<Correo>>,
    casillas: RefCell<Vec<Casilla>>,
    /// Los que se leyeron aca: en Gmail siguen sin leer, porque no hay permiso para cambiarlo
    leidos: RefCell<HashSet<String>>,
    /// Lo que encontro Gmail con lo escrito, cuantas respuestas faltan y el numero de la busqueda
    hallados: RefCell<HashSet<String>>,
    buscando: Cell<u32>,
    busqueda: Cell<u32>,
    entrando: Cell<bool>,
    /// La cuenta que se pregunto si desconectar
    por_soltar: RefCell<Option<String>>,
    /// Donde se abrio, para volver ahi despues de entrar
    donde: Cell<Option<(Monitor, f32)>>,
    pausa: slint::Timer,
    pausa_leer: slint::Timer,
    refresco: slint::Timer,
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
        self.donde.set(Some((m, desde)));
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
        self.al_dia();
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
        self.refresco.stop();
        self.pausa.stop();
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
        let casillas = self.casillas.borrow();
        let nuevas = |c: &Casilla| {
            let las = || (mails.iter()).filter(|m| m.nueva && c.id == m.cuenta);
            c.nuevas.unwrap_or_else(|| las().count() as i32)
        };
        let todas = CuentaMail {
            id: TODAS.into(),
            nombre: "All mail".into(),
            icono: "\u{e156}".into(),
            nuevas: casillas.iter().map(nuevas).sum(),
            afuera: false,
        };
        let las = casillas.iter().map(|c| CuentaMail {
            id: c.id.as_str().into(),
            nombre: c.nombre.as_str().into(),
            icono: c.icono.into(),
            nuevas: nuevas(c),
            afuera: c.afuera,
        });
        let visible = |c: &&Casilla| *cuenta == TODAS || *cuenta == c.id;
        let sin_leer = casillas.iter().filter(visible).map(nuevas).sum();
        p.set_sin_leer(sin_leer);
        let fuera = casillas.iter().filter(visible).find(|c| c.afuera);
        p.set_afuera(fuera.map_or("", |c| c.nombre.as_str()).into());
        p.set_estado(match () {
            _ if self.correo.is_none() => 0,
            _ if self.entrando.get() => 2,
            _ => casillas.is_empty() as i32,
        });
        p.set_cuentas(modelo(std::iter::once(todas).chain(las).collect()));
        p.set_cuenta(cuenta.as_str().into());

        let consulta = p.invoke_escrito();
        let palabras = normal(buscado(&consulta).unwrap_or_default());
        // Con varias cuentas, hasta donde se trajeron todas: mas abajo faltarian de alguna
        let hasta = (casillas.iter().filter(visible).map(|c| c.hasta)).max();
        let hallados = self.hallados.borrow();
        let va = |m: &Mail| {
            if *cuenta != TODAS && *cuenta != m.cuenta {
                return false;
            }
            if palabras.is_empty() {
                return m.en_bandeja && m.cuando >= hasta.unwrap_or(0);
            }
            hallados.contains(&m.clave)
                || normal(&format!("{} {} {}", m.de, m.asunto, m.resumen)).contains(&palabras)
        };
        let (mut filas, mut vistos, mut y, mut dia) = (Vec::new(), Vec::new(), 0.0, "");
        for m in mails.iter().filter(|m| va(m)) {
            let otro = m.dia != dia;
            dia = m.dia;
            let alto = ALTO_FILA + if otro { ALTO_DIA } else { 0.0 };
            // De cual es, si hay mas de una a la vista
            let de_cual = (casillas.iter())
                .find(|c| *cuenta == TODAS && casillas.len() > 1 && c.id == m.cuenta);
            filas.push(FilaMail {
                id: m.id,
                dia: if otro { dia.into() } else { "".into() },
                de: m.de.as_str().into(),
                asunto: m.asunto.as_str().into(),
                hora: m.hora.as_str().into(),
                cuenta: de_cual.map_or("", |c| c.nombre.as_str()).into(),
                nueva: m.nueva,
                pos: y,
                alto,
            });
            vistos.push((m.id, y, alto));
            y += alto;
        }
        let trayendo = casillas.iter().filter(visible).any(|c| c.trayendo);
        let (icono, titulo, detalle) = match () {
            _ if !palabras.is_empty() && self.buscando.get() > 0 => {
                ("\u{e8b6}", "Searching", "In all your Gmail")
            }
            _ if !palabras.is_empty() => (
                "\u{e8b6}",
                "Nothing matches",
                // Lo que no se bajo lo busca Gmail, y a los programas no les contesta por media palabra
                if self.correo.is_some() {
                    "Gmail needs the whole word"
                } else {
                    "Try the sender or a word of the subject"
                },
            ),
            _ if trayendo => ("\u{e627}", "Loading your mail", ""),
            _ => ("\u{e156}", "Nothing here", ""),
        };
        p.set_trayendo(trayendo);
        p.set_nada_icono(icono.into());
        p.set_nada_titulo(titulo.into());
        p.set_nada_detalle(detalle.into());
        p.set_largo(y);
        p.set_filas(modelo(filas));
        p.set_elegido(self.elegido.get());
        *self.vistos.borrow_mut() = vistos;
    }

    fn elegir(self: &Rc<Self>, id: i32) {
        self.guardar_borrador();
        {
            let mut mails = self.mails.borrow_mut();
            let Some(m) = mails.iter_mut().find(|m| m.id == id) else {
                return;
            };
            if std::mem::take(&mut m.nueva) && self.correo.is_some() {
                self.leidos.borrow_mut().insert(m.clave.clone());
                let mut c = self.casillas.borrow_mut();
                if let Some(n) =
                    (c.iter_mut().find(|c| c.id == m.cuenta)).and_then(|c| c.nuevas.as_mut())
                {
                    *n = (*n - 1).max(0);
                }
            }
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
            p.set_para(self.nombre(&m.cuenta).into());
            // Mientras llega entero, como empieza
            let texto = if m.entero { &m.texto } else { &m.resumen };
            p.set_texto(texto.as_str().into());
            p.set_con_diseno(m.con_diseno);
            p.set_adjuntos(modelo(m.adjuntos.iter().map(SharedString::from).collect()));
            p.set_vista(1);
            p.invoke_lectura_arriba();
        }
        self.elegido.set(id);
        self.pintar();
        self.traer_entero(id);
    }

    fn nombre(&self, cuenta: &str) -> String {
        let c = self.casillas.borrow();
        (c.iter().find(|c| c.id == cuenta)).map_or_else(String::new, |c| c.nombre.clone())
    }

    fn mover(self: &Rc<Self>, d: i32) {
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
    fn enter(self: &Rc<Self>) {
        let id = self.elegido.get();
        if self.panel.get_vista() == 1 && self.vistos.borrow().iter().any(|f| f.0 == id) {
            if self.correo.is_some() {
                self.al_navegador();
            } else {
                self.responder();
            }
        } else if self.panel.get_estado() == 1 {
            self.entrar("");
        } else {
            self.elegido.set(0);
            self.mover(0);
        }
    }

    fn otra_cuenta(&self, d: i32) {
        let ids: Vec<String> = std::iter::once(TODAS.to_string())
            .chain(self.casillas.borrow().iter().map(|c| c.id.clone()))
            .collect();
        let i = ids.iter().position(|c| *c == *self.cuenta.borrow());
        let i = (i.unwrap_or(0) as i32 + d).rem_euclid(ids.len() as i32);
        self.ver_cuenta(&ids[i as usize]);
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
        self.panel.set_aviso("".into());
        let soltar = self.por_soltar.borrow_mut().take();
        if let Some(c) = soltar {
            return self.soltar(&c);
        }
        let b = self.mandando.borrow_mut().take();
        if let Some(b) = b {
            self.abrir_hoja(&b);
            self.panel.invoke_enfocar_texto();
        }
    }

    fn decir(self: &Rc<Self>, t: &str, deshacer: bool, cuanto: Duration) {
        self.panel.set_aviso(t.into());
        self.panel.set_aviso_deshacer(deshacer);
        self.panel.set_aviso_boton("Undo".into());
        *self.por_soltar.borrow_mut() = None;
        let yo = self.clone();
        self.aviso
            .start(slint::TimerMode::SingleShot, cuanto, move || {
                yo.panel.set_aviso("".into());
                *yo.mandando.borrow_mut() = None;
                *yo.por_soltar.borrow_mut() = None;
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
            self.buscar_en_gmail();
            self.pintar();
            self.panel.invoke_lista_arriba();
            return;
        }
        let antes = self.antes.get();
        ui_lanzador::volver(t, antes);
        self.cerrar(false);
        monitores::mostrar(TITULO, false);
    }

    // --- Con Gmail (CAE-152) ---

    /// Hace algo que tarda en otro hilo y vuelve con lo que salio.
    fn aparte<T: Send + 'static>(
        &self,
        que: impl FnOnce(&Correo) -> T + Send + 'static,
        luego: impl FnOnce(&Rc<Self>, T) + Send + 'static,
    ) {
        let Some(c) = self.correo.clone() else { return };
        std::thread::spawn(move || {
            let r = que(&c);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(b) = LA_BANDEJA.with_borrow(|b| b.clone()) {
                    luego(&b, r);
                }
            });
        });
    }

    /// Las cuentas a la vista que no piden entrar de nuevo.
    fn a_mano(&self) -> Vec<String> {
        let cual = self.cuenta.borrow();
        (self.casillas.borrow().iter())
            .filter(|c| !c.afuera && (*cual == TODAS || *cual == c.id))
            .map(|c| c.id.clone())
            .collect()
    }

    /// Al abrir y cada tanto: trae lo nuevo de todas.
    fn al_dia(self: &Rc<Self>) {
        if self.correo.is_none() {
            return;
        }
        self.traer_nuevos();
        let yo = self.clone();
        self.refresco
            .start(slint::TimerMode::Repeated, REFRESCO, move || {
                yo.traer_nuevos()
            });
    }

    fn traer_nuevos(&self) {
        let reciente = Duration::from_secs(20);
        let v: Vec<String> = (self.casillas.borrow().iter())
            .filter(|c| !c.afuera && c.traida.is_none_or(|t| t.elapsed() > reciente))
            .map(|c| c.id.clone())
            .collect();
        v.iter().for_each(|c| self.traer(c, false));
    }

    /// La primera tanda de esa cuenta o, con `mas`, la que sigue.
    fn traer(&self, cuenta: &str, mas: bool) {
        let pagina = {
            let mut c = self.casillas.borrow_mut();
            let Some(c) = c.iter_mut().find(|c| c.id == cuenta) else {
                return;
            };
            if c.trayendo || (mas && c.sigue.is_none()) {
                return;
            }
            c.trayendo = true;
            c.sigue.clone().filter(|_| mas)
        };
        self.pintar();
        let (de, a) = (cuenta.to_string(), cuenta.to_string());
        self.aparte(
            move |c| c.bandeja(&de, pagina.as_deref()),
            move |yo, r| yo.llego(&a, mas, r),
        );
    }

    fn llego(self: &Rc<Self>, cuenta: &str, mas: bool, r: Result<Tanda, Fallo>) {
        if let Some(c) = (self.casillas.borrow_mut().iter_mut()).find(|c| c.id == cuenta) {
            c.trayendo = false;
        } else {
            // Se desconecto mientras tanto
            return;
        }
        match r {
            Ok(t) => self.sumar_tanda(cuenta, mas, t),
            Err(f) => self.fallo(cuenta, f),
        }
        self.repintar();
    }

    /// Lo que llega con la bandeja cerrada se ve al abrirla.
    fn repintar(&self) {
        if self.panel.get_abierto() {
            self.pintar();
        }
    }

    fn sumar_tanda(&self, cuenta: &str, mas: bool, t: Tanda) {
        let ultimo = t.mails.last().map_or(0, |m| m.cuando);
        let hasta = if t.sigue.is_some() { ultimo } else { 0 };
        if !mas {
            // Los de ese tramo que ya no vinieron se archivaron o se borraron
            let estan: HashSet<&str> = t.mails.iter().map(|m| m.clave.as_str()).collect();
            (self.mails.borrow_mut().iter_mut())
                .filter(|m| m.cuenta == cuenta && m.cuando >= hasta)
                .filter(|m| !estan.contains(m.clave.as_str()))
                .for_each(|m| m.en_bandeja = false);
        }
        {
            let mut casillas = self.casillas.borrow_mut();
            let Some(c) = casillas.iter_mut().find(|c| c.id == cuenta) else {
                return;
            };
            if let Some(n) = t.sin_leer {
                let leidos = self.leidos.borrow();
                let aca = (t.mails.iter()).filter(|m| m.nueva && leidos.contains(&m.clave));
                c.nuevas = Some((n - aca.count() as i32).max(0));
                c.traida = Some(Instant::now());
            }
            // Al ponerse al dia no se pierde hasta donde ya se habia bajado
            if mas || c.tandas <= 1 {
                c.sigue = t.sigue;
                c.hasta = hasta;
                c.tandas += 1;
            }
        }
        self.sumar(cuenta, t.mails);
    }

    fn sumar(&self, cuenta: &str, nuevos: Vec<Llegado>) {
        let leidos = self.leidos.borrow();
        let mut mails = self.mails.borrow_mut();
        let mut id = mails.iter().map(|m| m.id).max().unwrap_or(0);
        for l in nuevos {
            let nueva = l.nueva && !leidos.contains(&l.clave);
            if let Some(m) = (mails.iter_mut()).find(|m| m.clave == l.clave && m.cuenta == cuenta) {
                (m.nueva, m.en_bandeja) = (nueva, l.en_bandeja);
                continue;
            }
            id += 1;
            mails.push(Mail {
                id,
                clave: l.clave,
                hilo: l.hilo,
                cuando: l.cuando,
                resumen: l.resumen,
                en_bandeja: l.en_bandeja,
                de: l.de,
                correo: l.correo,
                asunto: l.asunto,
                cuenta: cuenta.into(),
                nueva,
                ..Default::default()
            });
        }
        mails.sort_by_key(|m| std::cmp::Reverse(m.cuando));
        // De nuevo todas: paso la medianoche y lo de hoy es de ayer
        let hoy = SystemTime::now().duration_since(UNIX_EPOCH);
        let hoy = en_hora_de_aca(hoy.unwrap_or_default().as_millis() as i64);
        for m in mails.iter_mut() {
            (m.dia, m.hora) = fecha(&en_hora_de_aca(m.cuando), &hoy);
        }
    }

    fn fallo(self: &Rc<Self>, cuenta: &str, f: Fallo) {
        let t = match f {
            Fallo::Afuera | Fallo::SinPermiso => {
                let mut c = self.casillas.borrow_mut();
                if let Some(c) = c.iter_mut().find(|c| c.id == cuenta) {
                    c.afuera = true;
                }
                return;
            }
            Fallo::Cancelado => return,
            Fallo::SinRed => "No connection with Gmail".into(),
            Fallo::Apurado => "Gmail asks to wait a minute".into(),
            Fallo::Otro(n) => format!("Gmail did not answer well ({n})"),
        };
        self.decir(&t, false, Duration::from_secs(5));
    }

    /// Se llego abajo: siguen las de la cuenta que menos bajo.
    fn mas_viejos(&self) {
        let hay_busqueda = !buscado(&self.panel.invoke_escrito())
            .unwrap_or_default()
            .is_empty();
        if self.correo.is_none() || hay_busqueda {
            return;
        }
        let v = self.a_mano();
        let cual = (self.casillas.borrow().iter())
            .filter(|c| v.contains(&c.id) && c.sigue.is_some())
            .max_by_key(|c| c.hasta)
            .map(|c| c.id.clone());
        if let Some(c) = cual {
            self.traer(&c, true);
        }
    }

    /// Cuando se deja de escribir, le pregunta tambien a Gmail: encuentra lo que esta adentro y lo viejo.
    fn buscar_en_gmail(self: &Rc<Self>) {
        let turno = self.busqueda.get() + 1;
        self.busqueda.set(turno);
        self.hallados.borrow_mut().clear();
        self.buscando.set(0);
        self.pausa.stop();
        let que = self.panel.invoke_escrito();
        let que = buscado(&que).unwrap_or_default().to_string();
        // En todas, aunque se vea una: asi al cambiar de cuenta ya estan
        let cuentas: Vec<String> = (self.casillas.borrow().iter())
            .filter(|c| !c.afuera)
            .map(|c| c.id.clone())
            .collect();
        if self.correo.is_none() || que.chars().count() < 2 || cuentas.is_empty() {
            return;
        }
        // Ya cuenta: que no diga "nada" antes de preguntar
        self.buscando.set(cuentas.len() as u32);
        let yo = self.clone();
        let una = slint::TimerMode::SingleShot;
        self.pausa.start(una, PAUSA, move || {
            for c in &cuentas {
                let (de, a, que) = (c.clone(), c.clone(), que.clone());
                yo.aparte(
                    move |c| c.buscar(&de, &que),
                    move |yo, r| yo.hallo(turno, &a, r),
                );
            }
        });
    }

    fn hallo(self: &Rc<Self>, turno: u32, cuenta: &str, r: Result<Tanda, Fallo>) {
        // De algo que ya no es lo escrito
        if self.busqueda.get() != turno {
            return;
        }
        self.buscando.set(self.buscando.get().saturating_sub(1));
        match r {
            Ok(t) => {
                let claves = t.mails.iter().map(|m| m.clave.clone());
                self.hallados.borrow_mut().extend(claves);
                self.sumar(cuenta, t.mails);
            }
            Err(f) => self.fallo(cuenta, f),
        }
        self.repintar();
    }

    fn traer_entero(self: &Rc<Self>, id: i32) {
        self.pausa_leer.stop();
        let falta = (self.mails.borrow().iter())
            .find(|m| m.id == id && !m.entero && !m.clave.is_empty())
            .map(|m| (m.cuenta.clone(), m.clave.clone()));
        let Some((cuenta, clave)) = falta else { return };
        let yo = self.clone();
        let una = slint::TimerMode::SingleShot;
        self.pausa_leer.start(una, PAUSA_LEER, move || {
            let (de, clave) = (cuenta.clone(), clave.clone());
            let a = cuenta.clone();
            yo.aparte(
                move |c| c.leer(&de, &clave),
                move |yo, r| match r {
                    Ok(c) => yo.llego_entero(id, c),
                    Err(f) => {
                        yo.fallo(&a, f);
                        yo.repintar();
                    }
                },
            );
        });
    }

    fn llego_entero(&self, id: i32, c: Cuerpo) {
        let mut mails = self.mails.borrow_mut();
        let Some(m) = mails.iter_mut().find(|m| m.id == id) else {
            return;
        };
        m.entero = true;
        m.con_diseno = c.con_fotos;
        m.adjuntos = c.adjuntos;
        m.texto = if c.texto.is_empty() {
            "This mail has no text. Open it in the browser to see it.".into()
        } else {
            c.texto
        };
        // Cerrada no se queda con lo leido
        if self.elegido.get() == id && self.panel.get_abierto() {
            let p = &self.panel;
            p.set_texto(m.texto.as_str().into());
            p.set_con_diseno(m.con_diseno);
            p.set_adjuntos(modelo(m.adjuntos.iter().map(SharedString::from).collect()));
        }
    }

    /// El mail elegido, en Gmail. La bandeja se cierra: si no, lo taparia.
    fn al_navegador(self: &Rc<Self>) {
        let id = self.elegido.get();
        let pagina = (self.mails.borrow().iter())
            .find(|m| m.id == id && !m.hilo.is_empty())
            .map(|m| correo::en_el_navegador(&m.cuenta, &m.hilo));
        if let Some(p) = pagina {
            self.cerrar(false);
            crate::sistema::abrir(&p);
        }
    }

    /// Abre la pagina de Google. La bandeja se cierra para no taparla y vuelve al terminar.
    fn entrar(self: &Rc<Self>, sugerida: &str) {
        if self.correo.is_none() || self.entrando.replace(true) {
            return;
        }
        self.panel.set_entrar_error("".into());
        self.cerrar(false);
        let s = sugerida.to_string();
        self.aparte(move |c| c.entrar(&s), |yo, r| yo.entro(r));
    }

    fn entro(self: &Rc<Self>, r: Result<String, Fallo>) {
        self.entrando.set(false);
        let error = match r {
            Ok(c) => {
                let mut v = self.casillas.borrow_mut();
                match v.iter_mut().find(|v| v.id == c) {
                    Some(v) => v.afuera = false,
                    None => v.push(casilla(c)),
                }
                ""
            }
            Err(Fallo::Cancelado) => "You did not finish signing in",
            Err(Fallo::SinPermiso) => {
                "Google did not give permission to read. Try again and tick the Gmail box"
            }
            Err(Fallo::SinRed) => "No connection with Google",
            Err(_) => "Google did not let Ferraria in. Try again",
        };
        self.panel.set_entrar_error(error.into());
        if self.panel.get_abierto() {
            self.pintar();
            self.al_dia();
        } else if let Some((m, alto)) = self.donde.get() {
            self.abrir(m, "/mail", alto, ventanas::activa());
        }
        if !error.is_empty() && !self.casillas.borrow().is_empty() {
            self.decir(error, false, Duration::from_secs(6));
        }
    }

    /// La que se esta viendo que pide entrar de nuevo.
    fn volver_a_entrar(self: &Rc<Self>) {
        let cual = self.cuenta.borrow().clone();
        let c = (self.casillas.borrow().iter())
            .find(|c| c.afuera && (cual == TODAS || cual == c.id))
            .map(|c| c.id.clone());
        self.entrar(&c.unwrap_or_default());
    }

    fn preguntar_si_soltar(self: &Rc<Self>) {
        let c = self.cuenta.borrow().clone();
        self.decir(&format!("Disconnect {c}?"), true, ESPERA);
        self.panel.set_aviso_boton("Disconnect".into());
        *self.por_soltar.borrow_mut() = Some(c);
    }

    fn soltar(self: &Rc<Self>, cuenta: &str) {
        if let Some(c) = &self.correo {
            c.olvidar(cuenta);
        }
        self.casillas.borrow_mut().retain(|c| c.id != cuenta);
        self.mails.borrow_mut().retain(|m| m.cuenta != cuenta);
        self.elegido.set(0);
        self.panel.set_vista(0);
        self.panel.set_texto("".into());
        self.ver_cuenta(TODAS);
    }
}

/// La casilla de una cuenta de Gmail. El nombre, lo de antes de la arroba: entero no entra.
fn casilla(correo: String) -> Casilla {
    Casilla {
        nombre: correo.split('@').next().unwrap_or_default().into(),
        icono: "\u{e853}",
        id: correo,
        ..Default::default()
    }
}

/// De ms desde 1970 a la fecha y la hora de aca.
fn en_hora_de_aca(ms: i64) -> SYSTEMTIME {
    let t = (ms * 10_000 + 116_444_736_000_000_000).max(0) as u64;
    let f = FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    // SAFETY: solo escriben las estructuras que se les pasan; en cero son validas.
    unsafe {
        let (mut u, mut l) = (std::mem::zeroed(), std::mem::zeroed());
        FileTimeToSystemTime(&f, &mut u);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l);
        l
    }
}

/// Bajo que titulo va y que dice a la derecha.
fn fecha(t: &SYSTEMTIME, hoy: &SYSTEMTIME) -> (&'static str, String) {
    // Los dias desde una fecha fija (el calendario de siempre, con marzo primero)
    let dias = |t: &SYSTEMTIME| {
        let (a, m) = (t.wYear as i64, t.wMonth as i64);
        let (a, m) = if m < 3 { (a - 1, m + 9) } else { (a, m - 3) };
        a * 365 + a / 4 - a / 100 + a / 400 + (m * 153 + 2) / 5 + t.wDay as i64
    };
    const MESES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mes = MESES[(t.wMonth as usize).clamp(1, 12) - 1];
    let hora = format!("{:02}:{:02}", t.wHour, t.wMinute);
    match dias(hoy) - dias(t) {
        ..=0 => ("Today", hora),
        1 => ("Yesterday", hora),
        n if n < 7 => ("This week", format!("{mes} {}", t.wDay)),
        _ if (t.wYear, t.wMonth) == (hoy.wYear, hoy.wMonth) => {
            ("This month", format!("{mes} {}", t.wDay))
        }
        _ if t.wYear == hoy.wYear => ("Older", format!("{mes} {}", t.wDay)),
        _ => ("Older", format!("{mes} {}, {}", t.wDay, t.wYear)),
    }
}

/// Sin el registro de Google ni la prueba, el Weak queda vacio y /mail no hace nada.
pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelMails>, slint::PlatformError> {
    let de_prueba = std::env::var_os("FERRARIA_MAILS").is_some();
    let correo = (!de_prueba)
        .then(|| Correo::abrir(&crate::config::carpeta()))
        .flatten();
    if mons.is_empty() || (!de_prueba && correo.is_none()) {
        return Ok(slint::Weak::default());
    }
    let b = nueva(cfg.medidas, correo.map(Arc::new))?;
    b.panel.show()?;
    let debil = b.panel.as_weak();
    LA_BANDEJA.set(Some(b));
    Ok(debil)
}

/// Sin `correo`, con los mails de prueba.
fn nueva(med: Medidas, correo: Option<Arc<Correo>>) -> Result<Rc<Bandeja>, slint::PlatformError> {
    let panel = PanelMails::new()?;
    panel.set_titulo(TITULO.into());
    panel.set_radio(med.cajones);
    panel.set_solo_leer(correo.is_some());
    let (casillas, mails) = match &correo {
        Some(c) => (c.cuentas().into_iter().map(casilla).collect(), Vec::new()),
        None => (inventadas(), inventados()),
    };
    let b = Rc::new(Bandeja {
        correo,
        casillas: RefCell::new(casillas),
        leidos: RefCell::default(),
        hallados: RefCell::default(),
        buscando: Cell::new(0),
        busqueda: Cell::new(0),
        entrando: Cell::new(false),
        por_soltar: RefCell::default(),
        donde: Cell::new(None),
        pausa: slint::Timer::default(),
        pausa_leer: slint::Timer::default(),
        refresco: slint::Timer::default(),
        panel,
        med,
        mails: RefCell::new(mails),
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
    p.on_navegador(move || match yo.correo {
        Some(_) => yo.al_navegador(),
        None => yo.decir("Test mail: nothing to open", false, corto),
    });
    let yo = b.clone();
    p.on_entrar(move || yo.volver_a_entrar());
    let yo = b.clone();
    p.on_otra_entrada(move || yo.entrar(""));
    let yo = b.clone();
    p.on_cancelar(move || {
        if let Some(c) = &yo.correo {
            c.cancelar();
        }
    });
    let yo = b.clone();
    p.on_desconectar(move || yo.preguntar_si_soltar());
    // Afuera del aviso de la lista: cambiarla desde ahi mismo la dejaria a medio dibujar
    let yo = b.clone();
    p.on_al_fondo(move || {
        let yo = yo.clone();
        slint::Timer::single_shot(Duration::ZERO, move || yo.mas_viejos());
    });
    let yo = b.clone();
    p.on_adjuntar(move || yo.decir("Test mail: nothing to attach", false, corto));
    Ok(b)
}

fn inventadas() -> Vec<Casilla> {
    let una = |(id, nombre, icono): (&str, &str, &'static str)| Casilla {
        id: id.into(),
        nombre: nombre.into(),
        icono,
        ..Default::default()
    };
    CUENTAS.map(una).into()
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
        cuenta: cuenta.into(),
        dia,
        hora: hora.into(),
        nueva,
        con_diseno: cuenta == "ou",
        adjuntos: adjuntos.iter().map(|a| a.to_string()).collect(),
        texto: texto.into(),
        en_bandeja: true,
        entero: true,
        ..Default::default()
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
            cuenta: m.cuenta.clone(),
            dia: if i < 60 { "This month" } else { "Older" },
            hora: format!("Dec {}", 20 - i.min(399) / 21),
            nueva: false,
            con_diseno: m.con_diseno,
            adjuntos: m.adjuntos.clone(),
            texto,
            en_bandeja: true,
            entero: true,
            ..Default::default()
        });
    }
    v.iter_mut().zip(1..).for_each(|(m, i)| m.id = i);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn pone_la_fecha() {
        let t = |a, m, d| SYSTEMTIME {
            wYear: a,
            wMonth: m,
            wDay: d,
            wHour: 9,
            wMinute: 5,
            ..en_hora_de_aca(0)
        };
        let hoy = t(2027, 1, 2);
        let f = |t| fecha(&t, &hoy);
        assert_eq!(f(t(2027, 1, 2)), ("Today", "09:05".into()));
        assert_eq!(f(t(2027, 1, 1)), ("Yesterday", "09:05".into()));
        assert_eq!(f(t(2026, 12, 28)), ("This week", "Dec 28".into()));
        assert_eq!(f(t(2026, 12, 20)), ("Older", "Dec 20, 2026".into()));
        assert_eq!(fecha(&t(2026, 12, 3), &t(2026, 12, 22)).0, "This month");
        assert_eq!(fecha(&t(2028, 2, 29), &t(2028, 3, 1)).0, "Yesterday");
    }

    /// Una bandeja de Gmail sin cuentas guardadas ni internet: lo que llega se le pone a mano.
    fn de_gmail(cuentas: &[&str]) -> Rc<Bandeja> {
        // Una carpeta por hilo: las pruebas corren a la vez
        let c = std::env::temp_dir().join(format!(
            "ferraria-mails-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&c).unwrap();
        let registro = r#"{"installed":{"client_id":"x","client_secret":"x"}}"#;
        std::fs::write(c.join("ferraria-google.json"), registro).unwrap();
        let correo = Correo::abrir(&c).unwrap();
        std::fs::remove_dir_all(&c).unwrap();
        let b = nueva(crate::config::interna().medidas, Some(Arc::new(correo))).unwrap();
        *b.casillas.borrow_mut() = cuentas.iter().map(|c| casilla(c.to_string())).collect();
        b
    }

    /// `n` mails de un minuto cada uno, para atras desde `desde` minutos.
    fn tanda(desde: i64, n: i64, sigue: bool) -> Tanda {
        let uno = |i: i64| Llegado {
            clave: format!("m{}", desde - i),
            hilo: "h".into(),
            de: "Marina Quiroga".into(),
            asunto: format!("Mail {}", desde - i),
            cuando: (desde - i) * 60_000,
            nueva: true,
            en_bandeja: true,
            ..Default::default()
        };
        Tanda {
            mails: (0..n).map(uno).collect(),
            sigue: sigue.then(|| "otra".into()),
            sin_leer: Some(70),
        }
    }

    #[test]
    #[ignore = "necesita el motor de dibujo, uno por proceso"]
    fn junta_lo_que_llega_de_gmail() {
        crate::pruebas::motor_de_dibujo();
        let b = de_gmail(&["a@x.example", "b@x.example"]);
        let filas = || b.vistos.borrow().len();
        b.sumar_tanda("a@x.example", false, tanda(1000, 50, true));
        b.sumar_tanda("b@x.example", false, tanda(1000, 10, false));
        b.pintar();
        assert_eq!(filas(), 60);
        assert_eq!(b.panel.get_sin_leer(), 140);
        // Otra tanda de la primera cuenta no repite nada
        b.sumar_tanda("a@x.example", true, tanda(950, 50, true));
        b.pintar();
        assert_eq!(filas(), 110);
        // Llegan dos y se archiva uno: al ponerse al dia no se pierde lo bajado
        let mut t = tanda(1002, 50, true);
        t.mails.remove(10);
        b.sumar_tanda("a@x.example", false, t);
        b.pintar();
        assert_eq!(filas(), 111);
        // Leer baja la cuenta, y el refresco no lo vuelve a poner como nuevo
        let id = b.vistos.borrow()[0].0;
        b.elegir(id);
        assert_eq!(b.panel.get_sin_leer(), 139);
        b.sumar_tanda("a@x.example", false, tanda(1002, 50, true));
        b.pintar();
        assert_eq!(b.panel.get_sin_leer(), 139);
        assert!(!b.mails.borrow().iter().find(|m| m.id == id).unwrap().nueva);
        // Lo que encuentra una busqueda no entra en la bandeja
        let antes = filas();
        let viejo = |n| {
            let mut t = tanda(n, 1, false);
            t.mails[0].en_bandeja = false;
            Ok(t)
        };
        let turno = b.busqueda.get();
        b.hallo(turno, "a@x.example", viejo(5));
        // Lo que contesta tarde, de otra busqueda, no cuenta
        b.hallo(turno.wrapping_sub(1), "a@x.example", viejo(6));
        b.pintar();
        assert_eq!(filas(), antes);
        b.panel.invoke_poner("/mail factura".into());
        b.pintar();
        assert_eq!(filas(), 1);
        // Sin permiso, pide entrar de nuevo; al desconectar se va todo lo suyo
        b.fallo("a@x.example", Fallo::Afuera);
        b.panel.invoke_poner("/mail".into());
        b.pintar();
        assert_eq!(b.panel.get_afuera(), "a");
        b.soltar("a@x.example");
        assert_eq!(filas(), 10);
        assert_eq!(b.panel.get_estado(), 0);
        b.soltar("b@x.example");
        assert_eq!((filas(), b.panel.get_estado()), (0, 1));
    }

    /// Los estados que solo hay con Gmail, dibujados: `cargo test dibuja_gmail -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_gmail() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let una = "marina.quiroga@x.example";
        let hojas: Vec<_> = [
            "entrar", "error", "esperar", "cargar", "leer", "afuera", "soltar",
        ]
        .into_iter()
        .map(|n| {
            let sin = ["entrar", "error", "esperar"].contains(&n);
            let b = de_gmail(if sin {
                &[]
            } else {
                &["marina.quiroga@x.example"]
            });
            b.panel.set_animar(false);
            match n {
                "error" => b
                    .panel
                    .set_entrar_error("You did not finish signing in".into()),
                "esperar" => b.entrando.set(true),
                "cargar" => b.casillas.borrow_mut()[0].trayendo = true,
                _ => {}
            }
            if ["leer", "afuera", "soltar"].contains(&n) {
                let ya = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                b.sumar_tanda(una, false, tanda(ya.as_secs() as i64 / 60, 50, true));
            }
            a_la_vista(&b, -30000);
            if n == "leer" {
                b.elegir(3);
                b.llego_entero(
                    3,
                    Cuerpo {
                        texto: "Hola,\n\nTe paso el resumen.".into(),
                        con_fotos: true,
                        adjuntos: vec!["Brief.pdf".into()],
                    },
                );
            }
            if n == "afuera" {
                b.fallo(una, Fallo::Afuera);
                b.pintar();
            }
            if n == "soltar" {
                b.ver_cuenta(una);
                b.preguntar_si_soltar();
            }
            (n, b)
        })
        .collect();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            for (n, b) in &hojas {
                let f = b.panel.window().take_snapshot().unwrap();
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/gmail-{n}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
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
            let b = nueva(crate::config::interna().medidas, None).unwrap();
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
        let b = nueva(crate::config::interna().medidas, None).unwrap();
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
                let b = nueva(crate::config::interna().medidas, None).unwrap();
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
        let b = nueva(crate::config::interna().medidas, None).unwrap();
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
