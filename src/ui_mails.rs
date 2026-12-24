//! /mail (CAE-150): el lanzador se agranda y queda una bandeja para leer y escribir (ui/panel-mails.slint).
//!
//! Con cuentas de Gmail (CAE-152 y CAE-154, `correo`): leer, archivar, borrar, contestar y escribir. Aparece solo si
//! esta PC tiene el registro de Google. Con `FERRARIA_MAILS=1`, los mails son inventados y no sale nada.

use crate::adjuntos::{self, Archivo};
use crate::ajustes;
use crate::buzon;
use crate::config::{Config, Medidas};
use crate::correo::{
    self, Adjunto, Carta, Correo, Cuerpo, Fallo, Llegado, Remitente, SinLeer, Tanda,
};
use crate::idioma::{corto, frase, tr, MESES};
use crate::lanzador::normal;
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::{
    ui_ajustes, ui_avisos, ui_buzon, ui_lanzador, ui_mini, ui_soltar, ventanas, ArchivoMail,
    CorreoMini, CuentaMail, FilaMail, PanelMails,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, SetForegroundWindow, GW_OWNER};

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
/// Lo que mide al abrirse sola, sin venir del lanzador.
const DE_CERO: f32 = 300.0;
/// Lo que queda a la vista un aviso con boton.
const ESPERA: Duration = Duration::from_secs(6);
const TODAS: &str = "all";
/// Cada cuanto se fija si llego algo, con la bandeja abierta.
const REFRESCO: Duration = Duration::from_secs(120);
/// Lo que espera despues de la ultima tecla para buscar en Gmail, y para traer el mail elegido con las flechas.
const PAUSA: Duration = Duration::from_millis(350);
const PAUSA_LEER: Duration = Duration::from_millis(120);
/// Lo que hay que mirar un mail para que quede leido: pasando de largo con las flechas, no.
const PAUSA_LEIDO: Duration = Duration::from_millis(1000);
/// Los relojes de Gmail y de aca pueden no estar iguales, en ms.
const MARGEN: i64 = 5 * 60_000;
/// Lo que espera para juntar en un solo aviso lo que llega a la vez a varias cuentas.
const JUNTAR: Duration = Duration::from_millis(1200);
/// Los que muestra la bandejita de la barra.
const EN_LA_BARRA: usize = 5;
/// Si se vuelve antes de esto de ver un adjunto, el mail sigue abierto (CAE-158).
const VUELTA: Duration = Duration::from_secs(10 * 60);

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
    /// Ni promocion ni social
    principal: bool,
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
    adjuntos: Vec<Adjunto>,
    texto: String,
    /// En la papelera: no se ve mas
    borrado: bool,
    /// Lo que hace falta para contestarlo (ver `correo::Cuerpo`)
    destinos: Vec<String>,
    responder_a: String,
    mensaje: String,
    referencias: String,
}

/// Lo que se le puede cambiar a un mail.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Estado {
    nueva: bool,
    en_bandeja: bool,
    borrado: bool,
}

impl Estado {
    /// Si esta entre los sin leer que cuenta Gmail
    fn cuenta(self) -> i32 {
        (self.nueva && self.en_bandeja && !self.borrado) as i32
    }
}

impl Mail {
    /// Si es de los que se muestran, segun lo elegido (CAE-155)
    fn toca(&self, solo_principal: bool) -> bool {
        self.principal || !solo_principal
    }

    fn estado(&self) -> Estado {
        Estado {
            nueva: self.nueva,
            en_bandeja: self.en_bandeja,
            borrado: self.borrado,
        }
    }
}

/// Lo que se hace con el mail abierto.
#[derive(Clone, Copy, PartialEq)]
enum Que {
    Archivar,
    Borrar,
    SinLeer,
}

/// Lo que hace el boton del aviso de abajo.
enum Pregunta {
    /// No mandar lo que esta por salir
    Envio,
    /// Volver los mails a como estaban
    Cambio(Vec<(i32, Estado)>),
    Soltar(String),
    Entrar(String),
    TodoLeido(Vec<String>),
    /// Abrir el que no salio
    Abrir,
    /// La carpeta donde se guardo un adjunto
    Mostrar(PathBuf),
}

type Trabajo = Box<dyn FnOnce(&Correo) + Send>;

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
    /// Se puede cambiar y mandar. false = entro cuando solo se leia (CAE-152)
    maneja: bool,
    /// Las direcciones desde las que manda. Vacio = todavia no se sabe: la suya
    remitentes: Vec<Remitente>,
    /// Los cambios que se hicieron aca y los que Gmail todavia no contesto: lo que se trajo en el medio es viejo
    cambios: u32,
    en_curso: u32,
    trayendo: bool,
    /// Cuando se trajo por ultima vez
    traida: Option<Instant>,
    /// Cuantas tandas se trajeron, con que se piden las que siguen y hasta que mail se llego
    tandas: u32,
    sigue: Option<String>,
    hasta: i64,
    /// Con el filtro de no leidos (CAE-176): si se estan trayendo y con que se piden los que siguen
    filtrando: bool,
    sigue_sin_leer: Option<String>,
    /// Con que eleccion se pidio lo que se esta trayendo (ver `Bandeja::vuelta`)
    vuelta: u32,
    /// Los sin leer que ya se conocen: los demas son nuevos. None = todavia no se miro
    vistas: Option<HashSet<String>>,
    /// Se le esta preguntando si llego algo, y cuando contesto por ultima vez (ms)
    mirando: bool,
    mirada: i64,
    /// Hasta donde se miro: si Gmail contesta lo mismo, no cambio nada
    historia: String,
}

impl Casilla {
    /// La direccion de esta cuenta a la que le escribieron, si es una desde la que tambien manda.
    fn alias_de(&self, destinos: &[String]) -> Option<&Remitente> {
        (destinos.iter()).find_map(|d| {
            let mut r = self.remitentes.iter();
            r.find(|r| r.correo.to_lowercase() == *d)
        })
    }

    /// Por que direccion llego.
    fn por_donde<'a>(&'a self, m: &'a Mail) -> &'a str {
        if let Some(r) = self.alias_de(&m.destinos) {
            return &r.correo;
        }
        match &m.destinos[..] {
            // Una que Gmail no tiene anotada como suya. Si se la mando a si mismo, vino en copia oculta
            [d] if *d != m.correo.to_lowercase() && *d != self.id.to_lowercase() => d,
            _ => &self.id,
        }
    }

    /// Un alias en poco lugar: lo de antes de la arroba o, si hay otro que empieza igual, lo de despues.
    fn corto<'a>(&self, alias: &'a str) -> &'a str {
        let (nombre, sitio) = alias.split_once('@').unwrap_or((alias, alias));
        let igual = |d: &str| d != alias && d.split('@').next() == Some(nombre);
        if igual(&self.id) || self.remitentes.iter().any(|r| igual(&r.correo)) {
            sitio
        } else {
            nombre
        }
    }
}

/// Lo que se esta escribiendo.
#[derive(Clone, Default, PartialEq, Debug)]
struct Borrador {
    desde: String,
    para: String,
    asunto: String,
    texto: String,
    /// El mail al que contesta; 0 = uno nuevo
    responde: i32,
    /// Los que lleva (CAE-158): se leen recien al mandarlo
    archivos: Vec<Archivo>,
}

const CUENTAS: [(&str, &str, &str); 4] = [
    ("ho", "Personal", "\u{e88a}"),
    ("pr", "Projects", "\u{e8f9}"),
    ("ou", "Club", "\u{e158}"),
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

/// Una o varias, separadas por comas. None = alguna esta mal.
fn direcciones(t: &str) -> Option<String> {
    let v: Vec<_> = (t.split([',', ';']).map(str::trim))
        .filter(|d| !d.is_empty())
        .collect();
    (!v.is_empty() && v.iter().all(|d| direccion(d))).then(|| v.join(", "))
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
        para: if m.responder_a.is_empty() {
            m.correo.clone()
        } else {
            m.responder_a.clone()
        },
        asunto,
        texto: frase("\n\n{} wrote:\n{}", &[&m.de, &citado.join("\n")]),
        responde: m.id,
        ..Default::default()
    }
}

struct Bandeja {
    panel: PanelMails,
    med: Medidas,
    /// None = de prueba
    correo: Option<Arc<Correo>>,
    casillas: RefCell<Vec<Casilla>>,
    /// Por donde salen los cambios, de a uno: deshacer no le puede ganar a lo que deshace
    obrero: Option<mpsc::Sender<Trabajo>>,
    /// Los que se leyeron aca en una cuenta que solo se lee: en Gmail siguen sin leer
    leidos: RefCell<HashSet<String>>,
    /// Lo que encontro Gmail con lo escrito, cuantas respuestas faltan y el numero de la busqueda
    hallados: RefCell<HashSet<String>>,
    buscando: Cell<u32>,
    busqueda: Cell<u32>,
    /// Se ven solo los no leidos (CAE-176). Queda asi hasta que se lo saque o se cierre Ferraria
    solo_nuevos: Cell<bool>,
    entrando: Cell<bool>,
    /// Lo que hace el boton del aviso
    pregunta: RefCell<Option<Pregunta>>,
    /// Donde se abrio, para volver ahi despues de entrar
    donde: Cell<Option<(Monitor, f32)>>,
    mons: Vec<Monitor>,
    /// Se entra desde los ajustes: se vuelve ahi
    de_ajustes: Cell<bool>,
    /// Si la bandeja es solo la principal, y cuantas veces se cambio: lo que se pidio antes no sirve
    principal: Cell<bool>,
    vuelta: Cell<u32>,
    /// Lo que llego con la bandeja cerrada, para avisarlo junto
    llegados: RefCell<Vec<i32>>,
    junta: slint::Timer,
    ronda: slint::Timer,
    pausa: slint::Timer,
    pausa_leer: slint::Timer,
    pausa_leido: slint::Timer,
    refresco: slint::Timer,
    mails: RefCell<Vec<Mail>>,
    /// Los que se ven, en orden: el id, donde empieza y lo que mide
    vistos: RefCell<Vec<(i32, f32, f32)>>,
    cuenta: RefCell<String>,
    elegido: Cell<i32>,
    /// Donde estaba el que se acaba de sacar: las flechas siguen desde ahi
    cerca: Cell<usize>,
    /// Un mail nuevo a medio escribir: vuelve con "Write"
    borrador: RefCell<Option<Borrador>>,
    /// Las respuestas a medio escribir, por mail: vuelven con "Reply"
    respuestas: RefCell<HashMap<i32, Borrador>>,
    /// A cual contesta lo que se esta escribiendo; 0 = es uno nuevo
    responde: Cell<i32>,
    /// Los archivos de lo que se esta escribiendo
    archivos: RefCell<Vec<Archivo>>,
    /// Los adjuntos que se estan bajando: de que mail y cual
    bajando: RefCell<HashSet<(i32, usize)>>,
    /// El mail que se dejo para ver un adjunto, y cuando
    vuelve: Cell<Option<(i32, Instant)>>,
    /// Lo que esta por salir, y lo que no salio
    mandando: RefCell<Option<Borrador>>,
    sin_salir: RefCell<Vec<Borrador>>,
    salida: slint::Timer,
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
    crate::ui_consola::ocultar();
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

// --- El sobre de la barra y los ajustes (CAE-155) ---

/// Lo que muestra el sobre: lo lee el hilo de `sistema`. Negativo = no hay sobre.
static SIN_LEER: AtomicI32 = AtomicI32::new(-1);
static AFUERA: AtomicBool = AtomicBool::new(false);

/// Cuantos hay sin leer y si alguna cuenta pide entrar. None = no va el sobre.
pub fn sobre() -> Option<(usize, bool)> {
    let n = usize::try_from(SIN_LEER.load(Ordering::Relaxed)).ok()?;
    Some((n, AFUERA.load(Ordering::Relaxed)))
}

/// Lo que muestra la bandejita.
pub struct Bandejita {
    pub sin_leer: i32,
    pub mails: Vec<CorreoMini>,
    /// La cuenta que pide entrar de nuevo
    pub afuera: String,
}

/// Una cuenta, para los ajustes.
pub struct Vista {
    pub id: String,
    pub nombre: String,
    pub icono: &'static str,
    pub afuera: bool,
    pub direcciones: Vec<Remitente>,
}

fn la_bandeja() -> Option<Rc<Bandeja>> {
    LA_BANDEJA.with_borrow(|b| b.clone())
}

/// Si esta PC puede tener mails.
pub fn hay() -> bool {
    LA_BANDEJA.with_borrow(|b| b.is_some())
}

pub fn bandejita() -> Option<Bandejita> {
    la_bandeja().map(|b| b.bandejita())
}

pub fn cuentas() -> Vec<Vista> {
    let Some(b) = la_bandeja() else {
        return Vec::new();
    };
    let c = b.casillas.borrow();
    (c.iter())
        .map(|c| Vista {
            id: c.id.clone(),
            nombre: c.nombre.clone(),
            icono: c.icono,
            afuera: c.afuera || (b.correo.is_some() && !c.maneja),
            direcciones: c.remitentes.clone(),
        })
        .collect()
}

/// Se esta esperando a que termine en el navegador.
pub fn entrando() -> bool {
    la_bandeja().is_some_and(|b| b.entrando.get())
}

/// Desde los ajustes; "" = una cuenta nueva.
pub fn entrar(cuenta: &str) {
    if let Some(b) = la_bandeja() {
        b.de_ajustes.set(true);
        b.entrar(cuenta);
    }
}

pub fn cancelar() {
    if let Some(c) = la_bandeja().and_then(|b| b.correo.clone()) {
        c.cancelar();
    }
}

pub fn desconectar(cuenta: &str) {
    if let Some(b) = la_bandeja() {
        b.soltar(cuenta);
    }
}

/// Cambio algo en los ajustes.
pub fn repasar() {
    if let Some(b) = la_bandeja() {
        b.repasar();
    }
}

/// Abre la bandeja en el monitor del mouse; con un mail, para leerlo.
pub fn mostrar(id: Option<i32>) {
    if let Some(b) = la_bandeja() {
        b.mostrar(id);
    }
}

pub fn archivar(id: i32) {
    if let Some(b) = la_bandeja() {
        b.archivar_uno(id);
    }
}

/// Empieza un mail con ese archivo, o lo suma al que se esta escribiendo (CAE-159).
pub fn mandar_archivo(ruta: PathBuf) {
    if let Some(b) = la_bandeja() {
        b.mostrar(None);
        b.teclado();
        b.sumar_archivos(&[ruta]);
    }
}

/// Uno solo, sin abrirlo (CAE-172).
pub fn uno_leido(id: i32) {
    if let Some(b) = la_bandeja() {
        b.leido(id);
        b.repintar();
    }
}

/// Todo lo de todas las cuentas.
pub fn todo_leido() {
    if let Some(b) = la_bandeja() {
        let v: Vec<_> = (b.casillas.borrow().iter()).map(|c| c.id.clone()).collect();
        let v: Vec<_> = v.into_iter().filter(|c| b.maneja(c)).collect();
        b.todo_leido(&v);
    }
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
        self.cerca.set(0);
        p.set_vista(0);
        p.set_aviso("".into());
        p.invoke_poner(escrito.into());
        self.pintar();
        p.invoke_lista_arriba();
        // Se cerro para ver un adjunto: sigue en ese mail
        if let Some((id, cuando)) = self.vuelve.take() {
            let esta = self.vistos.borrow().iter().find(|f| f.0 == id).copied();
            if let Some(f) = esta.filter(|_| cuando.elapsed() < VUELTA) {
                self.elegir(id);
                p.invoke_ver(f.1, f.2);
            }
        }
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
            } else if activa != 0
                && activa != monitores::ventana(ui_lanzador::TITULO)
                // Las de elegir un archivo son suyas
                && unsafe { GetWindow(activa as HWND, GW_OWNER) } as isize
                    != monitores::ventana(TITULO)
            {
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
        let solo = self.principal.get();
        let nuevas = |c: &Casilla| sin_leer_de(c, &mails, solo);
        let todas = CuentaMail {
            id: TODAS.into(),
            nombre: tr("All mail").into(),
            icono: "\u{e156}".into(),
            nuevas: casillas.iter().map(nuevas).sum(),
            ..Default::default()
        };
        let las = casillas.iter().map(|c| CuentaMail {
            id: c.id.as_str().into(),
            nombre: c.nombre.as_str().into(),
            icono: c.icono.into(),
            nuevas: nuevas(c),
            afuera: c.afuera,
            ..Default::default()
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
        let nuevos = self.solo_nuevos.get();
        p.set_solo_nuevos(nuevos);
        let va = |m: &Mail| {
            if m.borrado || (*cuenta != TODAS && *cuenta != m.cuenta) {
                return false;
            }
            // El abierto sigue en la lista aunque ya este leido: si no, se iria de abajo del mouse
            if nuevos && !m.nueva && m.id != self.elegido.get() {
                return false;
            }
            if palabras.is_empty() {
                let llega = nuevos || m.cuando >= hasta.unwrap_or(0);
                return m.en_bandeja && m.toca(solo) && llega;
            }
            hallados.contains(&m.clave)
                || normal(&format!("{} {} {}", m.de, m.asunto, m.resumen)).contains(&palabras)
        };
        let (mut filas, mut vistos, mut y, mut dia) = (Vec::new(), Vec::new(), 0.0, "");
        for m in mails.iter().filter(|m| va(m)) {
            let otro = m.dia != dia;
            dia = m.dia;
            let alto = ALTO_FILA + if otro { ALTO_DIA } else { 0.0 };
            // El alias por el que llego o, si hay mas de una cuenta a la vista, de cual es
            let de_cual = casillas.iter().find(|c| c.id == m.cuenta).map(|c| {
                let por = c.por_donde(m);
                if por != c.id {
                    c.corto(por)
                } else if *cuenta == TODAS && casillas.len() > 1 {
                    &c.nombre
                } else {
                    ""
                }
            });
            filas.push(FilaMail {
                id: m.id,
                dia: if otro { tr(dia).into() } else { "".into() },
                de: m.de.as_str().into(),
                asunto: m.asunto.as_str().into(),
                hora: m.hora.as_str().into(),
                cuenta: de_cual.unwrap_or_default().into(),
                nueva: m.nueva,
                pos: y,
                alto,
            });
            vistos.push((m.id, y, alto));
            y += alto;
        }
        let trayendo = (casillas.iter().filter(visible)).any(|c| c.trayendo || c.filtrando);
        let (icono, titulo, detalle) = match () {
            _ if !palabras.is_empty() && self.buscando.get() > 0 => {
                ("\u{e8b6}", tr("Searching"), tr("In all your Gmail"))
            }
            _ if !palabras.is_empty() => (
                "\u{e8b6}",
                tr("Nothing matches"),
                // Lo que no se bajo lo busca Gmail, y a los programas no les contesta por media palabra
                if self.correo.is_some() {
                    tr("Gmail needs the whole word")
                } else {
                    tr("Try the sender or a word of the subject")
                },
            ),
            _ if trayendo => ("\u{e627}", tr("Loading your mail"), ""),
            _ if nuevos => ("\u{e877}", tr("Nothing unread"), ""),
            _ => ("\u{e156}", tr("Nothing here"), ""),
        };
        p.set_trayendo(trayendo);
        p.set_nada_icono(icono.into());
        p.set_nada_titulo(tr(titulo).into());
        p.set_nada_detalle(detalle.into());
        p.set_largo(y);
        p.set_filas(modelo(filas));
        p.set_elegido(self.elegido.get());
        // Si queda leido a mano, el boton lo marca; si no, solo lo deja sin leer
        let abierto = mails.iter().find(|m| m.id == self.elegido.get());
        let a_mano = ajustes::de_mails(|o| o.leido) == 2;
        p.set_por_leer(a_mano && abierto.is_some_and(|m| m.nueva));
        *self.vistos.borrow_mut() = vistos;
        drop((mails, cuenta, casillas, hallados));
        self.al_sobre();
    }

    fn elegir(self: &Rc<Self>, id: i32) {
        self.guardar_borrador();
        {
            let mails = self.mails.borrow();
            let Some(m) = mails.iter().find(|m| m.id == id) else {
                return;
            };
            let p = &self.panel;
            p.set_de(m.de.as_str().into());
            p.set_inicial(m.de.chars().take(1).collect::<String>().into());
            p.set_correo(m.correo.as_str().into());
            p.set_asunto(m.asunto.as_str().into());
            p.set_cuando(
                match m.dia {
                    "Today" => m.hora.clone(),
                    d => format!("{}, {}", tr(d), m.hora),
                }
                .into(),
            );
            let casillas = self.casillas.borrow();
            let c = casillas.iter().find(|c| c.id == m.cuenta);
            // En la prueba las cuentas no tienen direccion
            let para = c.map_or("", |c| match self.correo {
                Some(_) => c.por_donde(m),
                None => &c.nombre,
            });
            p.set_para(para.into());
            // Mientras llega entero, como empieza
            let texto = if m.entero { &m.texto } else { &m.resumen };
            p.set_texto(texto.as_str().into());
            p.set_con_diseno(m.con_diseno);
            self.pintar_adjuntos(m);
            p.set_vista(1);
            p.invoke_lectura_arriba();
        }
        self.elegido.set(id);
        self.pausa_leido.stop();
        let cuando = ajustes::de_mails(|o| o.leido);
        if cuando == 0 || (cuando == 1 && self.correo.is_none()) {
            self.leido(id);
        }
        self.pintar();
        self.traer_entero(id);
        if cuando != 1 {
            return;
        }
        let yo = self.clone();
        let una = slint::TimerMode::SingleShot;
        self.pausa_leido.start(una, PAUSA_LEIDO, move || {
            if yo.elegido.get() == id && yo.panel.get_abierto() {
                yo.leido(id);
                yo.pintar();
            }
        });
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
                None => (self.cerca.get() as i32 - (d < 0) as i32).clamp(0, ultimo),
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
            self.responder();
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
        self.cerca.set(0);
        *self.cuenta.borrow_mut() = id.into();
        self.pintar();
        self.panel.invoke_lista_arriba();
        self.panel.invoke_enfocar();
    }

    /// Desde donde se puede mandar: con que se guarda y como se ve. En Gmail, "la cuenta la-direccion".
    fn remitentes(&self) -> Vec<(String, String)> {
        let casillas = self.casillas.borrow();
        if self.correo.is_none() {
            let una = |c: &Casilla| (c.id.clone(), c.nombre.clone());
            return casillas.iter().map(una).collect();
        }
        let mut v = Vec::new();
        for c in casillas.iter().filter(|c| c.maneja && !c.afuera) {
            if c.remitentes.is_empty() {
                v.push((format!("{0} {0}", c.id), c.id.clone()));
            }
            for r in &c.remitentes {
                v.push((format!("{} {}", c.id, r.correo), r.correo.clone()));
            }
        }
        v
    }

    /// Desde donde sale lo que se escribe.
    fn poner_desde(&self, id: &str) {
        let las = self.remitentes();
        let r = las.iter().find(|r| r.0 == id);
        self.panel.set_w_desde(id.into());
        self.panel
            .set_w_desde_nombre(r.map_or(tr("Choose an address"), |r| r.1.as_str()).into());
    }

    fn maneja(&self, cuenta: &str) -> bool {
        let c = self.casillas.borrow();
        self.correo.is_none() || c.iter().any(|c| c.id == cuenta && c.maneja && !c.afuera)
    }

    fn pedir_permiso(self: &Rc<Self>, cuenta: &str) {
        let t = frase("Sign in again to manage {}", &[&self.nombre(cuenta)]);
        self.preguntar(&t, "Sign in", Pregunta::Entrar(cuenta.into()));
    }

    fn abrir_hoja(&self, b: &Borrador) {
        let p = &self.panel;
        let desde = self.remitentes().into_iter();
        p.set_desde(modelo(
            desde
                .map(|(id, nombre)| CuentaMail {
                    // Si es un alias, de que cuenta
                    detalle: match id.split_once(' ') {
                        Some((c, d)) if c != d => c.into(),
                        _ => "".into(),
                    },
                    id: id.into(),
                    nombre: nombre.into(),
                    ..Default::default()
                })
                .collect(),
        ));
        self.poner_desde(&b.desde);
        p.set_w_para(b.para.as_str().into());
        p.set_w_asunto(b.asunto.as_str().into());
        p.set_w_texto(b.texto.as_str().into());
        p.set_w_error("".into());
        *self.archivos.borrow_mut() = b.archivos.clone();
        self.pintar_archivos();
        self.responde.set(b.responde);
        p.set_vista(2);
        if b.responde == 0 {
            p.invoke_enfocar_para();
        } else {
            p.invoke_enfocar_texto();
        }
    }

    fn en_la_hoja(&self) -> Borrador {
        let p = &self.panel;
        Borrador {
            desde: p.get_w_desde().into(),
            para: p.get_w_para().into(),
            asunto: p.get_w_asunto().into(),
            texto: p.get_w_texto().into(),
            responde: self.responde.get(),
            archivos: self.archivos.borrow().clone(),
        }
    }

    fn nuevo(self: &Rc<Self>) {
        if self.panel.get_vista() == 2 && self.responde.get() == 0 {
            return self.panel.invoke_enfocar_para();
        }
        let las = self.remitentes();
        let cuenta = self.cuenta.borrow().clone();
        let suya =
            |r: &&(String, String)| cuenta == TODAS || r.0.split(' ').next() == Some(&cuenta);
        // La que se eligio para esa cuenta (CAE-155); si no, la primera
        let elegida = las.iter().find(suya).and_then(|r| {
            let cuenta = r.0.split(' ').next()?;
            let d = ajustes::de_mails(|o| Some(o.cuenta(cuenta)?.desde.clone()))?;
            let id = format!("{cuenta} {d}");
            las.iter().any(|r| r.0 == id).then_some(id)
        });
        let primera = || las.iter().find(suya).map(|r| r.0.clone());
        let Some(desde) = elegida.or_else(primera) else {
            // Ninguna de las que se ven puede mandar
            let c = self.a_mano();
            if let Some(c) = c.first() {
                self.pedir_permiso(c);
            }
            return;
        };
        self.guardar_borrador();
        let b = self.borrador.borrow().clone();
        self.abrir_hoja(&b.unwrap_or_else(|| Borrador {
            texto: buzon::con_firma("", "", "", &firma(&desde)),
            desde,
            ..Default::default()
        }));
    }

    fn responder(self: &Rc<Self>) {
        let id = self.elegido.get();
        let guardada = self.respuestas.borrow().get(&id).cloned();
        let mails = self.mails.borrow();
        let Some(m) = mails.iter().find(|m| m.id == id) else {
            return;
        };
        if !self.maneja(&m.cuenta) {
            let c = m.cuenta.clone();
            drop(mails);
            return self.pedir_permiso(&c);
        }
        if !m.entero {
            return self.decir("Still loading this mail", Duration::from_secs(3));
        }
        let b = guardada.unwrap_or_else(|| {
            let mut b = respuesta(m);
            if self.correo.is_some() {
                // Desde la direccion a la que le escribieron; si no se sabe, la que usa siempre esa cuenta
                let casillas = self.casillas.borrow();
                if let Some(c) = casillas.iter().find(|c| c.id == m.cuenta) {
                    let r = c.alias_de(&m.destinos).or(c.remitentes.first());
                    b.desde = format!("{} {}", c.id, r.map_or(&c.id, |r| &r.correo));
                }
                if ajustes::de_mails(|o| o.firma_al_responder) {
                    b.texto = buzon::con_firma(&b.texto, &b.texto, "", &firma(&b.desde));
                }
            }
            b
        });
        drop(mails);
        self.abrir_hoja(&b);
    }

    /// Lo que se estaba escribiendo queda para despues.
    fn guardar_borrador(&self) {
        if self.panel.get_vista() != 2 {
            return;
        }
        let b = self.en_la_hoja();
        if b.responde != 0 {
            self.respuestas.borrow_mut().insert(b.responde, b);
            return;
        }
        // La firma sola no es algo escrito
        let texto = b.texto.trim() != firma(&b.desde).trim();
        let algo = texto || !b.para.is_empty() || !b.asunto.is_empty() || !b.archivos.is_empty();
        *self.borrador.borrow_mut() = algo.then_some(b);
    }

    fn olvidar_borrador(&self) {
        match self.responde.get() {
            0 => *self.borrador.borrow_mut() = None,
            id => {
                self.respuestas.borrow_mut().remove(&id);
            }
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
        let mut b = self.en_la_hoja();
        let Some(para) = direcciones(&b.para) else {
            self.panel.set_w_error(tr("Check the address").into());
            return self.panel.invoke_enfocar_para();
        };
        b.para = para;
        let las = self.remitentes();
        let Some(desde) = las.iter().find(|r| r.0 == b.desde).map(|r| &r.1) else {
            // Se desconecto mientras se escribia
            return self.decir("Choose who sends it", Duration::from_secs(4));
        };
        let texto = frase("Sending from {}", &[&desde]);
        let espera = espera_al_mandar();
        // Si habia otro esperando, ese ya no se deshace
        self.despachar();
        *self.mandando.borrow_mut() = Some(b);
        self.olvidar_borrador();
        self.volver();
        self.preguntar(&texto, "Undo", Pregunta::Envio);
        // ponytail: si Ferraria se cierra en estos segundos, no sale. Para cubrirlo, un borrador en Gmail
        let yo = self.clone();
        let una = slint::TimerMode::SingleShot;
        self.salida.start(una, espera, move || yo.despachar());
    }

    /// Lo que estaba esperando sale ahora.
    fn despachar(self: &Rc<Self>) {
        self.salida.stop();
        let Some(b) = self.mandando.borrow_mut().take() else {
            return;
        };
        // De prueba no sale nada
        let Some((cuenta, carta)) = self.carta(&b) else {
            return;
        };
        let a = cuenta.clone();
        self.aparte(
            move |c| c.mandar(&cuenta, &carta),
            move |yo, r| yo.salio(&a, b, r),
        );
    }

    /// De que cuenta sale y como. None en la prueba.
    fn carta(&self, b: &Borrador) -> Option<(String, Carta)> {
        self.correo.as_ref()?;
        let (cuenta, correo) = b.desde.split_once(' ')?;
        let casillas = self.casillas.borrow();
        let de = (casillas.iter().find(|c| c.id == cuenta))
            .and_then(|c| c.remitentes.iter().find(|r| r.correo == correo));
        let mut c = Carta {
            de: de.cloned().unwrap_or_else(|| Remitente {
                correo: correo.into(),
                ..Default::default()
            }),
            para: b.para.clone(),
            asunto: b.asunto.clone(),
            texto: b.texto.clone(),
            archivos: b.archivos.clone(),
            ..Default::default()
        };
        if let Some(m) = self.mails.borrow().iter().find(|m| m.id == b.responde) {
            c.mensaje = m.mensaje.clone();
            c.referencias = m.referencias.clone();
            // La conversacion es de la cuenta que lo recibio
            if m.cuenta == cuenta {
                c.hilo = m.hilo.clone();
            }
        }
        Some((cuenta.into(), c))
    }

    fn salio(self: &Rc<Self>, cuenta: &str, b: Borrador, r: Result<(), Fallo>) {
        let f = match r {
            Ok(()) => {
                if self.panel.get_abierto() {
                    self.decir("Sent", Duration::from_secs(3));
                }
                return;
            }
            Err(f) => f,
        };
        let t = match f {
            // Pudo haber llegado y cortarse la respuesta: que mire antes de mandarlo dos veces
            Fallo::SinRed => tr("No connection. Check Sent before trying again").to_string(),
            // Los programas, tambien adentro de un zip, no los deja pasar
            Fallo::Otro(n) if !b.archivos.is_empty() => {
                frase("Gmail did not accept the mail or its files ({})", &[&n])
            }
            Fallo::Otro(n) => frase("Gmail did not send the mail ({})", &[&n]),
            Fallo::SinArchivo => tr("Not sent: a file was moved or cannot be read").into(),
            Fallo::Apurado => tr("Gmail did not send it: too many requests").into(),
            _ => tr("Not sent: sign in again first").into(),
        };
        self.anotar_afuera(cuenta, f);
        self.sin_salir.borrow_mut().push(b);
        if self.panel.get_abierto() {
            self.pintar();
            self.preguntar(&t, "Open", Pregunta::Abrir);
        } else {
            ui_avisos::avisar(
                "\u{e158}",
                "Your mail was not sent",
                &t,
                ui_avisos::Tipo::Alerta,
            );
        }
    }

    /// El boton del aviso.
    fn deshacer(self: &Rc<Self>) {
        self.panel.set_aviso("".into());
        let Some(p) = self.pregunta.borrow_mut().take() else {
            return;
        };
        match p {
            Pregunta::Envio => {
                self.salida.stop();
                let b = self.mandando.borrow_mut().take();
                if let Some(b) = b {
                    self.reabrir(&b);
                }
            }
            Pregunta::Cambio(antes) => {
                self.aplicar(&antes);
                self.pintar();
            }
            Pregunta::Soltar(c) => self.soltar(&c),
            Pregunta::Entrar(c) => self.entrar(&c),
            Pregunta::TodoLeido(v) => self.todo_leido(&v),
            Pregunta::Abrir => {
                let b = self.sin_salir.borrow_mut().pop();
                if let Some(b) = b {
                    self.reabrir(&b);
                }
            }
            Pregunta::Mostrar(r) => {
                self.cerrar(false);
                crate::sistema::mostrar_en_su_carpeta(&r.to_string_lossy());
            }
        }
    }

    /// Vuelve a la hoja algo que ya se habia mandado.
    fn reabrir(&self, b: &Borrador) {
        self.guardar_borrador();
        self.abrir_hoja(b);
    }

    fn decir(self: &Rc<Self>, t: &str, cuanto: Duration) {
        self.panel.set_aviso(tr(t).into());
        self.panel.set_aviso_deshacer(false);
        *self.pregunta.borrow_mut() = None;
        let yo = self.clone();
        self.aviso
            .start(slint::TimerMode::SingleShot, cuanto, move || {
                yo.panel.set_aviso("".into());
                *yo.pregunta.borrow_mut() = None;
            });
    }

    /// Un aviso con boton. Si nadie lo toca, se va solo.
    fn preguntar(self: &Rc<Self>, t: &str, boton: &str, p: Pregunta) {
        // Lo que no salio espera mas: es lo unico que se puede perder
        let cuanto = match p {
            Pregunta::Abrir => Duration::from_secs(30),
            Pregunta::Envio => espera_al_mandar(),
            _ => ESPERA,
        };
        self.decir(t, cuanto);
        self.panel.set_aviso_boton(tr(boton).into());
        self.panel.set_aviso_deshacer(true);
        *self.pregunta.borrow_mut() = Some(p);
    }

    fn descartar(&self) {
        self.olvidar_borrador();
        self.volver();
    }

    // --- Cambiar mails (CAE-154) ---

    /// Archivar, borrar o dejar sin leer el que esta abierto.
    fn hacer(self: &Rc<Self>, que: Que) {
        let id = self.elegido.get();
        if self.panel.get_vista() != 1 {
            return;
        }
        // Con lo leido a mano, el mismo boton lo marca y sigue abierto
        if que == Que::SinLeer && self.panel.get_por_leer() {
            self.leido(id);
            return self.pintar();
        }
        let v = self.mails.borrow();
        let Some((cuenta, antes)) =
            (v.iter().find(|m| m.id == id)).map(|m| (m.cuenta.clone(), m.estado()))
        else {
            return;
        };
        drop(v);
        if !self.maneja(&cuenta) {
            return self.pedir_permiso(&cuenta);
        }
        if que == Que::Archivar && !antes.en_bandeja {
            return self.decir("It is already archived", Duration::from_secs(3));
        }
        let mut e = antes;
        match que {
            Que::Archivar => e.en_bandeja = false,
            Que::Borrar => (e.en_bandeja, e.borrado) = (false, true),
            Que::SinLeer => e.nueva = true,
        }
        let donde = self.vistos.borrow().iter().position(|f| f.0 == id);
        self.cerca.set(donde.unwrap_or(0));
        self.elegido.set(0);
        self.panel.set_vista(0);
        self.aplicar(&[(id, e)]);
        self.pintar();
        self.panel.invoke_enfocar();
        let t = match que {
            Que::Archivar => "Archived",
            Que::Borrar => "Moved to Trash",
            Que::SinLeer => return,
        };
        self.preguntar(t, "Undo", Pregunta::Cambio(vec![(id, antes)]));
    }

    /// Lo que se abrio queda leido.
    fn leido(self: &Rc<Self>, id: i32) {
        let v = self.mails.borrow();
        let Some(m) = v.iter().find(|m| m.id == id && m.nueva) else {
            return;
        };
        let e = Estado {
            nueva: false,
            ..m.estado()
        };
        let maneja = self.maneja(&m.cuenta);
        if !maneja {
            self.leidos.borrow_mut().insert(m.clave.clone());
        }
        drop(v);
        if maneja {
            self.aplicar(&[(id, e)]);
        } else {
            self.poner(id, e);
        }
    }

    /// Lo cambia aca, con la cuenta de los sin leer. Devuelve como estaba.
    fn poner(&self, id: i32, e: Estado) -> Option<Estado> {
        let mut v = self.mails.borrow_mut();
        let m = v.iter_mut().find(|m| m.id == id)?;
        let antes = m.estado();
        (m.nueva, m.en_bandeja, m.borrado) = (e.nueva, e.en_bandeja, e.borrado);
        let toca = m.toca(self.principal.get());
        let mut c = self.casillas.borrow_mut();
        if let Some(c) = c.iter_mut().find(|c| c.id == m.cuenta) {
            c.cambios += 1;
            if let Some(n) = c.nuevas.as_mut().filter(|_| toca) {
                *n = (*n + e.cuenta() - antes.cuenta()).max(0);
            }
        }
        Some(antes)
    }

    /// Los deja asi aca, y en Gmail. Si Gmail no puede, vuelven a como estaban.
    fn aplicar(self: &Rc<Self>, cambios: &[(i32, Estado)]) {
        // Los que cambian lo mismo en la misma cuenta van en un solo pedido
        type Grupo = (Vec<String>, Vec<(i32, Estado)>);
        let mut grupos: BTreeMap<(String, Vec<&str>, Vec<&str>), Grupo> = BTreeMap::new();
        for (id, e) in cambios {
            let Some(antes) = self.poner(*id, *e) else {
                continue;
            };
            let marcas = [
                ("UNREAD", antes.nueva, e.nueva),
                ("INBOX", antes.en_bandeja, e.en_bandeja),
                ("TRASH", antes.borrado, e.borrado),
            ];
            let las = |ahora: bool| {
                let v = marcas.iter().filter(|m| m.1 != m.2 && m.2 == ahora);
                v.map(|m| m.0).collect::<Vec<_>>()
            };
            let v = self.mails.borrow();
            let Some(m) = v.iter().find(|m| m.id == *id && antes != *e) else {
                continue;
            };
            let g = grupos
                .entry((m.cuenta.clone(), las(true), las(false)))
                .or_default();
            g.0.push(m.clave.clone());
            g.1.push((*id, antes));
        }
        for ((cuenta, pone, saca), (claves, antes)) in grupos {
            let c = cuenta.clone();
            self.en_orden(
                &cuenta,
                move |g| g.marcar(&c, &claves, &pone, &saca),
                move |yo| {
                    for (id, e) in antes {
                        yo.poner(id, e);
                    }
                },
            );
        }
    }

    /// Un cambio en Gmail, despues de los que ya estaban. Si falla, `mal` vuelve atras lo de aca.
    fn en_orden(
        &self,
        cuenta: &str,
        que: impl FnOnce(&Correo) -> Result<(), Fallo> + Send + 'static,
        mal: impl FnOnce(&Rc<Self>) + Send + 'static,
    ) {
        let Some(o) = &self.obrero else { return };
        let suma = |b: &Self, cuenta: &str, n: i32| {
            let mut c = b.casillas.borrow_mut();
            if let Some(c) = c.iter_mut().find(|c| c.id == cuenta) {
                c.en_curso = c.en_curso.saturating_add_signed(n);
                c.cambios += 1;
            }
        };
        suma(self, cuenta, 1);
        let cuenta = cuenta.to_string();
        let _ = o.send(Box::new(move |c| {
            let r = que(c);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(b) = LA_BANDEJA.with_borrow(|b| b.clone()) else {
                    return;
                };
                suma(&b, &cuenta, -1);
                if let Err(f) = r {
                    mal(&b);
                    b.fallo(&cuenta, f);
                    b.repintar();
                }
            });
        }));
    }

    fn preguntar_todo_leido(self: &Rc<Self>) {
        let v: Vec<_> = {
            let cual = self.cuenta.borrow();
            let c = self.casillas.borrow();
            (c.iter())
                .filter(|c| *cual == TODAS || *cual == c.id)
                .map(|c| c.id.clone())
                .collect()
        };
        let (si, no): (Vec<_>, Vec<_>) = v.into_iter().partition(|c| self.maneja(c));
        if si.is_empty() {
            if let Some(c) = no.first() {
                self.pedir_permiso(c);
            }
            return;
        }
        let cuantos: i32 = (self.casillas.borrow().iter())
            .filter(|c| si.contains(&c.id))
            .map(|c| c.nuevas.unwrap_or(0))
            .sum();
        let t = match cuantos {
            0 => tr("Mark everything as read?").into(),
            n => frase("Mark {} as read? This has no undo", &[&n]),
        };
        self.preguntar(&t, "Mark read", Pregunta::TodoLeido(si));
    }

    fn todo_leido(self: &Rc<Self>, cuentas: &[String]) {
        let solo = self.principal.get();
        for cuenta in cuentas {
            let ids: Vec<_> = (self.mails.borrow().iter())
                .filter(|m| m.cuenta == *cuenta && m.estado().cuenta() == 1 && m.toca(solo))
                .map(|m| (m.id, m.estado()))
                .collect();
            for (id, e) in &ids {
                let e = Estado { nueva: false, ..*e };
                self.poner(*id, e);
            }
            let mut habia = None;
            if let Some(c) = (self.casillas.borrow_mut().iter_mut()).find(|c| c.id == *cuenta) {
                habia = c.nuevas;
                c.nuevas = habia.map(|_| 0);
            }
            let (c, a) = (cuenta.clone(), cuenta.clone());
            self.en_orden(
                cuenta,
                move |g| g.todo_leido(&c, solo),
                move |yo| {
                    for (id, e) in ids {
                        yo.poner(id, e);
                    }
                    let mut c = yo.casillas.borrow_mut();
                    if let Some(c) = c.iter_mut().find(|c| c.id == a) {
                        c.nuevas = habia;
                    }
                },
            );
        }
        self.pintar();
    }

    /// Lo escrito cambio; si dejo de ser "/mail", vuelve el lanzador con eso.
    fn buscar(self: &Rc<Self>, t: &str) {
        if buscado(t).is_some() {
            self.cerca.set(0);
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
        if self.solo_nuevos.get() {
            self.traer_no_leidos(false);
        }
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
        let (pagina, desde) = {
            let mut c = self.casillas.borrow_mut();
            let Some(c) = c.iter_mut().find(|c| c.id == cuenta) else {
                return;
            };
            if c.trayendo || (mas && c.sigue.is_none()) {
                return;
            }
            c.trayendo = true;
            c.vuelta = self.vuelta.get();
            (c.sigue.clone().filter(|_| mas), c.cambios)
        };
        self.repintar();
        let (de, a) = (cuenta.to_string(), cuenta.to_string());
        let solo = self.principal.get();
        self.aparte(
            move |c| c.bandeja(&de, solo, pagina.as_deref()),
            move |yo, r| yo.llego(&a, mas, desde, r),
        );
    }

    /// `desde`: los cambios que habia cuando se pidio.
    fn llego(self: &Rc<Self>, cuenta: &str, mas: bool, desde: u32, r: Result<Tanda, Fallo>) {
        let viejo = {
            let mut c = self.casillas.borrow_mut();
            let Some(c) = c.iter_mut().find(|c| c.id == cuenta) else {
                // Se desconecto mientras tanto
                return;
            };
            c.trayendo = false;
            // Se cambio que muestra la bandeja mientras venia: esto es de la otra
            if c.vuelta != self.vuelta.get() {
                None
            } else {
                let cambio = c.cambios != desde || c.en_curso > 0;
                Some(!mas && c.tandas > 0 && cambio)
            }
        };
        let Some(viejo) = viejo else {
            return self.traer(cuenta, false);
        };
        if r.is_ok() {
            self.saber_remitentes(cuenta);
        }
        match r {
            // Desharia lo que se acaba de cambiar aca: la proxima
            Ok(_) if viejo => {}
            Ok(t) => self.sumar_tanda(cuenta, mas, t),
            Err(f) => self.fallo(cuenta, f),
        }
        self.repintar();
    }

    /// Las direcciones desde las que manda, si todavia no se saben.
    fn saber_remitentes(&self, cuenta: &str) {
        let c = self.casillas.borrow();
        if !(c.iter()).any(|c| c.id == cuenta && c.remitentes.is_empty()) {
            return;
        }
        drop(c);
        let (de, a) = (cuenta.to_string(), cuenta.to_string());
        self.aparte(
            move |c| c.remitentes(&de),
            move |yo, r| {
                let mut casillas = yo.casillas.borrow_mut();
                // Si no se pudo saber, queda la suya y se prueba la proxima vez
                if let (Some(c), Ok(r)) = (casillas.iter_mut().find(|c| c.id == a), r) {
                    c.remitentes = r;
                }
                drop(casillas);
                yo.repintar();
                ui_ajustes::repasar();
            },
        );
    }

    /// Lo que llega con la bandeja cerrada se ve al abrirla y, mientras, en el sobre de la barra.
    fn repintar(&self) {
        if self.panel.get_abierto() {
            self.pintar();
        } else {
            self.al_sobre();
        }
    }

    // --- Con la bandeja cerrada (CAE-155) ---

    /// Lo elegido en los ajustes: nombres, iconos y orden de las cuentas, que muestra y cada cuanto mira.
    fn repasar(self: &Rc<Self>) {
        let o = ajustes::mails();
        {
            let mut v = self.casillas.borrow_mut();
            for c in v.iter_mut().filter(|_| self.correo.is_some()) {
                (c.nombre, c.icono) = como_se_ve(&c.id, &o);
            }
            let lugar = |c: &Casilla| o.cuentas.iter().position(|d| d.correo == c.id);
            // Las que no se acomodaron, al final como estaban
            v.sort_by_key(|c| lugar(c).unwrap_or(usize::MAX));
            if self.principal.replace(o.principal) != o.principal {
                self.vuelta.set(self.vuelta.get() + 1);
                for c in v.iter_mut().filter(|_| self.correo.is_some()) {
                    (c.tandas, c.sigue, c.hasta) = (0, None, 0);
                    (c.traida, c.nuevas, c.vistas) = (None, None, None);
                    c.historia.clear();
                    c.sigue_sin_leer = None;
                    c.cambios += 1;
                }
                // Quedan los que siguen: vuelven a entrar cuando Gmail dice cuales son
                for m in self.mails.borrow_mut().iter_mut() {
                    m.en_bandeja &= self.correo.is_none();
                }
            }
        }
        let yo = self.clone();
        let cada = Duration::from_secs(60 * o.cada.clamp(1, 60));
        self.ronda
            .start(slint::TimerMode::Repeated, cada, move || yo.mirar());
        self.repintar();
        if self.panel.get_abierto() {
            self.traer_nuevos();
        } else {
            self.mirar();
        }
    }

    /// Les pregunta a las cuentas si llego algo. Con la bandeja abierta no hace falta: ella se pone al dia.
    fn mirar(self: &Rc<Self>) {
        let quiere = ajustes::de_mails(|o| o.sobre || o.avisa);
        if self.correo.is_none() || !quiere || self.panel.get_abierto() {
            return;
        }
        let mut v = Vec::new();
        for c in self.casillas.borrow_mut().iter_mut() {
            if !c.afuera && !c.mirando && !c.trayendo && c.en_curso == 0 {
                c.mirando = true;
                v.push((c.id.clone(), c.cambios, c.historia.clone()));
            }
        }
        let (solo, pedida) = (self.principal.get(), ahora());
        for (cuenta, desde, historia) in v {
            let conocidos: HashSet<String> = (self.mails.borrow().iter())
                .filter(|m| m.cuenta == cuenta)
                .map(|m| m.clave.clone())
                .collect();
            let a = cuenta.clone();
            self.aparte(
                move |c| c.sin_leer(&cuenta, solo, &conocidos, &historia),
                move |yo, r| yo.miro(&a, desde, pedida, r),
            );
        }
    }

    /// `desde`: los cambios que habia cuando se pregunto; `pedida`: cuando.
    fn miro(
        self: &Rc<Self>,
        cuenta: &str,
        desde: u32,
        pedida: i64,
        r: Result<Option<SinLeer>, Fallo>,
    ) {
        let (antes, mirada) = {
            let mut c = self.casillas.borrow_mut();
            let Some(c) = c.iter_mut().find(|c| c.id == cuenta) else {
                return;
            };
            c.mirando = false;
            // Se cambio algo en el medio: esto es de antes. La proxima
            if c.cambios != desde || c.en_curso > 0 {
                return;
            }
            (c.vistas.clone(), c.mirada)
        };
        let s = match r {
            Ok(Some(s)) => s,
            Ok(None) => {
                if let Some(c) = (self.casillas.borrow_mut().iter_mut()).find(|c| c.id == cuenta) {
                    c.mirada = pedida;
                }
                return;
            }
            // Sin conexion no se dice nada: con la bandeja cerrada no hay a quien, y se vuelve a probar solo
            Err(f) => {
                self.anotar_afuera(cuenta, f);
                return self.repintar();
            }
        };
        self.saber_remitentes(cuenta);
        self.sumar(cuenta, s.mails, true);
        let claves: HashSet<String> = s.claves.into_iter().collect();
        let leidos = self.leidos.borrow().intersection(&claves).count() as i32;
        let solo = self.principal.get();
        for m in (self.mails.borrow_mut().iter_mut()).filter(|m| m.cuenta == cuenta) {
            if claves.contains(&m.clave) {
                m.nueva = !self.leidos.borrow().contains(&m.clave);
                (m.en_bandeja, m.borrado) = (true, false);
            } else if s.todas && m.en_bandeja && m.toca(solo) {
                // Se leyo en otro lado
                m.nueva = false;
            }
        }
        if let Some(c) = (self.casillas.borrow_mut().iter_mut()).find(|c| c.id == cuenta) {
            c.nuevas = Some((s.cuantos - leidos).max(0));
            (c.mirada, c.historia) = (pedida, s.historia);
            c.vistas
                .get_or_insert_default()
                .extend(claves.iter().cloned());
        }
        // La primera vez no hay con que comparar. Uno viejo que se dejo sin leer no es nuevo
        if let Some(antes) = antes {
            let avisa = ajustes::de_mails(|o| {
                let callada = o.cuenta(cuenta).is_some_and(|c| c.callada);
                (o.avisa && !callada).then_some(o.avisa_todo)
            });
            if let Some(todo) = avisa {
                let v = self.mails.borrow();
                let nuevos = v.iter().filter(|m| {
                    m.cuenta == cuenta
                        && m.nueva
                        && claves.contains(&m.clave)
                        && !antes.contains(&m.clave)
                        && m.cuando >= mirada - MARGEN
                        && (todo || m.principal)
                });
                let nuevos: Vec<i32> = nuevos.map(|m| m.id).collect();
                drop(v);
                self.avisar(nuevos);
            }
        }
        self.repintar();
    }

    fn avisar(self: &Rc<Self>, nuevos: Vec<i32>) {
        if nuevos.is_empty() {
            return;
        }
        self.llegados.borrow_mut().extend(nuevos);
        let yo = self.clone();
        let una = slint::TimerMode::SingleShot;
        self.junta.start(una, JUNTAR, move || {
            let v = yo.llegados.take();
            if yo.panel.get_abierto() {
                return;
            }
            let nuevos: Vec<_> = v.iter().filter_map(|id| yo.para_avisar(*id)).collect();
            // El codigo puede estar mas abajo de lo que se ve
            if let [n] = &nuevos[..] {
                let habla = buzon::habla_de_un_codigo(&format!("{} {}", n.asunto, n.resumen));
                if n.codigo.is_none() && habla {
                    yo.buscar_codigo(n.id);
                }
            }
            ui_buzon::mostrar(nuevos);
        });
    }

    fn para_avisar(&self, id: i32) -> Option<ui_buzon::Nuevo> {
        let v = self.mails.borrow();
        let m = v.iter().find(|m| m.id == id && m.nueva)?;
        let varias = self.casillas.borrow().len() > 1;
        Some(ui_buzon::Nuevo {
            id,
            de: m.de.clone(),
            asunto: m.asunto.clone(),
            resumen: m.resumen.clone(),
            cuenta: if varias {
                self.nombre(&m.cuenta)
            } else {
                String::new()
            },
            codigo: buzon::codigo(&format!("{} {}", m.asunto, m.resumen)),
        })
    }

    fn buscar_codigo(&self, id: i32) {
        let v = self.mails.borrow();
        let Some(m) = v.iter().find(|m| m.id == id) else {
            return;
        };
        let (cuenta, clave) = (m.cuenta.clone(), m.clave.clone());
        drop(v);
        self.aparte(
            move |c| c.leer(&cuenta, &clave),
            move |yo, r| {
                if let Ok(c) = r {
                    if let Some(codigo) = buzon::codigo(&c.texto) {
                        ui_buzon::con_codigo(id, codigo);
                    }
                    yo.llego_entero(id, c);
                }
            },
        );
    }

    /// Lo que dice el sobre de la barra, y la bandejita si esta abierta.
    fn al_sobre(&self) {
        let va = ajustes::de_mails(|o| o.sobre) && !self.casillas.borrow().is_empty();
        let n = if va { self.cuantos() } else { -1 };
        let fuera = self.casillas.borrow().iter().any(|c| c.afuera);
        SIN_LEER.store(n, Ordering::Relaxed);
        AFUERA.store(fuera, Ordering::Relaxed);
        ui_mini::repintar_correo();
    }

    fn cuantos(&self) -> i32 {
        let (mails, solo) = (self.mails.borrow(), self.principal.get());
        let c = self.casillas.borrow();
        c.iter().map(|c| sin_leer_de(c, &mails, solo)).sum()
    }

    fn bandejita(&self) -> Bandejita {
        let mails = self.mails.borrow();
        let casillas = self.casillas.borrow();
        let ultimos = (mails.iter())
            .filter(|m| m.estado().cuenta() == 1 && m.toca(self.principal.get()))
            .take(EN_LA_BARRA)
            .map(|m| CorreoMini {
                id: m.id,
                inicial: inicial(&m.de).into(),
                de: m.de.as_str().into(),
                asunto: m.asunto.as_str().into(),
                hora: match m.dia {
                    "Yesterday" => tr(m.dia).into(),
                    _ => m.hora.as_str().into(),
                },
                cuenta: match casillas.iter().find(|c| c.id == m.cuenta) {
                    Some(c) if casillas.len() > 1 => c.nombre.as_str().into(),
                    _ => "".into(),
                },
            })
            .collect();
        let afuera = casillas.iter().find(|c| c.afuera);
        Bandejita {
            sin_leer: self.cuantos(),
            mails: ultimos,
            afuera: afuera.map_or_else(String::new, |c| c.nombre.clone()),
        }
    }

    fn mostrar(self: &Rc<Self>, id: Option<i32>) {
        if !self.panel.get_abierto() {
            let i = monitores::cual(&self.mons, monitores::mouse()).unwrap_or(0);
            let Some(m) = self.mons.get(i) else { return };
            self.abrir(*m, "/mail", DE_CERO, ventanas::activa());
        }
        if let Some(id) = id {
            self.elegir(id);
            self.panel.invoke_enfocar();
        }
    }

    fn archivar_uno(self: &Rc<Self>, id: i32) {
        let v = self.mails.borrow();
        let Some((cuenta, e)) =
            (v.iter().find(|m| m.id == id)).map(|m| (m.cuenta.clone(), m.estado()))
        else {
            return;
        };
        drop(v);
        // Sin permiso para tocarlo, que lo vea y desde ahi entre de nuevo
        if !self.maneja(&cuenta) {
            return self.mostrar(Some(id));
        }
        let e = Estado {
            en_bandeja: false,
            ..e
        };
        self.aplicar(&[(id, e)]);
        self.repintar();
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
                if let Some(v) = &mut c.vistas {
                    v.extend(t.mails.iter().map(|m| m.clave.clone()));
                }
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
        self.sumar(cuenta, t.mails, true);
    }

    /// `pisa`: lo que ya estaba queda como dice Gmail.
    fn sumar(&self, cuenta: &str, nuevos: Vec<Llegado>, pisa: bool) {
        let leidos = self.leidos.borrow();
        let mut mails = self.mails.borrow_mut();
        let mut id = mails.iter().map(|m| m.id).max().unwrap_or(0);
        for l in nuevos {
            let nueva = l.nueva && !leidos.contains(&l.clave);
            if let Some(m) = (mails.iter_mut()).find(|m| m.clave == l.clave && m.cuenta == cuenta) {
                if pisa {
                    (m.nueva, m.en_bandeja, m.borrado) = (nueva, l.en_bandeja, false);
                }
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
                principal: l.principal,
                de: l.de,
                correo: l.correo,
                asunto: l.asunto,
                destinos: l.destinos,
                cuenta: cuenta.into(),
                nueva,
                ..Default::default()
            });
        }
        mails.sort_by_key(|m| std::cmp::Reverse(m.cuando));
        // De nuevo todas: paso la medianoche y lo de hoy es de ayer
        let hoy = en_hora_de_aca(ahora());
        for m in mails.iter_mut() {
            (m.dia, m.hora) = fecha(&en_hora_de_aca(m.cuando), &hoy);
        }
    }

    /// Si es por el permiso, queda dicho en la cuenta.
    fn anotar_afuera(&self, cuenta: &str, f: Fallo) {
        let mut c = self.casillas.borrow_mut();
        if let Some(c) = c.iter_mut().find(|c| c.id == cuenta) {
            c.afuera |= f == Fallo::Afuera;
            c.maneja &= f != Fallo::SinPermiso;
        }
    }

    fn fallo(self: &Rc<Self>, cuenta: &str, f: Fallo) {
        self.anotar_afuera(cuenta, f);
        let t = match f {
            Fallo::Afuera => return,
            Fallo::SinPermiso => return self.pedir_permiso(cuenta),
            Fallo::Cancelado => return,
            Fallo::SinRed => tr("No connection with Gmail").into(),
            Fallo::Apurado => tr("Gmail asks to wait a minute").into(),
            Fallo::SinArchivo => tr("Could not read the file").into(),
            Fallo::Otro(n) => frase("Gmail did not answer well ({})", &[&n]),
        };
        self.decir(&t, Duration::from_secs(5));
    }

    /// Todos, o solo los no leidos (CAE-176).
    fn filtrar(self: &Rc<Self>, si: bool) {
        self.solo_nuevos.set(si);
        self.cerca.set(0);
        if si {
            self.traer_no_leidos(false);
        }
        self.pintar();
        self.panel.invoke_lista_arriba();
        self.panel.invoke_enfocar();
    }

    /// Los no leidos pueden ser mas viejos que lo que se bajo: se los pide aparte. En todas las cuentas, aunque se vea
    /// una: asi al cambiar ya estan. Con `mas`, los que siguen.
    fn traer_no_leidos(&self, mas: bool) {
        let mut v = Vec::new();
        for c in self.casillas.borrow_mut().iter_mut() {
            if !c.afuera && !c.filtrando && self.correo.is_some() {
                let pagina = c.sigue_sin_leer.take().filter(|_| mas);
                if !mas || pagina.is_some() {
                    c.filtrando = true;
                    v.push((c.id.clone(), c.cambios, pagina));
                }
            }
        }
        let (solo, vuelta) = (self.principal.get(), self.vuelta.get());
        for (cuenta, desde, pagina) in v {
            let a = cuenta.clone();
            self.aparte(
                move |c| c.no_leidos(&cuenta, solo, pagina.as_deref()),
                move |yo, r| yo.llegaron_no_leidos(&a, (desde, vuelta), r),
            );
        }
    }

    /// `cuando`: los cambios y la eleccion que habia cuando se pidio.
    fn llegaron_no_leidos(
        self: &Rc<Self>,
        cuenta: &str,
        cuando: (u32, u32),
        r: Result<Tanda, Fallo>,
    ) {
        let igual = {
            let mut c = self.casillas.borrow_mut();
            let Some(c) = c.iter_mut().find(|c| c.id == cuenta) else {
                return;
            };
            c.filtrando = false;
            if let Ok(t) = &r {
                c.sigue_sin_leer = t.sigue.clone();
            }
            c.cambios == cuando.0 && c.en_curso == 0
        };
        match r {
            _ if self.vuelta.get() != cuando.1 => {}
            // Si se cambio algo en el medio, lo que ya estaba queda como se dejo aca
            Ok(t) => self.sumar(cuenta, t.mails, igual),
            Err(f) => self.fallo(cuenta, f),
        }
        self.repintar();
    }

    /// Se llego abajo: siguen las de la cuenta que menos bajo.
    fn mas_viejos(&self) {
        let hay_busqueda = !buscado(&self.panel.invoke_escrito())
            .unwrap_or_default()
            .is_empty();
        if self.correo.is_none() || hay_busqueda {
            return;
        }
        if self.solo_nuevos.get() {
            return self.traer_no_leidos(true);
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
                self.sumar(cuenta, t.mails, false);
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
        m.responder_a = c.responder_a;
        m.mensaje = c.mensaje;
        m.referencias = c.referencias;
        m.texto = if c.texto.is_empty() {
            tr("This mail has no text. Open it in the browser to see it.").into()
        } else {
            c.texto
        };
        // Cerrada no se queda con lo leido
        if self.elegido.get() == id && self.panel.get_abierto() {
            let p = &self.panel;
            p.set_texto(m.texto.as_str().into());
            p.set_con_diseno(m.con_diseno);
            self.pintar_adjuntos(m);
        }
    }

    // --- Archivos (CAE-158) ---

    fn pintar_adjuntos(&self, m: &Mail) {
        let bajando = self.bajando.borrow();
        let las = m.adjuntos.iter().enumerate().map(|(i, a)| {
            let baja = bajando.contains(&(m.id, i));
            let mide = crate::red::cantidad(a.bytes as f64);
            ArchivoMail {
                nombre: a.nombre.as_str().into(),
                detalle: match () {
                    _ if baja => tr("Downloading").into(),
                    _ if adjuntos::es_programa(&a.nombre) => {
                        frase("{}, save only", &[&mide]).into()
                    }
                    _ => mide.into(),
                },
                icono: adjuntos::icono(&a.nombre).into(),
                ocupado: baja,
            }
        });
        self.panel.set_adjuntos(modelo(las.collect()));
    }

    /// Los del mail elegido, si esta a la vista.
    fn repintar_adjuntos(&self, id: i32) {
        if self.elegido.get() == id && self.panel.get_abierto() {
            if let Some(m) = self.mails.borrow().iter().find(|m| m.id == id) {
                self.pintar_adjuntos(m);
            }
        }
    }

    /// El adjunto `i` del mail elegido: lo abre o, si es un programa, pregunta donde guardarlo.
    fn abrir_adjunto(self: &Rc<Self>, i: usize) {
        let id = self.elegido.get();
        let programa = (self.mails.borrow().iter().find(|m| m.id == id))
            .and_then(|m| m.adjuntos.get(i))
            .is_some_and(|a| adjuntos::es_programa(&a.nombre));
        if programa {
            self.guardar_adjunto(i);
        } else {
            self.bajar(id, i, None);
        }
    }

    fn guardar_adjunto(self: &Rc<Self>, i: usize) {
        if self.correo.is_none() {
            return self.decir("Test mail: nothing to save", Duration::from_secs(3));
        }
        let id = self.elegido.get();
        let nombre = (self.mails.borrow().iter().find(|m| m.id == id))
            .and_then(|m| m.adjuntos.get(i))
            .map(|a| a.nombre.clone());
        let Some(nombre) = nombre else { return };
        let encima = monitores::ventana(TITULO);
        std::thread::spawn(move || {
            let Some(ruta) = adjuntos::donde_guardar(encima, &nombre) else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(b) = la_bandeja() {
                    b.bajar(id, i, Some(ruta));
                }
            });
        });
    }

    /// Lo trae y lo deja en `donde`; sin decir donde, es para abrirlo.
    fn bajar(self: &Rc<Self>, id: i32, i: usize, donde: Option<PathBuf>) {
        if self.correo.is_none() {
            return self.decir("Test mail: nothing to open", Duration::from_secs(3));
        }
        let cual = (self.mails.borrow().iter().find(|m| m.id == id)).and_then(|m| {
            Some((
                m.cuenta.clone(),
                m.clave.clone(),
                m.adjuntos.get(i)?.clone(),
            ))
        });
        let Some((cuenta, clave, a)) = cual else {
            return;
        };
        if !self.bajando.borrow_mut().insert((id, i)) {
            return;
        }
        self.repintar_adjuntos(id);
        let de = cuenta.clone();
        let abre = donde.is_none();
        self.aparte(
            move |c| {
                let b = c.adjunto(&de, &clave, &a)?;
                Ok(match donde {
                    Some(r) => adjuntos::escribir(&r, &b).map(|()| r),
                    None => adjuntos::para_abrir(&a.nombre, &b),
                })
            },
            move |yo, r: Result<std::io::Result<PathBuf>, Fallo>| {
                yo.bajando.borrow_mut().remove(&(id, i));
                yo.repintar_adjuntos(id);
                match r {
                    Err(f) => yo.fallo(&cuenta, f),
                    Ok(Err(_)) => yo.decir("Could not save the file", Duration::from_secs(5)),
                    Ok(Ok(ruta)) if abre => {
                        // La bandeja se cierra: si no, lo taparia
                        if yo.cerrar(false) {
                            yo.vuelve.set(Some((id, Instant::now())));
                        }
                        crate::sistema::abrir(&ruta.to_string_lossy());
                    }
                    Ok(Ok(ruta)) => {
                        let n = ruta.file_name().unwrap_or_default().to_string_lossy();
                        let t = frase("Saved {}", &[&recortado(&n, 40)]);
                        yo.preguntar(&t, "Show", Pregunta::Mostrar(ruta));
                    }
                }
            },
        );
    }

    fn pintar_archivos(&self) {
        let v = self.archivos.borrow();
        let las = v.iter().map(|a| ArchivoMail {
            nombre: a.nombre.as_str().into(),
            detalle: crate::red::cantidad(a.bytes as f64).into(),
            icono: adjuntos::icono(&a.nombre).into(),
            ocupado: false,
        });
        self.panel.set_w_archivos(modelo(las.collect()));
    }

    fn elegir_archivos(self: &Rc<Self>) {
        let encima = monitores::ventana(TITULO);
        std::thread::spawn(move || {
            let v = adjuntos::cuales(encima);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(b) = la_bandeja().filter(|_| !v.is_empty()) {
                    b.sumar_archivos(&v);
                }
            });
        });
    }

    /// Los suma a lo que se escribe. Si no se estaba escribiendo, empieza uno.
    fn sumar_archivos(self: &Rc<Self>, rutas: &[PathBuf]) {
        if self.panel.get_vista() != 2 {
            self.nuevo();
            if self.panel.get_vista() != 2 {
                return;
            }
        }
        let mut mal = "";
        {
            let mut v = self.archivos.borrow_mut();
            for r in rutas {
                let Some(a) = Archivo::de(r) else {
                    mal = "Folders cannot be attached. Zip them first";
                    continue;
                };
                if v.iter().any(|b| b.ruta == a.ruta) {
                    continue;
                }
                if v.iter().map(|b| b.bytes).sum::<u64>() + a.bytes > adjuntos::TOPE {
                    mal = "Too big: Gmail sends up to 25 MB per mail";
                    continue;
                }
                v.push(a);
            }
        }
        self.pintar_archivos();
        if !mal.is_empty() {
            self.decir(mal, Duration::from_secs(5));
        }
    }

    fn sacar_archivo(&self, i: usize) {
        if i < self.archivos.borrow().len() {
            self.archivos.borrow_mut().remove(i);
        }
        self.pintar_archivos();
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
                    Some(v) => (v.afuera, v.maneja) = (false, true),
                    None => v.push(casilla(c, true)),
                }
                drop(v);
                self.repasar();
                ""
            }
            Err(Fallo::Cancelado) => "You did not finish signing in",
            Err(Fallo::SinPermiso) => {
                "Google did not give permission. Try again and tick the Gmail box"
            }
            Err(Fallo::SinRed) => "No connection with Google",
            Err(_) => "Google did not let Ferraria in. Try again",
        };
        self.panel.set_entrar_error(error.into());
        if self.de_ajustes.take() {
            if !error.is_empty() {
                let t = "Mail was not connected";
                ui_avisos::avisar("\u{e158}", t, error, ui_avisos::Tipo::Urgente);
            }
            return ui_ajustes::abrir(Some(ui_ajustes::MAILS));
        }
        ui_ajustes::repasar();
        if self.panel.get_abierto() {
            self.pintar();
            self.al_dia();
        } else if let Some((m, alto)) = self.donde.get() {
            self.abrir(m, "/mail", alto, ventanas::activa());
        }
        if !error.is_empty() && !self.casillas.borrow().is_empty() {
            self.decir(error, Duration::from_secs(6));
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
        let t = frase("Disconnect {}?", &[&c]);
        self.preguntar(&t, "Disconnect", Pregunta::Soltar(c));
    }

    fn soltar(self: &Rc<Self>, cuenta: &str) {
        if let Some(c) = &self.correo {
            c.olvidar(cuenta);
        }
        std::thread::spawn(adjuntos::limpiar);
        // Con ella se va lo que se eligio, y la firma que se trajo de Gmail
        if ajustes::de_mails(|o| o.cuenta(cuenta).is_some()) {
            ajustes::cambiar_mails(|o| o.cuentas.retain(|c| c.correo != cuenta));
        }
        self.casillas.borrow_mut().retain(|c| c.id != cuenta);
        self.mails.borrow_mut().retain(|m| m.cuenta != cuenta);
        self.elegido.set(0);
        self.panel.set_vista(0);
        self.panel.set_texto("".into());
        self.ver_cuenta(TODAS);
        ui_ajustes::repasar();
    }

    /// Se eligio otra direccion para mandar: la firma es la de esa.
    fn cambiar_desde(&self, id: &str) {
        let p = &self.panel;
        let responde = self.responde.get();
        if responde == 0 || ajustes::de_mails(|o| o.firma_al_responder) {
            let mails = self.mails.borrow();
            let cita = mails.iter().find(|m| m.id == responde).map(respuesta);
            let cita = cita.map_or_else(String::new, |c| c.texto);
            let (vieja, nueva) = (firma(&p.get_w_desde()), firma(id));
            let t = buzon::con_firma(&p.get_w_texto(), &cita, &vieja, &nueva);
            p.set_w_texto(t.into());
        }
        self.poner_desde(id);
    }
}

/// Las sin leer de esa cuenta: lo que dice Gmail o, si no se sabe, las que hay.
fn sin_leer_de(c: &Casilla, mails: &[Mail], solo: bool) -> i32 {
    let las = || (mails.iter()).filter(|m| c.id == m.cuenta && m.toca(solo));
    c.nuevas
        .unwrap_or_else(|| las().map(|m| m.estado().cuenta()).sum())
}

/// La firma de una direccion, escrita "la-cuenta la-direccion".
fn firma(desde: &str) -> String {
    let (cuenta, direccion) = desde.split_once(' ').unwrap_or((desde, desde));
    ajustes::de_mails(|o| o.firma(cuenta, direccion).to_string())
}

/// Un nombre en poco lugar.
fn recortado(t: &str, letras: usize) -> String {
    match t.char_indices().nth(letras) {
        Some((i, _)) => format!("{}...", &t[..i]),
        None => t.into(),
    }
}

fn espera_al_mandar() -> Duration {
    Duration::from_secs(ajustes::de_mails(|o| o.deshacer).clamp(3, 60))
}

/// Con que letra se lo muestra.
pub fn inicial(de: &str) -> String {
    let letra = de.chars().find(|c| c.is_alphanumeric());
    letra.map_or_else(String::new, |c| c.to_uppercase().collect())
}

/// En ms desde 1970.
fn ahora() -> i64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH);
    t.unwrap_or_default().as_millis() as i64
}

/// El nombre y el icono de una cuenta. Sin elegir, lo de antes de la arroba: entero no entra.
fn como_se_ve(correo: &str, o: &buzon::Opciones) -> (String, &'static str) {
    let c = o.cuenta(correo);
    let nombre = (c.map(|c| c.nombre.as_str())).filter(|n| !n.is_empty());
    let icono = buzon::ICONOS.get(c.map_or(0, |c| c.icono));
    (
        nombre
            .or(correo.split('@').next())
            .unwrap_or_default()
            .into(),
        icono.unwrap_or(&buzon::ICONOS[0]).0,
    )
}

/// La casilla de una cuenta de Gmail.
fn casilla(correo: String, maneja: bool) -> Casilla {
    let (nombre, icono) = ajustes::de_mails(|o| como_se_ve(&correo, o));
    Casilla {
        maneja,
        nombre,
        icono,
        id: correo,
        ..Default::default()
    }
}

/// De ms desde 1970 a la fecha y la hora de aca.
pub(crate) fn en_hora_de_aca(ms: i64) -> SYSTEMTIME {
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
    let mes = corto(MESES[(t.wMonth as usize).clamp(1, 12) - 1]);
    let del_mes = frase("{} {}", &[&mes, &t.wDay]);
    let hora = format!("{:02}:{:02}", t.wHour, t.wMinute);
    match dias(hoy) - dias(t) {
        ..=0 => ("Today", hora),
        1 => ("Yesterday", hora),
        n if n < 7 => ("This week", del_mes),
        _ if (t.wYear, t.wMonth) == (hoy.wYear, hoy.wMonth) => ("This month", del_mes),
        _ if t.wYear == hoy.wYear => ("Older", del_mes),
        _ => ("Older", frase("{} {}, {}", &[&mes, &t.wDay, &t.wYear])),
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
    std::thread::spawn(adjuntos::limpiar);
    let b = nueva(cfg.medidas, correo.map(Arc::new), mons)?;
    let (uno, otro) = (b.clone(), b.clone());
    ui_soltar::recibir_archivos(
        TITULO,
        move |encima| uno.panel.set_soltando(encima),
        move |v| {
            otro.sumar_archivos(&v);
            otro.teclado();
        },
    );
    b.panel.show()?;
    let debil = b.panel.as_weak();
    LA_BANDEJA.set(Some(b.clone()));
    // Con el resto ya abierto: nada de esto apura al arranque
    slint::Timer::single_shot(Duration::from_secs(5), move || b.repasar());
    Ok(debil)
}

/// Unas cuentas inventadas, para dibujar los ajustes y la bandejita.
#[cfg(test)]
pub fn de_prueba() -> Vec<String> {
    let b = nueva(crate::config::interna().medidas, None, &[]).unwrap();
    let mut c = b.casillas.borrow_mut();
    let r = |c: &str| Remitente {
        correo: c.into(),
        ..Default::default()
    };
    c.truncate(3);
    for (c, id) in c.iter_mut().zip([
        "marina@quiroga.example",
        "ventas@quiroga.example",
        "marina.viejo@x.example",
    ]) {
        for m in b.mails.borrow_mut().iter_mut().filter(|m| m.cuenta == c.id) {
            m.cuenta = id.into();
        }
        c.id = id.into();
        c.remitentes = vec![r(id)];
    }
    c[0].remitentes.extend(
        [
            "taller@quiroga.example",
            "administracion.y.compras@quiroga.example",
        ]
        .map(r),
    );
    c[2].afuera = true;
    let v = c.iter().map(|c| c.id.clone()).collect();
    drop(c);
    LA_BANDEJA.set(Some(b));
    v
}

/// Sin `correo`, con los mails de prueba.
fn nueva(
    med: Medidas,
    correo: Option<Arc<Correo>>,
    mons: &[Monitor],
) -> Result<Rc<Bandeja>, slint::PlatformError> {
    let panel = PanelMails::new()?;
    panel.set_titulo(TITULO.into());
    panel.set_radio(med.cajones);
    panel.set_de_verdad(correo.is_some());
    let (casillas, mails) = match &correo {
        Some(c) => {
            let las = c
                .cuentas()
                .into_iter()
                .map(|(c, maneja)| casilla(c, maneja));
            (las.collect(), Vec::new())
        }
        None => (inventadas(), inventados()),
    };
    let obrero = correo.clone().map(|c| {
        let (manda, recibe) = mpsc::channel::<Trabajo>();
        std::thread::spawn(move || recibe.iter().for_each(|t| t(&c)));
        manda
    });
    let b = Rc::new(Bandeja {
        obrero,
        pausa_leido: slint::Timer::default(),
        cerca: Cell::new(0),
        respuestas: RefCell::default(),
        sin_salir: RefCell::default(),
        salida: slint::Timer::default(),
        correo,
        casillas: RefCell::new(casillas),
        leidos: RefCell::default(),
        hallados: RefCell::default(),
        buscando: Cell::new(0),
        busqueda: Cell::new(0),
        solo_nuevos: Cell::new(false),
        entrando: Cell::new(false),
        pregunta: RefCell::default(),
        donde: Cell::new(None),
        mons: mons.to_vec(),
        de_ajustes: Cell::new(false),
        principal: Cell::new(ajustes::de_mails(|o| o.principal)),
        vuelta: Cell::new(0),
        llegados: RefCell::default(),
        junta: slint::Timer::default(),
        ronda: slint::Timer::default(),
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
        archivos: RefCell::default(),
        bajando: RefCell::default(),
        vuelve: Cell::new(None),
        responde: Cell::new(0),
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
    p.on_filtrar(move |si| yo.filtrar(si));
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
    p.on_sin_leer_otra_vez(move || yo.hacer(Que::SinLeer));
    let yo = b.clone();
    p.on_archivar(move || yo.hacer(Que::Archivar));
    let yo = b.clone();
    p.on_borrar(move || yo.hacer(Que::Borrar));
    let yo = b.clone();
    p.on_todo_leido(move || yo.preguntar_todo_leido());
    let yo = b.clone();
    p.on_elegir_desde(move |c| yo.cambiar_desde(&c));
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
        None => yo.decir("Test mail: nothing to open", corto),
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
    p.on_adjuntar(move || yo.elegir_archivos());
    let yo = b.clone();
    p.on_abrir_adjunto(move |i| yo.abrir_adjunto(i as usize));
    let yo = b.clone();
    p.on_guardar_adjunto(move |i| yo.guardar_adjunto(i as usize));
    // Afuera del aviso de la fila: sacarla desde ahi mismo la dejaria a medio dibujar
    let yo = b.clone();
    p.on_sacar_archivo(move |i| {
        let yo = yo.clone();
        slint::Timer::single_shot(Duration::ZERO, move || yo.sacar_archivo(i as usize));
    });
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
        adjuntos: (adjuntos.iter().zip([184_320, 6_400_000]))
            .map(|(a, bytes)| Adjunto {
                nombre: a.to_string(),
                bytes,
                ..Default::default()
            })
            .collect(),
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
        let b = nueva(
            crate::config::interna().medidas,
            Some(Arc::new(correo)),
            &[],
        )
        .unwrap();
        *b.casillas.borrow_mut() = cuentas
            .iter()
            .map(|c| casilla(c.to_string(), true))
            .collect();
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
            principal: true,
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
        b.casillas.borrow_mut()[0].maneja = false;
        b.elegir(id);
        b.leido(id);
        b.pintar();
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

    #[test]
    #[ignore = "necesita el motor de dibujo, uno por proceso"]
    fn avisa_de_los_nuevos() {
        crate::pruebas::motor_de_dibujo();
        let a = "a@x.example";
        let b = de_gmail(&[a]);
        b.casillas.borrow_mut()[0].remitentes = vec![Remitente::default()];
        // Las claves de ahora, y los que no se conocian
        let dice = |claves: &[i64], nuevos: Vec<Llegado>| {
            Ok(Some(SinLeer {
                cuantos: claves.len() as i32,
                claves: claves.iter().map(|c| format!("m{c}")).collect(),
                todas: true,
                mails: nuevos,
                historia: "1".into(),
            }))
        };
        let uno = |n: i64| tanda(n, 1, false).mails;
        let avisados = || b.llegados.take().len();
        let ms = 60_000;
        // La primera vez no avisa: ya estaban
        b.miro(
            a,
            0,
            1000 * ms,
            dice(&[1000, 999], tanda(1000, 2, false).mails),
        );
        assert_eq!((avisados(), b.cuantos()), (0, 2));
        // Llega uno, y no lo vuelve a decir
        b.miro(a, 0, 1002 * ms, dice(&[1001, 1000, 999], uno(1001)));
        assert_eq!((avisados(), b.cuantos()), (1, 3));
        // Nada cambio en Gmail
        b.miro(a, 0, 1002 * ms, Ok(None));
        assert_eq!((avisados(), b.cuantos()), (0, 3));
        b.miro(a, 0, 1003 * ms, dice(&[1001, 1000, 999], vec![]));
        assert_eq!(avisados(), 0);
        // Dos se leyeron en otro lado, y uno viejo se dejo sin leer: no es nuevo
        b.miro(a, 0, 1004 * ms, dice(&[1001, 500], uno(500)));
        assert_eq!((avisados(), b.cuantos()), (0, 2));
        let nuevas = b.mails.borrow().iter().filter(|m| m.nueva).count();
        assert_eq!(nuevas, 2);
        // Una promocion cuenta en el sobre, pero no avisa
        let mut promo = uno(1005);
        promo[0].principal = false;
        b.miro(a, 0, 1005 * ms, dice(&[1005, 1001, 500], promo));
        assert_eq!((avisados(), b.cuantos()), (0, 3));
        // Lo que contesta despues de un cambio de aca es viejo; sin conexion no pasa nada
        b.casillas.borrow_mut()[0].cambios = 1;
        b.miro(a, 0, 1006 * ms, dice(&[1006], uno(1006)));
        b.miro(a, 1, 1006 * ms, Err(Fallo::SinRed));
        assert_eq!((avisados(), b.cuantos()), (0, 3));
        // La cuenta callada
        ajustes::cambiar_mails(|o| o.de(a).callada = true);
        b.miro(a, 1, 1007 * ms, dice(&[1007], uno(1007)));
        assert_eq!((avisados(), b.cuantos()), (0, 1));
        // La bandejita: los que se ven y nada mas
        let v = b.bandejita();
        assert_eq!((v.sin_leer, v.mails.len(), v.afuera.as_str()), (1, 1, ""));
        b.miro(a, 1, 1008 * ms, Err(Fallo::Afuera));
        assert_eq!(b.bandejita().afuera, "a");
        assert_eq!(sobre(), Some((1, true)));
    }

    #[test]
    #[ignore = "necesita el motor de dibujo, uno por proceso"]
    fn usa_lo_elegido() {
        crate::pruebas::motor_de_dibujo();
        let (a, z) = ("a@x.example", "z@x.example");
        let b = de_gmail(&[a, z]);
        let r = |c: &str| Remitente {
            correo: c.into(),
            ..Default::default()
        };
        b.casillas.borrow_mut()[0].remitentes = vec![r(a), r("taller@x.example")];
        ajustes::cambiar_mails(|o| {
            let c = o.de(z);
            (c.nombre, c.icono) = ("Zeta".into(), 1);
            let c = o.de(a);
            c.desde = "taller@x.example".into();
            c.firmas.insert(a.into(), "Marina".into());
            c.firmas
                .insert("taller@x.example".into(), "El taller".into());
        });
        b.panel.set_abierto(false);
        // En su orden, con su nombre y su icono
        for (c, o) in b.casillas.borrow_mut().iter_mut().zip([a, z]) {
            assert_eq!(c.id, o);
            // Que no salga a buscar nada
            c.afuera = true;
        }
        b.repasar();
        let c = |i: usize| {
            (
                b.casillas.borrow()[i].nombre.clone(),
                b.casillas.borrow()[i].icono,
            )
        };
        assert_eq!(c(0), ("Zeta".into(), buzon::ICONOS[1].0));
        assert_eq!(c(1), ("a".into(), buzon::ICONOS[0].0));
        // Uno nuevo sale de la elegida, con su firma; al cambiarla, cambia la firma
        b.casillas
            .borrow_mut()
            .iter_mut()
            .for_each(|c| c.afuera = false);
        b.sumar_tanda(a, false, tanda(1000, 5, false));
        b.ver_cuenta(a);
        b.nuevo();
        let p = &b.panel;
        assert_eq!(p.get_w_desde(), "a@x.example taller@x.example");
        assert_eq!(p.get_w_texto(), "\n\nEl taller");
        b.cambiar_desde("a@x.example a@x.example");
        assert_eq!(p.get_w_texto(), "\n\nMarina");
        // Sin nada escrito no queda de borrador
        b.guardar_borrador();
        assert!(b.borrador.borrow().is_none());
        // A mano: abrirlo no lo marca, el boton si, y sigue abierto
        ajustes::cambiar_mails(|o| o.leido = 2);
        let id = b.vistos.borrow()[0].0;
        b.elegir(id);
        assert!(p.get_por_leer());
        b.hacer(Que::SinLeer);
        assert!(!p.get_por_leer());
        assert_eq!((b.elegido.get(), p.get_vista()), (id, 1));
        // Solo la principal
        b.mails.borrow_mut()[1].principal = false;
        b.principal.set(true);
        b.pintar();
        assert_eq!(b.vistos.borrow().len(), 4);
    }

    #[test]
    #[ignore = "necesita el motor de dibujo, uno por proceso"]
    fn muestra_solo_los_no_leidos() {
        crate::pruebas::motor_de_dibujo();
        let (a, z) = ("a@x.example", "z@x.example");
        let b = de_gmail(&[a, z]);
        b.sumar_tanda(a, false, tanda(1000, 5, true));
        for m in b.mails.borrow_mut().iter_mut().take(2) {
            m.nueva = false;
        }
        let cuantos = || b.vistos.borrow().len();
        b.pintar();
        assert_eq!(cuantos(), 5);
        b.filtrar(true);
        assert_eq!(cuantos(), 3);
        // Al leer uno sigue ahi mientras esta abierto, y se va al pasar al otro
        let v: Vec<i32> = b.vistos.borrow().iter().map(|f| f.0).collect();
        b.elegir(v[0]);
        b.leido(v[0]);
        b.pintar();
        assert_eq!(cuantos(), 3);
        b.mover(1);
        b.pintar();
        assert_eq!((cuantos(), b.elegido.get()), (2, v[1]));
        // Llegan otros mas viejos que lo que se habia bajado
        let desde = b.casillas.borrow()[0].cambios;
        b.llegaron_no_leidos(a, (desde, 0), Ok(tanda(10, 4, false)));
        b.pintar();
        assert_eq!(cuantos(), 6);
        b.filtrar(false);
        assert_eq!(cuantos(), 5, "sin el filtro, hasta donde se bajo");
        assert!(!b.panel.get_solo_nuevos());
    }

    #[test]
    #[ignore = "necesita el motor de dibujo, uno por proceso"]
    fn cambia_y_deshace() {
        crate::pruebas::motor_de_dibujo();
        let (a, z) = ("a@x.example", "z@x.example");
        let b = de_gmail(&[a, z]);
        b.sumar_tanda(a, false, tanda(1000, 5, false));
        b.pintar();
        let vistos = || b.vistos.borrow().iter().map(|f| f.0).collect::<Vec<_>>();
        let (todos, sin_leer) = (vistos(), || b.panel.get_sin_leer());
        // Archivar saca de la lista y de los sin leer; las flechas siguen desde ahi
        b.elegir(todos[2]);
        b.hacer(Que::Archivar);
        assert_eq!((vistos().len(), sin_leer()), (4, 69));
        b.mover(1);
        assert_eq!(b.elegido.get(), todos[3]);
        b.hacer(Que::Borrar);
        assert_eq!((vistos().len(), sin_leer()), (3, 68));
        assert_eq!(b.panel.get_aviso(), "Moved to Trash");
        b.deshacer();
        assert_eq!((vistos().len(), sin_leer()), (4, 69));
        b.mover(-1);
        assert_eq!(b.elegido.get(), todos[1]);
        // Leido, y otra vez sin leer
        b.leido(todos[1]);
        b.leido(todos[1]);
        assert_eq!(b.casillas.borrow()[0].nuevas, Some(68));
        b.hacer(Que::SinLeer);
        assert_eq!(sin_leer(), 69);
        // Lo que se pidio antes de estos cambios los desharia
        b.llego(a, false, 0, Ok(tanda(1000, 5, false)));
        b.pintar();
        assert_eq!(vistos().len(), 4);
        b.casillas.borrow_mut()[0].en_curso = 0;
        let ya = b.casillas.borrow()[0].cambios;
        b.llego(a, false, ya, Ok(tanda(1000, 5, false)));
        b.pintar();
        assert_eq!(vistos().len(), 5);
        b.todo_leido(&[a.to_string()]);
        assert_eq!(sin_leer(), 0);
        // Con el permiso de antes no se toca nada y pide entrar
        b.casillas.borrow_mut()[0].maneja = false;
        b.elegir(todos[0]);
        b.hacer(Que::Borrar);
        assert_eq!(vistos().len(), 5);
        assert_eq!(b.panel.get_aviso_boton(), "Sign in");
        b.responder();
        assert_eq!(b.panel.get_vista(), 1);
    }

    #[test]
    #[ignore = "necesita el motor de dibujo, uno por proceso"]
    fn contesta_y_manda() {
        crate::pruebas::motor_de_dibujo();
        let (a, z) = ("a@x.example", "z@x.example");
        let b = de_gmail(&[a, z]);
        let r = |c: &str| Remitente {
            correo: c.into(),
            nombre: "Marina".into(),
            ..Default::default()
        };
        b.casillas.borrow_mut()[0].remitentes = vec![r(a), r("ventas@y.example")];
        b.sumar_tanda(a, false, tanda(1000, 5, false));
        b.pintar();
        let id = b.vistos.borrow()[0].0;
        let a_quien = |v: &[&str]| {
            let mut m = b.mails.borrow_mut();
            let m = m.iter_mut().find(|m| m.id == id).unwrap();
            m.destinos = v.iter().map(|d| d.to_string()).collect();
            let c = b.casillas.borrow();
            let por = c[0].por_donde(m);
            (por.to_string(), c[0].corto(por).to_string())
        };
        // Por donde llego: uno suyo, uno que Gmail no conoce, y cuando no se puede saber
        assert_eq!(a_quien(&["viejo@y.example"]).0, "viejo@y.example");
        assert_eq!(
            a_quien(&["a@y.example"]).1,
            "y.example",
            "empieza como la cuenta"
        );
        assert_eq!(a_quien(&["uno@w.example", "dos@w.example"]).0, a);
        assert_eq!(a_quien(&[]).0, a);
        assert_eq!(a_quien(&["otro@x.example", "ventas@y.example"]).1, "ventas");
        b.elegir(id);
        assert_eq!(b.panel.get_para(), "ventas@y.example");
        b.responder();
        assert_eq!(b.panel.get_vista(), 1, "todavia no llego entero");
        b.llego_entero(
            id,
            Cuerpo {
                texto: "Hola".into(),
                responder_a: "respuestas@w.example".into(),
                mensaje: "<1@w>".into(),
                ..Default::default()
            },
        );
        // Desde la direccion a la que le escribieron, y a la que pide
        b.responder();
        let p = &b.panel;
        assert_eq!(p.get_w_desde(), "a@x.example ventas@y.example");
        assert_eq!(p.get_w_para(), "respuestas@w.example");
        assert_eq!(p.get_w_desde_nombre(), "ventas@y.example");
        // Con Escape no se pierde
        p.set_w_texto("Va".into());
        b.escapar();
        b.responder();
        assert_eq!(p.get_w_texto(), "Va");
        let (cuenta, c) = b.carta(&b.en_la_hoja()).unwrap();
        assert_eq!((cuenta.as_str(), c.hilo.as_str()), (a, "h"));
        assert_eq!(
            (c.mensaje.as_str(), c.de.nombre.as_str()),
            ("<1@w>", "Marina")
        );
        // Desde otra cuenta, la conversacion no es suya
        p.set_w_desde("z@x.example z@x.example".into());
        assert_eq!(b.carta(&b.en_la_hoja()).unwrap().1.hilo, "");
        b.enviar();
        assert_eq!(p.get_vista(), 1);
        assert!(b.mandando.borrow().is_some() && b.respuestas.borrow().is_empty());
        b.deshacer();
        assert_eq!((p.get_vista(), p.get_w_texto().as_str()), (2, "Va"));
        assert!(b.mandando.borrow().is_none());
        // Lo que no sale no se pierde
        let carta = b.en_la_hoja();
        b.descartar();
        p.set_abierto(true);
        b.salio(z, carta, Err(Fallo::SinRed));
        assert_eq!(p.get_aviso_boton(), "Open");
        b.deshacer();
        assert_eq!(p.get_w_texto(), "Va");
        // Los archivos van con lo que se escribe: vuelven con Undo y se van con Discard (CAE-158)
        let ruta = std::env::temp_dir().join(format!("ferraria-va-{}.txt", std::process::id()));
        std::fs::write(&ruta, "hola").unwrap();
        b.sumar_archivos(&[ruta.clone(), ruta.clone(), std::env::temp_dir()]);
        assert_eq!(b.archivos.borrow().len(), 1, "ni repetidos ni carpetas");
        assert!(p.get_aviso().contains("Folders"));
        b.archivos.borrow_mut()[0].bytes = adjuntos::TOPE;
        let otra = ruta.with_extension("otra");
        std::fs::write(&otra, "hola").unwrap();
        b.sumar_archivos(std::slice::from_ref(&otra));
        assert_eq!(b.archivos.borrow().len(), 1);
        assert!(p.get_aviso().contains("25 MB"));
        b.enviar();
        assert_eq!(b.mandando.borrow().as_ref().unwrap().archivos.len(), 1);
        b.deshacer();
        assert_eq!(b.archivos.borrow().len(), 1);
        assert_eq!(b.carta(&b.en_la_hoja()).unwrap().1.archivos.len(), 1);
        b.sacar_archivo(0);
        assert!(b.archivos.borrow().is_empty());
        // Soltar uno sin estar escribiendo empieza un mail
        b.descartar();
        b.sumar_archivos(std::slice::from_ref(&ruta));
        assert_eq!((p.get_vista(), b.archivos.borrow().len()), (2, 1));
        b.escapar();
        assert_eq!(b.borrador.borrow().as_ref().unwrap().archivos.len(), 1);
        b.nuevo();
        for r in [ruta, otra] {
            std::fs::remove_file(r).unwrap();
        }
        // Uno nuevo sale de la cuenta que se mira
        b.descartar();
        assert!(b.borrador.borrow().is_none());
        b.ver_cuenta(z);
        b.nuevo();
        assert_eq!(p.get_w_desde(), "z@x.example z@x.example");
        assert_eq!(
            direcciones("a@b.co; c@d.co,").as_deref(),
            Some("a@b.co, c@d.co")
        );
        assert_eq!(direcciones("a@b.co, mal"), None);
        assert_eq!(direcciones(" "), None);
    }

    /// Los estados que solo hay con Gmail, dibujados: `cargo test dibuja_gmail -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_gmail() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let una = "marina.quiroga@x.example";
        let hojas: Vec<_> = [
            "entrar", "nada", "esperar", "cargar", "leer", "afuera", "escribir", "archivar",
            "adjuntar", "soltar",
        ]
        .into_iter()
        .map(|n| {
            let sin = ["entrar", "esperar"].contains(&n);
            let b = de_gmail(if sin {
                &[]
            } else {
                &["marina.quiroga@x.example"]
            });
            b.panel.set_animar(false);
            match n {
                "esperar" => b.entrando.set(true),
                "cargar" => b.casillas.borrow_mut()[0].trayendo = true,
                _ => {}
            }
            if !["entrar", "esperar", "cargar"].contains(&n) {
                let ya = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                b.sumar_tanda(una, false, tanda(ya.as_secs() as i64 / 60, 50, true));
            }
            if ["leer", "escribir"].contains(&n) {
                let r = |c: &str| Remitente {
                    correo: c.into(),
                    ..Default::default()
                };
                let alias = ["ventas@quiroga.example", "hola@estudio.example"];
                let mut c = b.casillas.borrow_mut();
                c[0].remitentes = [una].iter().chain(&alias).map(|c| r(c)).collect();
                c.push(casilla("taller@x.example".into(), true));
                for (i, m) in b.mails.borrow_mut().iter_mut().enumerate() {
                    m.destinos = vec![[alias[0], una, alias[1]][i % 3].into()];
                }
            }
            a_la_vista(&b, -30000);
            if n == "leer" {
                b.elegir(3);
                b.llego_entero(
                    3,
                    Cuerpo {
                        texto: "Hola,\n\nTe paso el resumen.".into(),
                        con_fotos: true,
                        adjuntos: [
                            ("Brief.pdf", 184_320),
                            (
                                "Fotos del taller y de la muestra de diciembre.zip",
                                6_400_000,
                            ),
                            ("Setup.exe", 1_250_000),
                        ]
                        .map(|(n, bytes)| Adjunto {
                            nombre: n.into(),
                            bytes,
                            ..Default::default()
                        })
                        .into(),
                        ..Default::default()
                    },
                );
            }
            if n == "afuera" {
                b.fallo(una, Fallo::Afuera);
                b.pintar();
            }
            if n == "nada" {
                b.preguntar_todo_leido();
            }
            if n == "escribir" {
                b.ver_cuenta(una);
                b.nuevo();
                b.panel.invoke_abrir_desde();
            }
            if ["adjuntar", "soltar"].contains(&n) {
                b.nuevo();
                *b.archivos.borrow_mut() = ["Presupuesto 2027.xlsx", "Frente.jpg", "Plano.pdf"]
                    .map(|n| Archivo {
                        ruta: n.into(),
                        nombre: n.into(),
                        bytes: 2_400_000,
                    })
                    .into();
                b.pintar_archivos();
                b.panel.set_soltando(n == "soltar");
            }
            if n == "archivar" {
                b.elegir(3);
                b.hacer(Que::Archivar);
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
            "nuevos",
            "sin nuevos",
        ]
        .into_iter()
        .map(|n| {
            let b = nueva(crate::config::interna().medidas, None, &[]).unwrap();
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
                    b.preguntar("Sending from Studio", "Undo", Pregunta::Envio);
                }
                "nuevos" => b.filtrar(true),
                "sin nuevos" => {
                    (b.mails.borrow_mut().iter_mut()).for_each(|m| m.nueva = false);
                    b.filtrar(true);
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
        let b = nueva(crate::config::interna().medidas, None, &[]).unwrap();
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
                let b = nueva(crate::config::interna().medidas, None, &[]).unwrap();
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
        let b = nueva(crate::config::interna().medidas, None, &[]).unwrap();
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
