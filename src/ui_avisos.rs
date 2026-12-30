//! La isla y los avisos (CAE-55). La isla sale de arriba al centro con cada notificacion y cada cancion
//! nueva; los avisos salen abajo a la derecha (o donde se elija, CAE-142) para confirmar algo. Hay una ventana de cada una, que va al
//! monitor donde esta el mouse. La notificacion se puede tocar (CAE-117).
//! Con No molestar, o un juego en pantalla completa, no salen.

use crate::ajustes::{self, si, Opcion};
use crate::avisos::{self, Aviso};
use crate::config::{Config, Medidas};
use crate::idioma::tr;
use crate::lugares::{Panel, Sitio};
use crate::medios::{self, Cancion, Pedido};
use crate::monitores::{self, Monitor};
use crate::{carteles, novedades, ui_tablero, PanelAvisos, PanelIsla, Tostada};
use slint::{ComponentHandle, Image, Model, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub const ISLA: &str = "ferraria-isla";
pub const AVISOS: &str = "ferraria-avisos";

/// Cuantos avisos se ven a la vez.
const MAXIMO: usize = 4;
/// Medidas de la isla en px logicos; el alto, con una cancion y con una notificacion.
const ANCHO_ISLA: f32 = 412.0;
const ALTO_CANCION: f32 = 152.0;
const ALTO_AVISO: f32 = 92.0;
const ALTO_LLAMADA: f32 = 104.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Tipo {
    Comun,
    /// Lo pidio el usuario, como el pomodoro: sale aunque este No molestar, y en el otro monitor si este esta
    /// tapado
    Pedido,
    Alerta,
    /// Sale aunque este No molestar
    Urgente,
    /// Una alerta del tiempo, con su nivel (CAE-188): sale siempre, y dura mas
    Tiempo(i32),
}

thread_local! {
    static PILA: RefCell<Option<Rc<Pila>>> = const { RefCell::new(None) };
    static LA_ISLA: RefCell<Option<Rc<Isla>>> = const { RefCell::new(None) };
    static CAMBIO: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Muestra un aviso. Se puede llamar desde cualquier hilo.
pub fn avisar(icono: &'static str, titulo: &str, mensaje: &str, tipo: Tipo) {
    let calla = avisos::no_molestar() || !si(Opcion::Confirmaciones);
    if calla && !matches!(tipo, Tipo::Urgente | Tipo::Pedido) {
        return;
    }
    let (titulo, mensaje) = (tr(titulo).to_string(), tr(mensaje).to_string());
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(p) = PILA.with_borrow(|p| p.clone()) {
            p.mostrar(icono, titulo, mensaje, tipo, |_| Image::default());
        }
    });
}

/// Una notita: con la foto de quien la manda, que se pide del lado que haga falta en pixeles.
pub fn avisar_de(titulo: &str, mensaje: &str, foto: impl Fn(u32) -> Image) {
    if let Some(p) = PILA.with_borrow(|p| p.clone()) {
        p.mostrar(
            "\u{e0cb}",
            titulo.into(),
            mensaje.into(),
            Tipo::Pedido,
            foto,
        );
    }
}

/// Una alerta del tiempo o del rio. Da si salio.
pub fn alarma(icono: &'static str, titulo: String, detalle: String, nivel: i32) -> bool {
    PILA.with_borrow(|p| p.clone()).is_some_and(|p| {
        let tipo = Tipo::Tiempo(nivel);
        p.mostrar(icono, titulo, detalle, tipo, |_| Image::default())
    })
}

/// Si un aviso comun saldria ahora donde esta el mouse.
pub fn se_ve_aca() -> bool {
    PILA.with_borrow(|p| p.as_ref().is_some_and(|p| monitor_libre(&p.mons).is_some()))
}

/// El monitor del mouse, si no hay un juego o un video tapandolo entero.
pub fn monitor_libre(mons: &[Monitor]) -> Option<Monitor> {
    let m = mons[monitores::cual(mons, monitores::mouse())?];
    (!monitores::tapado(&m)).then_some(m)
}

/// Si un `Tipo::Pedido` saldria ahora: hay un monitor sin un juego o un video encima.
pub fn se_ve() -> bool {
    PILA.with_borrow(|p| {
        let mons = p.iter().flat_map(|p| p.mons.iter());
        mons.into_iter().any(|m| !monitores::tapado(m))
    })
}

struct Pila {
    panel: PanelAvisos,
    modelo: Rc<VecModel<Tostada>>,
    mons: Vec<Monitor>,
    med: Medidas,
    numero: Cell<i32>,
}

impl Pila {
    fn mostrar(
        self: &Rc<Self>,
        icono: &'static str,
        titulo: String,
        mensaje: String,
        tipo: Tipo,
        foto: impl Fn(u32) -> Image,
    ) -> bool {
        let del_tiempo = matches!(tipo, Tipo::Tiempo(_));
        let mut mons = self.mons.iter().copied();
        let otro = || mons.find(|m| (del_tiempo || tipo == Tipo::Pedido) && !monitores::tapado(m));
        // Una alerta sale igual, aunque este todo tapado
        let igual = || {
            let i = monitores::cual(&self.mons, monitores::mouse()).unwrap_or(0);
            self.mons.get(i).copied().filter(|_| del_tiempo)
        };
        let Some(m) = monitor_libre(&self.mons).or_else(otro).or_else(igual) else {
            return false;
        };
        if self.modelo.row_count() == 0 {
            let w = self.panel.window();
            let s = ajustes::sitio(Panel::Avisos);
            self.panel.set_lado(s.lado() as i32);
            self.panel.set_esquina(s.esquina());
            let (ancho, alto) = (w.size().width as f32, w.size().height as f32);
            w.set_position(s.donde(&m, &self.med, (ancho / m.escala, alto / m.escala)));
            monitores::mostrar(AVISOS, true);
        }
        let id = self.numero.get() + 1;
        self.numero.set(id);
        self.modelo.push(Tostada {
            id,
            icono: icono.into(),
            titulo: titulo.into(),
            mensaje: mensaje.into(),
            alerta: matches!(tipo, Tipo::Alerta | Tipo::Urgente),
            nivel: if let Tipo::Tiempo(n) = tipo { n } else { 0 },
            sale: false,
            foto: foto((40.0 * m.escala) as u32),
        });
        let quedan = self.modelo.iter().filter(|t| !t.sale);
        let quedan: Vec<i32> = quedan.map(|t| t.id).collect();
        for &viejo in &quedan[..quedan.len().saturating_sub(MAXIMO)] {
            self.sacar(viejo);
        }
        let yo = self.clone();
        let ms = match tipo {
            Tipo::Comun => 3200,
            Tipo::Tiempo(_) => 20_000,
            _ => 6000,
        };
        slint::Timer::single_shot(Duration::from_millis(ms), move || yo.sacar(id));
        true
    }

    fn fila(&self, id: i32) -> Option<(usize, Tostada)> {
        self.modelo.iter().enumerate().find(|(_, t)| t.id == id)
    }

    fn sacar(self: &Rc<Self>, id: i32) {
        let Some((i, t)) = self.fila(id).filter(|(_, t)| !t.sale) else {
            return;
        };
        self.modelo.set_row_data(i, Tostada { sale: true, ..t });
        let yo = self.clone();
        // Lo que tarda en irse
        slint::Timer::single_shot(Duration::from_millis(380), move || {
            if let Some((i, _)) = yo.fila(id) {
                yo.modelo.remove(i);
            }
            if yo.modelo.row_count() == 0 {
                monitores::mostrar(AVISOS, false);
            }
        });
    }
}

struct Isla {
    panel: PanelIsla,
    mons: Vec<Monitor>,
    med: Medidas,
    espera: slint::Timer,
    /// La notificacion que muestra
    actual: RefCell<Option<Aviso>>,
}

impl Isla {
    /// `modo` es "cancion", "aviso" o "llamada"; lo que muestra ya esta puesto. Da la escala del monitor donde salio.
    fn abrir(self: &Rc<Self>, modo: &str, alto: f32) -> Option<f32> {
        let llamada = modo == "llamada";
        // Salen del mismo lugar: con el tablero abierto se taparian. Una llamada si va encima, y nada la saca
        if !llamada && (ui_tablero::abierto() || self.llaman()) {
            return None;
        }
        let otro = || (self.mons.iter().copied()).find(|m| llamada && !monitores::tapado(m));
        let m = monitor_libre(&self.mons).or_else(otro)?;
        let (p, k) = (&self.panel, m.escala);
        p.set_modo(modo.into());
        let ancho = ANCHO_ISLA + 2.0 * self.med.cajones;
        let w = p.window();
        crate::tamano::medir(w, ancho, alto);
        w.set_position(Sitio::Arriba.donde(&m, &self.med, (ancho, alto)));
        monitores::mostrar(ISLA, true);
        if llamada {
            monitores::al_frente(ISLA);
        }
        p.set_abierto(true);
        self.cerrar_en(4000);
        Some(k)
    }

    /// Hay una llamada a la vista, o lo que contestaron.
    fn llaman(&self) -> bool {
        self.panel.get_abierto() && self.panel.get_modo() == "llamada"
    }

    fn cerrar_en(self: &Rc<Self>, ms: u64) {
        let yo = self.clone();
        let hacer = move || yo.cerrar();
        let ms = Duration::from_millis(ms);
        self.espera.start(slint::TimerMode::SingleShot, ms, hacer);
    }

    fn cerrar(self: &Rc<Self>) {
        self.panel.set_abierto(false);
        // El cajon tarda 350 ms en esconderse; recien ahi se va la ventana
        let ms = Duration::from_millis(380);
        self.espera.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(ISLA, false)
        });
    }

    /// Con el mouse encima no se va.
    fn encima(self: &Rc<Self>, v: bool) {
        // Una llamada dura lo suyo, pase lo que pase con el mouse
        if !self.panel.get_abierto() || self.llaman() {
            return;
        }
        if v {
            self.espera.stop();
        } else {
            self.cerrar_en(250);
        }
    }

    fn cancion(self: &Rc<Self>, c: Cancion, nueva: bool) {
        let p = &self.panel;
        p.set_titulo_cancion(c.titulo.into());
        p.set_artista(c.artista.into());
        p.set_suena(c.suena);
        p.set_puede_mezclar(c.mezclar.is_some());
        p.set_mezcla(c.mezclar.unwrap_or(false));
        p.set_puede_repetir(c.repetir.is_some());
        p.set_repite(c.repetir.unwrap_or(0));
        p.set_tapa(c.tapa.map(Image::from_rgba8).unwrap_or_default());
        if nueva && si(Opcion::Isla) && !avisos::no_molestar() {
            self.abrir("cancion", ALTO_CANCION);
        }
    }

    /// true = salio.
    fn aviso(self: &Rc<Self>, a: Aviso) -> bool {
        let p = &self.panel;
        *self.actual.borrow_mut() = Some(a.clone());
        p.set_app(a.app.nombre.to_uppercase().into());
        p.set_app_icono(crate::apps::para(a.app.icono, 40.0, p.window()));
        p.set_titulo_aviso(a.titulo.into());
        p.set_cuerpo(a.cuerpo.into());
        self.abrir("aviso", ALTO_AVISO).is_some()
    }
}

impl Isla {
    /// Lo que se toco en la notificacion: "abrir" su programa, "descartar"la o "callar" todo (CAE-117).
    fn tocar(self: &Rc<Self>, que: &str) {
        let Some(a) = self.actual.borrow_mut().take() else {
            return;
        };
        match que {
            "abrir" => novedades::abrir(&a.app),
            "callar" => avisos::poner_no_molestar(true),
            _ => {}
        }
        // Ya se atendio; si se callo, sigue en el historial para despues
        if que != "callar" {
            avisos::descartar(Some(a.hora));
        }
        self.cerrar();
        if let Some(c) = CAMBIO.with_borrow(|c| c.clone()) {
            c();
        }
        // El punto de la barra
        crate::ventanas::avisar();
    }
}

/// Hace algo con la isla, desde cualquier hilo.
fn con_la_isla(f: impl FnOnce(Rc<Isla>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(i) = LA_ISLA.with_borrow(|i| i.clone()) {
            f(i);
        }
    });
}

// --- Las llamadas de las notitas (CAE-110): las maneja ui_notas, desde el hilo de las ventanas ---

/// `entra`: con las respuestas sugeridas; si no, la que se hace desde aca. false = no hay donde mostrarla.
pub fn llamada(entra: bool, nombre: &str, texto: &str, foto: impl Fn(u32) -> Image) -> bool {
    let Some(i) = LA_ISLA.with_borrow(|i| i.clone()) else {
        return false;
    };
    let p = &i.panel;
    p.set_llamada_estado(if entra { 0 } else { 1 });
    p.set_llamada_nombre(nombre.into());
    p.set_llamada_texto(texto.into());
    let Some(k) = i.abrir("llamada", ALTO_LLAMADA) else {
        return false;
    };
    p.set_llamada_foto(foto((60.0 * k) as u32));
    i.espera.stop();
    true
}

/// Como termino la que se hizo, y si fue porque contestaron. false = ya no estaba a la vista.
pub fn llamada_dice(texto: &str, contesto: bool) -> bool {
    let Some(i) = LA_ISLA.with_borrow(|i| i.clone()).filter(|i| i.llaman()) else {
        return false;
    };
    i.panel.set_llamada_estado(if contesto { 2 } else { 3 });
    i.panel.set_llamada_texto(texto.into());
    i.cerrar_en(5000);
    true
}

pub fn llamada_fin() {
    if let Some(i) = LA_ISLA.with_borrow(|i| i.clone()).filter(|i| i.llaman()) {
        i.cerrar();
    }
}

/// Crea las dos ventanas y arranca lo que las llena. `cambio` avisa, en el hilo de las ventanas, que las
/// notificaciones son otras.
pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    cambio: impl Fn() + 'static,
) -> Result<(slint::Weak<PanelIsla>, slint::Weak<PanelAvisos>), slint::PlatformError> {
    CAMBIO.set(Some(Rc::new(cambio)));

    let panel = PanelAvisos::new()?;
    let modelo = Rc::new(VecModel::default());
    panel.set_tostadas(modelo.clone().into());
    panel.set_animar(cfg.movimiento.animaciones);
    let de_avisos = panel.as_weak();
    panel.show()?;
    PILA.set(Some(Rc::new(Pila {
        panel,
        modelo,
        mons: mons.to_vec(),
        med: cfg.medidas,
        numero: Cell::new(0),
    })));

    let panel = PanelIsla::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    let de_isla = panel.as_weak();
    panel.show()?;
    let tx = medios::arrancar(|c, nueva| {
        if let Some(c) = c {
            con_la_isla(move |i| i.cancion(c, nueva));
        }
    });
    panel.on_control(move |que| {
        let _ = tx.send(Pedido::de_boton(&que));
    });
    let isla = Rc::new(Isla {
        panel,
        mons: mons.to_vec(),
        med: cfg.medidas,
        espera: slint::Timer::default(),
        actual: RefCell::default(),
    });
    let i = isla.clone();
    isla.panel.on_encima(move |v| i.encima(v));
    isla.panel.on_contestar(crate::ui_notas::contestar);
    let i = isla.clone();
    isla.panel.on_tocar_aviso(move |que| i.tocar(&que));
    // Si la isla va a mostrar la notificacion, Windows no muestra la suya (CAE-118)
    let donde = mons.to_vec();
    carteles::arrancar(move || {
        si(Opcion::Isla)
            && si(Opcion::SoloIsla)
            && !avisos::no_molestar()
            && monitor_libre(&donde).is_some()
    });
    LA_ISLA.set(Some(isla));

    avisos::arrancar(
        |a| {
            if si(Opcion::Isla) && !avisos::no_molestar() {
                con_la_isla(move |i| match i.aviso(a) {
                    true => carteles::atendido(),
                    false => carteles::devolver(),
                });
            } else {
                carteles::devolver();
            }
        },
        || {
            // La barra marca de que programa es (CAE-111)
            crate::ventanas::avisar();
            let _ = slint::invoke_from_event_loop(|| {
                if let Some(c) = CAMBIO.with_borrow(|c| c.clone()) {
                    c();
                }
            });
        },
    );
    Ok((de_isla, de_avisos))
}
