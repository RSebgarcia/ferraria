//! La ventana de ajustes (CAE-60): Win+Alt+S o el lanzador. Las paginas van por grupo, con un buscador (CAE-143). Se
//! arman aca como una lista de secciones y filas; ui/panel-ajustes.slint sabe dibujar cada tipo de fila.
//!
//! Casi todo se aplica en el momento. Las medidas y GlazeWM piden reiniciar Ferraria: hay un boton que lo hace y
//! vuelve a la misma pagina.

mod mails;

use crate::agenda;
use crate::ajustes::{self, si, Ciudad, Opcion};
use crate::config::{self, Config, Lado, Medidas, Tamano};
use crate::idioma::{self, frase, tr};
use crate::lugares::{paneles, Lugares, Panel, Sitio};
use crate::monitores::{self, Monitor};
use crate::sistema::{self, Orden};
use crate::tamano;
use crate::ui_avisos::{avisar, Tipo};
use crate::ui_lanzador::{self, LISTA_ATAJOS, VARIANTES};
use crate::ui_notas::Pareja;
use crate::videos::Musica;
use crate::widgets::{self, Forma, Widget, DEL_TABLERO, UTILES};
use crate::{
    actualizar, archivos, avisos, calendario, campanita, clima, estado, extras, fondos,
    inactividad, inicio, lanzador, portapapeles, tema, ui_agenda, ui_agenda_completa, ui_bandeja,
    ui_inactividad, ui_inicio, ui_mails, ui_notas, ui_osd, ui_pendientes, ui_reloj, ui_sesion,
    ui_tablero, ui_utilidades, ventanas, Barra, FilaAjuste, OpcionAjuste, PanelAjustes,
    SeccionAjuste,
};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

pub const TITULO: &str = "ferraria-ajustes";
/// Medidas en px logicos; las mismas que ui/panel-ajustes.slint.
const TAMANO: (f32, f32) = (980.0, 732.0);

const BIENVENIDA: usize = 0;
const TEMA: usize = 1;
const FONDO: usize = 2;
const TAMANOS: usize = 3;
const QUIETA: usize = 4;
const LUGARES: usize = 5;
const BARRA: usize = 6;
const WINDOWS: usize = 7;
const TABLERO: usize = 8;
const UTILIDADES: usize = 9;
const LANZADOR: usize = 10;
const AVISOS: usize = 11;
const ATAJOS: usize = 12;
const EXTRAS: usize = 13;
pub const MAILS: usize = 14;
const AGENDA: usize = 15;
const ACERCA: usize = 16;

/// Las partes de la barra: nombre, icono, como se llama y que muestra.
const PARTES: [(&str, &str, &str, &str); 10] = [
    ("logo", "\u{e9b0}", "Logo", "Opens the launcher"),
    ("espacios", "\u{e8ec}", "Workspaces", "One dot for each"),
    ("tareas", "\u{e5c3}", "Open apps", "Grouped by app"),
    ("app", "\u{e6fa}", "Active window", "Its icon and title"),
    ("|", "\u{f830}", "Gap", "What follows goes to the other end"),
    (
        "bandeja",
        "\u{e66b}",
        "System tray",
        "Apps in the background",
    ),
    ("clima", "\u{f172}", "Weather", "Needs the weather on"),
    ("reloj", "\u{efd6}", "Clock", "Opens the dashboard"),
    (
        "estado",
        "\u{e429}",
        "Status icons",
        "Sound, network and the rest",
    ),
    ("apagado", "\u{f8c7}", "Power", "Opens the power menu"),
];

/// Los iconos de estado, en el orden en que se suman a la barra.
const ICONOS: [(&str, &str); 8] = [
    ("teclado", "Keyboard"),
    ("mayus", "Caps Lock"),
    ("microfono", "Microphone"),
    ("volumen", "Volume"),
    ("bluetooth", "Bluetooth"),
    ("bateria", "Battery"),
    ("red", "Network"),
    ("avisos", "Notifications"),
];

struct Ventana {
    panel: PanelAjustes,
    mons: Vec<Monitor>,
    tx: Sender<Orden>,
    barras: Vec<slint::Weak<Barra>>,
    secciones: Rc<VecModel<SeccionAjuste>>,
    /// Las paginas, a la izquierda
    entradas: Rc<VecModel<OpcionAjuste>>,
    pagina: Cell<usize>,
    /// Con las que arranco Ferraria y las elegidas
    medidas: (Medidas, Cell<Medidas>),
    tamano: (Tamano, Cell<Tamano>),
    glaze: bool,
    /// Como se llaman las apps, para mostrar las ocultas
    apps: RefCell<HashMap<String, String>>,
    /// En el mapa de Positions (CAE-142): lo elegido (None = la barra) y lo que paso recien
    elegido: Cell<Option<Panel>>,
    paso: RefCell<String>,
    /// Si se acaba de copiar lo que conecta a Claude, y si se pudo (CAE-180)
    copiado: Cell<Option<(PorDonde, bool)>>,
    /// Lo que esta abierto en Mail (CAE-155)
    mail: RefCell<mails::Abierto>,
    /// Donde estaba el mouse dentro de la ventana al empezar a moverla
    agarre: Cell<(i32, i32)>,
    cierre: slint::Timer,
}

thread_local! {
    static LA: RefCell<Option<Rc<Ventana>>> = const { RefCell::new(None) };
}

fn ventana() -> Option<Rc<Ventana>> {
    LA.with_borrow(|v| v.clone())
}

/// Desde otro hilo.
fn con_la_ventana(f: impl FnOnce(Rc<Ventana>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(v) = ventana() {
            f(v);
        }
    });
}

/// Cambio algo que se muestra en una pagina: si esta a la vista, se pinta de nuevo.
pub fn repasar() {
    if let Some(v) = ventana() {
        v.pintar(false);
    }
}

/// La abre; si otra la estaba tapando, la trae; si ya estaba al frente, la cierra.
pub fn alternar() {
    let Some(v) = ventana() else { return };
    if v.panel.get_abierto() && ventanas::activa() == monitores::ventana(TITULO) {
        v.cerrar();
    } else {
        abrir(None);
    }
}

/// Un disco empezo o termino de recorrerse (CAE-185). Desde otro hilo.
pub fn cambio_la_busqueda() {
    con_la_ventana(|w| {
        if w.panel.get_abierto() && w.pagina.get() == LANZADOR {
            w.pintar(false);
        }
    });
}

/// None = en la pagina en que quedo.
pub fn abrir(pagina: Option<usize>) {
    if let Some(v) = ventana() {
        v.abrir(pagina);
    }
}

pub fn abrir_en_el_lanzador() {
    abrir(Some(LANZADOR));
}

// --- Reiniciar ---

/// Lo que sigue a esa palabra entre los argumentos del programa.
fn argumento(nombre: &str) -> Option<u32> {
    std::env::args()
        .skip_while(|a| a != nombre)
        .nth(1)?
        .parse()
        .ok()
}

/// Si esta la abrio otra Ferraria para reemplazarla, espera a que termine. Devuelve la pagina a la que volver.
pub fn esperar_a_la_anterior() -> Option<usize> {
    let pid = argumento("--despues-de")?;
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 5000);
            CloseHandle(h);
        }
    }
    argumento("--ajustes").map(|p| p as usize)
}

/// Ya estan las ventanas: vuelve a la pagina de antes de reiniciar o, la primera vez, da la bienvenida.
pub fn al_arrancar(pagina: Option<usize>) {
    // Recien creada desde el lanzador (CAE-162)
    if argumento("--agenda").is_some() {
        return ui_agenda_completa::abrir_aca();
    }
    let e = estado::leer();
    if !e.bienvenida && pagina.is_none() {
        // Una sola vez, se siga o no. Los extras son uno de sus pasos
        estado::cambiar(|e| (e.bienvenida, e.extras_ofrecidos) = (true, true));
        return abrir(Some(BIENVENIDA));
    }
    // A quien ya la tenia, al actualizar (CAE-137): tambien una sola vez, y solo si le falta alguno
    if e.bienvenida && !e.extras_ofrecidos {
        estado::cambiar(|e| e.extras_ofrecidos = true);
        if extras::estan().contains(&false) {
            return abrir(Some(EXTRAS));
        }
    }
    if pagina.is_some() {
        abrir(pagina);
    }
}

/// `con`: lo que se le dice a la nueva, por ejemplo a que pagina volver.
pub fn reiniciar(con: &[&str]) {
    let pid = std::process::id().to_string();
    let nueva = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(["--despues-de", &pid])
            .args(con)
            .spawn()
    });
    match nueva {
        Ok(_) => drop(slint::quit_event_loop()),
        Err(e) => avisar("\u{f053}", "Restart", &e.to_string(), Tipo::Urgente),
    }
}

// --- Las filas ---

fn lista<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn fila(tipo: i32, clave: &str, icono: &str, titulo: &str, detalle: &str) -> FilaAjuste {
    FilaAjuste {
        tipo,
        clave: clave.into(),
        icono: icono.into(),
        titulo: tr(titulo).into(),
        detalle: tr(detalle).into(),
        ..Default::default()
    }
}

fn llave(clave: &str, icono: &str, titulo: &str, detalle: &str) -> FilaAjuste {
    let prendido = match clave {
        "inteligente" => tema::ajustes().inteligente,
        "vidrio" => tema::ajustes().vidrio,
        "juego" => ui_utilidades::juego(),
        "no_molestar" => avisos::no_molestar(),
        "inactividad_musica" => ui_inactividad::diseno().con_musica,
        "cab_linea" => ajustes::encabezados().linea_del_dia,
        "cab_cielo" => ajustes::encabezados().sol_y_luna,
        "cab_titulos" => ajustes::encabezados().titulos,
        "agenda" => ajustes::agenda().rincon,
        "agenda_prendida" => ajustes::agenda().prendida,
        "agenda_fijo" => ajustes::agenda().fijo,
        "agenda_inicio" => ajustes::agenda().inicio,
        "agenda_avisos" => ajustes::agenda().avisos,
        "agenda_entreno" => ajustes::agenda().entreno,
        "agenda_pendientes" => ajustes::agenda().en_pendientes,
        "agenda_youtube" => ajustes::agenda().sin_bordes,
        c => ajustes::por_nombre(c).is_some_and(si),
    };
    FilaAjuste {
        prendido,
        ..fila(0, clave, icono, titulo, detalle)
    }
}

/// Que tan alto va el encabezado de ese panel (CAE-145).
fn de_alto(
    clave: &str,
    ahora: Forma,
    formas: &[(Forma, &str)],
    titulo: &str,
    detalle: &str,
) -> FilaAjuste {
    let v = formas
        .iter()
        .map(|(f, nombre)| opcion(&(*f as i32).to_string(), "", nombre, *f == ahora))
        .collect();
    con_opciones(fila(5, clave, "\u{ea16}", titulo, detalle), v)
}

/// Los iconos de la bandeja que se ocultaron (CAE-116), para devolverlos.
fn de_la_bandeja() -> Vec<FilaAjuste> {
    let ocultos = ui_bandeja::ocultos();
    if ocultos.is_empty() {
        let detalle = "Right click an icon in the bar for its menu, with the option to hide it";
        return vec![fila(2, "", "\u{e8f5}", "Hidden tray icons", detalle)];
    }
    (ocultos.iter())
        .map(|(nombre, clave)| {
            let que = format!("mostrar_icono:{clave}");
            let b = ("\u{e8f4}", "Show");
            boton(&que, "\u{e8f5}", nombre, "Hidden from the bar", b)
        })
        .collect()
}

fn boton(clave: &str, icono: &str, titulo: &str, detalle: &str, b: (&str, &str)) -> FilaAjuste {
    FilaAjuste {
        boton_icono: b.0.into(),
        boton: tr(b.1).into(),
        ..fila(2, clave, icono, titulo, detalle)
    }
}

fn con_opciones(f: FilaAjuste, v: Vec<OpcionAjuste>) -> FilaAjuste {
    FilaAjuste {
        opciones: lista(v),
        ..f
    }
}

fn opcion(id: &str, icono: &str, nombre: &str, elegida: bool) -> OpcionAjuste {
    OpcionAjuste {
        id: id.into(),
        icono: icono.into(),
        nombre: tr(nombre).into(),
        elegida,
        ..Default::default()
    }
}

fn atajo(teclas: &str, que: &str) -> OpcionAjuste {
    OpcionAjuste {
        teclas: lista(teclas.split(" + ").map(|t| tr(t).into()).collect()),
        ..opcion("", "", que, false)
    }
}

fn seccion(titulo: &str, filas: Vec<FilaAjuste>) -> SeccionAjuste {
    SeccionAjuste {
        titulo: tr(titulo).into(),
        numero: 0,
        filas: lista(filas),
    }
}

/// Como se llama cada panel, su icono y como se abre.
fn de_panel(p: Panel) -> (&'static str, &'static str, &'static str) {
    match p {
        Panel::Tablero => (
            "Dashboard",
            "\u{e871}",
            "Click the clock or press Win + Alt + A",
        ),
        Panel::Utilidades => ("Utilities", "\u{e1bd}", "Press Win + Alt + U"),
        Panel::Volumen => (
            "Volume",
            "\u{e050}",
            "It also shows when the volume changes",
        ),
        Panel::Lanzador => ("Launcher", "\u{e8b6}", "Press Win or click the logo"),
        Panel::Sesion => ("Power menu", "\u{f8c7}", "Click the power button"),
        Panel::Avisos => ("Notices", "\u{e7f4}", "They show up by themselves"),
        Panel::Agenda => ("Agenda", "\u{e878}", "Press Win + Alt + H"),
    }
}

fn panel(id: &str) -> Option<Panel> {
    paneles().find(|p| p.1 == id).map(|p| p.0)
}

fn id_de(p: Option<Panel>) -> &'static str {
    paneles().find(|o| Some(o.0) == p).map_or("", |o| o.1)
}

/// Lleva a Positions, con ese panel ya elegido (None = la barra).
fn sale(p: Option<Panel>) -> FilaAjuste {
    let (titulo, ahora) = match p {
        None => (tr("Where the bar goes").into(), "In Positions"),
        Some(p) => {
            let nombre = tr(de_panel(p).0).to_lowercase();
            let varios = matches!(p, Panel::Avisos | Panel::Utilidades);
            let titulo = if varios {
                frase("Where the {} come from", &[&nombre])
            } else {
                frase("Where the {} comes from", &[&nombre])
            };
            (titulo, ajustes::sitio(p).nombre())
        }
    };
    let clave = format!("sale:{}", id_de(p));
    fila(14, &clave, "\u{e8d4}", &titulo, ahora)
}

/// Donde hay que llevar el mouse para abrirlo.
fn con_el_mouse(p: Panel) -> String {
    let s = ajustes::sitio(p);
    let nombre = tr(s.nombre()).to_lowercase();
    if s.esquina() == 0 {
        frase("In the middle of the {} edge", &[&nombre])
    } else {
        frase("At the {} corner", &[&nombre])
    }
}

// --- Las paginas ---

/// Una pagina de la izquierda. Las que no tienen grupo van con las de arriba; la bienvenida no esta en la lista.
struct Pagina {
    n: usize,
    grupo: &'static str,
    icono: &'static str,
    nombre: &'static str,
    texto: &'static str,
}

const fn pagina(
    n: usize,
    grupo: &'static str,
    icono: &'static str,
    nombre: &'static str,
    texto: &'static str,
) -> Pagina {
    Pagina {
        n,
        grupo,
        icono,
        nombre,
        texto,
    }
}

/// Va con el numero de version en su lugar.
const DE_LA_VERSION: &str = "Ferraria for Windows {}, GPL-3.0 license.";

/// En el orden en que se ven, con el titulo del grupo en la primera de cada uno.
const PAGINAS: [Pagina; 16] = [
    pagina(
        TEMA,
        "Look",
        "\u{e40a}",
        "Theme",
        "Colors, glass and motion.",
    ),
    pagina(
        FONDO,
        "",
        "\u{e1bc}",
        "Wallpaper",
        "The colors of everything come from here.",
    ),
    pagina(
        TAMANOS,
        "",
        "\u{e91a}",
        "Size and shape",
        "How big everything is and how round.",
    ),
    pagina(
        QUIETA,
        "",
        "\u{f6c4}",
        "Idle screen",
        "What shows when nobody touches the PC.",
    ),
    pagina(
        LUGARES,
        "Screen",
        "\u{e8d4}",
        "Positions",
        "Drag the bar and the panels to where you want them.",
    ),
    pagina(
        BARRA,
        "",
        "\u{f7e5}",
        "Bar",
        "What the bar shows. Drag the parts to change their order.",
    ),
    pagina(
        WINDOWS,
        "",
        "\u{e30c}",
        "Windows",
        "How Ferraria gets along with Windows.",
    ),
    pagina(
        TABLERO,
        "Panels",
        "\u{e871}",
        "Dashboard",
        "Drag the widgets to change their order. The music goes at either end.",
    ),
    pagina(
        UTILIDADES,
        "",
        "\u{e1bd}",
        "Utilities",
        "Drag the cards to change their order.",
    ),
    pagina(
        LANZADOR,
        "",
        "\u{e8b6}",
        "Launcher",
        "Apps, files, music and answers.",
    ),
    pagina(
        MAILS,
        "",
        "\u{e158}",
        "Mail",
        "Your accounts, and how you read and send.",
    ),
    pagina(
        AGENDA,
        "",
        "\u{e878}",
        "Agenda",
        "Tasks, reminders and projects, only on this PC.",
    ),
    pagina(
        AVISOS,
        "",
        "\u{e7f4}",
        "Notifications",
        "What tells you things, and when.",
    ),
    pagina(
        ATAJOS,
        "Help",
        "\u{e312}",
        "Shortcuts",
        "Everything from the keyboard and the mouse.",
    ),
    pagina(
        EXTRAS,
        "",
        "\u{e87b}",
        "Extras",
        "Free programs that Ferraria works with. Each one is optional and comes from its authors.",
    ),
    pagina(ACERCA, "", "\u{e88e}", "About", DE_LA_VERSION),
];

/// Las que hay en esta PC: sin el registro de Google no hay mails.
fn paginas() -> impl Iterator<Item = &'static Pagina> {
    (PAGINAS.iter()).filter(|p| p.n != MAILS || ui_mails::hay())
}

/// Una fila que lleva a otra pagina.
fn ir(pagina: usize, titulo: &str, detalle: &str) -> FilaAjuste {
    let icono = PAGINAS
        .iter()
        .find(|p| p.n == pagina)
        .map_or("", |p| p.icono);
    fila(14, &format!("ir:{pagina}"), icono, titulo, detalle)
}

fn regla(
    clave: &str,
    icono: &str,
    titulo: &str,
    detalle: &str,
    valor: f32,
    (minimo, maximo): (f32, f32),
    unidad: &str,
) -> FilaAjuste {
    FilaAjuste {
        valor: valor.clamp(minimo, maximo),
        minimo,
        maximo,
        unidad: unidad.into(),
        ..fila(1, clave, icono, titulo, detalle)
    }
}

impl Ventana {
    fn abrir(self: &Rc<Self>, pagina: Option<usize>) {
        self.copiado.set(None);
        if let Some(p) = pagina {
            self.pagina.set(p.min(ACERCA));
            self.panel.set_busca("".into());
        }
        if !self.panel.get_abierto() {
            self.cierre.stop();
            let m = self.mons[monitores::cual(&self.mons, monitores::mouse()).unwrap_or(0)];
            let (ancho, alto) = (TAMANO.0 * m.escala, TAMANO.1 * m.escala);
            self.panel
                .window()
                .set_position(slint::PhysicalPosition::new(
                    m.x + (m.ancho - ancho as i32) / 2,
                    m.y + (m.alto - alto as i32) / 2,
                ));
            self.leer_apps();
        }
        self.pintar(true);
        monitores::mostrar(TITULO, true);
        unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
        self.panel.invoke_enfocar();
        self.panel.set_abierto(true);
    }

    fn cerrar(self: &Rc<Self>) {
        self.panel.set_abierto(false);
        let yo = self.clone();
        let ms = Duration::from_millis(320);
        self.cierre
            .start(slint::TimerMode::SingleShot, ms, move || {
                monitores::mostrar(TITULO, false);
                // Cerrada no ocupa memoria de mas
                yo.secciones.set_vec(Vec::new());
                yo.panel.set_vista(Image::default());
            });
    }

    /// Los nombres de las apps ocultas. Solo si hay alguna: leerlas todas tarda.
    fn leer_apps(&self) {
        if estado::leer().lanzador.ocultas.is_empty() {
            return;
        }
        std::thread::spawn(|| {
            unsafe {
                use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let v = inicio::lista().into_iter().map(|a| (a.id, a.nombre));
            let v: HashMap<String, String> = v.collect();
            con_la_ventana(move |w| {
                *w.apps.borrow_mut() = v;
                w.pintar(false);
            });
        });
    }

    /// Pinta la pagina. Si es la misma de antes cambia solo las filas distintas: asi las llaves se animan y la
    /// pagina no salta.
    fn pintar(self: &Rc<Self>, desde_cero: bool) {
        let p = &self.panel;
        if !desde_cero && !p.get_abierto() {
            return;
        }
        let n = self.pagina.get();
        let busca = p.get_busca().trim().to_string();
        let v = if busca.is_empty() {
            self.pagina(n)
        } else {
            self.encontradas(&busca)
        };
        let (titulo, texto) = if !busca.is_empty() {
            let cuantas: usize = v
                .iter()
                .flat_map(|s| s.filas.iter())
                .filter(|f| f.tipo != 15)
                .count();
            match cuantas {
                0 => (
                    tr("Nothing found").into(),
                    "Try another word, like volume, corner or color.",
                ),
                1 => (tr("1 result").into(), "You can change it right here."),
                c => (
                    frase("{} results", &[&c]),
                    "You can change them right here.",
                ),
            }
        } else {
            let p = PAGINAS.iter().find(|p| p.n == n);
            let p = p.map_or(
                ("Welcome to Ferraria", "Six quick steps to make it yours."),
                |p| (p.nombre, p.texto),
            );
            (tr(p.0).to_string(), p.1)
        };
        p.set_titulo(titulo.into());
        p.set_texto(match texto {
            DE_LA_VERSION => frase(texto, &[&actualizar::VERSION]).into(),
            t => tr(t).into(),
        });
        if self.entradas.row_count() != paginas().count() {
            let v = vec![OpcionAjuste::default(); paginas().count()];
            self.entradas.set_vec(v);
        }
        let entradas = paginas().map(|p| OpcionAjuste {
            detalle: tr(p.grupo).into(),
            ..opcion(
                &p.n.to_string(),
                p.icono,
                p.nombre,
                p.n == n && busca.is_empty(),
            )
        });
        for (i, e) in entradas.enumerate() {
            if self.entradas.row_data(i).as_ref() != Some(&e) {
                self.entradas.set_row_data(i, e);
            }
        }
        p.set_falta_reiniciar(
            self.medidas.0 != self.medidas.1.get()
                || self.tamano.0 != self.tamano.1.get()
                || self.glaze != si(Opcion::GlazeWm)
                || ajustes::idioma() != idioma::actual()
                || falta_la_agenda(),
        );
        let igual = !desde_cero
            && self.secciones.row_count() == v.len()
            && (self.secciones.iter().zip(&v)).all(|(a, b)| a.titulo == b.titulo);
        if igual {
            for (n, b) in v.into_iter().enumerate() {
                let Some(a) = self.secciones.row_data(n) else {
                    continue;
                };
                // Con otra cantidad de filas (al emparejar, CAE-97) se cambia esa seccion sola
                if a.filas.row_count() != b.filas.row_count() {
                    self.secciones.set_row_data(n, b);
                    continue;
                }
                for (i, nueva) in b.filas.iter().enumerate() {
                    if a.filas.row_data(i).as_ref() != Some(&nueva) {
                        a.filas.set_row_data(i, nueva);
                    }
                }
            }
            return;
        }
        self.secciones.set_vec(v);
        if desde_cero {
            p.set_pagina(n as i32);
            p.invoke_arriba();
            p.set_vista(Image::default());
            if n == FONDO {
                leer_vista();
            }
        }
    }

    fn pagina(&self, n: usize) -> Vec<SeccionAjuste> {
        match n {
            BIENVENIDA => self.bienvenida(),
            TEMA => self.tema(),
            FONDO => self.fondo(),
            TAMANOS => self.tamanos(),
            QUIETA => self.quieta(),
            LUGARES => self.lugares(),
            BARRA => self.barra(),
            WINDOWS => self.windows(),
            TABLERO => self.tablero(),
            UTILIDADES => self.utilidades(),
            LANZADOR => vec![
                seccion("", self.del_lanzador()),
                seccion("Files it finds", de_la_busqueda()),
                seccion("Header", vec![del_alto_del_lanzador()]),
                seccion("How it opens", vec![sale(Some(Panel::Lanzador))]),
            ],
            MAILS => self.mails(),
            AGENDA => agenda(self.copiado.get()),
            AVISOS => self.avisos(),
            ATAJOS => self.atajos(),
            EXTRAS => vec![seccion("Programs", de_extras(&extras::estan()))],
            _ => self.acerca(),
        }
    }

    /// Todo lo que tiene esas palabras, de todas las paginas: se cambia ahi mismo.
    fn encontradas(&self, busca: &str) -> Vec<SeccionAjuste> {
        let palabras = lanzador::normal(busca);
        let palabras: Vec<&str> = palabras.split_whitespace().collect();
        let esta = |t: &str| {
            let t = lanzador::normal(t);
            palabras.iter().all(|p| t.contains(p))
        };
        let mut v = Vec::new();
        for p in paginas() {
            let mut filas = Vec::new();
            for s in self.pagina(p.n) {
                for f in s.filas.iter() {
                    let nombres: Vec<String> =
                        f.opciones.iter().map(|o| o.nombre.to_string()).collect();
                    let todo = format!(
                        "{} {} {} {} {}",
                        tr(p.nombre),
                        s.titulo,
                        f.titulo,
                        f.detalle,
                        nombres.join(" ")
                    );
                    match f.tipo {
                        // Los titulos, los dibujos y los atajos a otra pagina no son una opcion
                        10..=15 | 17 => {}
                        // Las cuentas se abren en su pagina
                        7 if mails::es_cuenta(&f.clave) => {}
                        // Del mapa, uno por panel, que lleva ahi
                        16 => {
                            let salen = paneles().map(|o| sale(Some(o.0)));
                            filas.extend(
                                salen.filter(|f| esta(&format!("{} {}", tr(p.nombre), f.titulo))),
                            );
                        }
                        // De los atajos, solo los que dicen eso
                        8 => {
                            let dice = |o: &OpcionAjuste| {
                                let teclas: Vec<String> = o.teclas.iter().map(Into::into).collect();
                                esta(&format!("shortcut atajo {} {}", o.nombre, teclas.join(" ")))
                            };
                            let van: Vec<_> = f.opciones.iter().filter(dice).collect();
                            if !van.is_empty() {
                                filas.push(con_opciones(fila(8, "", "", "", ""), van));
                            }
                        }
                        // Aca no se ordena: solo se prende o se apaga
                        7 if esta(&todo) && f.clave != "|" => {
                            filas.push(FilaAjuste { lugar: -1, ..f })
                        }
                        7 => {}
                        // Las opciones sueltas no dicen de que son: eso lo dice su seccion
                        4 | 6 if esta(&todo) => {
                            filas.push(fila(15, "", "", &s.titulo, ""));
                            filas.push(f);
                        }
                        _ if esta(&todo) => filas.push(f),
                        _ => {}
                    }
                }
            }
            if !filas.is_empty() {
                v.push(seccion(p.nombre, filas));
            }
        }
        v
    }

    fn bienvenida(&self) -> Vec<SeccionAjuste> {
        let texto = |t: &str| fila(10, "", "", "", t);
        let botones = |v| con_opciones(fila(12, "", "", "", ""), v);
        let esenciales = vec![
            atajo("Win", "Launcher"),
            atajo("Win + Alt + A", "Dashboard"),
            atajo("Win + Alt + U", "Utilities"),
            atajo("Win + Alt + K", "All the shortcuts"),
        ];
        let elegir = opcion("elegir_fondo", "\u{e413}", "Choose a wallpaper", false);
        let pasos = vec![
            seccion("Language", vec![del_idioma()]),
            seccion(
                "Wallpaper",
                vec![
                    texto("The colors of everything come from your wallpaper."),
                    botones(vec![elegir]),
                ],
            ),
            seccion(
                "Essential shortcuts",
                vec![con_opciones(fila(8, "", "", "", ""), esenciales)],
            ),
            seccion("Appearance", vec![claridad(), isla()]),
            seccion("Extras", de_extras(&extras::estan())),
            seccion(
                "Ready",
                vec![
                    texto("Open these settings again with Win+Alt+S or from the launcher."),
                    botones(vec![opcion("empezar", "\u{e668}", "Let's go", true)]),
                ],
            ),
        ];
        let numerados = pasos.into_iter().enumerate().map(|(i, s)| SeccionAjuste {
            numero: i as i32 + 1,
            ..s
        });
        numerados.collect()
    }

    fn tema(&self) -> Vec<SeccionAjuste> {
        let a = tema::ajustes();
        let del_fondo = a.esquema.is_empty();
        let mut esquemas = vec![opcion("", "", "Dynamic", del_fondo)];
        esquemas.extend(tema::esquemas().iter().map(|e| OpcionAjuste {
            c1: e.colores[0],
            c2: e.colores[1],
            c3: e.colores[2],
            ..opcion(&e.id, "", &e.nombre, es_esquema(&a.esquema, &e.id))
        }));
        let variantes = VARIANTES
            .iter()
            .map(|v| opcion(v.0, "", v.1, del_fondo && a.variante == v.0))
            .collect();
        vec![
            seccion("Mode", vec![claridad()]),
            seccion(
                "Color scheme",
                vec![con_opciones(fila(6, "esquema", "", "", ""), esquemas)],
            ),
            seccion(
                "Dynamic scheme variant",
                vec![
                    con_opciones(fila(4, "variante", "", "", ""), variantes),
                    llave(
                        "inteligente",
                        "\u{e65f}",
                        "Smart scheme",
                        "A black and white wallpaper gives a palette without color",
                    ),
                ],
            ),
            seccion(
                "Glass and motion",
                vec![
                    llave(
                        "vidrio",
                        "\u{e3a5}",
                        "Glass",
                        "The bar and the panels let the wallpaper show through",
                    ),
                    regla(
                        "opacidad",
                        "\u{e91c}",
                        "Glass opacity",
                        "How much the glass covers",
                        a.opacidad,
                        (20.0, 100.0),
                        "%",
                    ),
                    llave(
                        "animaciones",
                        "\u{e71c}",
                        "Animations",
                        "Panels slide out of the edges; off, they just appear",
                    ),
                ],
            ),
        ]
    }

    /// El tamano de la interfaz y el de los popups (CAE-92), hasta donde entran en la pantalla, y las medidas del marco.
    fn tamanos(&self) -> Vec<SeccionAjuste> {
        let (t, m) = (self.tamano.1.get(), self.medidas.1.get());
        let topes = tamano::topes(&monitores::lista(), &m, t.interfaz);
        // De a 5: el 100 se vuelve a encontrar facil
        let grande = |clave, icono, titulo, detalle, valor, maximo| FilaAjuste {
            paso: 5.0,
            ..regla(
                clave,
                icono,
                titulo,
                detalle,
                valor,
                (tamano::MINIMO, maximo),
                "%",
            )
        };
        vec![
            seccion(
                "Size",
                vec![
                    grande(
                        "tamano_interfaz",
                        "\u{f7e5}",
                        "Interface",
                        "The bar, the clock, the notifications and this window",
                        t.interfaz,
                        topes.0,
                    ),
                    grande(
                        "tamano_popups",
                        "\u{e8d0}",
                        "Panels",
                        "The launcher, the dashboard and everything that slides out",
                        t.popups,
                        topes.1,
                    ),
                ],
            ),
            seccion(
                "Frame",
                vec![
                    regla(
                        "barra",
                        "\u{f7e5}",
                        "Bar thickness",
                        "Stellaria uses 48",
                        m.barra,
                        (44.0, 72.0),
                        "px",
                    ),
                    regla(
                        "borde",
                        "\u{e91a}",
                        "Border thickness",
                        "The frame on the other three sides",
                        m.borde,
                        (4.0, 24.0),
                        "px",
                    ),
                    regla(
                        "radio",
                        "\u{e920}",
                        "Frame corners",
                        "8 matches Windows 11 windows",
                        m.radio,
                        (0.0, 40.0),
                        "px",
                    ),
                    regla(
                        "cajones",
                        "\u{e920}",
                        "Panel corners",
                        "The curves of the panels that slide out",
                        m.cajones,
                        (8.0, 40.0),
                        "px",
                    ),
                ],
            ),
        ]
    }

    fn fondo(&self) -> Vec<SeccionAjuste> {
        let nota = if tema::programa_de_fondos().is_some() {
            "Wallpaper Engine is open: its wallpapers are used instead of this folder"
        } else {
            "Add or remove images, the picker updates itself"
        };
        vec![
            seccion(
                "Change it",
                vec![
                    boton(
                        "elegir_fondo",
                        "\u{e413}",
                        "Choose a wallpaper",
                        "See them all and pick one",
                        ("\u{e89e}", "Choose"),
                    ),
                    boton(
                        "al_azar",
                        "\u{e043}",
                        "Random wallpaper",
                        "Replaces the current one",
                        ("\u{e043}", "Surprise me"),
                    ),
                ],
            ),
            seccion(
                "Wallpaper folder",
                vec![
                    FilaAjuste {
                        texto: ajustes::otros().fondos.into(),
                        ..fila(3, "fondos", "", "Wallpaper folder", r"C:\Images")
                    },
                    boton(
                        "carpeta",
                        "\u{e2c8}",
                        "Open the folder",
                        nota,
                        ("\u{e89e}", "Open"),
                    ),
                ],
            ),
        ]
    }

    fn quieta(&self) -> Vec<SeccionAjuste> {
        let espera = ui_inactividad::diseno().espera();
        let esperas = ["5 min", "10 min", "20 min", "Never"].iter().enumerate();
        vec![seccion(
            "",
            vec![
                con_opciones(
                    fila(
                        5,
                        "inactividad_espera",
                        "\u{e425}",
                        "Appears after",
                        "Never over a video or a full-screen game",
                    ),
                    esperas
                        .map(|(i, n)| opcion(&i.to_string(), "", n, i == espera))
                        .collect(),
                ),
                llave(
                    "inactividad_musica",
                    "\u{e405}",
                    "Even while music plays",
                    "Off, it waits until the music stops",
                ),
                boton(
                    "inactividad_editar",
                    "\u{e429}",
                    "How it looks",
                    "Clock, background and what is around it",
                    ("\u{f097}", "Customize"),
                ),
                boton(
                    "inactividad_empezar",
                    "\u{f6c4}",
                    "See it now",
                    "Also in the power menu and the launcher",
                    ("\u{e037}", "Start"),
                ),
            ],
        )]
    }

    fn lugares(&self) -> Vec<SeccionAjuste> {
        let ahora = self.medidas.1.get().lado;
        let bordes = Lado::TODOS.map(|l| {
            let nombre = ["Left", "Top", "Right", "Bottom"][l as usize];
            opcion(&(l as i32).to_string(), "", nombre, l == ahora)
        });
        vec![
            seccion("", vec![self.mapa()]),
            seccion(
                "",
                vec![
                    con_opciones(
                        fila(
                            5,
                            "lugar_barra",
                            "\u{f7e5}",
                            "Bar position",
                            "A panel that was there moves",
                        ),
                        bordes.to_vec(),
                    ),
                    boton(
                        "mapa_de_siempre",
                        "\u{e8d4}",
                        "Everything back in its place",
                        "The bar on the left and the panels where they were at first",
                        ("\u{f053}", "Reset"),
                    ),
                ],
            ),
        ]
    }

    /// La pantalla en chico, con la barra y los paneles para llevar (tipo 16).
    fn mapa(&self) -> FilaAjuste {
        let lugares = ajustes::otros().lugares;
        let elegido = self.elegido.get();
        let juntos = |s: Sitio| paneles().filter(move |p| lugares.de(p.0) == s);
        let fichas = paneles().map(|&(p, id)| {
            let s = lugares.de(p);
            let (x, y) = s.celda();
            let antes = juntos(s).position(|o| o.0 == p).unwrap_or(0);
            OpcionAjuste {
                x: x as f32,
                y: y as f32,
                // Si se abre con el mouse, y su lugar entre los que comparten el sitio
                ancho: p.con_mouse() as i32 as f32,
                alto: antes as f32 - (juntos(s).count() - 1) as f32 / 2.0,
                ..opcion(id, de_panel(p).1, de_panel(p).0, elegido == Some(p))
            }
        });
        let f = match elegido {
            None => FilaAjuste {
                boton_icono: "\u{f7e5}".into(),
                boton: tr("What it shows").into(),
                unidad: format!("ir:{BARRA}").into(),
                ..fila(16, "", "", "Bar", "One edge, the same on every screen.")
            },
            Some(p) => {
                let (nombre, icono, como) = de_panel(p);
                let s = lugares.de(p);
                let clave = id_de(Some(p));
                FilaAjuste {
                    puntas: p.con_mouse(),
                    prendido: match p {
                        Panel::Agenda => ajustes::agenda().rincon,
                        _ => ajustes::por_nombre(clave).is_some_and(si),
                    },
                    primero: s.celda().0,
                    ultimo: s.celda().1,
                    boton_icono: "\u{e037}".into(),
                    boton: tr("See it").into(),
                    unidad: "mapa_ver".into(),
                    ..fila(
                        16,
                        clave,
                        icono,
                        nombre,
                        &format!("{}. {}.", tr(s.nombre()), tr(como)),
                    )
                }
            }
        };
        let f = FilaAjuste {
            valor: self.medidas.1.get().lado as i32 as f32,
            texto: self.paso.borrow().as_str().into(),
            ..f
        };
        con_opciones(f, fichas.collect())
    }

    fn mover_sitio(&self, p: Panel, s: Sitio) {
        let mut l = ajustes::otros().lugares;
        let otro = l.mover(p, s, self.medidas.1.get().lado);
        self.contar(otro, &l, "");
        self.elegido.set(Some(p));
        ajustes::poner_lugares(l);
    }

    /// Vale al volver a abrir Ferraria; el panel que estaba ahi se corre ya.
    fn mover_barra(&self, lado: Lado) {
        let mut m = self.medidas.1.get();
        self.elegido.set(None);
        if m.lado == lado {
            return;
        }
        let mut l = ajustes::otros().lugares;
        let otro = l.con_barra(lado, m.lado);
        self.contar(otro, &l, ", the bar goes there now");
        m.lado = lado;
        self.medidas.1.set(m);
        ajustes::poner_medidas(m);
        ajustes::poner_lugares(l);
    }

    /// Dice cual se tuvo que mover.
    fn contar(&self, otro: Option<Panel>, l: &Lugares, por: &str) {
        *self.paso.borrow_mut() = otro.map_or(String::new(), |o| {
            let va = tr(l.de(o).nombre()).to_lowercase();
            frase("{} moved to the {}{}", &[&tr(de_panel(o).0), &va, &tr(por)])
        });
    }

    /// Abre el elegido, para ver de donde sale, en la pantalla de esta ventana.
    fn mostrar_elegido(&self) {
        let w = self.panel.window();
        let (p, t) = (w.position(), w.size());
        let medio = (p.x + t.width as i32 / 2, p.y + t.height as i32 / 2);
        let i = monitores::cual(&self.mons, medio).unwrap_or(0);
        match self.elegido.get() {
            None => {}
            Some(Panel::Tablero) => ui_tablero::alternar(Some(i), None),
            Some(Panel::Utilidades) => ui_utilidades::alternar(Some(i)),
            Some(Panel::Volumen) => ui_osd::abrir(i, false),
            Some(Panel::Lanzador) => ui_lanzador::alternar(Some(i), ""),
            Some(Panel::Sesion) => ui_sesion::alternar(Some(i)),
            Some(Panel::Avisos) => {
                avisar("\u{e7f4}", "Notices", "They come from here", Tipo::Comun)
            }
            Some(Panel::Agenda) => ui_agenda::mostrar_en(i),
        }
    }

    fn barra(&self) -> Vec<SeccionAjuste> {
        let o = ajustes::otros();
        let iconos = ICONOS
            .iter()
            .map(|(id, nombre)| opcion(id, "", nombre, o.estado.iter().any(|e| e == id)))
            .collect();
        vec![
            seccion(
                "Parts",
                partes(&o.orden, self.medidas.1.get().lado.acostado()),
            ),
            seccion(
                "Status icons",
                vec![con_opciones(fila(4, "estado", "", "", ""), iconos)],
            ),
            seccion(
                "Details",
                vec![
                    llave(
                        "segundos",
                        "\u{e425}",
                        "Show seconds",
                        "In the clocks of the bar and the dashboard",
                    ),
                    llave(
                        "minipaneles",
                        "\u{f716}",
                        "Mini panels",
                        "Rest the mouse on sound, network, keyboard or a window",
                    ),
                    llave(
                        "plegar",
                        "\u{e66b}",
                        "Collapse the system tray",
                        "Four icons stay visible, the rest go behind an arrow",
                    ),
                ],
            ),
            seccion("System tray", de_la_bandeja()),
            seccion(
                "More",
                vec![
                    sale(None),
                    ir(TAMANOS, "Bar thickness", "In Size and shape"),
                ],
            ),
        ]
    }

    fn windows(&self) -> Vec<SeccionAjuste> {
        vec![seccion(
            "",
            vec![
                llave(
                    "barra_windows",
                    "\u{f7e6}",
                    "Replace the Windows taskbar",
                    "Hides it while Ferraria is open; it comes back by itself",
                ),
                llave(
                    "glazewm",
                    "\u{e9b0}",
                    "Open GlazeWM with Ferraria",
                    "Separate workspaces on each screen; off, Windows desktops",
                ),
                llave(
                    "esquina",
                    "\u{e6fa}",
                    "Hot corner",
                    "The top right corner opens the task view",
                ),
                llave(
                    "reloj_escritorio",
                    "\u{e8b5}",
                    "Desktop clock",
                    "The time and date over the wallpaper, bottom right",
                ),
                llave(
                    "juego",
                    "\u{e6ec}",
                    "Game mode",
                    "Turns off the animations of the panels",
                ),
            ],
        )]
    }

    fn tablero(&self) -> Vec<SeccionAjuste> {
        let o = ajustes::otros();
        let ciudad = FilaAjuste {
            texto: o.ciudad.nombre.into(),
            ..fila(
                3,
                "ciudad",
                "",
                "City",
                "City for the weather (empty: approximate, from your connection)",
            )
        };
        vec![
            seccion("Widgets", del_tablero(&o.widgets, "")),
            seccion(
                "Header",
                vec![de_alto(
                    "cab_tablero",
                    o.encabezados.tablero,
                    &Forma::TODAS[..2],
                    "Tabs",
                    "Slim puts the icon next to the name",
                )],
            ),
            seccion(
                "Weather and lyrics",
                vec![
                    llave(
                        "clima",
                        "\u{f172}",
                        "Weather",
                        "From Open-Meteo. Off, nothing is sent",
                    ),
                    ciudad,
                    llave(
                        "clima_alertas",
                        "\u{e002}",
                        "Weather alerts",
                        "From Argentina's weather service (SMN). Orange and red ones show even in a game",
                    ),
                    llave(
                        "clima_rio",
                        "\u{f084}",
                        "River level",
                        "From Prefectura Naval, near ports. Only shows up when the river is high",
                    ),
                    llave(
                        "clima_rayos",
                        "\u{ea0b}",
                        "Lightning",
                        "Seen by NOAA's GOES-19 satellite. Warns only when there is a lot nearby",
                    ),
                    llave(
                        "letras",
                        "\u{ec0b}",
                        "Synced lyrics",
                        "From LRCLIB, in Media and the idle screen. Off, nothing is sent",
                    ),
                ],
            ),
            seccion(
                "How it opens",
                vec![
                    llave(
                        "tablero",
                        "\u{e871}",
                        "Open with the mouse",
                        &con_el_mouse(Panel::Tablero),
                    ),
                    sale(Some(Panel::Tablero)),
                ],
            ),
            seccion("Notes between two PCs", notitas()),
        ]
    }

    fn utilidades(&self) -> Vec<SeccionAjuste> {
        let e = ajustes::encabezados();
        let mut cabecera = vec![de_alto(
            "cab_utilidades",
            e.utilidades,
            &Forma::TODAS,
            "Height",
            match e.utilidades {
                Forma::Alto => "Room for what is left to do",
                Forma::Bajo => "One line, 64 px shorter",
                Forma::Sin => "The cards go up to the top",
            },
        )];
        if e.utilidades != Forma::Sin {
            let v = widgets::MUESTRA.iter();
            let v = v.map(|(id, icono, nombre)| opcion(id, icono, nombre, e.tiene(id)));
            let detalle = "The date, and up to two of these. A third one replaces the first.";
            cabecera.extend([
                fila(10, "", "", "", detalle),
                con_opciones(fila(4, "cab_muestra", "", "", ""), v.collect()),
                llave(
                    "cab_linea",
                    "\u{e422}",
                    "Day line",
                    "Fills up as the day goes by",
                ),
                llave(
                    "cab_cielo",
                    "\u{e518}",
                    "Sun and moon",
                    "The icon follows the time of day",
                ),
            ]);
        }
        let titulos = llave(
            "cab_titulos",
            "\u{e264}",
            "Card titles",
            "In Shortcuts and Screen capture. Off, they are shorter",
        );
        let mut tarjetas = de_utiles(&ajustes::otros().utiles, "");
        tarjetas.push(titulos);
        vec![
            seccion("Cards", tarjetas),
            seccion("Header", cabecera),
            seccion(
                "How it opens",
                vec![
                    llave(
                        "utilidades",
                        "\u{e1bd}",
                        "Open with the mouse",
                        &con_el_mouse(Panel::Utilidades),
                    ),
                    sale(Some(Panel::Utilidades)),
                ],
            ),
        ]
    }

    fn del_lanzador(&self) -> Vec<FilaAjuste> {
        let mut v = vec![
            llave(
                "tecla_win",
                "\u{eae7}",
                "Win key opens the launcher",
                "Off, it opens the Start menu",
            ),
            llave(
                "fijadas",
                "\u{e6aa}",
                "Pinned apps at the top",
                "Up to ten: wheel to see them all, drag to reorder, right click to unpin",
            ),
        ];
        let nombres = self.apps.borrow();
        let ocultas = estado::leer().lanzador.ocultas;
        if ocultas.is_empty() {
            let detalle = "The star or Ctrl+F pins an app and Ctrl+H hides it. Right click or → for its files and actions";
            v.push(fila(2, "", "\u{f09a}", "Pin and hide apps", detalle));
        }
        v.extend(ocultas.iter().map(|id| {
            let nombre = nombres.get(id).map_or(id.as_str(), |n| n.as_str());
            boton(
                &format!("mostrar_app:{id}"),
                "\u{e8f5}",
                nombre,
                "Hidden from the launcher",
                ("\u{e8f4}", "Show"),
            )
        }));
        v
    }

    fn avisos(&self) -> Vec<SeccionAjuste> {
        vec![
            seccion(
                "Messages",
                vec![
                    llave("no_molestar", "\u{e7f8}", "Do not disturb", "The same switch as in Windows: nothing pops up, the history stays complete"),
                    isla(),
                    llave("solo_isla", "\u{e7f6}", "Only the island", "Windows doesn't show its own pop-up: one notice per message"),
                ],
            ),
            seccion(
                "Notices from Ferraria",
                vec![
                    llave("confirmaciones", "\u{e7f5}", "Notices", "Small confirmations of what you do"),
                    sale(Some(Panel::Avisos)),
                    llave("al_cambiar_volumen", "\u{e429}", "Volume on every change", "Shows the volume panel when it changes"),
                    llave("sistema", "\u{e7f7}", "System events", "Audio devices, keyboard layout, Caps Lock, Num Lock and charger"),
                    llave("bateria", "\u{e19c}", "Low battery", "Warns at 20, 10 and 5 %"),
                ],
            ),
            seccion(
                "Volume, microphone and brightness",
                vec![llave("volumen", "\u{e050}", "Open with the mouse", &con_el_mouse(Panel::Volumen)), sale(Some(Panel::Volumen))],
            ),
        ]
    }

    fn atajos(&self) -> Vec<SeccionAjuste> {
        let de_teclado = |t: &str| t == "Win" || t.starts_with("Win +") || t.starts_with("Alt +");
        let (teclado, mouse): (Vec<_>, Vec<_>) = LISTA_ATAJOS
            .iter()
            .filter(|a| !a.0.ends_with("in the launcher"))
            .partition(|a| de_teclado(a.0));
        let en_lanzador = [
            ("/", "Commands"),
            (">", "Console"),
            ("/wallpaper", "Wallpapers"),
            ("/scheme", "Color schemes"),
            ("/variant", "Dynamic variants"),
            ("/clip", "Clipboard history"),
            (":", "Emojis"),
            ("2+2", "Calculator"),
        ];
        let grilla = |v: Vec<(&str, &str)>| {
            let v = v.into_iter().map(|(t, que)| atajo(t, que)).collect();
            vec![con_opciones(fila(8, "", "", "", ""), v)]
        };
        vec![
            seccion("Keyboard", grilla(teclado)),
            seccion("Mouse", grilla(mouse)),
            seccion("In the launcher", grilla(en_lanzador.to_vec())),
        ]
    }

    fn acerca(&self) -> Vec<SeccionAjuste> {
        let tarjeta = |icono, nombre, detalle: &str| OpcionAjuste {
            detalle: tr(detalle).into(),
            ..opcion("", icono, nombre, false)
        };
        let tarjetas = vec![
            tarjeta(
                "\u{e40a}",
                "Material You",
                "A full palette from your wallpaper, dark or light.",
            ),
            tarjeta(
                "\u{e71c}",
                "Expressive motion",
                "The curves and bounces of Material 3 Expressive.",
            ),
            tarjeta(
                "\u{eb9b}",
                "Native and light",
                "Made in Rust and Slint, without a browser inside.",
            ),
        ];
        use actualizar::Paso;
        let paso = actualizar::paso();
        let detalle = match &paso {
            _ if !actualizar::se_actualiza() => {
                "This copy was built from its source folder and updates from there".into()
            }
            Paso::Nada => frase("Version {}", &[&actualizar::VERSION]),
            Paso::Mirando => tr("Checking…").into(),
            Paso::Bajando(v) => frase("Downloading version {}…", &[&v]),
            Paso::AlDia => frase("Version {} is the latest", &[&actualizar::VERSION]),
            Paso::Lista(v) => frase(
                "Version {} is ready: it starts the next time Ferraria opens",
                &[&v],
            ),
            Paso::Fallo(e) => tr(e).into(),
        };
        let icono = "\u{e923}";
        let mut versiones = vec![match paso {
            _ if !actualizar::se_actualiza() => fila(2, "", icono, "Updates", &detalle),
            Paso::Mirando | Paso::Bajando(_) => fila(2, "", icono, "Updates", &detalle),
            Paso::Lista(_) => boton(
                "reiniciar",
                icono,
                "Updates",
                &detalle,
                ("\u{f053}", "Restart"),
            ),
            _ => boton(
                "buscar_version",
                icono,
                "Updates",
                &detalle,
                ("\u{e5d5}", "Check now"),
            ),
        }];
        if actualizar::se_actualiza() {
            versiones.push(llave(
                "actualizar",
                "\u{e8b5}",
                "Download new versions",
                "Checks GitHub every few hours. Your settings are kept",
            ));
        }
        let credito = |icono, titulo, detalle| fila(2, "", icono, titulo, detalle);
        vec![
            seccion("Language", vec![del_idioma()]),
            seccion("Updates", versiones),
            seccion(
                "More",
                vec![
                    boton("archivo", "\u{e873}", "Advanced options", "Workspace names and GlazeWM paths are in ferraria.toml", ("\u{e89e}", "Open file")),
                    boton("ver_bienvenida", "\u{e766}", "Welcome", "See the first steps again", ("\u{e766}", "Show")),
                    boton("reiniciar", "\u{f053}", "Restart Ferraria", "Takes a couple of seconds", ("\u{f053}", "Restart")),
                ],
            ),
            seccion("", vec![con_opciones(fila(11, "", "", "", ""), tarjetas)]),
            seccion(
                "Credits",
                vec![
                    credito("\u{e65f}", "Stellaria", "SMIDR76: the design that Ferraria follows (GPL-3.0)"),
                    credito("\u{e87e}", "Caelestia", "caelestia-dots: the original design, colors and motion (GPL-3.0)"),
                    credito("\u{e9b0}", "glzr", "GlazeWM, and systray-util for the tray"),
                    credito("\u{e86f}", "Built with", "Rust, Slint, Material Color Utilities, Open-Meteo, LRCLIB, Google Sans Flex, Rubik"),
                ],
            ),
        ]
    }

    // --- Lo que se toca ---

    /// Mientras se arrastra esa parte: como quedaria todo si se la suelta en ese lugar.
    fn previa(&self, clave: &str, a: usize) {
        // Las cuentas no tienen dibujo
        if mails::es_cuenta(clave) {
            return;
        }
        let o = ajustes::otros();
        let nueva = if let Some(id) = clave.strip_prefix("tablero:") {
            del_tablero(&widgets::mover(&o.widgets, id, a), id)
        } else if let Some(id) = clave.strip_prefix("utiles:") {
            de_utiles(&llevar(o.utiles, id, a), id)
        } else {
            let mut v = partes(
                &llevar(o.orden, clave, a),
                self.medidas.1.get().lado.acostado(),
            );
            resaltar(&mut v, clave);
            v
        };
        let Some(dibujo) = nueva.first() else { return };
        // La seccion de lo que se ordena es siempre la primera. Se cambian los mismos rectangulos: asi se animan
        let Some(ahora) = self.secciones.row_data(0).and_then(|s| s.filas.row_data(0)) else {
            return;
        };
        for (i, o) in dibujo.opciones.iter().enumerate() {
            ahora.opciones.set_row_data(i, o);
        }
    }

    /// Se solto ahi, o se movio con el teclado.
    fn mover_parte(self: &Rc<Self>, clave: &str, a: usize, teclado: bool) {
        if self.mover_cuenta(clave, a) {
        } else if let Some(id) = clave.strip_prefix("tablero:") {
            ajustes::poner_widgets(widgets::mover(&ajustes::otros().widgets, id, a));
            ui_tablero::repasar_widgets();
        } else if let Some(id) = clave.strip_prefix("utiles:") {
            ajustes::poner_utiles(llevar(ajustes::otros().utiles, id, a));
            ui_utilidades::repasar_tarjetas();
        } else {
            self.poner_orden(llevar(ajustes::otros().orden, clave, a));
        }
        self.panel.set_foco("".into());
        self.pintar(false);
        // El que la movio con las flechas la puede seguir moviendo
        if teclado {
            self.panel.set_foco(clave.into());
        }
    }

    fn poner_orden(&self, v: Vec<String>) {
        for b in self.barras.iter().filter_map(|b| b.upgrade()) {
            b.set_orden(lista(v.iter().map(|p| p.into()).collect()));
        }
        ajustes::poner_orden(v);
    }

    fn cambiar_busqueda(&self, f: impl FnOnce(&mut ajustes::Busqueda)) {
        ajustes::cambiar_busqueda(f);
        archivos::elegir(&ajustes::busqueda());
    }

    /// Saca de la busqueda la carpeta que se elija (CAE-185).
    fn sacar_carpeta(self: &Rc<Self>) {
        let encima = monitores::ventana(TITULO);
        std::thread::spawn(move || {
            let Some(c) = cual_carpeta(encima) else {
                return;
            };
            con_la_ventana(move |w| {
                let raiz = c.get(..3).unwrap_or_default().to_string();
                if !archivos::discos()
                    .iter()
                    .any(|d| d.raiz.eq_ignore_ascii_case(&raiz))
                {
                    let que = "The launcher only looks in the drives of this PC";
                    return avisar("\u{e2c7}", "It was already out", que, Tipo::Comun);
                }
                w.cambiar_busqueda(|b| {
                    // Un disco entero es su llave
                    if c.len() <= 3 {
                        if !b.sin_discos.contains(&raiz) {
                            b.sin_discos.push(raiz);
                        }
                    } else if !b.sin_carpetas.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
                        b.sin_carpetas.push(c);
                    }
                });
                w.pintar(false);
            });
        });
    }

    fn alternar(self: &Rc<Self>, clave: &str, v: bool) {
        if self.alternar_mail(clave, v) {
            return;
        }
        match clave {
            "inteligente" => tema::elegir(|a| a.inteligente = v),
            "vidrio" => tema::elegir(|a| a.vidrio = v),
            "juego" => ui_utilidades::alternar_juego(),
            "no_molestar" => {
                avisos::poner_no_molestar(v);
                let _ = self.tx.send(Orden::Avisos);
            }
            "inactividad_musica" => ui_inactividad::cambiar(|d| d.con_musica = v),
            "agenda" | "agenda_prendida" | "agenda_fijo" | "agenda_inicio" | "agenda_avisos"
            | "agenda_entreno" | "agenda_pendientes" | "agenda_youtube" => {
                ajustes::cambiar_agenda(|a| match clave {
                    "agenda" => a.rincon = v,
                    "agenda_prendida" => a.prendida = v,
                    "agenda_fijo" => a.fijo = v,
                    "agenda_inicio" => a.inicio = v,
                    "agenda_avisos" => a.avisos = v,
                    "agenda_pendientes" => a.en_pendientes = v,
                    "agenda_youtube" => a.sin_bordes = v,
                    _ => a.entreno = v,
                });
                ui_inicio::repasar();
                ui_pendientes::cambio_de_juntas();
            }
            "buscar_archivos" => self.cambiar_busqueda(|b| b.prendida = v),
            c if c.starts_with("buscar_disco:") => {
                let d = c.split_once(':').map_or("", |p| p.1).to_string();
                self.cambiar_busqueda(|b| {
                    b.sin_discos.retain(|x| *x != d);
                    if !v {
                        b.sin_discos.push(d);
                    }
                });
            }
            "cab_linea" | "cab_cielo" | "cab_titulos" => {
                ajustes::cambiar_encabezados(|e| match clave {
                    "cab_linea" => e.linea_del_dia = v,
                    "cab_cielo" => e.sol_y_luna = v,
                    _ => e.titulos = v,
                });
                ui_utilidades::repasar_tarjetas();
                ui_utilidades::repasar_cabecera();
            }
            c => {
                let Some(o) = ajustes::por_nombre(c) else {
                    return;
                };
                ajustes::poner(o, v);
                match o {
                    Opcion::Animaciones => ui_utilidades::repasar_animaciones(),
                    Opcion::Clima
                    | Opcion::ClimaAlertas
                    | Opcion::ClimaRio
                    | Opcion::ClimaRayos => clima::despertar(),
                    Opcion::Letras => ui_tablero::con_letra(v),
                    Opcion::Plegar => ui_bandeja::repintar(),
                    Opcion::Reloj => ui_reloj::repasar(),
                    _ => {}
                }
            }
        }
        self.pintar(false);
    }

    fn numero(self: &Rc<Self>, clave: &str, v: f32) {
        if clave == "opacidad" {
            tema::elegir(|a| a.opacidad = v.round());
            self.pintar(false);
            return;
        }
        if clave.starts_with("tamano_") {
            let mut t = self.tamano.1.get();
            if clave == "tamano_interfaz" {
                t.interfaz = v;
            } else {
                t.popups = v;
            }
            self.tamano.1.set(t);
            ajustes::poner_tamano(t);
            self.pintar(false);
            return;
        }
        let mut m = self.medidas.1.get();
        match clave {
            "barra" => m.barra = v,
            "borde" => m.borde = v,
            "radio" => m.radio = v,
            "cajones" => m.cajones = v,
            _ => return,
        }
        self.medidas.1.set(m);
        ajustes::poner_medidas(m);
        self.pintar(false);
    }

    fn elegir(self: &Rc<Self>, clave: &str, id: &str) {
        self.panel.set_foco("".into());
        if self.elegir_mail(clave, id) {
            return;
        }
        match clave {
            "idioma" => ajustes::poner_idioma(id),
            "agenda_cierre" => ajustes::cambiar_agenda(|a| a.cierre = id.into()),
            "agenda_musica" => ajustes::cambiar_agenda(|a| a.musica = id.into()),
            "agenda_notas" => {
                ajustes::cambiar_agenda(|a| a.notas = id.into());
                ui_inicio::repasar();
            }
            "modo" => tema::elegir(|a| a.modo = id.into()),
            "esquema" => tema::elegir(|a| a.esquema = id.into()),
            "variante" => tema::elegir(|a| {
                a.variante = id.into();
                a.esquema.clear();
            }),
            "cab_utilidades" | "cab_tablero" | "cab_lanzador" => {
                let forma = Forma::TODAS[id.parse().unwrap_or(0usize).min(2)].0;
                ajustes::cambiar_encabezados(|e| match clave {
                    "cab_utilidades" => e.utilidades = forma,
                    "cab_tablero" => e.tablero = forma,
                    _ => e.lanzador = forma,
                });
                ui_utilidades::repasar_tarjetas();
                ui_tablero::irse();
            }
            "cab_muestra" => {
                ajustes::cambiar_encabezados(|e| e.alternar(id));
                ui_utilidades::repasar_cabecera();
            }
            "inactividad_espera" => {
                let i = id.parse().unwrap_or(1usize).min(3);
                ui_inactividad::cambiar(|d| d.minutos = inactividad::ESPERAS[i]);
            }
            "lugar_barra" => self.mover_barra(Lado::TODOS[id.parse().unwrap_or(0usize).min(3)]),
            "mapa_elegir" => {
                self.elegido.set(panel(id));
                self.paso.borrow_mut().clear();
            }
            _ if clave.starts_with("mapa:") => {
                let celda = id.split_once(',');
                let celda = celda.and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
                let sitio = celda.and_then(Sitio::de_celda);
                if let (Some(p), Some(s)) = (panel(&clave["mapa:".len()..]), sitio) {
                    self.mover_sitio(p, s);
                }
            }
            "estado" => {
                let v = con_icono(ajustes::otros().estado, id);
                let _ = self.tx.send(Orden::Partes(v.clone()));
                ajustes::poner_estado(v);
            }
            _ if id.starts_with("tablero:") => {
                let id = &id["tablero:".len()..];
                ajustes::poner_widgets(widgets::reordenar(&ajustes::otros().widgets, clave, id));
                ui_tablero::repasar_widgets();
            }
            _ if id.starts_with("utiles:") => {
                let id = &id["utiles:".len()..];
                ajustes::poner_utiles(reordenar(ajustes::otros().utiles, clave, id));
                ui_utilidades::repasar_tarjetas();
            }
            _ => self.poner_orden(reordenar(ajustes::otros().orden, clave, id)),
        }
        self.pintar(false);
    }

    fn escrito(self: &Rc<Self>, clave: &str, t: &str) {
        let t = t.trim().to_string();
        if self.escrito_mail(clave, &t) {
            return;
        }
        if clave == "fondos" {
            let t = if t.is_empty() {
                config::Lanzador::default().fondos
            } else {
                t
            };
            if !std::path::Path::new(&config::expandir(&t)).is_dir() {
                return avisar("\u{e2c7}", "Folder not found", &t, Tipo::Urgente);
            }
            avisar("\u{e2c7}", "Wallpaper folder", &t, Tipo::Comun);
            ajustes::poner_fondos(t);
            return self.pintar(false);
        }
        if clave == "notas_codigo" {
            if !ui_notas::usar_codigo(&t) {
                avisar(
                    "\u{e0cb}",
                    "That is not a code",
                    "It has 16 letters and numbers",
                    Tipo::Urgente,
                );
            }
            return;
        }
        if clave == "notas_apodo" {
            return ui_notas::poner_apodo(&t);
        }
        if t.is_empty() {
            return self.en_ciudad(Ciudad::default());
        }
        std::thread::spawn(move || {
            let c = clima::buscar(&t);
            con_la_ventana(move |w| match c {
                Some(c) => w.en_ciudad(c),
                None => avisar("\u{f1db}", "City not found", &t, Tipo::Urgente),
            });
        });
    }

    fn en_ciudad(self: &Rc<Self>, c: Ciudad) {
        let donde = if c.lugar.is_empty() {
            tr("Approximate location")
        } else {
            c.nombre.as_str()
        };
        avisar("\u{f1db}", "Weather", donde, Tipo::Comun);
        ajustes::poner_ciudad(c);
        clima::despertar();
        self.pintar(false);
    }

    fn hacer(self: &Rc<Self>, que: &str) {
        if self.hacer_mail(que) {
            return;
        }
        match que {
            "reiniciar" => reiniciar(&["--ajustes", &self.pagina.get().to_string()]),
            "agenda_crear" => ui_agenda::crear(),
            "agenda_abrir" => {
                self.cerrar();
                ui_agenda_completa::abrir_aca();
            }
            "calendario_cancelar" => calendario::cancelar(),
            q if q.starts_with("calendario_entrar:") => {
                calendario::entrar(q.split_once(':').map_or("", |p| p.1));
            }
            q if q.starts_with("calendario_soltar:") => {
                calendario::soltar(q.split_once(':').map_or("", |p| p.1));
            }
            "claude_app" | "claude_terminal" => {
                let por = if que == "claude_app" {
                    PorDonde::App
                } else {
                    PorDonde::Terminal
                };
                let bien =
                    conector().is_some_and(|c| portapapeles::copiar(&para_conectar(por, &c)));
                self.copiado.set(Some((por, bien)));
                self.pintar(false);
            }
            "carpeta_afuera" => self.sacar_carpeta(),
            "claude_guia" => sistema::abrir(GUIA_DE_CLAUDE),
            "agenda_carpeta" => {
                if let Some(c) = agenda::carpeta_personal() {
                    sistema::abrir(&c.to_string_lossy());
                }
            }
            "buscar_version" => actualizar::buscar(),
            "empezar" => self.abrir(Some(TEMA)),
            "ver_bienvenida" => self.abrir(Some(BIENVENIDA)),
            "mapa_ver" => self.mostrar_elegido(),
            "mapa_de_siempre" => {
                self.mover_barra(Lado::Izquierda);
                ajustes::poner_lugares(Lugares::DE_SIEMPRE);
                *self.paso.borrow_mut() = tr("Everything is back in its place").into();
                self.pintar(false);
            }
            "elegir_fondo" => {
                self.cerrar();
                ui_lanzador::alternar(None, ui_lanzador::FONDOS);
            }
            "inactividad_editar" => ui_inactividad::editar(),
            "inactividad_empezar" => ui_inactividad::empezar(),
            "al_azar" => ui_lanzador::fondo_al_azar(),
            "notas_mostrar" => ui_notas::mostrar_codigo(),
            "notas_soltar" => ui_notas::soltar(),
            "notas_foto" => ui_notas::elegir_foto(),
            "notas_foto_windows" => ui_notas::poner_foto(String::new()),
            "llamada_elegir" => ui_notas::elegir_sonido(),
            "llamada_escuchar" => ui_notas::escuchar_sonido(),
            "llamada_de_siempre" => ui_notas::sonido_de_siempre(),
            "carpeta" => sistema::abrir(&config::expandir(&ajustes::otros().fondos)),
            "archivo" => {
                sistema::abrir(&config::archivo().to_string_lossy());
            }
            _ => {
                if let Some(id) = que.strip_prefix("sale:") {
                    self.elegido.set(panel(id));
                    self.paso.borrow_mut().clear();
                    self.abrir(Some(LUGARES));
                } else if let Some(n) = que.strip_prefix("ir:") {
                    self.abrir(n.parse().ok());
                } else if let Some(nombre) = que.strip_prefix("extra:") {
                    extras::instalar(nombre);
                } else if let Some(clave) = que.strip_prefix("mostrar_icono:") {
                    ui_bandeja::ocultar(clave, false);
                    self.pintar(false);
                } else if let Some(c) = que.strip_prefix("carpeta_vuelve:") {
                    self.cambiar_busqueda(|b| b.sin_carpetas.retain(|x| x != c));
                    self.pintar(false);
                } else if let Some(id) = que.strip_prefix("mostrar_app:") {
                    estado::cambiar(|e| e.lanzador.ocultas.retain(|o| o != id));
                    self.pintar(false);
                }
            }
        }
    }

    fn tomar(&self) {
        let (x, y) = monitores::mouse();
        let p = self.panel.window().position();
        self.agarre.set((x - p.x, y - p.y));
    }

    fn mover(&self) {
        let ((x, y), (dx, dy)) = (monitores::mouse(), self.agarre.get());
        self.panel
            .window()
            .set_position(slint::PhysicalPosition::new(x - dx, y - dy));
    }
}

/// Una fila por programa aparte, con lo que se puede hacer con el (CAE-137).
fn de_extras(estan: &[bool]) -> Vec<FilaAjuste> {
    use extras::Paso;
    (extras::EXTRAS.iter().enumerate())
        .map(|(i, e)| {
            let quieta = |detalle: &str| fila(2, "", e.icono, e.nombre, detalle);
            let que = format!("extra:{}", e.nombre);
            let con = |detalle: &str, b| boton(&que, e.icono, e.nombre, detalle, b);
            match extras::paso(i) {
                Some(Paso::Espera) => quieta("Waiting for the other one to finish"),
                Some(Paso::Bajando(p)) => quieta(&frase("Downloading… {} %", &[&p])),
                Some(Paso::Instalando) => quieta("Installing… Windows may ask for permission"),
                // Es el unico que Ferraria abre al arrancar
                Some(Paso::Listo) if e.nombre == "GlazeWM" => FilaAjuste {
                    clave: "reiniciar".into(),
                    ..con(
                        "Installed. Ferraria starts using it when it restarts",
                        ("\u{f053}", "Restart"),
                    )
                },
                _ if estan[i] => quieta(&frase("Installed · {}", &[&tr(e.que)])),
                Some(Paso::Fallo(m)) => con(m, ("\u{e5d5}", "Try again")),
                _ => con(
                    &format!("{} · {} MB", e.que, e.megas),
                    ("\u{f090}", "Install"),
                ),
            }
        })
        .collect()
}

/// Con que PC se comparten las notitas (CAE-97).
fn notitas() -> Vec<FilaAjuste> {
    let soltar = |icono, titulo: &str, detalle: &str, b| {
        vec![boton(
            "notas_soltar",
            icono,
            titulo,
            detalle,
            ("\u{e5cd}", b),
        )]
    };
    let apodo = FilaAjuste {
        texto: ui_notas::apodo().into(),
        ..fila(
            3,
            "notas_apodo",
            "",
            "Name of the other person",
            "What you call the other person (empty: their Windows name)",
        )
    };
    match ui_notas::pareja() {
        Pareja::Ninguna => vec![
            boton(
                "notas_mostrar",
                "\u{e157}",
                "Pair with another PC at home",
                "Shows a code to type on the other one. Windows asks to let it in",
                ("\u{e73c}", "Show a code"),
            ),
            fila(
                3,
                "notas_codigo",
                "",
                "Code of the other PC",
                "Or type here the code that the other PC shows",
            ),
        ],
        Pareja::Espera(codigo) => soltar(
            "\u{e73c}",
            &codigo,
            "Type this code on the other PC, in this same place. Waiting for it",
            "Cancel",
        ),
        Pareja::Busca => soltar(
            "\u{e157}",
            "Looking for the other PC",
            "It has to be on, with the code still showing",
            "Cancel",
        ),
        Pareja::Con(otro, si) => {
            let mut v = soltar(
                "\u{e0cb}",
                &frase("Paired with {}", &[&otro]),
                if si {
                    "Connected. The notes are in the dashboard"
                } else {
                    "Not there right now: what you write waits here"
                },
                "Unpair",
            );
            v.push(apodo);
            v.push(boton(
                "notas_foto",
                "\u{e7fd}",
                "Your picture",
                "What the other person sees. Without one, it is your Windows picture",
                ("\u{e413}", "Choose"),
            ));
            if ui_notas::foto_elegida() {
                v.push(boton(
                    "notas_foto_windows",
                    "\u{e853}",
                    "You chose your own picture",
                    "You can go back to the one of your Windows account",
                    ("\u{e5d5}", "Use that one"),
                ));
            }
            v.push(llave(
                "sonido_notas",
                "\u{e7f7}",
                "Sounds",
                "When a note arrives or the other person calls. Silent in a meeting",
            ));
            let propio = campanita::nombre_propio();
            v.push(boton(
                "llamada_elegir",
                "\u{e405}",
                "Call sound",
                (propio.as_deref())
                    .unwrap_or("What you hear when they call. It can be your own MP3"),
                ("\u{e2c8}", "Choose"),
            ));
            let parar = campanita::probando();
            v.push(boton(
                "llamada_escuchar",
                "\u{e050}",
                "Listen to it",
                "The way it rings here",
                if parar {
                    ("\u{e047}", "Stop")
                } else {
                    ("\u{e037}", "Play")
                },
            ));
            if propio.is_some() {
                v.push(boton(
                    "llamada_de_siempre",
                    "\u{e5d5}",
                    "You chose your own sound",
                    "You can go back to the one Ferraria brings",
                    ("\u{e5d5}", "Use that one"),
                ));
            }
            v
        }
    }
}

fn isla() -> FilaAjuste {
    llave(
        "isla",
        "\u{f06a}",
        "Dynamic island",
        "New songs and notifications at the top of the screen",
    )
}

/// Con el nombre en los dos idiomas: asi lo encuentra quien no entiende el que esta puesto (CAE-161).
/// Prendida o apagada, o con los widgets puestos o sacados, distinto de como arranco.
fn falta_la_agenda() -> bool {
    let a = ajustes::agenda();
    let va = a.prendida && ui_agenda::hay_archivo();
    va != ui_agenda::prendida() || (va && a.inicio != ui_inicio::puesto())
}

/// Las cuentas de Google Calendar (CAE-140).
fn de_google() -> SeccionAjuste {
    let mut filas = Vec::new();
    for c in calendario::cuentas() {
        if c.afuera {
            filas.push(boton(
                &format!("calendario_entrar:{}", c.correo),
                "\u{e000}",
                &c.correo,
                "Google asks you to sign in again",
                ("\u{e898}", "Sign in"),
            ));
        }
        filas.push(boton(
            &format!("calendario_soltar:{}", c.correo),
            "\u{e878}",
            &c.correo,
            "The calendars you have ticked in Google",
            ("\u{e5cd}", "Disconnect"),
        ));
    }
    // Las de los mails, sin tener que elegirlas de nuevo. El permiso es otro: Google lo pide igual
    if !calendario::entrando() {
        let ya = calendario::cuentas();
        let faltan = ui_mails::cuentas().into_iter();
        filas.extend(
            faltan
                .filter(|m| !ya.iter().any(|c| c.correo.eq_ignore_ascii_case(&m.id)))
                .map(|m| {
                    boton(
                        &format!("calendario_entrar:{}", m.id),
                        "\u{e878}",
                        &m.id,
                        "You already use it for mail. Google asks you once for the calendar",
                        ("\u{e145}", "Connect"),
                    )
                }),
        );
    }
    let t = if filas.is_empty() {
        "Connect Google Calendar"
    } else {
        "Add account"
    };
    filas.push(if calendario::entrando() {
        let b = ("\u{e5cd}", "Cancel");
        boton(
            "calendario_cancelar",
            "\u{e145}",
            t,
            "Finish in the browser",
            b,
        )
    } else {
        let d = "Your events in the agenda, only to look at. You sign in on Google's page";
        boton("calendario_entrar:", "\u{e145}", t, d, ("\u{e145}", "Add"))
    });
    seccion("Google Calendar", filas)
}

const GUIA_DE_CLAUDE: &str = "https://rsebgarcia.github.io/ferraria/claude.html";

/// Las dos formas de conectar Claude Code con la agenda (CAE-180). La app no trae el comando `claude`: ahi se le
/// pide a Claude mismo que se conecte.
#[derive(Clone, Copy, PartialEq)]
enum PorDonde {
    App,
    Terminal,
}

/// El conector, si esta al lado de Ferraria.
fn conector() -> Option<std::path::PathBuf> {
    let c = std::env::current_exe()
        .ok()?
        .with_file_name("ferraria-agenda.exe");
    c.is_file().then_some(c)
}

fn para_conectar(por: PorDonde, conector: &std::path::Path) -> String {
    let ruta = conector.to_string_lossy();
    match por {
        PorDonde::App => frase(
            "Connect yourself to my Ferraria agenda, for all my projects. Add this local MCP server to \"mcpServers\" in the .claude.json file of my user folder, and leave the rest of the file as it is. Name: ferraria-agenda. Type: stdio. Program: {} (no arguments). If it is already there, just tell me. When you finish, remind me to close Claude completely and open it again.",
            &[&ruta],
        ),
        // Entre comillas simples PowerShell no interpreta nada: una carpeta puede tener espacios o un $
        PorDonde::Terminal => format!(
            "claude mcp add --scope user ferraria-agenda -- '{}'",
            ruta.replace('\'', "''")
        ),
    }
}

/// Conectar Claude a la agenda (CAE-180). Es optativo y lo hace la persona.
fn de_claude(copiado: Option<(PorDonde, bool)>) -> SeccionAjuste {
    let copiar = |por, clave, icono, titulo, antes, hecho, texto| {
        let (detalle, b) = match copiado {
            Some((p, true)) if p == por => (hecho, ("\u{e5ca}", "Copied")),
            Some((p, false)) if p == por => (
                "Could not copy it. It is also in the guide",
                ("\u{e14d}", texto),
            ),
            _ => (antes, ("\u{e14d}", texto)),
        };
        boton(clave, icono, titulo, detalle, b)
    };
    seccion(
        "Claude",
        vec![
            copiar(
                PorDonde::App,
                "claude_app",
                "\u{e157}",
                "Connect the Claude app",
                "Copy a message and paste it to Claude in the Code tab",
                "Copied. Paste it to Claude in the Code tab, and it connects itself",
                "Copy message",
            ),
            copiar(
                PorDonde::Terminal,
                "claude_terminal",
                "\u{eb8e}",
                "Connect Claude Code in the terminal",
                "Only if you installed it: copy the command and paste it in PowerShell",
                "Copied. Paste it in PowerShell, then close Claude and open it again",
                "Copy command",
            ),
            boton(
                "claude_guia",
                "\u{e873}",
                "What Claude can do and see",
                "It reads and changes this agenda when you ask. What it reads goes to Anthropic",
                ("\u{e89e}", "Open guide"),
            ),
        ],
    )
}

/// La pagina de la agenda (CAE-162).
fn agenda(copiado: Option<(PorDonde, bool)>) -> Vec<SeccionAjuste> {
    if !ui_agenda::hay_archivo() {
        return vec![seccion(
            "",
            vec![
                boton(
                    "agenda_crear",
                    "\u{e878}",
                    "Create my agenda",
                    "It stays in your Documents. Ferraria restarts, it takes two seconds",
                    ("\u{e145}", "Create"),
                ),
                fila(
                    10,
                    "",
                    "",
                    "",
                    "Open it or add to it by typing /agenda in the launcher.",
                ),
            ],
        )];
    }
    let mut primera = vec![llave(
        "agenda_prendida",
        "\u{e878}",
        "Use the agenda",
        "Turning it off deletes nothing",
    )];
    if ui_agenda::prendida() {
        primera.push(boton(
            "agenda_abrir",
            "\u{e89e}",
            "Open the agenda",
            "Also with /agenda in the launcher or Win + Alt + H",
            ("\u{e89e}", "Open"),
        ));
    }
    primera.push(boton(
        "agenda_carpeta",
        "\u{e2c7}",
        "Where it is saved",
        "In your Documents, with a copy from the day before",
        ("\u{e2c8}", "Open folder"),
    ));
    let mut v = vec![seccion("", primera)];
    if !ajustes::agenda().prendida {
        return v;
    }
    let cierre = ajustes::agenda().cierre;
    let horas = [
        ("", "Never"),
        ("18:00", "18:00"),
        ("20:00", "20:00"),
        ("22:00", "22:00"),
    ];
    let horas = horas.map(|(id, nombre)| opcion(id, "", nombre, id == cierre));
    v.push(seccion(
        "Reminders",
        vec![
            llave(
                "agenda_avisos",
                "\u{e7f4}",
                "Tell me when it is time",
                "A card with Finish it and In an hour",
            ),
            con_opciones(
                fila(
                    5,
                    "agenda_cierre",
                    "\u{e51c}",
                    "End of the day",
                    "Offers to move what is left to tomorrow",
                ),
                horas.to_vec(),
            ),
        ],
    ));
    let mut muestra = vec![
        llave(
            "agenda_inicio",
            "\u{e871}",
            "Home on the second screen",
            "Today, the month and your notes, on the desktop",
        ),
        llave(
            "agenda_pendientes",
            "\u{e6b1}",
            "Share with my to-do list",
            "Today's agenda shows in Utilities, and your to-dos in the agenda. Tick them off from either",
        ),
        llave(
            "agenda_entreno",
            "\u{eb43}",
            "Workouts",
            "Monday, Wednesday and Friday, to tick off",
        ),
    ];
    muestra.insert(
        1,
        llave(
            "agenda_youtube",
            "\u{e069}",
            "YouTube without borders",
            "Only the video window. Bring the mouse to its top edge to move or close it",
        ),
    );
    // Con Spotify solo no hay nada que elegir
    let programas = Musica::las_que_hay();
    if programas.len() > 1 {
        let cual = Musica::elegida();
        muestra.insert(
            1,
            con_opciones(
                fila(
                    5,
                    "agenda_musica",
                    "\u{e405}",
                    "Music button",
                    "What it opens from Home",
                ),
                (programas.iter())
                    .map(|m| opcion(m.id(), "", m.nombre(), *m == cual))
                    .collect(),
            ),
        );
    }
    let a = ajustes::agenda();
    if a.inicio {
        let estilos = [
            ("papeles", "Loose"),
            ("taco", "Pad"),
            ("tarjeta", "Card"),
            ("igual", "List"),
        ];
        muestra.insert(
            1,
            con_opciones(
                fila(
                    5,
                    "agenda_notas",
                    "\u{f1fc}",
                    "Notes on Home",
                    "Loose papers, a pad, papers in a card or a list",
                ),
                estilos
                    .map(|(id, nombre)| opcion(id, "", nombre, id == a.notas))
                    .to_vec(),
            ),
        );
    }
    v.push(seccion("What it shows", muestra));
    if ui_agenda::prendida() && calendario::hay() {
        v.push(de_google());
    }
    if ui_agenda::prendida() {
        v.push(seccion(
            "How it opens",
            vec![
                llave(
                    "agenda",
                    "\u{e878}",
                    "Open with the mouse",
                    &con_el_mouse(Panel::Agenda),
                ),
                llave(
                    "agenda_fijo",
                    "\u{e897}",
                    "Stay open",
                    "Until you click somewhere else. Off, it leaves with the mouse",
                ),
                sale(Some(Panel::Agenda)),
            ],
        ));
    }
    if conector().is_some() || cfg!(test) {
        v.push(de_claude(copiado));
    }
    v
}

fn del_idioma() -> FilaAjuste {
    let elegido = ajustes::idioma();
    let v = idioma::IDIOMAS.map(|(id, nombre)| opcion(id, "", nombre, id == elegido));
    con_opciones(
        fila(
            5,
            "idioma",
            "\u{e8e2}",
            "Language / Idioma",
            "It changes when Ferraria restarts",
        ),
        v.to_vec(),
    )
}

fn claridad() -> FilaAjuste {
    let modo = tema::ajustes().modo;
    let v = [
        ("oscuro", "\u{e51c}", "Dark"),
        ("claro", "\u{e518}", "Light"),
        ("auto", "\u{e1ab}", "Auto"),
    ];
    con_opciones(
        fila(
            5,
            "modo",
            "\u{eb37}",
            "Dark or light",
            "Auto follows the mode of Windows",
        ),
        v.map(|(id, i, n)| opcion(id, i, n, modo == id)).to_vec(),
    )
}

/// En ferraria.toml se puede poner "nord" a secas.
fn es_esquema(puesto: &str, id: &str) -> bool {
    puesto == id || id.split_once('/').is_some_and(|(f, _)| f == puesto)
}

/// Como quedan las partes, en chico: cada rectangulo en su lugar, achicado a `k`.
fn en_chico(ancho: f32, alto: f32, k: f32, v: Vec<OpcionAjuste>) -> FilaAjuste {
    let f = FilaAjuste {
        valor: ancho,
        maximo: alto,
        paso: k,
        ..fila(13, "", "", "", "")
    };
    con_opciones(f, v)
}

/// Marca en el dibujo la que se esta llevando.
fn resaltar(filas: &mut [FilaAjuste], id: &str) {
    let Some(f) = filas.first_mut() else { return };
    let marcada = |o: OpcionAjuste| OpcionAjuste {
        elegida: !id.is_empty() && o.id == id,
        ..o
    };
    f.opciones = lista(f.opciones.iter().map(marcada).collect());
}

/// Las filas que se ordenan, en su orden y con hasta donde llega cada una, y abajo las que no se ven.
fn en_filas(
    puestas: Vec<FilaAjuste>,
    faltan: Vec<FilaAjuste>,
    donde: impl Fn(usize) -> (usize, usize, bool),
) -> impl Iterator<Item = FilaAjuste> {
    let puestas = puestas.into_iter().enumerate().map(move |(i, f)| {
        let (primero, ultimo, puntas) = donde(i);
        FilaAjuste {
            prendido: true,
            lugar: i as i32,
            primero: primero as i32,
            ultimo: ultimo as i32,
            puntas,
            ..f
        }
    });
    let titulo = (!faltan.is_empty()).then(|| fila(15, "", "", "Not shown", ""));
    let faltan = faltan.into_iter().map(|f| FilaAjuste { lugar: -1, ..f });
    puestas
        .collect::<Vec<_>>()
        .into_iter()
        .chain(titulo)
        .chain(faltan)
}

/// La barra en chico y una fila por parte.
fn partes(orden: &[String], abajo: bool) -> Vec<FilaAjuste> {
    let una = |p: &(&str, &str, &str, &str)| fila(7, p.0, p.1, p.2, p.3);
    let puestas: Vec<_> = (orden.iter())
        .filter_map(|o| PARTES.iter().find(|p| p.0 == o))
        .collect();
    // Lo que ocupa cada una, mas o menos; el hueco, lo que sobra
    let mide = |id: &str| match id {
        "espacios" => 88.0,
        "tareas" | "estado" => 104.0,
        "app" => 112.0,
        "bandeja" => 76.0,
        "clima" | "reloj" => 58.0,
        _ => 40.0,
    };
    const AIRE: f32 = 6.0;
    const LARGO: f32 = 650.0;
    const HUECO: f32 = 28.0;
    let fijas = puestas.iter().filter(|p| p.0 != "|");
    let fijas: f32 = fijas.map(|p| mide(p.0)).sum();
    let aires = AIRE * puestas.len().saturating_sub(1) as f32;
    // Si no entran todas, se achican parejo
    let k = ((LARGO - aires - HUECO) / fijas.max(1.0)).min(1.0);
    let mut lugares = HashMap::new();
    let mut x = 0.0;
    for p in &puestas {
        let ancho = if p.0 == "|" {
            LARGO - aires - fijas * k
        } else {
            mide(p.0) * k
        };
        lugares.insert(p.0, (x, ancho));
        x += ancho + AIRE;
    }
    // Siempre en el mismo orden: asi, al mover una, cada rectangulo viaja a su lugar
    let chica = PARTES.iter().filter_map(|p| {
        let (x, ancho) = *lugares.get(p.0)?;
        Some(OpcionAjuste {
            x,
            ancho,
            alto: 38.0,
            ..opcion(p.0, p.1, p.2, false)
        })
    });
    let (desde, hasta) = if abajo {
        ("Left", "Right")
    } else {
        ("Top", "Bottom")
    };
    let dibujo = FilaAjuste {
        texto: tr(desde).into(),
        unidad: tr(hasta).into(),
        ..en_chico(LARGO, 38.0, 1.0, chica.collect())
    };
    let ultimo = puestas.len().saturating_sub(1);
    let faltan = PARTES.iter().filter(|p| !orden.iter().any(|o| o == p.0));
    let faltan = faltan.map(una).collect();
    let filas = en_filas(puestas.into_iter().map(una).collect(), faltan, |_| {
        (0, ultimo, false)
    });
    std::iter::once(dibujo).chain(filas).collect()
}

/// El inicio del tablero en chico y una fila por widget (CAE-96).
fn del_tablero(orden: &[String], resalta: &str) -> Vec<FilaAjuste> {
    let orden = widgets::en_orden(orden);
    let una = |w: &Widget| {
        fila(
            7,
            &format!("tablero:{}", w.id),
            w.icono,
            w.nombre,
            w.detalle,
        )
    };
    let (sitios, ancho, alto) = widgets::tablero(&orden, false, false);
    let chico = (DEL_TABLERO.iter().zip(&sitios))
        .filter(|(_, s)| s.ve)
        .map(|(w, s)| OpcionAjuste {
            x: s.x,
            y: s.y,
            ancho: s.ancho,
            alto: s.alto,
            ..opcion(w.id, w.icono, w.nombre, false)
        });
    let mut v = vec![en_chico(ancho, alto, 0.5, chico.collect())];
    resaltar(&mut v, resalta);
    let puestas = orden
        .iter()
        .filter_map(|id| DEL_TABLERO.iter().find(|w| w.id == id));
    let faltan = DEL_TABLERO
        .iter()
        .filter(|w| !orden.iter().any(|o| o == w.id));
    let (puestas, faltan) = (puestas.map(una).collect(), faltan.map(una).collect());
    v.extend(en_filas(puestas, faltan, |i| widgets::donde(&orden, i)));
    v
}

/// Que discos y carpetas mira el lanzador (CAE-185).
fn de_la_busqueda() -> Vec<FilaAjuste> {
    let b = ajustes::busqueda();
    let mut v = vec![FilaAjuste {
        prendido: b.prendida,
        ..fila(
            0,
            "buscar_archivos",
            "\u{e8b6}",
            "Find files and folders",
            "By their name, as you type. The list never leaves this PC",
        )
    }];
    if !b.prendida {
        return v;
    }
    v.extend(archivos::discos().into_iter().map(|d| {
        let detalle = match () {
            _ if !d.entra => tr("Left out").into(),
            _ if d.andando && d.cuantos == 0 => {
                tr("Reading it for the first time. A big one takes a while").into()
            }
            _ if d.andando => tr("Updating the list").into(),
            _ if d.cuantos == 0 => tr("Starts in a moment").into(),
            _ => frase("{} files and folders", &[&en_miles(d.cuantos)]),
        };
        let nombre = frase("Drive {}", &[&d.raiz.trim_end_matches('\\')]);
        let clave = format!("buscar_disco:{}", d.raiz);
        FilaAjuste {
            prendido: d.entra,
            ..fila(0, &clave, "\u{e1db}", &nombre, &detalle)
        }
    }));
    v.extend(b.sin_carpetas.iter().map(|c| {
        let nombre = c.rsplit('\\').next().unwrap_or(c);
        boton(
            &format!("carpeta_vuelve:{c}"),
            "\u{e2c7}",
            nombre,
            &frase("Left out · {}", &[c]),
            ("\u{e145}", "Include"),
        )
    }));
    v.push(boton(
        "carpeta_afuera",
        "\u{e8f5}",
        "Leave a folder out",
        "Nothing inside it shows up in the launcher",
        ("\u{e2c7}", "Choose"),
    ));
    v
}

/// 1234567 -> "1.234.567" o "1,234,567", segun el idioma.
fn en_miles(n: usize) -> String {
    let t = n.to_string();
    let punto = if crate::idioma::actual() == "es" {
        '.'
    } else {
        ','
    };
    let mut s = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i).is_multiple_of(3) {
            s.push(punto);
        }
        s.push(c);
    }
    s
}

/// La ventana de Windows para elegir una carpeta. Frena el hilo: va en uno aparte.
fn cual_carpeta(encima: isize) -> Option<String> {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let como = d.GetOptions().ok()?;
        d.SetOptions(como | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = d.SetTitle(&windows_core::HSTRING::from(tr("Leave a folder out")));
        d.Show(Some(windows::Win32::Foundation::HWND(encima as *mut _)))
            .ok()?;
        let r = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let t = r.to_string().ok();
        CoTaskMemFree(Some(r.0 as *const _));
        t
    }
}

fn del_alto_del_lanzador() -> FilaAjuste {
    let forma = ajustes::encabezados().lanzador;
    let detalle = match forma {
        Forma::Alto => "What you are looking at, and your pinned apps",
        Forma::Bajo => "Only your pinned apps",
        Forma::Sin => "Your pinned apps hide too",
    };
    de_alto("cab_lanzador", forma, &Forma::TODAS, "Height", detalle)
}

/// Lo mismo con las tarjetas de las utilidades.
fn de_utiles(orden: &[String], resalta: &str) -> Vec<FilaAjuste> {
    let encabezados = ajustes::encabezados();
    let una = |w: &Widget| fila(7, &format!("utiles:{}", w.id), w.icono, w.nombre, w.detalle);
    let (lugares, ancho, alto) = widgets::utiles(orden, ui_utilidades::tope(), &encabezados);
    // Mas petiso de lo que es, para que la lista quede a la vista
    const A: f32 = 0.5;
    const B: f32 = 0.2;
    let caja = |x: f32, y: f32, ancho: f32, alto: f32, o: OpcionAjuste| OpcionAjuste {
        x: x * A,
        y: y * B,
        ancho: ancho * A,
        alto: alto * B,
        ..o
    };
    // Arriba, el encabezado
    let de_arriba = match encabezados.utilidades {
        Forma::Alto => Some(110.0),
        Forma::Bajo => Some(46.0),
        Forma::Sin => None,
    };
    let mut chico: Vec<_> = (de_arriba.iter())
        .map(|&alto| caja(16.0, 16.0, ancho - 32.0, alto, opcion("", "", "", false)))
        .collect();
    let puestas = UTILES.iter().zip(&lugares).filter(|(_, s)| s.ve);
    chico.extend(puestas.map(|(u, s)| {
        let o = opcion(u.0.id, u.0.icono, u.0.nombre, false);
        caja(s.x, s.y, s.ancho, s.alto, o)
    }));
    let mut v = vec![en_chico(ancho * A, alto * B, 1.0, chico)];
    resaltar(&mut v, resalta);
    let puestas = orden
        .iter()
        .filter_map(|id| UTILES.iter().find(|u| u.0.id == id));
    let puestas: Vec<_> = puestas.map(|u| una(&u.0)).collect();
    let faltan = UTILES.iter().filter(|u| !orden.iter().any(|o| o == u.0.id));
    let faltan = faltan.map(|u| una(&u.0)).collect();
    let ultimo = puestas.len().saturating_sub(1);
    v.extend(en_filas(puestas, faltan, |_| (0, ultimo, false)));
    v
}

/// Lleva una parte de la barra o una tarjeta de las utilidades a ese lugar.
fn llevar(mut v: Vec<String>, parte: &str, a: usize) -> Vec<String> {
    if let Some(i) = v.iter().position(|p| p == parte) {
        let p = v.remove(i);
        v.insert(a.min(v.len()), p);
    }
    v
}

/// La esconde o la muestra.
fn reordenar(mut v: Vec<String>, que: &str, parte: &str) -> Vec<String> {
    match (que, v.iter().position(|p| p == parte)) {
        ("esconder", Some(i)) => drop(v.remove(i)),
        ("mostrar", None) => v.push(parte.into()),
        _ => {}
    }
    v
}

/// Saca ese icono de estado o lo suma en su lugar, sin mover los demas.
fn con_icono(mut v: Vec<String>, id: &str) -> Vec<String> {
    if let Some(i) = v.iter().position(|e| e == id) {
        v.remove(i);
        return v;
    }
    let puesto = |e: &str| ICONOS.iter().position(|i| i.0 == e).unwrap_or(usize::MAX);
    let lugar = v.iter().position(|e| puesto(e) > puesto(id));
    v.insert(lugar.unwrap_or(v.len()), id.into());
    v
}

/// El fondo de ahora, en chico y con las esquinas redondas.
fn leer_vista() {
    std::thread::spawn(|| {
        let img = fondos::actual().and_then(|p| image::open(p).ok());
        let Some(img) = img else { return };
        let (ancho, alto) = (352, 220);
        let filtro = image::imageops::FilterType::Triangle;
        let img = img.resize_to_fill(ancho, alto, filtro).into_rgba8();
        let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(ancho, alto);
        let radio = 36.0_f32;
        for (p, (x, y, c)) in b.make_mut_slice().iter_mut().zip(img.enumerate_pixels()) {
            let afuera = |v: u32, largo: u32| {
                let v = v as f32 + 0.5;
                (radio - v).max(v - (largo as f32 - radio)).max(0.0)
            };
            let borde = radio - afuera(x, ancho).hypot(afuera(y, alto)) + 0.5;
            let a = (borde.clamp(0.0, 1.0) * 255.0) as u8;
            *p = Rgba8Pixel::new(c[0], c[1], c[2], a);
        }
        con_la_ventana(move |w| {
            if w.pagina.get() == FONDO && w.panel.get_abierto() && w.panel.get_busca().is_empty() {
                w.panel.set_vista(Image::from_rgba8(b));
            }
        });
    });
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    tx: Sender<Orden>,
    barras: &[Barra],
) -> Result<slint::Weak<PanelAjustes>, slint::PlatformError> {
    let panel = PanelAjustes::new()?;
    let secciones = Rc::new(VecModel::default());
    panel.set_secciones(secciones.clone().into());
    let entradas = Rc::new(VecModel::from(vec![OpcionAjuste::default(); PAGINAS.len()]));
    panel.set_paginas(entradas.clone().into());
    panel.show()?;
    let debil = panel.as_weak();
    let v = Rc::new(Ventana {
        panel,
        mons: mons.to_vec(),
        tx,
        barras: barras.iter().map(|b| b.as_weak()).collect(),
        secciones,
        entradas,
        pagina: Cell::new(TEMA),
        medidas: (cfg.medidas, Cell::new(cfg.medidas)),
        tamano: (cfg.tamano, Cell::new(cfg.tamano)),
        glaze: cfg.glazewm.abrir,
        apps: RefCell::default(),
        elegido: Cell::new(Some(Panel::Tablero)),
        paso: RefCell::default(),
        copiado: Cell::default(),
        mail: RefCell::default(),
        agarre: Cell::default(),
        cierre: slint::Timer::default(),
    });
    let p = &v.panel;
    let yo = v.clone();
    p.on_cerrar(move || yo.cerrar());
    let yo = v.clone();
    p.on_elegir_pagina(move |i| {
        yo.panel.set_busca("".into());
        yo.pagina.set(i as usize);
        yo.copiado.set(None);
        yo.pintar(true);
    });
    let yo = v.clone();
    p.on_buscar(move || yo.pintar(true));
    let yo = v.clone();
    p.on_previa(move |c, a| yo.previa(&c, a.max(0) as usize));
    let yo = v.clone();
    p.on_mover_parte(move |c, a, teclado| yo.mover_parte(&c, a.max(0) as usize, teclado));
    let yo = v.clone();
    p.on_alternar(move |c, v| yo.alternar(&c, v));
    let yo = v.clone();
    p.on_numero(move |c, v| yo.numero(&c, v));
    let yo = v.clone();
    p.on_elegir(move |c, id| yo.elegir(&c, &id));
    let yo = v.clone();
    p.on_con_teclado(move |c, id| {
        yo.elegir(&c, &id);
        // La que se movio con las flechas se puede seguir moviendo
        let elegida = match yo.elegido.get() {
            None => "lugar_barra".into(),
            e => format!("mapa:{}", id_de(e)),
        };
        yo.panel.set_foco(elegida.into());
    });
    let yo = v.clone();
    p.on_escrito(move |c, t| yo.escrito(&c, &t));
    let yo = v.clone();
    p.on_hacer(move |c| yo.hacer(&c));
    let yo = v.clone();
    p.on_tomar(move || yo.tomar());
    let yo = v.clone();
    p.on_mover(move || yo.mover());
    LA.set(Some(v));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja todas las paginas, una busqueda y un arrastre a medias, afuera de la pantalla, en la carpeta
    /// FERRARIA_VOLCAR: `cargo test dibuja_los_ajustes -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_ajustes() {
        use slint::platform::{PointerEventButton, WindowEvent};
        crate::pruebas::motor_de_dibujo();
        ajustes::cargar(&config::interna());
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        const RUEDITA: f32 = -3000.0;
        let mut dibujos = Vec::new();
        ui_agenda::de_prueba();
        calendario::de_prueba("2026-12-21");
        let cuentas = ui_mails::de_prueba();
        ajustes::cambiar_mails(|o| {
            let c = o.de(&cuentas[0]);
            c.firmas
                .insert(cuentas[0].clone(), "Marina Quiroga\nTaller, Rosario".into());
        });
        let paginas = (0..=ACERCA).map(|n| (n, "", 0.0));
        let otros = [
            (BARRA, "", 150.0),
            (TABLERO, "", 116.0),
            (LUGARES, "", -200.0),
            (LUGARES, "", -155.0),
            (TEMA, "volume", 0.0),
            (TEMA, "comes from", 0.0),
            // Hasta abajo de todo
            (TABLERO, "", RUEDITA),
            (UTILIDADES, "", RUEDITA),
            (LANZADOR, "", RUEDITA),
            (MAILS, "", 1.0),
            (MAILS, "", 2.0),
            (MAILS, "", 58.0),
            (MAILS, "", RUEDITA),
            (TEMA, "mail", 0.0),
            (AGENDA, "", RUEDITA),
        ];
        for (n, busca, arrastra) in paginas.chain(otros) {
            let (tx, _) = std::sync::mpsc::channel();
            armar(&[], &config::interna(), tx, &[]).unwrap();
            let v = ventana().unwrap();
            let w = v.panel.window();
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            v.panel.set_animar(false);
            v.panel.set_busca(busca.into());
            v.pagina.set(n);
            if n == MAILS && [1.0, 2.0].contains(&arrastra) {
                mails::abrir_de_prueba(&v, &cuentas[0], arrastra == 2.0);
            }
            v.pintar(true);
            v.panel.set_abierto(true);
            if arrastra != 0.0 && arrastra != 1.0 {
                let v = v.clone();
                slint::Timer::single_shot(Duration::from_millis(700), move || {
                    let w = v.panel.window();
                    if arrastra == RUEDITA || arrastra == 2.0 {
                        w.dispatch_event(WindowEvent::PointerScrolled {
                            position: slint::LogicalPosition::new(500.0, 440.0),
                            delta_x: 0.0,
                            delta_y: if arrastra == RUEDITA { RUEDITA } else { -330.0 },
                        });
                        return;
                    }
                    // En Positions, las utilidades a la izquierda de arriba y la barra al borde de arriba
                    let (x, y) = match (n, arrastra as i32) {
                        (BARRA, _) => (500.0, 330.0),
                        (MAILS, _) => (500.0, 160.0),
                        (LUGARES, -200) => (618.0, 352.0),
                        (LUGARES, _) => (268.0, 270.0),
                        _ => (500.0, 440.0),
                    };
                    let recta = x + if x == 268.0 { 180.0 } else { -280.0 };
                    let en = |a: f32| {
                        let avance = if n == LUGARES { (y - a) / 250.0 } else { 0.0 };
                        slint::LogicalPosition::new(x + (recta - x) * avance, a)
                    };
                    let button = PointerEventButton::Left;
                    w.dispatch_event(WindowEvent::PointerMoved { position: en(y) });
                    let position = en(y);
                    w.dispatch_event(WindowEvent::PointerPressed { position, button });
                    for p in [0.3, 0.7, 1.0] {
                        let position = en(y + arrastra * p);
                        w.dispatch_event(WindowEvent::PointerMoved { position });
                    }
                });
            }
            dibujos.push((format!("{n}{busca}{arrastra}"), v));
        }
        slint::Timer::single_shot(Duration::from_secs(2), move || {
            for (nombre, v) in &dibujos {
                let f = v.panel.window().take_snapshot().unwrap();
                let (an, al) = (f.width(), f.height());
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/ajustes-{nombre}.png");
                image::save_buffer(ruta, f.as_bytes(), an, al, color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    #[test]
    fn lo_que_conecta_a_claude_lleva_la_carpeta() {
        let c = |por, r: &str| para_conectar(por, std::path::Path::new(r));
        let r = r"C:\O'Hara y yo\$x.exe";
        let antes = "claude mcp add --scope user ferraria-agenda -- ";
        assert_eq!(
            c(PorDonde::Terminal, r),
            format!(r"{antes}'C:\O''Hara y yo\$x.exe'")
        );
        assert!(c(PorDonde::App, r).contains(r));
    }

    fn v(t: &str) -> Vec<String> {
        t.split(' ').map(Into::into).collect()
    }

    #[test]
    fn partes_de_la_barra() {
        assert_eq!(llevar(v("a b c"), "b", 0), v("b a c"));
        assert_eq!(llevar(v("a b c"), "a", 2), v("b c a"));
        assert_eq!(llevar(v("a b c"), "a", 9), v("b c a"));
        assert_eq!(llevar(v("a b c"), "z", 0), v("a b c"));
        assert_eq!(reordenar(v("a b c"), "esconder", "b"), v("a c"));
        assert_eq!(reordenar(v("a c"), "mostrar", "b"), v("a c b"));
        assert_eq!(reordenar(v("a c"), "mostrar", "c"), v("a c"));
    }

    #[test]
    fn iconos_de_estado_en_su_lugar() {
        assert_eq!(
            con_icono(v("teclado volumen red"), "red"),
            v("teclado volumen")
        );
        assert_eq!(
            con_icono(v("teclado red"), "volumen"),
            v("teclado volumen red")
        );
        assert_eq!(
            con_icono(v("red teclado"), "avisos"),
            v("red teclado avisos")
        );
    }
}
