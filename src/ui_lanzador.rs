//! El lanzador (CAE-58): busca y abre apps, hace cuentas y tiene las acciones, los fondos, los colores, los
//! atajos, los emojis y el portapapeles. Se abre con la tecla Win, Alt+Espacio o el logo.

use crate::agenda;
use crate::ajustes::Opcion;
use crate::apps;
use crate::archivos::{self, Hallado};
use crate::avisos;
use crate::config::{Config, Lado, Medidas};
use crate::de_windows::{self, Ajuste};
use crate::emojis;
use crate::estado;
use crate::fondos::{self, Fondo};
use crate::idioma::{frase, tr};
use crate::inicio;
use crate::juegos::{self, Juego};
use crate::lanzador::{self, entender, normal, puntaje, Modo};
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::musica::{self, Cancion};
use crate::perfiles::{self, Perfil};
use crate::portapapeles::{self, Copiado};
use crate::recientes;
use crate::sharex;
use crate::sistema::{self, Energia};
use crate::tema;
use crate::ui_agenda;
use crate::ui_avisos::{avisar, Tipo};
use crate::ui_color;
use crate::ui_tablero;
use crate::ventanas;
use crate::widgets::Forma;
use crate::{
    ajustes, consola, ui_ajustes, ui_inactividad, ui_utilidades, AppFijada, BloqueConsola,
    FilaFicha, FilaLanzador, FondoLanzador, PanelLanzador,
};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

pub const TITULO: &str = "ferraria-lanzador";
/// Medidas en px logicos (como en ui/panel-lanzador.slint).
const ANCHO: f32 = 640.0;
const ALTO: f32 = 574.0;
/// Lo que se achica sin el encabezado o solo con las apps fijadas (CAE-145).
const BAJO: [f32; 3] = [0.0, 44.0, 104.0];
/// Cuanto se ensancha, mitad para cada lado (CAE-101), para mostrar lo de una app (CAE-94).
const FICHA: f32 = 270.0;
/// Cuanto hay que quedarse sobre una app para que salga.
const POSADO: Duration = Duration::from_millis(350);
/// Cuantos archivos recientes muestra.
const RECIENTES: usize = 5;
/// Cuantos resultados entran en la lista.
const MAXIMO: usize = 40;
/// Cuantos archivos de los discos (CAE-81). Se ven pocos; los demas, con "Show N more" (CAE-127).
const ARCHIVOS: usize = 30;
/// Lo que miden las filas, sus titulos de seccion y el espacio entre ellas (CAE-127): igual que en el .slint.
const ALTO_FILA: f32 = 56.0;
const ALTO_MAS: f32 = 42.0;
const ALTO_TITULO: f32 = 26.0;
const ENTRE: f32 = 2.0;
/// Desde este puntaje el nombre tiene lo escrito tal cual; por debajo, solo sus letras en orden (CAE-127).
const TAL_CUAL: f32 = 400.0;

/// Las partes de lo buscado (CAE-127), en el orden en que se ven de abajo hacia arriba.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Seccion {
    Ventanas,
    Apps,
    Juegos,
    Ajustes,
    Archivos,
    Carpetas,
}

impl Seccion {
    fn titulo(self) -> &'static str {
        match self {
            Seccion::Ventanas => "Open windows",
            Seccion::Apps => "Apps",
            Seccion::Juegos => "Games",
            Seccion::Ajustes => "Settings",
            Seccion::Archivos => "Files",
            Seccion::Carpetas => "Folders",
        }
    }

    /// Cuantas se ven antes de "Show N more".
    fn tope(self) -> usize {
        match self {
            Seccion::Apps | Seccion::Archivos => 4,
            Seccion::Ventanas | Seccion::Juegos | Seccion::Ajustes | Seccion::Carpetas => 3,
        }
    }
}
/// Cuantas canciones se piden (CAE-136).
const CANCIONES: usize = 8;
/// Cuantas apps puede tener la franja de arriba (CAE-114). Se ven seis; las demas, con la ruedita.
const FIJADAS: usize = 10;
/// Cuanto mide la que esta abajo del mouse, en px logicos; las demas, 32.
const CRECIDA: f32 = 39.0;
/// Cada cuanto se vuelve a leer el menu Inicio y la lista de fondos.
const FRESCO: Duration = Duration::from_secs(600);
/// Cuantas miniaturas se preparan a cada lado de la elegida.
const ALREDEDOR: usize = 6;

pub const FONDOS: &str = "/wallpaper ";
pub const ATAJOS: &str = "/shortcuts ";
pub const EMOJIS: &str = ":";
pub const PORTAPAPELES: &str = "/clip ";
const VARIANTE: &str = "/variant ";
const ESQUEMA: &str = "/scheme ";
const CONSOLA: &str = ">";

pub const VARIANTES: [(&str, &str); 9] = [
    ("tonalspot", "Tonal Spot"),
    ("vibrant", "Vibrant"),
    ("expressive", "Expressive"),
    ("fidelity", "Fidelity"),
    ("content", "Content"),
    ("fruitsalad", "Fruit Salad"),
    ("rainbow", "Rainbow"),
    ("neutral", "Neutral"),
    ("monochrome", "Monochrome"),
];

pub const LISTA_ATAJOS: [(&str, &str); 28] = [
    ("Win", "Open the launcher"),
    ("Alt + Space", "Open the launcher"),
    ("Win + Alt + A", "Dashboard"),
    ("Win + Alt + U", "Utilities"),
    ("Win + Alt + C", "Color picker"),
    ("Win + Alt + P", "Power menu"),
    ("Win + Alt + S", "Ferraria settings"),
    ("Win + Alt + V", "Clipboard history"),
    ("Win + Alt + .", "Emojis"),
    ("Win + Alt + K", "This cheat sheet"),
    ("Alt + E", "Wallpapers"),
    ("Hover the top edge", "Dashboard"),
    ("Hover the right edge", "Volume, microphone and brightness"),
    ("Top right corner", "Task view"),
    ("Bottom right corner", "Utilities"),
    ("Hover the logo", "Tiling or floating windows"),
    ("Wheel on the workspaces", "Change workspace"),
    ("Alt + 1 … 0", "Go to a workspace"),
    ("Alt + Shift + 1 … 0", "Move the window to a workspace"),
    ("Win + ← → ↑ ↓", "Snap, maximize or minimize the window"),
    ("Win + Z", "Snap layouts"),
    ("Win + Shift + S", "Capture an area"),
    ("Win + Alt + R", "Record the screen (Xbox Game Bar)"),
    (
        "/ in the launcher",
        "Every command: wallpapers, colors, clipboard, power and more",
    ),
    (
        "> in the launcher",
        "A console: type a command and see what it answers",
    ),
    (": in the launcher", "Find an emoji"),
    ("/agenda in the launcher", "Your agenda, or add to it: /agenda call the bank tomorrow 15:00"),
    (
        "/pdf, /xls, /app, /settings… in the launcher",
        "Only that kind: also /games /yt /img /doc /ppt /pbi /video /music /folder or any extension",
    ),
];

/// La pagina de YouTube Music, en el navegador: con lo escrito, o los accesos si no hay nada (CAE-136).
fn de_youtube(buscado: &str) -> Filas {
    let fila = |icono, titulo: &str, detalle: &str, donde: String| {
        let url = format!("https://music.youtube.com/{donde}");
        (
            simbolo(icono, titulo, detalle),
            Accion::AbrirCon(url, String::new()),
        )
    };
    if buscado.is_empty() {
        let mut v = vec![
            fila(
                "\u{e405}",
                "YouTube Music",
                "Type a song to search it, or Enter to open",
                String::new(),
            ),
            fila(
                "\u{e87d}",
                "Liked music",
                "YouTube Music",
                "playlist?list=LM".into(),
            ),
            fila("\u{e030}", "Library", "YouTube Music", "library".into()),
        ];
        titular(&mut v, "YouTube Music");
        return v;
    }
    let donde = format!("search?q={}", crate::web::escapar(buscado));
    vec![fila("\u{e8b6}", buscado, "Search on YouTube Music", donde)]
}

/// El titulo va arriba de su seccion, y la lista va de abajo hacia arriba salvo que el panel salga de arriba (CAE-142).
fn titular(filas: &mut [(FilaLanzador, Accion)], titulo: &str) {
    let de_arriba = ajustes::sitio(Panel::Lanzador).lado() == Lado::Arriba;
    let una = if de_arriba {
        filas.first_mut()
    } else {
        filas.last_mut()
    };
    if let Some((f, _)) = una {
        f.seccion = tr(titulo).into();
    }
}

type Pixeles = SharedPixelBuffer<Rgba8Pixel>;
type Filas = Vec<(FilaLanzador, Accion)>;

/// Lo que hace una fila al elegirla.
#[derive(Clone)]
enum Accion {
    Nada,
    App(String),
    /// "Show N more": muestra toda la seccion (CAE-127)
    Mas(Seccion),
    /// Un juego (CAE-127) o algo de Windows (CAE-129): lo que se abre y sus parametros
    AbrirCon(String, String),
    /// Un archivo o una carpeta de los discos (CAE-81)
    Archivo(String),
    /// Una de YouTube Music (CAE-136)
    Cancion(Cancion),
    Ventana(isize),
    /// Copia el resultado de una cuenta
    Copiar(String),
    /// Copia y pega en la ventana de antes
    Pegar(&'static str),
    Copiado(Copiado),
    /// Va a otro modo
    Escribir(&'static str),
    AlAzar,
    Claridad,
    /// El modo juego (CAE-59)
    Juego,
    /// El selector de color (CAE-59)
    Color,
    /// Copiar el texto de una zona de la pantalla (CAE-107)
    Texto,
    /// Un modo de ShareX, si esta
    ShareX(&'static str),
    Variante(&'static str, &'static str),
    /// Sin id = los colores del fondo
    Esquema(String, String),
    MostrarOcultas,
    Configuracion,
    /// Los de Ferraria (CAE-60)
    Ajustes,
    /// La pantalla del reloj, sin esperar (CAE-62)
    Inactividad,
    Agenda(EnAgenda),
    Energia(Energia),
}

/// Lo de /agenda (CAE-162).
#[derive(Clone)]
enum EnAgenda {
    /// Crearla en esta PC, o prenderla si estaba apagada
    Crear,
    Abrir,
    /// Lo escrito, para anotar
    Anotar(String),
    /// Cambiar esa tarea
    Tarea(String),
}

/// Lo que hace cada cosa al costado de una app.
#[derive(Clone)]
enum Paso {
    /// Un archivo, o una pagina de los ajustes de Windows
    Abrir(String),
    /// Va arriba de todo en el lanzador, o deja de ir (CAE-95)
    Anclar(String),
    Carpeta(String),
    /// Un mail nuevo con ese archivo (CAE-159)
    Mail(String),
    /// Ese navegador, con ese perfil (CAE-163)
    Perfil(String, String),
}

/// Lo que se averigua de una app para mostrarlo al costado.
struct DeLaApp {
    id: String,
    recientes: Vec<(String, Option<Pixeles>)>,
    /// De un navegador, en lugar de los recientes (CAE-163)
    perfiles: Vec<(Perfil, Option<Pixeles>)>,
    programa: Option<String>,
    desinstalar: Option<String>,
}

/// Quien pidio ver lo de una app.
#[derive(Clone, Copy, PartialEq)]
enum Pedido {
    /// El mouse se quedo arriba: si no hay recientes, no sale
    Solo,
    Clic,
    Teclado,
}

struct Abierta {
    hwnd: isize,
    titulo: String,
    programa: String,
    icono: Option<Pixeles>,
}

/// Lo que dice el portapapeles de Windows.
enum Historial {
    Leyendo,
    Apagado,
    Fallo,
    Hay(Vec<Copiado>),
}

/// Lo que contesto YouTube Music.
#[derive(Default)]
enum Canciones {
    #[default]
    Buscando,
    Fallo,
    Hay(Vec<(Cancion, Image)>),
}

/// Trae una ventana al frente.
pub type Traer = Arc<dyn Fn(isize) + Send + Sync>;

struct Lanzador {
    panel: PanelLanzador,
    mons: Vec<Monitor>,
    med: Medidas,
    traer: Traer,
    /// La del monitor donde se abrio: los iconos se preparan de ese tamano (CAE-114)
    escala: Cell<f32>,
    /// En que monitor se abrio
    donde: Cell<Option<Monitor>>,
    /// La ventana que tenia el teclado, para devolverselo
    antes: Cell<isize>,
    tuvo: Cell<bool>,
    cerrado: Cell<Option<Instant>>,
    abierto: Cell<Option<Instant>>,
    vigia: slint::Timer,
    cierre: slint::Timer,
    posado: slint::Timer,
    /// Lo que hace cada cosa del costado, y el numero del ultimo que se pidio
    pasos: RefCell<Vec<Paso>>,
    ficha: Cell<u32>,

    modo: Cell<Modo>,
    filas: Rc<VecModel<FilaLanzador>>,
    bloques: Rc<VecModel<BloqueConsola>>,
    acciones: RefCell<Vec<Accion>>,
    recuerdo: RefCell<estado::Lanzador>,
    apps: RefCell<Vec<(inicio::App, Image)>>,
    /// Los juegos instalados de Steam (CAE-127)
    juegos: RefCell<Vec<(Juego, Image)>>,
    /// La configuracion y las herramientas de Windows (CAE-129)
    de_windows: RefCell<Vec<(Ajuste, Image)>>,
    apps_leidas: Cell<Option<Instant>>,
    /// Las de la franja de arriba, en orden (CAE-114)
    fijadas: RefCell<Vec<String>>,
    /// Lo buscado en los discos y lo encontrado, con su icono (CAE-81)
    archivos: RefCell<(String, Vec<(Hallado, Image)>)>,
    archivos_pedidos: RefCell<String>,
    /// Lo buscado en YouTube Music y lo que hay, con su tapa (CAE-136)
    canciones: RefCell<(String, Canciones)>,
    /// Las secciones abiertas con "Show N more", para lo escrito (CAE-127)
    desplegadas: RefCell<(String, Vec<Seccion>)>,
    abiertas: RefCell<Vec<Abierta>>,
    copiado: RefCell<Historial>,
    /// Cuantas veces Windows no contesto
    intentos: Cell<u32>,
    /// Lo ultimo que se mostro de la consola y por donde va el historial (CAE-184)
    vuelta: Cell<u32>,
    anterior: Cell<Option<usize>>,
    dibujos: RefCell<HashMap<&'static str, Image>>,

    tira: Rc<VecModel<FondoLanzador>>,
    fondos: RefCell<Vec<Fondo>>,
    leyendo_fondos: Cell<bool>,
    actual: RefCell<Option<PathBuf>>,
    /// Los fondos que coinciden con lo escrito, en el orden de la tira
    vistos: RefCell<Vec<Fondo>>,
    minis: RefCell<HashMap<PathBuf, (Image, Image)>>,
    /// Cambia con cada pedido de miniaturas: el hilo del pedido anterior se corta
    pedido: Arc<AtomicU32>,
}

thread_local! {
    static EL_LANZADOR: RefCell<Option<Rc<Lanzador>>> = const { RefCell::new(None) };
}

fn el_lanzador() -> Option<Rc<Lanzador>> {
    EL_LANZADOR.with_borrow(|l| l.clone())
}

/// Desde otro hilo.
fn con_el_lanzador(f: impl FnOnce(Rc<Lanzador>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(l) = el_lanzador() {
            f(l);
        }
    });
}

/// Un hilo que puede hablar con Windows (COM).
fn aparte(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        f()
    });
}

/// Lo abre en ese monitor (None = donde esta el mouse) con eso escrito. Si ya estaba abierto en lo mismo,
/// lo cierra.
pub fn alternar(i: Option<usize>, escrito: &'static str) {
    let Some(l) = el_lanzador() else { return };
    // Es el lanzador agrandado: la misma tecla lo cierra (CAE-150)
    if crate::ui_mails::cerrar() {
        return;
    }
    if l.panel.get_abierto() {
        if escrito.is_empty() || entender(escrito).0 == l.modo.get() {
            return l.cerrar(true);
        }
        return l.escribir(escrito);
    }
    // El clic que lo cerro por perder el teclado no lo vuelve a abrir
    if (l.cerrado.get()).is_some_and(|c| c.elapsed() < Duration::from_millis(300)) {
        return;
    }
    let i = i.or_else(|| monitores::cual(&l.mons, monitores::mouse()));
    l.abrir(l.mons[i.unwrap_or(0)], escrito);
}

/// Vuelve de /mail (CAE-150) con lo que quedo escrito.
pub fn volver(escrito: &str, antes: isize) {
    let Some(l) = el_lanzador() else { return };
    let Some(m) = l.donde.get() else { return };
    // Ya estaba a la vista: aparece de una
    let animar = l.panel.get_animar();
    l.panel.set_animar(false);
    l.abrir(m, escrito);
    l.antes.set(antes);
    slint::Timer::single_shot(Duration::from_millis(50), move || {
        l.panel.set_animar(animar)
    });
}

/// Pone un fondo cualquiera de la carpeta o de Wallpaper Engine.
pub fn fondo_al_azar() {
    if let Some(l) = el_lanzador() {
        l.al_azar();
    }
}

/// Al soltar Win, esa tecla le llega al programa de atras, y Windows le da el teclado al que recibio lo ultimo:
/// pedirlo solo no alcanza (CAE-115).
fn tomar_teclado() {
    let mia = monitores::ventana(TITULO);
    unsafe { SetForegroundWindow(mia as HWND) };
    if ventanas::activa() != mia {
        ventanas::activar(mia);
    }
}

impl Lanzador {
    fn abrir(self: &Rc<Self>, m: Monitor, escrito: &str) {
        let (p, k) = (&self.panel, m.escala);
        self.donde.set(Some(m));
        let s = ajustes::sitio(Panel::Lanzador);
        p.set_lado(s.lado() as i32);
        p.set_esquina(s.esquina());
        // Sin las fijadas, el bajo no tendria nada adentro
        let forma = match ajustes::encabezados().lanzador {
            Forma::Bajo if !ajustes::si(Opcion::Fijadas) => Forma::Sin,
            f => f,
        } as i32;
        p.set_cabecera(forma);
        let alto = ALTO - BAJO[forma as usize];
        let t = s.con_curvas((ANCHO + FICHA, alto), self.med.cajones);
        crate::tamano::medir(p.window(), t.0, t.1);
        p.window().set_position(s.donde(&m, &self.med, t));
        self.cierre.stop();
        p.set_primera_fijada(0);
        self.tuvo.set(false);
        self.intentos.set(0);
        *self.recuerdo.borrow_mut() = estado::leer().lanzador;
        self.abiertas.borrow_mut().clear();
        if self.escala.replace(k) != k {
            // En otro monitor los iconos tienen otro tamano
            self.apps_leidas.set(None);
            *self.archivos.borrow_mut() = Default::default();
            *self.canciones.borrow_mut() = Default::default();
            self.archivos_pedidos.borrow_mut().clear();
            // Si no hubo respuesta, la proxima vez pregunta de nuevo
            if !matches!(self.canciones.borrow().1, Canciones::Hay(_)) {
                *self.canciones.borrow_mut() = Default::default();
            }
        }
        // Que el modo cuente como nuevo: vuelve a leer lo que haga falta
        self.modo.set(Modo::Apps);
        self.escribir(escrito);

        monitores::mostrar(TITULO, true);
        unsafe {
            self.antes.set(GetForegroundWindow() as isize);
        }
        tomar_teclado();
        p.invoke_enfocar();
        p.set_abierto(true);
        self.abierto.set(Some(Instant::now()));
        let yo = self.clone();
        let ms = Duration::from_millis(80);
        self.vigia
            .start(slint::TimerMode::Repeated, ms, move || yo.vigilar());

        self.leer_apps();
        archivos::calentar();
        aparte(|| {
            let v: Vec<Abierta> = ventanas::tareas()
                .into_iter()
                .map(|t| {
                    let a = apps::de_ventana(t.hwnd);
                    let (programa, icono) = a.map(|a| (a.nombre, a.icono)).unwrap_or_default();
                    Abierta {
                        hwnd: t.hwnd,
                        titulo: t.titulo,
                        programa,
                        icono,
                    }
                })
                .collect();
            con_el_lanzador(move |l| {
                *l.abiertas.borrow_mut() = v;
                l.repintar(Modo::Apps);
            });
        });
    }

    /// Mientras esta abierto: si otra ventana toma el teclado, se cierra.
    fn vigilar(self: &Rc<Self>) {
        if self.modo.get() == Modo::Consola && self.vuelta.get() != consola::vuelta() {
            self.pintar_consola();
        }
        let mia = monitores::ventana(TITULO);
        if ventanas::activa() == mia {
            self.tuvo.set(true);
            // Slint le saca el foco al campo si llega una tecla antes de que se vea, y al abrir con Win esa tecla
            // sigue apretada (CAE-79). Si ya lo tiene, esto no hace nada
            self.panel.invoke_enfocar();
        } else if self.tuvo.get() {
            self.cerrar(false);
        } else {
            // Windows no se lo dio: se insiste, que sin teclado no sirve
            tomar_teclado();
        }
    }

    /// `devolver`: el teclado vuelve a la ventana de antes.
    fn cerrar(self: &Rc<Self>, devolver: bool) {
        if !self.panel.get_abierto() {
            return;
        }
        self.vigia.stop();
        self.soltar_ficha();
        self.panel.set_abierto(false);
        self.cerrado.set(Some(Instant::now()));
        if devolver && ventanas::activa() == monitores::ventana(TITULO) {
            unsafe { SetForegroundWindow(self.antes.get() as HWND) };
        }
        self.pedido.fetch_add(1, Ordering::Relaxed);
        let yo = self.clone();
        let ms = Duration::from_millis(380);
        self.cierre
            .start(slint::TimerMode::SingleShot, ms, move || {
                monitores::mostrar(TITULO, false);
                // Cerrado no ocupa memoria de mas ni se queda con lo copiado
                yo.filas.set_vec(Vec::new());
                yo.tira.set_vec(Vec::new());
                yo.acciones.borrow_mut().clear();
                yo.panel.set_ficha_recientes(ModelRc::default());
                yo.panel.set_ficha_acciones(ModelRc::default());
                yo.pasos.borrow_mut().clear();
                yo.vistos.borrow_mut().clear();
                yo.minis.borrow_mut().clear();
                yo.dibujos.borrow_mut().clear();
                *yo.copiado.borrow_mut() = Historial::Leyendo;
            });
    }

    /// Escribe por el usuario.
    fn escribir(self: &Rc<Self>, t: &str) {
        self.panel.invoke_poner(t.into());
        self.escrito();
    }

    fn escrito(self: &Rc<Self>) {
        let t = self.panel.get_consulta();
        if let (true, Some(m)) = (crate::ui_mails::es(&t), self.donde.get()) {
            // Se agranda y pasa a ser la bandeja (CAE-150): ella lo tapa y recien ahi este se va, sin animacion
            let alto = ALTO - BAJO[self.panel.get_cabecera() as usize];
            crate::ui_mails::abrir(m, &t, alto, self.antes.get());
            self.cerrar(false);
            slint::Timer::single_shot(Duration::from_millis(50), || {
                monitores::mostrar(TITULO, false)
            });
            return;
        }
        self.pintar(true)
    }

    // --- La consola (CAE-184) ---

    fn pintar_consola(&self) {
        self.vuelta.set(consola::vuelta());
        let p = &self.panel;
        let bloques = consola::ver().into_iter().map(|b| BloqueConsola {
            orden: b.orden.into(),
            salida: b.salida.into(),
            andando: b.andando,
        });
        let v: Vec<_> = bloques.collect();
        let igual = self.bloques.row_count() == v.len();
        if igual {
            // Solo lo que cambio: volver a armar todo haria saltar la lista
            for (i, b) in v.into_iter().enumerate() {
                if self.bloques.row_data(i).as_ref() != Some(&b) {
                    self.bloques.set_row_data(i, b);
                }
            }
        } else {
            self.bloques.set_vec(v);
        }
        p.set_detalle(consola::carpeta().into());
        p.invoke_consola_al_final();
    }

    fn a_la_consola(self: &Rc<Self>, en_ventana: bool) {
        let (_, orden) = entender(&self.panel.get_consulta());
        self.anterior.set(None);
        let r = if en_ventana {
            self.cerrar(false);
            consola::en_ventana(&orden)
        } else {
            self.panel.invoke_poner(CONSOLA.into());
            consola::escribir(&orden)
        };
        if let Err(e) = r {
            avisar(
                "\u{eb8e}",
                "The console did not open",
                &e.to_string(),
                Tipo::Alerta,
            );
        }
        if !en_ventana {
            self.pintar_consola();
        }
    }

    /// Lo que se escribio antes: -1 = mas viejo, 1 = mas nuevo.
    fn recorrer(&self, d: i32) {
        let h = consola::historial();
        let ahora = self.anterior.get().unwrap_or(h.len());
        let i = if d < 0 {
            ahora.saturating_sub(1)
        } else {
            (ahora + 1).min(h.len())
        };
        self.anterior.set(Some(i));
        let t = h.get(i).map_or("", String::as_str);
        self.panel.invoke_poner(format!("{CONSOLA}{t}").into());
    }

    /// Llego algo que estaba faltando: si se esta viendo ese modo, se vuelve a armar.
    fn repintar(self: &Rc<Self>, modo: Modo) {
        if self.panel.get_abierto() && self.modo.get() == modo {
            self.pintar(false);
        }
    }

    /// Si se instalo o se saco algo desde la ultima lectura, se lee todo de nuevo (CAE-82). Sin los iconos, la lista
    /// es rapida, y va en otro hilo: no demora la apertura.
    fn mirar_instaladas(&self) {
        aparte(|| {
            let hay: Vec<_> = inicio::lista().into_iter().map(|a| a.id).collect();
            con_el_lanzador(move |l| {
                // Sin ninguna, la primera lectura todavia no termino
                let cambio = {
                    let apps = l.apps.borrow();
                    !apps.is_empty()
                        && !hay.is_empty()
                        && !hay.iter().eq(apps.iter().map(|(a, _)| &a.id))
                };
                if cambio {
                    l.apps_leidas.set(None);
                    l.leer_apps();
                }
            });
        });
    }

    fn leer_apps(self: &Rc<Self>) {
        if (self.apps_leidas.get()).is_some_and(|c| c.elapsed() < FRESCO) {
            return self.mirar_instaladas();
        }
        self.apps_leidas.set(Some(Instant::now()));
        let lado = (32.0 * self.escala.get()).round() as u32;
        aparte(move || {
            let v: Vec<_> = inicio::lista()
                .into_iter()
                .map(|a| {
                    let i = inicio::icono(&a.id, lado);
                    (a, i)
                })
                .collect();
            let juegos: Vec<_> = juegos::instalados()
                .into_iter()
                .map(|j| {
                    let i = match (&j.foto, &j.icono_de) {
                        (Some(f), _) => imagen_de(f, lado),
                        (None, Some(p)) => icono_de(&p.to_string_lossy(), lado),
                        _ => None,
                    };
                    (j, i)
                })
                .collect();
            let de_windows: Vec<_> = de_windows::lista()
                .into_iter()
                .map(|a| {
                    let i = a.icono_de.as_ref().and_then(|r| icono_de(r, lado));
                    (a, i)
                })
                .collect();
            con_el_lanzador(move |l| {
                *l.de_windows.borrow_mut() = de_windows
                    .into_iter()
                    .map(|(a, i)| (a, i.map(Image::from_rgba8).unwrap_or_default()))
                    .collect();
                *l.juegos.borrow_mut() = juegos
                    .into_iter()
                    .map(|(j, i)| (j, i.map(Image::from_rgba8).unwrap_or_default()))
                    .collect();
                *l.apps.borrow_mut() = v
                    .into_iter()
                    .map(|(a, i)| (a, i.map(Image::from_rgba8).unwrap_or_default()))
                    .collect();
                // Para que la franja tome los iconos nuevos
                l.fijadas.borrow_mut().clear();
                l.repintar(Modo::Apps);
            });
        });
    }

    fn leer_fondos(self: &Rc<Self>) {
        if self.leyendo_fondos.replace(true) {
            return;
        }
        let carpeta = ajustes::otros().fondos;
        std::thread::spawn(move || {
            let (v, actual) = (fondos::lista(&carpeta), fondos::actual());
            con_el_lanzador(move |l| {
                l.leyendo_fondos.set(false);
                *l.fondos.borrow_mut() = v;
                *l.actual.borrow_mut() = actual;
                l.repintar(Modo::Fondos);
            });
        });
    }

    fn leer_copiado(self: &Rc<Self>) {
        *self.copiado.borrow_mut() = Historial::Leyendo;
        let yo = self.clone();
        let _ = slint::spawn_local(async move {
            let r = portapapeles::leer().await;
            // Cerrado no se guarda
            if !yo.panel.get_abierto() {
                return;
            }
            // Al abrirse directo en este modo, Windows contesta recien cuando tiene el teclado
            if r.is_err() && yo.intentos.get() < 8 {
                yo.intentos.set(yo.intentos.get() + 1);
                let ms = Duration::from_millis(80);
                return slint::Timer::single_shot(ms, move || yo.leer_copiado());
            }
            yo.intentos.set(0);
            *yo.copiado.borrow_mut() = match r {
                Ok(Some(v)) => Historial::Hay(v),
                Ok(None) => Historial::Apagado,
                Err(_) => Historial::Fallo,
            };
            yo.repintar(Modo::Portapapeles);
        });
    }

    /// Arma los resultados de lo escrito. `desde_cero`: elige el primero.
    fn pintar(self: &Rc<Self>, desde_cero: bool) {
        let p = &self.panel;
        // Las filas cambian de lugar
        self.soltar_ficha();
        self.pintar_fijadas();
        let (modo, texto) = entender(&p.get_consulta());
        let t = normal(&texto);
        // "/rpp" no es ninguna orden: son los archivos de ese tipo
        let ordenes = (modo == Modo::Acciones)
            .then(|| self.de_ordenes(&t))
            .filter(|v| !v.is_empty());
        let (modo, texto) = if modo == Modo::Acciones && ordenes.is_none() {
            (Modo::Apps, p.get_consulta().trim().to_string())
        } else {
            (modo, texto)
        };
        let cambio = self.modo.replace(modo) != modo;
        let (titulo, detalle) = match modo {
            Modo::Apps => (saludo(), ui_tablero::fecha()),
            Modo::Acciones => ("Commands", tr("Theme, session and tools").into()),
            Modo::Consola => ("Console", consola::carpeta()),
            Modo::Fondos => (
                "Wallpapers",
                tr("The colors follow the one you pick").into(),
            ),
            Modo::Variantes => ("Variants", tr("Material You dynamic palettes").into()),
            Modo::Esquemas => ("Color schemes", tr("Fixed palettes, light or dark").into()),
            Modo::Atajos => ("Shortcuts", tr("Everything from the keyboard").into()),
            Modo::Emojis => ("Emojis", tr("Enter to paste").into()),
            Modo::Portapapeles => ("Clipboard", tr("Windows history, Enter to paste").into()),
        };
        p.set_titulo(tr(titulo).into());
        p.set_detalle(detalle.into());
        p.set_modo(modo as i32);
        if modo == Modo::Fondos {
            if cambio {
                self.leer_fondos();
            }
            return self.pintar_fondos(&texto, desde_cero || cambio);
        }
        if modo == Modo::Consola {
            p.set_vacio(tr("Type a command and press Enter").into());
            self.filas.set_vec(Vec::new());
            self.acciones.borrow_mut().clear();
            return self.pintar_consola();
        }
        if cambio && modo == Modo::Portapapeles {
            self.leer_copiado();
        }
        let mut v = match modo {
            Modo::Apps => self.de_apps(&texto),
            Modo::Acciones => ordenes.unwrap_or_default(),
            Modo::Variantes => de_variantes(),
            Modo::Esquemas => de_esquemas(),
            Modo::Atajos => de_atajos(&t),
            Modo::Emojis => self.de_emojis(&texto),
            Modo::Portapapeles => self.de_copiado(&t),
            Modo::Fondos | Modo::Consola => Vec::new(),
        };
        if matches!(modo, Modo::Variantes | Modo::Esquemas) {
            v.retain(|(f, _)| puntaje(&f.titulo, &t) > 0.0);
        }
        let vacio = match modo {
            Modo::Apps if self.apps.borrow().is_empty() => "Loading applications…",
            Modo::Portapapeles => match *self.copiado.borrow() {
                Historial::Leyendo => "Reading the clipboard…",
                Historial::Fallo => "Windows did not share the clipboard history",
                _ => "Nothing here",
            },
            _ => "No results",
        };
        p.set_vacio(tr(vacio).into());
        let (mut filas, acciones): (Vec<_>, Vec<_>) = v.into_iter().unzip();
        // La lista va de abajo hacia arriba: cada una sabe cuanto hay debajo (CAE-127)
        let mut pos = 0.0;
        for f in &mut filas {
            let titulo = if f.seccion.is_empty() {
                0.0
            } else {
                ALTO_TITULO
            };
            f.alto = titulo + if f.mas { ALTO_MAS } else { ALTO_FILA };
            f.pos = pos;
            pos += f.alto + ENTRE;
        }
        p.set_largo((pos - ENTRE).max(0.0));
        let ultima = filas.len() as i32 - 1;
        self.filas.set_vec(filas);
        *self.acciones.borrow_mut() = acciones;
        if desde_cero || cambio {
            p.invoke_al_principio();
        } else {
            p.set_elegido(p.get_elegido().min(ultima).max(0));
            p.invoke_ver_elegido();
        }
    }

    // --- Las filas de cada modo ---

    fn de_apps(self: &Rc<Self>, texto: &str) -> Filas {
        if let Some(resto) = ui_agenda::buscado(texto) {
            return de_agenda(resto);
        }
        let mut v = Vec::new();
        if let Some(n) = lanzador::calcular(texto) {
            let n = lanzador::numero(n);
            let mut f = simbolo("\u{ea5f}", &format!("= {n}"), "Enter to copy the result");
            f.cuenta = true;
            v.push((f, Accion::Copiar(n)));
        }
        let (filtro, resto) = lanzador::filtro(texto);
        let t = normal(&resto);
        // Sin nada escrito, todas las apps, con las favoritas primero
        if t.is_empty() && filtro.is_none() {
            v.extend(self.apps_para(&t).into_iter().map(|(_, f, a)| (f, a)));
            return v;
        }
        if filtro == Some(lanzador::Filtro::YouTube) {
            return self.de_youtube(&resto);
        }
        // Lo escrito cambio: las secciones vuelven a cerrarse
        {
            let mut d = self.desplegadas.borrow_mut();
            if d.0 != texto {
                *d = (texto.to_string(), Vec::new());
            }
        }
        let solo_apps = filtro == Some(lanzador::Filtro::Apps);
        let solo_juegos = filtro == Some(lanzador::Filtro::Juegos);
        let mut ventanas = if filtro.is_none() && !t.is_empty() {
            self.ventanas_para(&t)
        } else {
            Vec::new()
        };
        let mut apps = if filtro.is_none() || solo_apps {
            self.apps_para(&t)
        } else {
            Vec::new()
        };
        let mut juegos = if filtro.is_none() || solo_juegos {
            self.juegos_para(&t, &apps)
        } else {
            Vec::new()
        };
        let solo_ajustes = filtro == Some(lanzador::Filtro::Ajustes);
        let de_windows = if filtro.is_none() || solo_ajustes {
            self.ajustes_para(&t)
        } else {
            Vec::new()
        };
        let (archivos, carpetas, aviso) = if solo_apps || solo_juegos || solo_ajustes {
            Default::default()
        } else {
            self.de_archivos(&normal(texto), filtro.is_some())
        };
        // Si algo tiene lo escrito tal cual (los archivos siempre), lo que solo tiene sus letras sueltas sobra
        let tal_cual = |v: &[(f32, FilaLanzador, Accion)]| v.iter().any(|(p, _, _)| *p >= TAL_CUAL);
        if tal_cual(&apps)
            || tal_cual(&ventanas)
            || tal_cual(&juegos)
            || !de_windows.is_empty()
            || !archivos.is_empty()
            || !carpetas.is_empty()
        {
            apps.retain(|(p, _, _)| *p >= TAL_CUAL);
            ventanas.retain(|(p, _, _)| *p >= TAL_CUAL);
            juegos.retain(|(p, _, _)| *p >= TAL_CUAL);
        }
        let ventanas: Filas = ventanas.into_iter().map(|(_, f, a)| (f, a)).collect();
        // Lo mejor va primero, solo: una app que tiene lo escrito; si no, una ventana; si no, lo que haya
        let punta = |v: &[(f32, FilaLanzador, Accion)]| v.first().map_or(0.0, |(p, _, _)| *p);
        let app_o_juego = punta(&apps).max(punta(&juegos));
        // Una pagina de Windows les gana solo si coincide bastante mejor: "pantalla" no es "Teclado en pantalla"
        let gana_ajuste = punta(&de_windows) > app_o_juego + 100.0;
        let fuerte = app_o_juego.max(punta(&de_windows)) >= 600.0;
        // Entre una app y un juego, el que mejor coincide
        let cual = if gana_ajuste {
            Seccion::Ajustes
        } else if punta(&juegos) > punta(&apps) {
            Seccion::Juegos
        } else {
            Seccion::Apps
        };
        // Con un filtro todo es de un tipo: va entero, sin uno destacado
        let mejor = if filtro.is_some() {
            None
        } else if fuerte || (ventanas.is_empty() && (app_o_juego > 0.0 || gana_ajuste)) {
            Some(cual)
        } else if !ventanas.is_empty() {
            Some(Seccion::Ventanas)
        } else if !archivos.is_empty() {
            Some(Seccion::Archivos)
        } else if !carpetas.is_empty() {
            Some(Seccion::Carpetas)
        } else {
            None
        };
        let apps: Filas = apps.into_iter().map(|(_, f, a)| (f, a)).collect();
        let juegos: Filas = juegos.into_iter().map(|(_, f, a)| (f, a)).collect();
        let de_windows: Filas = de_windows.into_iter().map(|(_, f, a)| (f, a)).collect();
        let mut secciones = [
            (Seccion::Ventanas, ventanas),
            (Seccion::Apps, apps),
            (Seccion::Juegos, juegos),
            (Seccion::Ajustes, de_windows),
            (Seccion::Archivos, archivos),
            (Seccion::Carpetas, carpetas),
        ];
        if let Some((_, filas)) = secciones.iter_mut().find(|(s, _)| Some(*s) == mejor) {
            let (mut f, a) = filas.remove(0);
            f.seccion = tr("Top result").into();
            v.push((f, a));
        }
        let desplegadas = self.desplegadas.borrow().1.clone();
        for (s, filas) in secciones {
            if filas.is_empty() {
                continue;
            }
            let todas = filtro.is_some() || desplegadas.contains(&s) || filas.len() <= s.tope() + 1;
            let quedan = filas.len().saturating_sub(s.tope());
            let desde = v.len();
            v.extend(
                filas
                    .into_iter()
                    .take(if todas { usize::MAX } else { s.tope() }),
            );
            if !todas {
                let mut f = simbolo("\u{e5cf}", &frase("Show {} more", &[&quedan]), "");
                f.mas = true;
                v.push((f, Accion::Mas(s)));
            }
            titular(&mut v[desde..], s.titulo());
        }
        v.extend(aviso);
        // Con "/music", ademas de los archivos
        let musica = |f: &lanzador::Filtro| matches!(f, lanzador::Filtro::Extensiones(e) if e.iter().any(|e| e == "mp3"));
        if filtro.as_ref().is_some_and(musica) && !resto.is_empty() {
            v.extend(self.de_youtube(&resto));
        }
        v
    }

    /// Los juegos de Steam que tienen lo escrito, del que mejor coincide; los que ya estan como app, no (CAE-127).
    fn juegos_para(
        &self,
        t: &str,
        apps: &[(f32, FilaLanzador, Accion)],
    ) -> Vec<(f32, FilaLanzador, Accion)> {
        let ya: Vec<String> = apps.iter().map(|(_, f, _)| normal(&f.titulo)).collect();
        let mut v: Vec<_> = (self.juegos.borrow().iter())
            .map(|(j, i)| (puntaje(&j.nombre, t), j, i))
            .filter(|(p, j, _)| *p > 0.0 && !ya.contains(&normal(&j.nombre)))
            .map(|(p, j, i)| {
                let mut f = suyo("\u{e5c3}", &j.nombre, &frase("{} game", &[&j.de]));
                if i.size().width > 0 {
                    f.tipo = 1;
                    f.imagen = i.clone();
                }
                (p, f, Accion::AbrirCon(j.abre.clone(), j.args.clone()))
            })
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v
    }

    /// La configuracion y las herramientas de Windows para lo escrito, de la que mejor coincide (CAE-129). Lo que el
    /// menu Inicio ya trae sale como app.
    fn ajustes_para(&self, t: &str) -> Vec<(f32, FilaLanzador, Accion)> {
        let apps: Vec<String> = (self.apps.borrow().iter())
            .map(|(a, _)| normal(&a.nombre))
            .collect();
        let mut v: Vec<_> = (self.de_windows.borrow().iter())
            .map(|(a, i)| (a.puntaje(t), a, i))
            .filter(|(p, a, _)| *p > 0.0 && !apps.contains(&normal(&a.nombre)))
            .map(|(p, a, i)| {
                let mut f = simbolo(a.icono, &a.nombre, a.detalle);
                if i.size().width > 0 {
                    f.tipo = 1;
                    f.imagen = i.clone();
                }
                (p, f, Accion::AbrirCon(a.abre.clone(), a.args.into()))
            })
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v
    }

    /// Las ventanas abiertas que tienen lo escrito, de la que mejor coincide.
    fn ventanas_para(&self, t: &str) -> Vec<(f32, FilaLanzador, Accion)> {
        let abiertas = self.abiertas.borrow();
        let mut a: Vec<_> = abiertas
            .iter()
            .map(|a| (puntaje(&a.titulo, t).max(puntaje(&a.programa, t)), a))
            .filter(|(p, _)| *p > 0.0)
            .collect();
        a.sort_by(|a, b| b.0.total_cmp(&a.0));
        a.into_iter()
            .map(|(p, a)| {
                let detalle = if a.programa.is_empty() {
                    tr("Open window").into()
                } else {
                    frase("Open window · {}", &[&a.programa])
                };
                let mut f = suyo("\u{e6fa}", &a.titulo, &detalle);
                if let Some(i) = &a.icono {
                    f.tipo = 1;
                    f.imagen = apps::para(Some(i.clone()), 32.0, self.panel.window());
                }
                (p, f, Accion::Ventana(a.hwnd))
            })
            .collect()
    }

    /// Las apps que tienen lo escrito, de la mejor; con cuanto coincide su nombre. Los otros accesos directos de una
    /// app que tambien va no salen: casi nunca se usan, y salen escribiendo lo suyo ("reap rewire") (CAE-127).
    fn apps_para(&self, t: &str) -> Vec<(f32, FilaLanzador, Accion)> {
        let r = self.recuerdo.borrow();
        let (apps, arriba) = (self.apps.borrow(), self.fijadas.borrow());
        let van: Vec<_> = apps
            .iter()
            .filter(|(a, _)| !r.ocultas.contains(&a.id))
            .map(|(a, i)| (a, i, puntaje(&a.nombre, t)))
            .filter(|(_, _, p)| *p > 0.0)
            .collect();

        let mut a: Vec<_> = van
            .iter()
            .filter_map(|&(a, i, p)| {
                // Es variante de otra que tambien va
                if van
                    .iter()
                    .any(|(b, _, _)| agrega(&b.nombre, &a.nombre).is_some())
                {
                    return None;
                }
                let favorita = r.favoritas.contains(&a.id);
                let extra = match (favorita, t.is_empty()) {
                    // Las de la franja ya estan a mano: en la lista van como las demas (CAE-114)
                    (true, true) if arriba.contains(&a.id) => 0.0,
                    (true, true) => 100_000.0,
                    (true, false) => 400.0,
                    _ => 0.0,
                };
                let veces = r.veces.get(&a.id).copied().unwrap_or(0).min(50) as f32;
                Some((p + veces * 6.0 + extra, a, i, favorita, p))
            })
            .collect();
        // Con el mismo puntaje queda el orden alfabetico
        a.sort_by(|a, b| b.0.total_cmp(&a.0));
        a.into_iter()
            .take(MAXIMO)
            .map(|(_, a, i, favorita, p)| {
                let detalle = if inicio::de_la_tienda(&a.id) {
                    tr("Windows app")
                } else {
                    tr("Application")
                };
                let mut f = suyo("\u{e5c3}", &a.nombre, detalle);
                if i.size().width > 0 {
                    f.tipo = 1;
                    f.imagen = i.clone();
                }
                f.app = true;
                f.favorita = favorita;
                (p, f, Accion::App(a.id.clone()))
            })
            .collect()
    }

    /// Lo encontrado en los discos para lo escrito: (archivos, carpetas, aviso de lo que falta indexar). Si todavia
    /// no esta, lo pide y llega despues (CAE-81). `t` va con el filtro: con uno, alcanza con menos letras.
    fn de_archivos(self: &Rc<Self>, t: &str, con_filtro: bool) -> (Filas, Filas, Filas) {
        let (_, resto) = lanzador::filtro(t);
        let letras: usize = resto
            .split_whitespace()
            .filter(|p| !archivos::es_unidad(p))
            .map(|p| p.chars().count())
            .sum();
        if letras < if con_filtro { 1 } else { 2 } {
            return Default::default();
        }
        let (buscado, hallados) = &*self.archivos.borrow();
        if buscado != t {
            self.pedir_archivos(t);
            return Default::default();
        }
        let (mut archivos, mut carpetas) = (Vec::new(), Vec::new());
        for (h, i) in hallados {
            let icono = if h.carpeta { "\u{e2c7}" } else { "\u{e873}" };
            let donde = h.ruta[..h.ruta.len() - h.nombre.len()].trim_end_matches('\\');
            let donde = if donde.ends_with(':') {
                format!("{donde}\\")
            } else {
                donde.to_string()
            };
            let mut f = suyo(icono, &h.nombre, &donde);
            f.se_lleva = true;
            if i.size().width > 0 {
                f.tipo = 1;
                f.imagen = i.clone();
            }
            let fila = (f, Accion::Archivo(h.ruta.clone()));
            if h.carpeta {
                carpetas.push(fila);
            } else {
                archivos.push(fila);
            }
        }
        let mut aviso = Vec::new();
        let faltan = archivos::indexando();
        if !faltan.is_empty() {
            let cuales = faltan
                .iter()
                .map(|r| r.trim_end_matches('\\'))
                .collect::<Vec<_>>();
            let titulo = frase("Indexing {}", &[&cuales.join(", ")]);
            let f = simbolo(
                "\u{e627}",
                &titulo,
                "Its files show up here when it finishes",
            );
            aviso.push((f, Accion::Nada));
        }
        (archivos, carpetas, aviso)
    }

    /// Las canciones de YouTube Music y, al final, la busqueda en su pagina (CAE-136).
    fn de_youtube(self: &Rc<Self>, t: &str) -> Filas {
        let mut pagina = de_youtube(t);
        if t.is_empty() {
            return pagina;
        }
        if self.canciones.borrow().0 != t {
            self.pedir_canciones(t);
        }
        let mut v = Filas::new();
        match &self.canciones.borrow().1 {
            Canciones::Buscando => pagina[0].0.detalle = tr("Searching YouTube Music…").into(),
            Canciones::Fallo => {
                pagina[0].0.detalle = tr("No answer here. Enter to search it in the browser").into()
            }
            Canciones::Hay(c) if c.is_empty() => {
                pagina[0].0.detalle = tr("No songs found. Enter to search it in the browser").into()
            }
            Canciones::Hay(c) => {
                pagina[0].0.detalle = tr("See everything on YouTube Music").into();
                for (c, tapa) in c {
                    let mut f = suyo("\u{e405}", &c.titulo, &c.detalle);
                    if tapa.size().width > 0 {
                        f.tipo = 1;
                        f.imagen = tapa.clone();
                    }
                    v.push((f, Accion::Cancion(c.clone())));
                }
            }
        }
        v.append(&mut pagina);
        titular(&mut v, "YouTube Music");
        v
    }

    fn pedir_canciones(self: &Rc<Self>, t: &str) {
        *self.canciones.borrow_mut() = (t.to_string(), Canciones::Buscando);
        let (t, lado) = (t.to_string(), (32.0 * self.escala.get()).round() as u32);
        // Cuando se deja de escribir, no con cada letra
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            let sigue = |l: &Rc<Lanzador>, t: &str| l.canciones.borrow().0 == t;
            if !el_lanzador().is_some_and(|l| sigue(&l, &t) && l.panel.get_abierto()) {
                return;
            }
            aparte(move || {
                let hay = musica::buscar(&t, CANCIONES);
                // Primero los nombres; las tapas, cuando llegan
                let poner = |t: String, hay: Option<Vec<(Cancion, Option<Pixeles>)>>| {
                    con_el_lanzador(move |l| {
                        if !sigue(&l, &t) {
                            return;
                        }
                        l.canciones.borrow_mut().1 = match hay {
                            None => Canciones::Fallo,
                            Some(v) => Canciones::Hay(
                                v.into_iter()
                                    .map(|(c, i)| (c, i.map(Image::from_rgba8).unwrap_or_default()))
                                    .collect(),
                            ),
                        };
                        l.repintar(Modo::Apps);
                    })
                };
                let sin_tapa = |v: &[Cancion]| v.iter().map(|c| (c.clone(), None)).collect();
                poner(t.clone(), hay.as_deref().map(sin_tapa));
                let Some(hay) = hay.filter(|v| !v.is_empty()) else {
                    return;
                };
                let tapas: Vec<_> = std::thread::scope(|s| {
                    let hilos: Vec<_> = hay.iter().map(|c| s.spawn(move || c.tapa(lado))).collect();
                    hilos.into_iter().map(|h| h.join().ok().flatten()).collect()
                });
                poner(t, Some(hay.into_iter().zip(tapas).collect()));
            });
        });
    }

    fn pedir_archivos(self: &Rc<Self>, t: &str) {
        if *self.archivos_pedidos.borrow() == t {
            return;
        }
        *self.archivos_pedidos.borrow_mut() = t.to_string();
        let (t, lado) = (t.to_string(), (32.0 * self.escala.get()).round() as u32);
        aparte(move || {
            let (filtro, resto) = lanzador::filtro(&t);
            let v: Vec<_> = archivos::buscar(&resto, ARCHIVOS, filtro.as_ref())
                .into_iter()
                .map(|h| {
                    let i = icono_de(&h.ruta, lado);
                    (h, i)
                })
                .collect();
            con_el_lanzador(move |l| {
                if *l.archivos_pedidos.borrow() != t {
                    return;
                }
                let v = v
                    .into_iter()
                    .map(|(h, i)| (h, i.map(Image::from_rgba8).unwrap_or_default()))
                    .collect();
                *l.archivos.borrow_mut() = (t, v);
                l.repintar(Modo::Apps);
            });
        });
    }

    /// Las ordenes que se llaman como lo escrito despues de "/".
    fn de_ordenes(&self, t: &str) -> Filas {
        let mut v = self.de_acciones();
        let va = |titulo: &str| lanzador::nombra(titulo, t);
        // Al pasar a claro la fila cambia de nombre: que no desaparezca de lo buscado
        let luz = va(tr("Light mode")) || va(tr("Dark mode"));
        v.retain(|(f, a)| match a {
            Accion::Claridad if luz => true,
            Accion::Escribir(o) if !t.is_empty() && o[1..].starts_with(t) => true,
            _ => va(&f.titulo),
        });
        v
    }

    fn de_acciones(&self) -> Filas {
        let a = tema::ajustes();
        let esquema = tema::esquemas()
            .iter()
            .find(|e| e.id == a.esquema)
            .map_or(tr("From the wallpaper"), |e| &e.nombre);
        let esquema = frase("Current: {}", &[&esquema]);
        let variante = (VARIANTES.iter().find(|v| v.0 == a.variante)).map_or("", |v| v.1);
        let variante = frase("Current: {}", &[&variante]);
        let (luz, claridad) = if a.oscuro() {
            ("\u{e518}", "Light mode")
        } else {
            ("\u{e51c}", "Dark mode")
        };
        let juego = if ui_utilidades::juego() {
            "Game mode: on"
        } else {
            "Game mode: off"
        };
        let ocultas = self.recuerdo.borrow().ocultas.len();
        let cuantas = frase("{} hidden from the launcher", &[&ocultas]);
        use Accion::*;
        let todas = [
            (
                "\u{e312}",
                "Shortcuts",
                "Cheat sheet of every shortcut",
                Escribir(ATAJOS),
            ),
            (
                "\u{eb8e}",
                "Console",
                "Run a command and see what it answers: >",
                Escribir(CONSOLA),
            ),
            (
                "\u{e878}",
                "Agenda",
                "Open it or add to it: /agenda",
                Escribir("/agenda "),
            ),
            (
                "\u{e158}",
                "Mail",
                "Read and write from your accounts: /mail",
                Escribir("/mail "),
            ),
            (
                "\u{e405}",
                "YouTube Music",
                "Search a song: /yt",
                Escribir("/yt "),
            ),
            (
                "\u{ea28}",
                "Games",
                "Only your games: /games",
                Escribir("/games "),
            ),
            (
                "\u{e1bc}",
                "Wallpaper",
                "Pick one of your wallpapers",
                Escribir(FONDOS),
            ),
            ("\u{e043}", "Random wallpaper", "Let luck pick one", AlAzar),
            (
                "\u{e14f}",
                "Clipboard",
                "What you copied (Win+Alt+V)",
                Escribir(PORTAPAPELES),
            ),
            (
                "\u{ea22}",
                "Emojis",
                "Find and paste an emoji (Win+Alt+.)",
                Escribir(EMOJIS),
            ),
            (
                "\u{e3b8}",
                "Color picker",
                "Copy a color from the screen (Win+Alt+C)",
                Color,
            ),
            (
                "\u{e262}",
                "Copy text",
                "Read the text of an area of the screen",
                Texto,
            ),
            ("\u{e40a}", "Color scheme", &esquema, Escribir(ESQUEMA)),
            ("\u{e429}", "Dynamic variant", &variante, Escribir(VARIANTE)),
            (luz, claridad, "Switch the Material You theme", Claridad),
            ("\u{e6ec}", juego, "Turns off the animations", Juego),
            ("\u{e8f4}", "Show hidden apps", &cuantas, MostrarOcultas),
            (
                "\u{e429}",
                "Ferraria settings",
                "Colors, bar, panels and shortcuts (Win+Alt+S)",
                Ajustes,
            ),
            (
                "\u{e8b8}",
                "Windows Settings",
                "Open the settings",
                Configuracion,
            ),
            (
                "\u{f6c4}",
                "Idle screen",
                "The clock over your wallpaper, right now",
                Inactividad,
            ),
            (
                "\u{e899}",
                "Lock",
                "Lock the session",
                Energia(self::Energia::Bloquear),
            ),
            (
                "\u{f159}",
                "Sleep",
                "Put the PC to sleep",
                Energia(self::Energia::Suspender),
            ),
            (
                "\u{e9ba}",
                "Sign out",
                "Close the Windows session",
                Energia(self::Energia::CerrarSesion),
            ),
            (
                "\u{f053}",
                "Restart",
                "Restart right now",
                Energia(self::Energia::Reiniciar),
            ),
            (
                "\u{f8c7}",
                "Shut down",
                "Shut down right now",
                Energia(self::Energia::Apagar),
            ),
        ];
        let mut v: Filas = todas
            .into_iter()
            .filter(|t| ocultas > 0 || !matches!(t.3, MostrarOcultas))
            .filter(|t| !matches!(t.3, Escribir("/mail ")) || crate::ui_mails::es("/mail"))
            .map(|(icono, titulo, detalle, a)| (simbolo(icono, titulo, detalle), a))
            .collect();
        // Al lado de la otra captura
        if let Some(i) = v.iter().position(|f| matches!(f.1, Texto)) {
            if sharex::esta() {
                let modos = sharex::MODOS.map(|(i, t, d, modo)| (simbolo(i, t, d), ShareX(modo)));
                v.splice(i + 1..i + 1, modos);
            }
        }
        v
    }

    fn de_emojis(&self, texto: &str) -> Filas {
        let v = emojis::buscar(texto, MAXIMO);
        let mut dibujos = self.dibujos.borrow_mut();
        let faltan: Vec<&'static str> = v
            .iter()
            .map(|e| e.dibujo)
            .filter(|d| !dibujos.contains_key(d))
            .collect();
        if !faltan.is_empty() {
            let lado = (36.0 * self.escala.get()).round() as u32;
            if let Ok(b) = emojis::dibujar(&faltan, lado) {
                dibujos.extend(faltan.into_iter().zip(b.into_iter().map(Image::from_rgba8)));
            }
        }
        v.into_iter()
            .map(|e| {
                let mut f = simbolo("\u{ea22}", e.nombre, e.palabras);
                if let Some(i) = dibujos.get(e.dibujo) {
                    f.tipo = 2;
                    f.imagen = i.clone();
                }
                (f, Accion::Pegar(e.dibujo))
            })
            .collect()
    }

    fn de_copiado(&self, texto: &str) -> Filas {
        let copiado = self.copiado.borrow();
        let v = match &*copiado {
            Historial::Hay(v) => v,
            Historial::Apagado => {
                let f = simbolo(
                    "\u{e4f8}",
                    "Clipboard history is off",
                    "Press Win+V and then “Turn on”",
                );
                return vec![(f, Accion::Nada)];
            }
            _ => return Vec::new(),
        };
        let ahora = avisos::ahora();
        v.iter()
            .filter(|c| texto.is_empty() || normal(&c.texto).contains(texto))
            .map(|c| {
                let (icono, titulo) = c.decir();
                let mut f = suyo(icono, &titulo, &avisos::hace(c.hora, ahora));
                // Un color copiado se muestra (CAE-109)
                if let Some(c) = ui_color::leer(&c.texto) {
                    f.tipo = 3;
                    (f.c1, f.c2, f.c3, f.c4) = (c, c, c, c);
                }
                (f, Accion::Copiado(c.clone()))
            })
            .collect()
    }

    // --- Fondos ---

    fn pintar_fondos(self: &Rc<Self>, texto: &str, desde_cero: bool) {
        let t = normal(texto);
        let mut v: Vec<(f32, Fondo)> = (self.fondos.borrow().iter())
            .map(|f| (puntaje(&f.nombre, &t), f.clone()))
            .filter(|(p, _)| *p > 0.0)
            .collect();
        if !t.is_empty() {
            v.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        let v: Vec<Fondo> = v.into_iter().map(|(_, f)| f).collect();
        let actual = self.actual.borrow().clone();
        let es_actual = |f: &Fondo| actual.as_ref().is_some_and(|a| f.es(a));
        // Sin buscar nada, arranca en el que esta puesto
        let primero = if t.is_empty() {
            v.iter().position(es_actual).unwrap_or(0)
        } else {
            0
        };
        let otros = *self.vistos.borrow() != v;
        let minis = self.minis.borrow();
        let filas = v.iter().map(|f| {
            let (chica, grande) = minis.get(&f.vista).cloned().unwrap_or_default();
            FondoLanzador {
                nombre: f.nombre.as_str().into(),
                chica,
                grande,
                actual: es_actual(f),
            }
        });
        let filas: Vec<_> = filas.collect();
        drop(minis);
        let p = &self.panel;
        // Primero el lugar: con la lista nueva, el de antes puede no existir
        if desde_cero || otros {
            p.set_elegido(primero as i32);
        }
        self.tira.set_vec(filas);
        p.set_vacio(if self.leyendo_fondos.get() {
            tr("Loading wallpapers…").into()
        } else {
            tr("No wallpaper found").into()
        });
        *self.vistos.borrow_mut() = v;
        self.pedir_miniaturas();
    }

    /// Prepara las miniaturas que se ven, de la elegida hacia afuera, y suelta las que quedaron lejos.
    fn pedir_miniaturas(&self) {
        let numero = self.pedido.fetch_add(1, Ordering::Relaxed) + 1;
        let vistos = self.vistos.borrow();
        let elegido = self.panel.get_elegido().max(0) as usize;
        let mut minis = self.minis.borrow_mut();
        for (i, f) in vistos.iter().enumerate() {
            if i.abs_diff(elegido) > 2 * ALREDEDOR && minis.remove(&f.vista).is_some() {
                if let Some(mut r) = self.tira.row_data(i) {
                    (r.chica, r.grande) = Default::default();
                    self.tira.set_row_data(i, r);
                }
            }
        }
        let mut faltan: Vec<(usize, PathBuf)> = (vistos.iter().enumerate())
            .map(|(i, f)| (i.abs_diff(elegido), f))
            .filter(|(d, f)| *d <= ALREDEDOR && !minis.contains_key(&f.vista))
            .map(|(d, f)| (d, f.vista.clone()))
            .collect();
        if faltan.is_empty() {
            return;
        }
        faltan.sort();
        let (pedido, k) = (self.pedido.clone(), self.escala.get());
        std::thread::spawn(move || {
            let px = |v: f32| (v * k).round() as u32;
            let medidas = [(px(165.0), px(93.0)), (px(256.0), px(144.0))];
            for (_, vista) in faltan {
                if pedido.load(Ordering::Relaxed) != numero {
                    return;
                }
                if let Some([chica, grande]) = fondos::miniaturas(&vista, medidas, 12.0 * k) {
                    con_el_lanzador(move |l| l.llego_miniatura(vista, chica, grande));
                }
            }
        });
    }

    fn llego_miniatura(&self, vista: PathBuf, chica: Pixeles, grande: Pixeles) {
        // Cerrado ya no hace falta
        if !self.panel.get_abierto() {
            return;
        }
        let i = self.vistos.borrow().iter().position(|f| f.vista == vista);
        if let Some((i, mut r)) = i.and_then(|i| Some((i, self.tira.row_data(i)?))) {
            (r.chica, r.grande) = (Image::from_rgba8(chica), Image::from_rgba8(grande));
            let par = (r.chica.clone(), r.grande.clone());
            self.minis.borrow_mut().insert(vista, par);
            self.tira.set_row_data(i, r);
        }
    }

    fn aplicar(self: &Rc<Self>, f: Fondo) {
        *self.actual.borrow_mut() = Some(f.vista.clone());
        for (i, v) in self.vistos.borrow().iter().enumerate() {
            let es = *v == f;
            if let Some(mut r) = self.tira.row_data(i).filter(|r| r.actual != es) {
                r.actual = es;
                self.tira.set_row_data(i, r);
            }
        }
        avisar("\u{e1bc}", "Wallpaper", &f.nombre, Tipo::Comun);
        let monitores = self.mons.len();
        std::thread::spawn(move || {
            fondos::aplicar(&f, monitores);
            tema::despertar();
        });
    }

    fn al_azar(&self) {
        let (carpeta, monitores) = (ajustes::otros().fondos, self.mons.len());
        std::thread::spawn(move || {
            let (mut v, actual) = (fondos::lista(&carpeta), fondos::actual());
            v.retain(|f| !actual.as_ref().is_some_and(|a| f.es(a)));
            if v.is_empty() {
                return avisar(
                    "\u{e1bc}",
                    "Wallpaper",
                    tr("No wallpaper found"),
                    Tipo::Alerta,
                );
            }
            // La hora en decimas de microsegundo alcanza como azar
            let f = v.swap_remove(avisos::ahora() as usize / 10 % v.len());
            avisar("\u{e043}", "Random wallpaper", &f.nombre, Tipo::Comun);
            fondos::aplicar(&f, monitores);
            tema::despertar();
        });
    }

    // --- Elegir ---

    fn ejecutar(self: &Rc<Self>, i: usize) {
        // Un doble clic no lo hace dos veces
        if !self.panel.get_abierto() {
            return;
        }
        if self.modo.get() == Modo::Consola {
            return self.a_la_consola(false);
        }
        if self.modo.get() == Modo::Fondos {
            let f = self.vistos.borrow().get(i).cloned();
            if let Some(f) = f {
                self.aplicar(f);
            }
            return;
        }
        let Some(a) = self.acciones.borrow().get(i).cloned() else {
            return;
        };
        match a {
            Accion::Nada => {}
            Accion::Mas(s) => {
                self.desplegadas.borrow_mut().1.push(s);
                // Queda elegida la primera de las que aparecen
                self.pintar(false);
            }
            Accion::App(id) => {
                self.abrir_app(id);
            }
            Accion::AbrirCon(abre, args) => {
                sistema::abrir_con(&abre, &args);
                self.cerrar(false);
            }
            Accion::Archivo(ruta) => {
                sistema::abrir(&ruta);
                self.cerrar(false);
            }
            Accion::Cancion(c) => {
                c.poner();
                self.cerrar(false);
            }
            Accion::Ventana(h) => {
                self.cerrar(false);
                let traer = self.traer.clone();
                std::thread::spawn(move || traer(h));
            }
            Accion::Copiar(t) => {
                if portapapeles::copiar(&t) {
                    avisar("\u{e14d}", "Copied", &t, Tipo::Comun);
                }
                self.cerrar(true);
            }
            Accion::Pegar(t) => self.pegar(portapapeles::copiar(t)),
            Accion::Copiado(c) => self.pegar(c.poner()),
            Accion::Escribir(t) => self.escribir(t),
            Accion::AlAzar => {
                self.al_azar();
                self.cerrar(true);
            }
            Accion::Juego => {
                ui_utilidades::alternar_juego();
                self.pintar(false);
            }
            Accion::Color => {
                self.cerrar(true);
                // Cuando el lanzador ya se fue
                slint::Timer::single_shot(Duration::from_millis(420), ui_color::alternar);
            }
            Accion::Texto => {
                self.cerrar(true);
                let ms = Duration::from_millis(420);
                slint::Timer::single_shot(ms, ui_utilidades::copiar_texto);
            }
            Accion::ShareX(modo) => {
                self.cerrar(true);
                slint::Timer::single_shot(Duration::from_millis(420), move || {
                    sharex::pedir(modo);
                });
            }
            Accion::Claridad => {
                let nuevo = if tema::ajustes().oscuro() {
                    "claro"
                } else {
                    "oscuro"
                };
                tema::elegir(|a| a.modo = nuevo.into());
                self.pintar(false);
            }
            Accion::Variante(id, nombre) => {
                tema::elegir(|a| {
                    a.variante = id.into();
                    a.esquema.clear();
                });
                avisar("\u{e429}", "Dynamic variant", nombre, Tipo::Comun);
                self.pintar(false);
            }
            Accion::Esquema(id, nombre) => {
                tema::elegir(|a| a.esquema = id);
                avisar("\u{e40a}", "Color scheme", &nombre, Tipo::Comun);
                self.pintar(false);
            }
            Accion::MostrarOcultas => {
                self.recordar(|r| r.ocultas.clear());
                self.escribir("");
            }
            Accion::Ajustes => {
                self.cerrar(false);
                ui_ajustes::abrir(None);
            }
            Accion::Configuracion => {
                sistema::abrir("ms-settings:");
                self.cerrar(false);
            }
            Accion::Agenda(que) => {
                self.cerrar(false);
                let m = self.donde.get();
                let i = m.and_then(|m| self.mons.iter().position(|x| (x.x, x.y) == (m.x, m.y)));
                let i = i.unwrap_or(0);
                match que {
                    EnAgenda::Crear => ui_agenda::crear(),
                    EnAgenda::Abrir => crate::ui_agenda_completa::abrir(i),
                    EnAgenda::Anotar(t) => ui_agenda::anotar(&t),
                    EnAgenda::Tarea(id) => ui_agenda::editar_en(i, &id),
                }
            }
            Accion::Inactividad => {
                self.cerrar(true);
                slint::Timer::single_shot(Duration::from_millis(420), ui_inactividad::empezar);
            }
            Accion::Energia(e) => {
                self.cerrar(true);
                // Cuando el lanzador ya se fue
                slint::Timer::single_shot(Duration::from_millis(420), move || sistema::energia(e));
            }
        }
    }

    // --- Lo de una app, al costado (CAE-94, CAE-95) ---

    fn soltar_ficha(&self) {
        self.posado.stop();
        self.ficha.set(self.ficha.get().wrapping_add(1));
        self.panel.set_ficha(false);
        self.panel.set_ficha_elegida(-1);
    }

    /// El mouse (o el teclado) esta sobre esa fila. Al salir queda a la vista: puede estar yendo hacia ahi.
    fn posar(self: &Rc<Self>, i: i32) {
        self.posado.stop();
        // Recien abierto, la fila quedo abajo del mouse sin que nadie la eligiera
        let recien = (self.abierto.get()).is_some_and(|a| a.elapsed() < Duration::from_millis(600));
        if i < 0 || recien {
            return;
        }
        let yo = self.clone();
        self.posado
            .start(slint::TimerMode::SingleShot, POSADO, move || {
                yo.ver_ficha(i, Pedido::Solo);
            });
    }

    /// Busca lo de esa app y lo muestra. Da false si la fila no es una app.
    fn ver_ficha(self: &Rc<Self>, i: i32, quien: Pedido) -> bool {
        self.posado.stop();
        let Some(id) = self.app(i) else {
            self.soltar_ficha();
            // La de un archivo se pide: al pasar el mouse por la lista molestaria (CAE-159)
            if let Some(ruta) = self.archivo(i).filter(|_| quien != Pedido::Solo) {
                self.mostrar_archivo(i, quien, ruta);
                return true;
            }
            return false;
        };
        let numero = self.ficha.get().wrapping_add(1);
        self.ficha.set(numero);
        let lado = (28.0 * self.escala.get()).round() as u32;
        aparte(move || {
            let programa = inicio::programa(&id);
            let perfiles: Vec<_> = (perfiles::de(&id, programa.as_deref().unwrap_or_default()))
                .into_iter()
                .take(RECIENTES)
                .map(|p| {
                    let i = p.icono.as_ref().and_then(|i| icono_de(i, lado));
                    (p, i)
                })
                .collect();
            let cuantos = if perfiles.is_empty() { RECIENTES } else { 0 };
            let recientes = recientes::archivos(&id, cuantos)
                .into_iter()
                .map(|r| {
                    // El icono de uno de la red puede tardar
                    let i = (!r.starts_with(r"\\"))
                        .then(|| icono_de(&r, lado))
                        .flatten();
                    (r, i)
                })
                .collect();
            let v = DeLaApp {
                desinstalar: inicio::desinstalar(&id, programa.as_deref()),
                id,
                recientes,
                perfiles,
                programa,
            };
            con_el_lanzador(move |l| {
                if l.ficha.get() == numero && l.panel.get_abierto() {
                    l.mostrar_ficha(i, quien, v);
                }
            });
        });
        true
    }

    /// Lo que se puede hacer con un archivo o una carpeta (CAE-159).
    fn mostrar_archivo(&self, i: i32, quien: Pedido, ruta: String) {
        // Uno de la red puede tardar en contestar: el tamano, solo de los de aca
        let mide = (!ruta.starts_with(r"\\"))
            .then(|| std::fs::metadata(&ruta).ok())
            .flatten()
            .filter(|m| m.is_file())
            .map(|m| crate::red::cantidad(m.len() as f64));
        let nombre = ruta.trim_end_matches('\\').rsplit('\\').next();
        let nombre = nombre.unwrap_or(&ruta).to_string();
        let accion = |icono: &str, titulo: &str, detalle: &str| FilaFicha {
            titulo: tr(titulo).into(),
            detalle: tr(detalle).into(),
            icono: icono.into(),
            ..Default::default()
        };
        let mut acciones = vec![
            accion("\u{e89e}", "Open", "Open it"),
            accion("\u{e2c8}", "Folder", "Show it in its folder"),
        ];
        let mut pasos = vec![Paso::Abrir(ruta.clone()), Paso::Carpeta(ruta.clone())];
        if mide.is_some() && !crate::ui_mails::cuentas().is_empty() {
            acciones.push(accion("\u{e158}", "Mail", "Send it by mail"));
            pasos.push(Paso::Mail(ruta.clone()));
        }
        let p = &self.panel;
        p.set_ficha_nombre(nombre.into());
        p.set_ficha_tamano(mide.unwrap_or_default().into());
        let donde = std::path::Path::new(&ruta).parent();
        p.set_ficha_ruta(donde.map_or("".into(), |d| d.to_string_lossy().as_ref().into()));
        p.set_ficha_recientes(ModelRc::default());
        p.set_ficha_acciones(ModelRc::new(VecModel::from(acciones)));
        *self.pasos.borrow_mut() = pasos;
        p.invoke_abrir_ficha(i, quien == Pedido::Teclado);
    }

    /// Se lo empezo a arrastrar: el lanzador se corre, que taparia a donde va.
    fn llevar(self: &Rc<Self>, ruta: String) {
        if !self.panel.get_abierto() {
            return;
        }
        crate::llevar::llevar(ruta.into());
        // Afuera del aviso del mouse, que todavia esta en curso
        let yo = self.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            // El boton se suelta en otro lado: que no lo siga esperando
            (yo.panel.window()).dispatch_event(slint::platform::WindowEvent::PointerExited);
            yo.cerrar(true);
        });
    }

    fn mostrar_ficha(&self, i: i32, quien: Pedido, v: DeLaApp) {
        if v.recientes.is_empty() && v.perfiles.is_empty() && quien == Pedido::Solo {
            return self.soltar_ficha();
        }
        let programa = v.programa.clone().unwrap_or_default();
        self.panel.set_ficha_perfiles(!v.perfiles.is_empty());
        let perfiles = v.perfiles.into_iter().map(|(p, i)| {
            let f = FilaFicha {
                titulo: p.nombre.into(),
                detalle: p.cuenta.into(),
                icono: "\u{e853}".into(),
                imagen: i.map(Image::from_rgba8).unwrap_or_default(),
            };
            (f, Paso::Perfil(programa.clone(), p.carpeta))
        });
        let (recientes, mut pasos): (Vec<_>, Vec<_>) = perfiles
            .chain(v.recientes.into_iter().map(|(ruta, i)| {
                let p = std::path::Path::new(&ruta);
                let parte = |p: Option<&std::ffi::OsStr>| {
                    p.map_or_else(|| ruta.clone(), |n| n.to_string_lossy().into_owned())
                };
                let f = FilaFicha {
                    titulo: parte(p.file_name()).into(),
                    detalle: parte(
                        p.parent()
                            .and_then(|p| p.file_name().or(Some(p.as_os_str()))),
                    )
                    .into(),
                    icono: "\u{e873}".into(),
                    imagen: i.map(Image::from_rgba8).unwrap_or_default(),
                };
                (f, Paso::Abrir(ruta))
            }))
            .unzip();
        let anclada = self.recuerdo.borrow().favoritas.contains(&v.id);
        let mut acciones = Vec::new();
        let mut accion = |icono: &str, titulo: &str, detalle: &str, p: Paso| {
            acciones.push(FilaFicha {
                titulo: tr(titulo).into(),
                detalle: tr(detalle).into(),
                icono: icono.into(),
                ..Default::default()
            });
            pasos.push(p);
        };
        let (icono, titulo, detalle) = if anclada {
            ("\u{e6f9}", "Unpin", "Unpin from the top of the launcher")
        } else {
            ("\u{e6aa}", "Pin", "Pin to the top of the launcher")
        };
        accion(icono, titulo, detalle, Paso::Anclar(v.id));
        if let Some(p) = v.programa {
            accion("\u{e2c8}", "Folder", "Open its folder", Paso::Carpeta(p));
        }
        if let Some(p) = v.desinstalar {
            let detalle = "Uninstall in Windows Settings";
            accion("\u{e872}", "Uninstall", detalle, Paso::Abrir(p));
        }
        let p = &self.panel;
        p.set_ficha_nombre("".into());
        p.set_ficha_recientes(ModelRc::new(VecModel::from(recientes)));
        p.set_ficha_acciones(ModelRc::new(VecModel::from(acciones)));
        *self.pasos.borrow_mut() = pasos;
        self.panel.invoke_abrir_ficha(i, quien == Pedido::Teclado);
    }

    fn dar_paso(self: &Rc<Self>, i: i32) {
        let p = self.pasos.borrow().get(i.max(0) as usize).cloned();
        if !self.panel.get_abierto() || !self.panel.get_ficha() {
            return;
        }
        match p {
            None => {}
            Some(Paso::Abrir(ruta)) => {
                sistema::abrir(&ruta);
                self.cerrar(false);
            }
            Some(Paso::Anclar(id)) => self.anclar(id),
            Some(Paso::Perfil(programa, carpeta)) => {
                if let Err(e) = perfiles::abrir(&programa, &carpeta) {
                    avisar("\u{e853}", "Launcher", &e.to_string(), Tipo::Pedido);
                }
                self.cerrar(false);
            }
            Some(Paso::Mail(ruta)) => {
                self.cerrar(true);
                crate::ui_mails::mandar_archivo(ruta.into());
            }
            Some(Paso::Carpeta(ruta)) => {
                sistema::mostrar_en_su_carpeta(&ruta);
                self.cerrar(false);
            }
        }
    }

    fn abrir_app(self: &Rc<Self>, id: String) {
        inicio::abrir(&id);
        self.recordar(|r| *r.veces.entry(id).or_default() += 1);
        // Sin devolver el teclado: lo toma la app que se abre
        self.cerrar(false);
    }

    /// Las que van en la franja de arriba: las primeras favoritas que estan instaladas (CAE-114).
    fn pintar_fijadas(&self) {
        let con = ajustes::si(Opcion::Fijadas);
        self.panel.set_con_fijadas(con);
        let (r, apps) = (self.recuerdo.borrow(), self.apps.borrow());
        let v: Vec<_> = (r.favoritas.iter())
            .filter(|f| con && !r.ocultas.contains(f))
            .filter_map(|f| apps.iter().find(|(a, _)| a.id == *f))
            .take(FIJADAS)
            .collect();
        let ids: Vec<String> = v.iter().map(|(a, _)| a.id.clone()).collect();
        // Al escribir no cambian: volver a ponerlas cortaria la ayuda y lo que se este arrastrando
        if *self.fijadas.borrow() == ids {
            return;
        }
        let v: Vec<_> = (v.iter())
            .map(|(a, i)| AppFijada {
                nombre: a.nombre.as_str().into(),
                imagenes: ModelRc::new(VecModel::from(vec![i.clone()])),
            })
            .collect();
        self.panel.set_apps_fijadas(ModelRc::new(VecModel::from(v)));
        *self.fijadas.borrow_mut() = ids.clone();
        // Las de crecer al pasar el mouse llegan despues: hay que pedirlas en grande
        let lado = |px: f32| (px * self.escala.get()).round() as u32;
        let (chica, grande) = (lado(32.0), lado(CRECIDA));
        aparte(move || {
            let de_una = |id: &String| -> Vec<Pixeles> {
                let i = apps::de_identidad(id).icono;
                i.map(|i| (chica..=grande).map(|l| apps::achicar(&i, l)).collect())
                    .unwrap_or_default()
            };
            let v: Vec<_> = ids.iter().map(de_una).collect();
            con_el_lanzador(move |l| {
                if *l.fijadas.borrow() != ids {
                    return;
                }
                let m = l.panel.get_apps_fijadas();
                for (i, v) in v.into_iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                    if let Some(mut f) = m.row_data(i) {
                        let v: Vec<_> = v.into_iter().map(Image::from_rgba8).collect();
                        f.imagenes = ModelRc::new(VecModel::from(v));
                        m.set_row_data(i, f);
                    }
                }
            });
        });
    }

    fn fijada(&self, i: i32) -> Option<String> {
        (self.fijadas.borrow().get(usize::try_from(i).ok()?)).cloned()
    }

    /// La pone arriba de todo, o la saca de ahi.
    fn anclar(self: &Rc<Self>, id: String) {
        self.recordar(|r| match r.favoritas.iter().position(|f| *f == id) {
            Some(n) => {
                r.favoritas.remove(n);
            }
            None => {
                r.favoritas.push(id);
                // Que se vea la nueva, que va al final
                self.panel.set_primera_fijada(FIJADAS as i32);
            }
        });
        self.pintar(false);
    }

    /// Cierra y pega lo copiado en la ventana de antes, cuando ya tiene el teclado.
    fn pegar(self: &Rc<Self>, copiado: bool) {
        self.cerrar(true);
        if !copiado {
            let m = "Another program is using it";
            return avisar("\u{e4f8}", "Clipboard", m, Tipo::Alerta);
        }
        let destino = self.antes.get();
        std::thread::spawn(move || {
            for _ in 0..25 {
                std::thread::sleep(Duration::from_millis(20));
                if ventanas::activa() == destino {
                    // Que la ventana termine de acomodar su foco
                    std::thread::sleep(Duration::from_millis(60));
                    return ventanas::pegar();
                }
            }
        });
    }

    /// La app de esa fila, si es una app.
    fn app(&self, i: i32) -> Option<String> {
        match self.acciones.borrow().get(usize::try_from(i).ok()?) {
            Some(Accion::App(id)) => Some(id.clone()),
            _ => None,
        }
    }

    /// El archivo o la carpeta de esa fila.
    fn archivo(&self, i: i32) -> Option<String> {
        match self.acciones.borrow().get(usize::try_from(i).ok()?) {
            Some(Accion::Archivo(ruta)) => Some(ruta.clone()),
            _ => None,
        }
    }

    /// Cambia lo que se recuerda entre reinicios.
    fn recordar(&self, f: impl FnOnce(&mut estado::Lanzador)) {
        estado::cambiar(|e| {
            f(&mut e.lanzador);
            *self.recuerdo.borrow_mut() = e.lanzador.clone();
        });
    }
}

/// Pone esa en el lugar de la otra y corre las del medio.
fn mudar(v: &mut Vec<String>, de: &str, a: &str) {
    let lugar = |id: &str| v.iter().position(|f| f == id);
    if let (Some(de), Some(a)) = (lugar(de), lugar(a)) {
        let id = v.remove(de);
        v.insert(a, id);
    }
}

/// El icono que el Explorador le pone a ese archivo.
/// Una foto del disco, de `lado` px.
fn imagen_de(ruta: &std::path::Path, lado: u32) -> Option<Pixeles> {
    let i = image::open(ruta).ok()?;
    let i = i
        .resize_exact(lado, lado, image::imageops::FilterType::Triangle)
        .into_rgba8();
    Some(Pixeles::clone_from_slice(i.as_raw(), lado, lado))
}

fn icono_de(ruta: &str, lado: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let i: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(ruta), None) }.ok()?;
    apps::imagen(&i, lado)
}

/// Lo que `variante` le agrega al nombre de `base`, sin parentesis: "create new project". None si no es una
/// variante suya.
fn agrega(base: &str, variante: &str) -> Option<String> {
    let resto = variante.strip_prefix(base)?.strip_prefix(' ')?.trim();
    let resto = resto.trim_start_matches('(').trim_end_matches(')').trim();
    (!resto.is_empty()).then(|| resto.to_string())
}

fn simbolo(icono: &str, titulo: &str, detalle: &str) -> FilaLanzador {
    FilaLanzador {
        titulo: tr(titulo).into(),
        detalle: tr(detalle).into(),
        icono: icono.into(),
        ..Default::default()
    }
}

/// Con el nombre de algo de la persona (un archivo, una ventana, una tarea): va como esta, sin traducir.
fn suyo(icono: &str, titulo: &str, detalle: &str) -> FilaLanzador {
    FilaLanzador {
        titulo: titulo.into(),
        ..simbolo(icono, "", detalle)
    }
}

/// /agenda (CAE-162): lo de hoy y lo que viene, o anotar lo escrito, diciendo antes como se entendio. Sin agenda en
/// esta PC, ofrece crearla.
fn de_agenda(resto: &str) -> Filas {
    if !ui_agenda::prendida() {
        let (titulo, detalle) = if ui_agenda::hay_archivo() {
            (
                "Turn on my agenda",
                "Ferraria restarts, it takes two seconds",
            )
        } else {
            (
                "Create my agenda",
                "Tasks, reminders and projects, only on this PC. Ferraria restarts",
            )
        };
        let f = simbolo("\u{e878}", titulo, detalle);
        return vec![(f, Accion::Agenda(EnAgenda::Crear))];
    }
    let (a, hoy) = (ui_agenda::leer(), ui_agenda::hoy());
    let de_tarea = |t: &agenda::Tarea| {
        let f = ui_agenda::fila(&a, t, 0, &hoy);
        let partes = [f.fecha.as_str(), f.proyecto.as_str(), f.detalle.as_str()];
        let partes: Vec<&str> = partes.into_iter().filter(|p| !p.is_empty()).collect();
        let icono = if t.fecha.is_some() {
            "\u{e855}"
        } else {
            "\u{e836}"
        };
        let f = suyo(icono, &t.titulo, &partes.join(" · "));
        (f, Accion::Agenda(EnAgenda::Tarea(t.id.clone())))
    };
    let mut v = Filas::new();
    let poner = |v: &mut Filas, seccion: &str, tareas: &[&agenda::Tarea], tope: usize| {
        for (i, t) in tareas.iter().take(tope).enumerate() {
            let (mut f, a) = de_tarea(t);
            if i == 0 {
                f.seccion = tr(seccion).into();
            }
            v.push((f, a));
        }
    };
    if resto.is_empty() {
        let de_hoy = a.de_hoy(&hoy);
        let detalle = match de_hoy.len() {
            0 => tr("Nothing for today. Keep typing to add something").into(),
            n => frase("{} for today. Keep typing to add something", &[&n]),
        };
        let f = simbolo("\u{e878}", "Open my agenda", &detalle);
        v.push((f, Accion::Agenda(EnAgenda::Abrir)));
        poner(&mut v, "Today", &de_hoy, 5);
        poner(&mut v, "Next 7 days", &a.proximos(&hoy, 7), 4);
        return v;
    }
    let n = ui_agenda::entender(resto, &hoy, &ui_agenda::ahora());
    let detalle = frase("Add: {}", &[&ui_agenda::decir(&n, &hoy)]);
    let f = suyo("\u{e145}", &n.titulo, &detalle);
    v.push((f, Accion::Agenda(EnAgenda::Anotar(resto.into()))));
    let palabras = normal(resto);
    let esta = |t: &&agenda::Tarea| {
        let titulo = normal(&t.titulo);
        !t.hecha && a.a_la_vista(t) && palabras.split_whitespace().all(|p| titulo.contains(p))
    };
    let iguales: Vec<_> = a.tareas.iter().filter(esta).collect();
    poner(&mut v, "In your agenda", &iguales, 6);
    v
}

/// El circulo de una opcion, lleno si es la elegida.
fn opcion(activa: bool) -> &'static str {
    if activa {
        "\u{e837}"
    } else {
        "\u{e836}"
    }
}

fn de_variantes() -> Filas {
    let a = tema::ajustes();
    VARIANTES
        .iter()
        .map(|&(id, nombre)| {
            let activa = a.esquema.is_empty() && a.variante == id;
            let detalle = if activa {
                "Active variant"
            } else {
                "Colors from the wallpaper"
            };
            let f = simbolo(opcion(activa), nombre, detalle);
            (f, Accion::Variante(id, nombre))
        })
        .collect()
}

fn de_esquemas() -> Filas {
    let puesto = tema::ajustes().esquema;
    let nombre = tr("From the wallpaper");
    let detalle = if puesto.is_empty() {
        "Active scheme"
    } else {
        "Material You colors"
    };
    let primero = (
        simbolo(opcion(puesto.is_empty()), nombre, detalle),
        Accion::Esquema(String::new(), nombre.into()),
    );
    let otros = tema::esquemas().iter().map(|e| {
        let activa = e.id == puesto;
        let detalle = if activa { "Active scheme" } else { e.modos };
        let mut f = simbolo("", &e.nombre, detalle);
        f.tipo = 3;
        f.activa = activa;
        [f.c1, f.c2, f.c3, f.c4] = e.colores;
        (f, Accion::Esquema(e.id.clone(), e.nombre.clone()))
    });
    std::iter::once(primero).chain(otros).collect()
}

fn de_atajos(texto: &str) -> Filas {
    LISTA_ATAJOS
        .iter()
        .filter(|(t, d)| {
            texto.is_empty() || normal(&format!("{} {}", tr(t), tr(d))).contains(texto)
        })
        .map(|(t, d)| (simbolo("\u{e312}", t, d), Accion::Nada))
        .collect()
}

fn saludo() -> &'static str {
    match ui_tablero::hora() {
        0..5 => "Good night",
        5..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    }
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    traer: Traer,
) -> Result<slint::Weak<PanelLanzador>, slint::PlatformError> {
    let panel = PanelLanzador::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    let (filas, tira) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
    panel.set_filas(ModelRc::from(filas.clone()));
    panel.set_fondos(ModelRc::from(tira.clone()));
    let bloques = Rc::new(VecModel::default());
    panel.set_bloques(ModelRc::from(bloques.clone()));
    panel.show()?;
    let debil = panel.as_weak();
    let l = Rc::new(Lanzador {
        panel,
        mons: mons.to_vec(),
        med: cfg.medidas,
        traer,
        escala: Cell::new(mons.first().map_or(1.0, |m| m.escala)),
        donde: Cell::new(None),
        antes: Cell::new(0),
        tuvo: Cell::new(false),
        cerrado: Cell::new(None),
        abierto: Cell::new(None),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
        posado: slint::Timer::default(),
        pasos: RefCell::default(),
        ficha: Cell::new(0),
        modo: Cell::new(Modo::Apps),
        filas,
        bloques,
        acciones: RefCell::default(),
        recuerdo: RefCell::default(),
        apps: RefCell::default(),
        juegos: RefCell::default(),
        de_windows: RefCell::default(),
        apps_leidas: Cell::new(None),
        fijadas: RefCell::default(),
        archivos: RefCell::default(),
        archivos_pedidos: RefCell::default(),
        canciones: RefCell::default(),
        desplegadas: RefCell::default(),
        abiertas: RefCell::default(),
        copiado: RefCell::new(Historial::Leyendo),
        intentos: Cell::new(0),
        vuelta: Cell::new(0),
        anterior: Cell::new(None),
        dibujos: RefCell::default(),
        tira,
        fondos: RefCell::default(),
        leyendo_fondos: Cell::new(false),
        actual: RefCell::default(),
        vistos: RefCell::default(),
        minis: RefCell::default(),
        pedido: Arc::default(),
    });
    let p = &l.panel;
    let yo = l.clone();
    p.on_cerrar(move || yo.cerrar(true));
    let yo = l.clone();
    p.on_ajustes(move || {
        yo.cerrar(false);
        ui_ajustes::abrir_en_el_lanzador();
    });
    let yo = l.clone();
    p.on_escrito(move || {
        yo.anterior.set(None);
        yo.escrito()
    });
    let yo = l.clone();
    p.on_retroceder(move || {
        // De "/clip " se vuelve a las ordenes de una
        let t = yo.panel.get_consulta();
        let suya = !matches!(entender(&t).0, Modo::Apps | Modo::Acciones | Modo::Consola);
        let orden = suya && t.starts_with('/') && t.find(' ') == Some(t.len() - 1);
        if orden {
            yo.escribir("/");
        }
        orden
    });
    let yo = l.clone();
    p.on_abrir_fijada(move |i| {
        if let Some(id) = yo.fijada(i).filter(|_| yo.panel.get_abierto()) {
            yo.abrir_app(id);
        }
    });
    let yo = l.clone();
    p.on_mover_fijada(move |de, a| {
        if let (Some(de), Some(a)) = (yo.fijada(de), yo.fijada(a)) {
            yo.recordar(|r| mudar(&mut r.favoritas, &de, &a));
            yo.pintar(false);
        }
    });
    let yo = l.clone();
    p.on_sacar_fijada(move |i| {
        if let Some(id) = yo.fijada(i) {
            yo.anclar(id);
        }
    });
    let yo = l.clone();
    p.on_ejecutar(move |i| yo.ejecutar(i.max(0) as usize));
    let yo = l.clone();
    p.on_consola_en_ventana(move || yo.a_la_consola(true));
    let yo = l.clone();
    p.on_recorrer(move |d| yo.recorrer(d));
    p.on_parar(consola::parar);
    let yo = l.clone();
    p.on_copiar_salida(move |i| {
        let b = yo.bloques.row_data(i.max(0) as usize);
        b.is_some_and(|b| portapapeles::copiar(&b.salida.replace('\n', "\r\n")))
    });
    let yo = l.clone();
    p.on_posado(move |i| yo.posar(i));
    let yo = l.clone();
    p.on_a_la_derecha(move |byte| {
        // En el medio de lo escrito, la flecha mueve el cursor
        let p = &yo.panel;
        byte as usize >= p.get_consulta().len() && yo.ver_ficha(p.get_elegido(), Pedido::Teclado)
    });
    let yo = l.clone();
    p.on_derecho(move |i| {
        yo.ver_ficha(i, Pedido::Clic);
    });
    let yo = l.clone();
    p.on_ficha_clic(move |i| yo.dar_paso(i));
    let yo = l.clone();
    p.on_llevar(move |i| {
        if let Some(ruta) = yo.archivo(i) {
            yo.llevar(ruta);
        }
    });
    let yo = l.clone();
    p.on_ficha_llevar(move |i| {
        let p = yo.pasos.borrow().get(i.max(0) as usize).cloned();
        if let Some(Paso::Abrir(ruta)) = p {
            yo.llevar(ruta);
        }
    });
    let yo = l.clone();
    p.on_fondo_elegido(move || yo.pedir_miniaturas());
    let yo = l.clone();
    p.on_favorita(move |i| {
        if let Some(id) = yo.app(i) {
            yo.anclar(id);
        }
    });
    let yo = l.clone();
    p.on_ocultar(move |i| {
        let Some(id) = yo.app(i) else { return };
        yo.recordar(|r| r.ocultas.push(id));
        avisar(
            "\u{e8f5}",
            "Hidden from the launcher",
            "Type / and pick “Show hidden apps” to bring it back",
            Tipo::Comun,
        );
        yo.pintar(false);
    });
    // La primera vez que se abre ya estan leidas
    let yo = l.clone();
    slint::Timer::single_shot(Duration::from_secs(4), move || yo.leer_apps());
    EL_LANZADOR.set(Some(l));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El lanzador de verdad, afuera de la pantalla, con busquedas que no muestran nada de nadie (CAE-157)
    #[test]
    #[ignore]
    fn dibuja_las_busquedas() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let m = Monitor {
            x: 0,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        armar(&[m], &crate::config::interna(), Arc::new(|_| {})).unwrap();
        let l = el_lanzador().unwrap();
        let w = l.panel.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        crate::tamano::medir(w, ANCHO + 2.0 * l.med.cajones + FICHA, ALTO);
        l.panel.set_animar(false);
        l.panel.set_cabecera(2);
        l.panel.set_abierto(true);
        l.panel.show().unwrap();
        l.leer_apps();
        ui_agenda::de_prueba();
        let casos = [
            "/",
            "/scheme ",
            "/settings display",
            "/agenda",
            "/agenda llamar al banco mañana 15:00",
            "/apag",
            "/wal",
            ">",
            ">dir",
        ];
        for (i, t) in casos.into_iter().enumerate() {
            let (a, b, carpeta) = (l.clone(), l.clone(), carpeta.clone());
            let ms = 4000 * i as u64;
            slint::Timer::single_shot(Duration::from_millis(2500 + ms), move || a.escribir(t));
            slint::Timer::single_shot(Duration::from_millis(6000 + ms), move || {
                if t == ">" {
                    // Para el dibujo que sigue
                    consola::tests::hacer(&[
                        "cd /d C:\\Windows\\Media",
                        "ping -n 2 127.0.0.1",
                        "ping -t 127.0.0.1",
                    ]);
                }
                b.pintar(false);
                let f = b.panel.window().take_snapshot().unwrap();
                let ruta = format!("{carpeta}/pag-lanzador-{i}.png");
                let color = image::ColorType::Rgba8;
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
                if i == casos.len() - 1 {
                    consola::cerrar();
                    slint::quit_event_loop().unwrap();
                }
            });
        }
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Lo que sale con el clic derecho en un archivo inventado (CAE-159)
    #[test]
    #[ignore]
    fn dibuja_lo_de_un_archivo() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let m = Monitor {
            x: 0,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        armar(&[m], &crate::config::interna(), Arc::new(|_| {})).unwrap();
        let l = el_lanzador().unwrap();
        let w = l.panel.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        crate::tamano::medir(w, ANCHO + 2.0 * l.med.cajones + FICHA, ALTO);
        l.panel.set_animar(false);
        l.panel.set_abierto(true);
        l.panel.show().unwrap();
        let t = "presupuesto 2027";
        let uno = |n: &str, carpeta| {
            let ruta = format!("D:\\Taller\\Clientes\\Obra nueva\\{n}");
            let nombre = n.to_string();
            (
                Hallado {
                    ruta,
                    nombre,
                    carpeta,
                },
                Image::default(),
            )
        };
        *l.archivos.borrow_mut() = (
            normal(t),
            vec![
                uno("Presupuesto 2027 con materiales y mano de obra.xlsx", false),
                uno("Presupuesto 2027", true),
            ],
        );
        l.escribir(t);
        let de = |i: &i32| l.archivo(*i).is_some_and(|r| r.ends_with(".xlsx"));
        let i = (0..20).find(de).expect("no esta el archivo");
        assert!(!l.ver_ficha(99, Pedido::Clic));
        assert!(l.ver_ficha(i, Pedido::Clic) && l.panel.get_ficha());
        assert_eq!(
            l.pasos.borrow().len(),
            2,
            "sin mails y sin medir: abrir y la carpeta"
        );
        l.panel.set_ficha_tamano("184 KB".into());
        let b = l.clone();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            let f = b.panel.window().take_snapshot().unwrap();
            let color = image::ColorType::Rgba8;
            let ruta = format!("{carpeta}/lanzador-archivo.png");
            image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Dibuja la ficha de un navegador, con perfiles inventados (CAE-163):
    /// `cargo test dibuja_los_perfiles -- --ignored`.
    #[test]
    #[ignore]
    fn dibuja_los_perfiles() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let m = Monitor {
            x: 0,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        armar(&[m], &crate::config::interna(), Arc::new(|_| {})).unwrap();
        let l = el_lanzador().unwrap();
        let w = l.panel.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        crate::tamano::medir(w, ANCHO + 2.0 * l.med.cajones + FICHA, ALTO);
        l.panel.set_animar(false);
        l.panel.set_abierto(true);
        l.panel.show().unwrap();
        l.escribir("/");
        let uno = |nombre: &str, cuenta: &str| {
            let p = Perfil {
                carpeta: nombre.into(),
                nombre: nombre.into(),
                cuenta: cuenta.into(),
                icono: None,
            };
            (p, None)
        };
        let v = DeLaApp {
            id: "MSEdge".into(),
            recientes: Vec::new(),
            perfiles: vec![
                uno("Casa", "nadia@roldan.example"),
                uno("Taller", "administracion.y.compras@quiroga.example"),
                uno("Sin cuenta", ""),
            ],
            programa: Some(r"C:\x\msedge.exe".into()),
            desinstalar: None,
        };
        // La lista se vuelve a pintar apenas se abre, y eso cierra la ficha
        let c = l.clone();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            c.mostrar_ficha(1, Pedido::Clic, v);
            assert_eq!(
                c.pasos.borrow().len(),
                5,
                "tres perfiles, anclar y la carpeta"
            );
        });
        let b = l.clone();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            let f = b.panel.window().take_snapshot().unwrap();
            let color = image::ColorType::Rgba8;
            let ruta = format!("{carpeta}/lanzador-perfiles.png");
            image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Dibuja lo que contesta YouTube Music de verdad, afuera de la pantalla, en la carpeta FERRARIA_VOLCAR (CAE-136):
    /// `cargo test dibuja_las_canciones -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_las_canciones() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let m = Monitor {
            x: 0,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        armar(&[m], &crate::config::interna(), Arc::new(|_| {})).unwrap();
        let l = el_lanzador().unwrap();
        let w = l.panel.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        crate::tamano::medir(w, ANCHO + 2.0 * l.med.cajones + FICHA, ALTO);
        l.panel.set_abierto(true);
        l.escribir("/yt daft punk one more time");
        slint::Timer::single_shot(Duration::from_secs(5), move || {
            let f = l.panel.window().take_snapshot().unwrap();
            let (an, al) = (f.width(), f.height());
            let color = image::ColorType::Rgba8;
            image::save_buffer(
                format!("{carpeta}/canciones.png"),
                f.as_bytes(),
                an,
                al,
                color,
            )
            .unwrap();
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    #[test]
    fn busca_en_youtube_music() {
        let v = de_youtube("daft punk & más");
        let Accion::AbrirCon(url, _) = &v[0].1 else {
            panic!("abre una pagina");
        };
        let q = "daft%20punk%20%26%20m%C3%A1s";
        assert_eq!(url, &format!("https://music.youtube.com/search?q={q}"));
        assert_eq!(de_youtube("").len(), 3, "sin nada escrito, los accesos");
    }

    #[test]
    fn variantes_de_una_app() {
        let b = "REAPER (x64)";
        assert_eq!(
            agrega(b, "REAPER (x64) (create new project)").as_deref(),
            Some("create new project")
        );
        assert_eq!(agrega(b, "REAPER (x64)"), None);
        assert_eq!(agrega("Word", "WordPad"), None);
        assert_eq!(
            agrega("Power BI Desktop", "Power BI Desktop for Apps").as_deref(),
            Some("for Apps")
        );
    }

    #[test]
    fn una_fijada_cambia_de_lugar() {
        let orden = |de, a| {
            let mut v = ["a", "b", "c", "d"].map(String::from).to_vec();
            mudar(&mut v, de, a);
            v.concat()
        };
        assert_eq!(orden("a", "c"), "bcad");
        assert_eq!(orden("d", "b"), "adbc");
        assert_eq!(orden("b", "b"), "abcd");
        assert_eq!(orden("x", "b"), "abcd");
    }
}
