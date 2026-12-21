//! La ventana de ajustes (CAE-60), la de Stellaria: Win+Alt+S o el lanzador. Ocho paginas que se arman aca como una
//! lista de secciones y filas; ui/panel-ajustes.slint sabe dibujar cada tipo de fila.
//!
//! Casi todo se aplica en el momento. Las medidas y GlazeWM piden reiniciar Ferraria: hay un boton que lo hace y
//! vuelve a la misma pagina.

use crate::ajustes::{self, si, Ciudad, Opcion};
use crate::config::{self, Config, Medidas, Tamano};
use crate::monitores::{self, Monitor};
use crate::sistema::{self, Orden};
use crate::tamano;
use crate::ui_avisos::{avisar, Tipo};
use crate::ui_lanzador::{self, LISTA_ATAJOS, VARIANTES};
use crate::ui_notas::Pareja;
use crate::widgets::{self, Widget, DEL_TABLERO, UTILES};
use crate::{
    actualizar, avisos, campanita, clima, estado, extras, fondos, inactividad, inicio, tecla_win,
    tema, ui_bandeja, ui_inactividad, ui_notas, ui_reloj, ui_tablero, ui_utilidades, ventanas,
    Barra, FilaAjuste, OpcionAjuste, PanelAjustes, SeccionAjuste,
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
const TAMANO: (f32, f32) = (940.0, 680.0);

const BIENVENIDA: usize = 0;
const APARIENCIA: usize = 1;
const FONDO: usize = 2;
const ESCRITORIO: usize = 3;
const PANELES: usize = 4;
const ATAJOS: usize = 5;
const EXTRAS: usize = 6;

/// Las partes de la barra: nombre, icono, como se llama y que muestra.
const PARTES: [(&str, &str, &str, &str); 10] = [
    ("logo", "\u{e9b0}", "Logo", "Opens the launcher"),
    ("espacios", "\u{e8ec}", "Workspaces", "One dot for each"),
    ("tareas", "\u{e5c3}", "Open apps", "Grouped by app"),
    ("app", "\u{e6fa}", "Active window", "Its icon and title"),
    ("|", "\u{f830}", "Gap", "What follows goes to the bottom"),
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
    pagina: Cell<usize>,
    /// Con las que arranco Ferraria y las elegidas
    medidas: (Medidas, Cell<Medidas>),
    tamano: (Tamano, Cell<Tamano>),
    glaze: bool,
    /// Como se llaman las apps, para mostrar las ocultas
    apps: RefCell<HashMap<String, String>>,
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

/// None = en la pagina en que quedo.
pub fn abrir(pagina: Option<usize>) {
    if let Some(v) = ventana() {
        v.abrir(pagina);
    }
}

/// En lo del lanzador, que es lo ultimo de la pagina de los paneles (CAE-93).
pub fn abrir_en_el_lanzador() {
    if let Some(v) = ventana() {
        v.abrir(Some(PANELES));
        // Cuando la pagina ya tiene su alto
        slint::Timer::single_shot(Duration::from_millis(50), move || v.panel.invoke_abajo());
    }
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

fn reiniciar(pagina: usize) {
    let pid = std::process::id().to_string();
    let nueva = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(["--despues-de", &pid, "--ajustes", &pagina.to_string()])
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
        titulo: titulo.into(),
        detalle: detalle.into(),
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
        c => ajustes::por_nombre(c).is_some_and(si),
    };
    FilaAjuste {
        prendido,
        ..fila(0, clave, icono, titulo, detalle)
    }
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
        boton: b.1.into(),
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
        nombre: nombre.into(),
        elegida,
        ..Default::default()
    }
}

fn atajo(teclas: &str, que: &str) -> OpcionAjuste {
    OpcionAjuste {
        teclas: lista(teclas.split(" + ").map(Into::into).collect()),
        ..opcion("", "", que, false)
    }
}

fn seccion(titulo: &str, filas: Vec<FilaAjuste>) -> SeccionAjuste {
    SeccionAjuste {
        titulo: titulo.into(),
        numero: 0,
        filas: lista(filas),
    }
}

/// La parte de arriba de cada pagina.
struct Heroe {
    icono: &'static str,
    /// Que dibujo va atras del icono (el orden esta en el .slint)
    forma: i32,
    titulo: &'static str,
    texto: &'static str,
    chips: Vec<OpcionAjuste>,
}

fn chip(icono: &str, texto: &str) -> OpcionAjuste {
    opcion("", icono, texto, false)
}

impl Ventana {
    fn abrir(self: &Rc<Self>, pagina: Option<usize>) {
        if let Some(p) = pagina {
            self.pagina.set(p.min(7));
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
        let (h, v) = match n {
            BIENVENIDA => self.bienvenida(),
            APARIENCIA => self.apariencia(),
            FONDO => self.fondo(),
            ESCRITORIO => self.escritorio(),
            PANELES => self.paneles(),
            ATAJOS => self.atajos(),
            EXTRAS => self.extras(),
            _ => self.acerca(),
        };
        p.set_heroe_icono(h.icono.into());
        p.set_heroe_forma(h.forma);
        p.set_heroe_titulo(h.titulo.into());
        p.set_heroe_texto(h.texto.into());
        p.set_heroe_chips(lista(h.chips));
        p.set_falta_reiniciar(
            self.medidas.0 != self.medidas.1.get()
                || self.tamano.0 != self.tamano.1.get()
                || self.glaze != si(Opcion::GlazeWm),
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

    // --- Las paginas ---

    fn bienvenida(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let h = Heroe {
            icono: "\u{e65f}",
            forma: 0,
            titulo: "Welcome to Ferraria",
            texto:
                "Five quick steps to make it yours. You can change everything later in this window.",
            chips: Vec::new(),
        };
        let texto = |t: &str| fila(10, "", "", "", t);
        let botones = |v| con_opciones(fila(12, "", "", "", ""), v);
        let esenciales = vec![
            atajo("Win", "Launcher"),
            atajo("Win + Alt + A", "Dashboard"),
            atajo("Win + Alt + U", "Utilities"),
            atajo("Win + Alt + K", "All the shortcuts"),
        ];
        let pasos = vec![
            seccion(
                "Wallpaper",
                vec![
                    texto("The colors of everything come from your wallpaper."),
                    botones(vec![opcion(
                        "elegir_fondo",
                        "\u{e413}",
                        "Choose a wallpaper",
                        false,
                    )]),
                ],
            ),
            seccion(
                "Essential shortcuts",
                vec![con_opciones(fila(8, "", "", "", ""), esenciales)],
            ),
            seccion(
                "Appearance",
                vec![
                    claridad(),
                    llave(
                        "isla",
                        "\u{f06a}",
                        "Dynamic island",
                        "New songs and notifications at the top of the screen",
                    ),
                ],
            ),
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
        (h, numerados.collect())
    }

    fn apariencia(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let a = tema::ajustes();
        let del_fondo = a.esquema.is_empty();
        let variante = (VARIANTES.iter().find(|v| v.0 == a.variante)).map_or("", |v| v.1);
        let puesto = tema::esquemas()
            .iter()
            .find(|e| es_esquema(&a.esquema, &e.id));
        let nombre = match puesto {
            Some(e) => e.nombre.clone(),
            None => format!("Dynamic · {variante}"),
        };
        let (luz, modo) = if a.oscuro() {
            ("\u{e51c}", "Dark")
        } else {
            ("\u{e518}", "Light")
        };
        let h = Heroe {
            icono: "\u{e40a}",
            forma: 1,
            titulo: "Colors and mode",
            texto: "A full Material You palette, from your wallpaper or from a fixed scheme, applied to everything.",
            chips: vec![chip(luz, modo), chip("\u{e997}", &nombre)],
        };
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
        let v = vec![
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
                    llave(
                        "vidrio",
                        "\u{e3a5}",
                        "Glass",
                        "The bar and the panels let the wallpaper show through",
                    ),
                    FilaAjuste {
                        valor: tema::ajustes().opacidad,
                        minimo: 20.0,
                        maximo: 100.0,
                        unidad: "%".into(),
                        ..fila(
                            1,
                            "opacidad",
                            "\u{e91c}",
                            "Glass opacity",
                            "How much the glass covers",
                        )
                    },
                ],
            ),
            self.tamanos(),
            seccion(
                "Motion",
                vec![llave(
                    "animaciones",
                    "\u{e71c}",
                    "Animations",
                    "Panels slide out of the edges; off, they just appear",
                )],
            ),
            seccion(
                "Desktop",
                vec![llave(
                    "reloj_escritorio",
                    "\u{e8b5}",
                    "Desktop clock",
                    "The time and date over the wallpaper, bottom right",
                )],
            ),
        ];
        (h, v)
    }

    /// El tamano de la interfaz y el de los popups (CAE-92), hasta donde entran en la pantalla.
    fn tamanos(&self) -> SeccionAjuste {
        let t = self.tamano.1.get();
        let topes = tamano::topes(&monitores::lista(), &self.medidas.1.get(), t.interfaz);
        let regla = |clave, icono, titulo, detalle, valor: f32, maximo| FilaAjuste {
            valor: valor.clamp(tamano::MINIMO, maximo),
            minimo: tamano::MINIMO,
            maximo,
            unidad: "%".into(),
            // El 100 se vuelve a encontrar facil
            paso: 5.0,
            ..fila(1, clave, icono, titulo, detalle)
        };
        seccion(
            "Size",
            vec![
                regla(
                    "tamano_interfaz",
                    "\u{f7e5}",
                    "Interface",
                    "The bar, the clock, the notifications and this window",
                    t.interfaz,
                    topes.0,
                ),
                regla(
                    "tamano_popups",
                    "\u{e8d0}",
                    "Popups",
                    "The launcher, the dashboard and all the panels that slide out",
                    t.popups,
                    topes.1,
                ),
            ],
        )
    }

    fn fondo(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let motor = tema::programa_de_fondos().is_some();
        let h = Heroe {
            icono: "\u{e1bc}",
            forma: 0,
            titulo: "Your wallpaper, your colors",
            texto: "Each wallpaper gives a matching palette. Shortcut: Alt+E.",
            chips: vec![if motor {
                chip("\u{e1bc}", "Wallpaper Engine")
            } else {
                chip("\u{e2c7}", "Images from a folder")
            }],
        };
        let nota = if motor {
            "Wallpaper Engine is open: its wallpapers are used instead of this folder"
        } else {
            "Add or remove images, the picker updates itself"
        };
        let v = vec![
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
        ];
        (h, v)
    }

    fn escritorio(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let inactiva = ui_inactividad::diseno();
        let estado = |o, nombre| {
            let icono = if si(o) { "\u{f0be}" } else { "\u{f08f}" };
            chip(icono, nombre)
        };
        let h = Heroe {
            icono: "\u{e30c}",
            forma: 2,
            titulo: "Your desktop",
            texto: "What Ferraria adds around your windows: the frame, the island, the hot corner and the workspaces.",
            chips: vec![
                estado(Opcion::Isla, "Dynamic island"),
                estado(Opcion::Esquina, "Hot corner"),
                estado(Opcion::GlazeWm, "GlazeWM"),
            ],
        };
        let m = self.medidas.1.get();
        let regla = |clave, icono, titulo, detalle, valor, (minimo, maximo)| FilaAjuste {
            valor,
            minimo,
            maximo,
            unidad: "px".into(),
            ..fila(1, clave, icono, titulo, detalle)
        };
        let v = vec![
            seccion(
                "Desktop",
                vec![
                    llave(
                        "isla",
                        "\u{f06a}",
                        "Dynamic island",
                        "New songs and notifications at the top of the screen",
                    ),
                    llave(
                        "solo_isla",
                        "\u{e7f6}",
                        "Only the island",
                        "Windows doesn't show its own pop-up: one notice per message",
                    ),
                    llave(
                        "esquina",
                        "\u{e6fa}",
                        "Hot corner",
                        "The top right corner opens the task view",
                    ),
                    llave(
                        "segundos",
                        "\u{e425}",
                        "Show seconds",
                        "In the clocks of the bar and the dashboard",
                    ),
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
                ],
            ),
            seccion(
                "Idle screen",
                vec![
                    con_opciones(
                        fila(
                            5,
                            "inactividad_espera",
                            "\u{e425}",
                            "Appears after",
                            "Without touching the PC; never over a video or a full-screen game",
                        ),
                        ["5 min", "10 min", "20 min", "Never"]
                            .iter()
                            .enumerate()
                            .map(|(i, n)| opcion(&i.to_string(), "", n, i == inactiva.espera()))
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
            ),
            seccion(
                "Frame",
                vec![
                    con_opciones(
                        fila(
                            5,
                            "lugar_barra",
                            "\u{e8d4}",
                            "Bar position",
                            "On the left edge or along the bottom",
                        ),
                        vec![
                            opcion("izquierda", "\u{f7e5}", "Left", !m.abajo),
                            opcion("abajo", "\u{f7e6}", "Bottom", m.abajo),
                        ],
                    ),
                    regla(
                        "barra",
                        "\u{f7e5}",
                        "Bar thickness",
                        "Stellaria uses 48",
                        m.barra,
                        (44.0, 72.0),
                    ),
                    regla(
                        "borde",
                        "\u{e91a}",
                        "Border thickness",
                        "The frame on the other three sides",
                        m.borde,
                        (4.0, 24.0),
                    ),
                    regla(
                        "radio",
                        "\u{e920}",
                        "Frame corners",
                        "8 matches Windows 11 windows",
                        m.radio,
                        (0.0, 40.0),
                    ),
                    regla(
                        "cajones",
                        "\u{e920}",
                        "Panel corners",
                        "The curves of the panels that slide out",
                        m.cajones,
                        (8.0, 40.0),
                    ),
                ],
            ),
            seccion(
                "Performance",
                vec![llave(
                    "juego",
                    "\u{e6ec}",
                    "Game mode",
                    "Turns off the animations of the panels",
                )],
            ),
        ];
        (h, v)
    }

    fn paneles(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let h = Heroe {
            icono: "\u{f7e5}",
            forma: 3,
            titulo: "Bar and panels",
            texto: "Panels slide out of the edges of the screen. Choose what opens by itself and what the bar shows.",
            chips: vec![
                chip("\u{f1e0}", "Top: dashboard"),
                chip("\u{f1df}", "Right: volume"),
                chip("\u{f1e4}", "Corner: utilities"),
            ],
        };
        let o = ajustes::otros();
        let iconos = ICONOS
            .iter()
            .map(|(id, nombre)| opcion(id, "", nombre, o.estado.iter().any(|e| e == id)))
            .collect();
        let v = vec![
            seccion("The bar", self.partes(&o.orden)),
            seccion(
                "Status icons",
                vec![
                    con_opciones(fila(4, "estado", "", "", ""), iconos),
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
                "Open on hover",
                vec![
                    llave("tablero", "\u{e871}", "Dashboard", "Center of the top edge"),
                    llave(
                        "volumen",
                        "\u{e050}",
                        "Volume, microphone and brightness",
                        "Middle of the right edge",
                    ),
                    llave("utilidades", "\u{e1bd}", "Utilities", "Bottom right corner"),
                    llave(
                        "minipaneles",
                        "\u{f716}",
                        "Bar mini panels",
                        "Sound, network, keyboard, window and notifications",
                    ),
                ],
            ),
            seccion(
                "Notifications",
                vec![
                    llave(
                        "no_molestar",
                        "\u{e7f8}",
                        "Do not disturb",
                        "The same switch as in Windows: nothing pops up, the history stays complete",
                    ),
                    llave(
                        "al_cambiar_volumen",
                        "\u{e429}",
                        "Volume on every change",
                        "Shows the volume panel when it changes",
                    ),
                    llave(
                        "confirmaciones",
                        "\u{e7f5}",
                        "Notices",
                        "Small confirmations at the bottom right",
                    ),
                    llave(
                        "sistema",
                        "\u{e7f7}",
                        "System events",
                        "Audio devices, keyboard layout, Caps Lock, Num Lock and charger",
                    ),
                    llave(
                        "bateria",
                        "\u{e19c}",
                        "Low battery",
                        "Warns at 20, 10 and 5 %",
                    ),
                ],
            ),
            seccion("Dashboard widgets", del_tablero(&o.widgets)),
            seccion("Utilities", de_utiles(&o.utiles)),
            seccion(
                "Dashboard",
                vec![
                    llave(
                        "clima",
                        "\u{f172}",
                        "Weather",
                        "From Open-Meteo. Off, nothing is sent",
                    ),
                    FilaAjuste {
                        texto: o.ciudad.nombre.into(),
                        ..fila(
                            3,
                            "ciudad",
                            "",
                            "City",
                            "City for the weather (empty: approximate, from your connection)",
                        )
                    },
                    llave(
                        "letras",
                        "\u{ec0b}",
                        "Synced lyrics",
                        "From LRCLIB, in Media and the idle screen. Off, nothing is sent",
                    ),
                ],
            ),
            seccion("Notes between two PCs", notitas()),
            seccion("Launcher", self.del_lanzador()),
        ];
        (h, v)
    }

    /// La barra en chico y una fila por parte: primero las que se ven, en su orden.
    fn partes(&self, orden: &[String]) -> Vec<FilaAjuste> {
        let parte = |id: &str| PARTES.iter().find(|p| p.0 == id);
        let puestas: Vec<_> = orden.iter().filter_map(|p| parte(p)).collect();
        let chica = puestas
            .iter()
            .map(|p| opcion(p.0, p.1, p.2, false))
            .collect();
        let mut v = vec![con_opciones(fila(9, "", "", "", ""), chica)];
        let n = puestas.len();
        v.extend(puestas.iter().enumerate().map(|(i, p)| FilaAjuste {
            prendido: true,
            sube: i > 0,
            baja: i + 1 < n,
            ..fila(7, p.0, p.1, p.2, p.3)
        }));
        let faltan = PARTES.iter().filter(|p| !orden.iter().any(|o| o == p.0));
        v.extend(faltan.map(|p| fila(7, p.0, p.1, p.2, p.3)));
        v
    }

    fn del_lanzador(&self) -> Vec<FilaAjuste> {
        let mut v = vec![llave(
            "tecla_win",
            "\u{eae7}",
            "Win key opens the launcher",
            "Off, it opens the Start menu",
        )];
        v.push(llave(
            "fijadas",
            "\u{e6aa}",
            "Pinned apps at the top",
            "Up to ten: wheel to see them all, drag to reorder, right click to unpin",
        ));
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

    fn atajos(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let h = Heroe {
            icono: "\u{e312}",
            forma: 4,
            titulo: "Everything from the keyboard",
            texto: "Each panel has its shortcut. Win opens the launcher and Win+Alt+K shows this list anywhere.",
            chips: vec![
                chip("\u{eae7}", "Win: launcher"),
                chip("\u{e8fd}", "Win+Alt+K: help"),
            ],
        };
        let de_teclado = |t: &str| t == "Win" || t.starts_with("Win +") || t.starts_with("Alt +");
        let (teclado, mouse): (Vec<_>, Vec<_>) = LISTA_ATAJOS
            .iter()
            .filter(|a| !a.0.ends_with("in the launcher"))
            .partition(|a| de_teclado(a.0));
        let en_lanzador = [
            (">", "Actions"),
            (">wallpaper", "Wallpapers"),
            (">scheme", "Color schemes"),
            (">variant", "Dynamic variants"),
            (">clip", "Clipboard history"),
            (":", "Emojis"),
            ("2+2", "Calculator"),
        ];
        let grilla = |v: Vec<(&str, &str)>| {
            let v = v.into_iter().map(|(t, que)| atajo(t, que)).collect();
            vec![con_opciones(fila(8, "", "", "", ""), v)]
        };
        let v = vec![
            seccion("Keyboard", grilla(teclado)),
            seccion("Mouse", grilla(mouse)),
            seccion("In the launcher", grilla(en_lanzador.to_vec())),
        ];
        (h, v)
    }

    fn extras(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let estan = extras::estan();
        let hay = estan.iter().filter(|e| **e).count();
        let h = Heroe {
            icono: "\u{e87b}",
            forma: 2,
            titulo: "Better together",
            texto: "Free programs that Ferraria works with. Each one is optional and comes from its authors, checked before it opens.",
            chips: vec![chip(
                "\u{e86c}",
                &format!("{hay} of {} installed", extras::EXTRAS.len()),
            )],
        };
        (h, vec![seccion("Programs", de_extras(&estan))])
    }

    fn acerca(&self) -> (Heroe, Vec<SeccionAjuste>) {
        let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
        let h = Heroe {
            icono: "\u{e65f}",
            forma: 0,
            titulo: "Ferraria for Windows",
            texto: "A Material You desktop for Windows 11, native and light: bar, panels and expressive motion around your usual windows.",
            chips: vec![chip("\u{e88e}", version), chip("\u{e873}", "GPL-3.0 license")],
        };
        let tarjeta = |icono, nombre, detalle: &str| OpcionAjuste {
            detalle: detalle.into(),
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
            Paso::Nada => format!("Version {}", actualizar::VERSION),
            Paso::Mirando => "Checking…".into(),
            Paso::Bajando(v) => format!("Downloading version {v}…"),
            Paso::AlDia => format!("Version {} is the latest", actualizar::VERSION),
            Paso::Lista(v) => {
                format!("Version {v} is ready: it starts the next time Ferraria opens")
            }
            Paso::Fallo(e) => (*e).into(),
        };
        let icono = "\u{e923}";
        let mut versiones = vec![match paso {
            _ if !actualizar::se_actualiza() => fila(2, "", icono, "Updates", &detalle),
            Paso::Mirando | Paso::Bajando(_) => fila(2, "", icono, "Updates", &detalle),
            Paso::Lista(_) => {
                let b = ("\u{f053}", "Restart");
                boton("reiniciar", icono, "Updates", &detalle, b)
            }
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
        let v = vec![
            seccion("", vec![con_opciones(fila(11, "", "", "", ""), tarjetas)]),
            seccion("Updates", versiones),
            seccion(
                "Credits",
                vec![
                    credito(
                        "\u{e65f}",
                        "Stellaria",
                        "SMIDR76: the design that Ferraria follows (GPL-3.0)",
                    ),
                    credito(
                        "\u{e87e}",
                        "Caelestia",
                        "caelestia-dots: the original design, colors and motion (GPL-3.0)",
                    ),
                    credito("\u{e9b0}", "glzr", "GlazeWM, and systray-util for the tray"),
                    credito(
                        "\u{e86f}",
                        "Built with",
                        "Rust, Slint, Material Color Utilities, Open-Meteo, LRCLIB, Google Sans Flex, Rubik",
                    ),
                ],
            ),
            seccion(
                "More",
                vec![
                    boton(
                        "archivo",
                        "\u{e873}",
                        "Advanced options",
                        "Workspace names and GlazeWM paths are in ferraria.toml",
                        ("\u{e89e}", "Open file"),
                    ),
                    boton(
                        "ver_bienvenida",
                        "\u{e766}",
                        "Welcome",
                        "See the first steps again",
                        ("\u{e766}", "Show"),
                    ),
                    boton(
                        "reiniciar",
                        "\u{f053}",
                        "Restart Ferraria",
                        "Takes a couple of seconds",
                        ("\u{f053}", "Restart"),
                    ),
                ],
            ),
        ];
        (h, v)
    }

    // --- Lo que se toca ---

    fn alternar(self: &Rc<Self>, clave: &str, v: bool) {
        match clave {
            "inteligente" => tema::elegir(|a| a.inteligente = v),
            "vidrio" => tema::elegir(|a| a.vidrio = v),
            "juego" => ui_utilidades::alternar_juego(),
            "no_molestar" => {
                avisos::poner_no_molestar(v);
                let _ = self.tx.send(Orden::Avisos);
            }
            "inactividad_musica" => ui_inactividad::cambiar(|d| d.con_musica = v),
            c => {
                let Some(o) = ajustes::por_nombre(c) else {
                    return;
                };
                ajustes::poner(o, v);
                match o {
                    Opcion::Animaciones => ui_utilidades::repasar_animaciones(),
                    Opcion::Clima => clima::despertar(),
                    Opcion::Letras => ui_tablero::con_letra(v),
                    Opcion::Plegar => ui_bandeja::repintar(),
                    Opcion::Reloj => ui_reloj::repasar(),
                    Opcion::TeclaWin if v => tecla_win::arrancar(self.mons.clone()),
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
        match clave {
            "modo" => tema::elegir(|a| a.modo = id.into()),
            "esquema" => tema::elegir(|a| a.esquema = id.into()),
            "variante" => tema::elegir(|a| {
                a.variante = id.into();
                a.esquema.clear();
            }),
            "inactividad_espera" => {
                let i = id.parse().unwrap_or(1usize).min(3);
                ui_inactividad::cambiar(|d| d.minutos = inactividad::ESPERAS[i]);
            }
            "lugar_barra" => {
                let mut m = self.medidas.1.get();
                m.abajo = id == "abajo";
                self.medidas.1.set(m);
                ajustes::poner_medidas(m);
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
            _ => {
                let v = reordenar(ajustes::otros().orden, clave, id);
                for b in self.barras.iter().filter_map(|b| b.upgrade()) {
                    b.set_orden(lista(v.iter().map(|p| p.into()).collect()));
                }
                ajustes::poner_orden(v);
            }
        }
        self.pintar(false);
    }

    fn escrito(self: &Rc<Self>, clave: &str, t: &str) {
        let t = t.trim().to_string();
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
            "Approximate location"
        } else {
            c.nombre.as_str()
        };
        avisar("\u{f1db}", "Weather", donde, Tipo::Comun);
        ajustes::poner_ciudad(c);
        clima::despertar();
        self.pintar(false);
    }

    fn hacer(self: &Rc<Self>, que: &str) {
        match que {
            "reiniciar" => reiniciar(self.pagina.get()),
            "buscar_version" => actualizar::buscar(),
            "empezar" => self.abrir(Some(APARIENCIA)),
            "ver_bienvenida" => self.abrir(Some(BIENVENIDA)),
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
                if let Some(nombre) = que.strip_prefix("extra:") {
                    extras::instalar(nombre);
                } else if let Some(clave) = que.strip_prefix("mostrar_icono:") {
                    ui_bandeja::ocultar(clave, false);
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
                Some(Paso::Bajando(p)) => quieta(&format!("Downloading… {p} %")),
                Some(Paso::Instalando) => quieta("Installing… Windows may ask for permission"),
                // Es el unico que Ferraria abre al arrancar
                Some(Paso::Listo) if e.nombre == "GlazeWM" => FilaAjuste {
                    clave: "reiniciar".into(),
                    ..con(
                        "Installed. Ferraria starts using it when it restarts",
                        ("\u{f053}", "Restart"),
                    )
                },
                _ if estan[i] => quieta(&format!("Installed · {}", e.que)),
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
                &format!("Paired with {otro}"),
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

/// Un panel en chico: cada rectangulo en su lugar.
fn en_chico(ancho: f32, alto: f32, v: Vec<OpcionAjuste>) -> FilaAjuste {
    let f = FilaAjuste {
        valor: ancho,
        maximo: alto,
        ..fila(13, "", "", "", "")
    };
    con_opciones(f, v)
}

/// El inicio del tablero en chico y una fila por widget (CAE-96): primero los que se ven, en su orden.
fn del_tablero(orden: &[String]) -> Vec<FilaAjuste> {
    let orden = widgets::en_orden(orden);
    let una = |w: &Widget| {
        let clave = format!("tablero:{}", w.id);
        fila(7, &clave, w.icono, w.nombre, w.detalle)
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
    let mut v = vec![en_chico(ancho, alto, chico.collect())];
    for (i, id) in orden.iter().enumerate() {
        let (sube, baja) = widgets::se_mueve(&orden, i);
        v.extend(
            DEL_TABLERO
                .iter()
                .filter(|w| w.id == id)
                .map(|w| FilaAjuste {
                    prendido: true,
                    sube,
                    baja,
                    ..una(w)
                }),
        );
    }
    let faltan = DEL_TABLERO
        .iter()
        .filter(|w| !orden.iter().any(|o| o == w.id));
    v.extend(faltan.map(una));
    v
}

/// Lo mismo con las tarjetas de las utilidades.
fn de_utiles(orden: &[String]) -> Vec<FilaAjuste> {
    let una = |w: &Widget| {
        let clave = format!("utiles:{}", w.id);
        fila(7, &clave, w.icono, w.nombre, w.detalle)
    };
    let (lugares, ancho, alto) = widgets::utiles(orden, ui_utilidades::tope());
    let caja = |x: f32, y: f32, ancho: f32, alto: f32, icono: &str| OpcionAjuste {
        x,
        y,
        ancho,
        alto,
        ..opcion("", icono, "", false)
    };
    // Arriba, el encabezado, que esta siempre
    let mut chico = vec![caja(16.0, 16.0, ancho - 32.0, 110.0, "")];
    let puestas = UTILES.iter().zip(&lugares).filter(|(_, s)| s.ve);
    chico.extend(puestas.map(|(u, s)| caja(s.x, s.y, s.ancho, s.alto, u.0.icono)));
    let mut v = vec![en_chico(ancho, alto, chico)];
    for (i, id) in orden.iter().enumerate() {
        v.extend(UTILES.iter().filter(|u| u.0.id == id).map(|u| FilaAjuste {
            prendido: true,
            sube: i > 0,
            baja: i + 1 < orden.len(),
            ..una(&u.0)
        }));
    }
    let faltan = UTILES.iter().filter(|u| !orden.iter().any(|o| o == u.0.id));
    v.extend(faltan.map(|u| una(&u.0)));
    v
}

/// Mueve, esconde o muestra una parte de la barra o una tarjeta de las utilidades.
fn reordenar(mut v: Vec<String>, que: &str, parte: &str) -> Vec<String> {
    let donde = v.iter().position(|p| p == parte);
    match (que, donde) {
        ("subir", Some(i)) if i > 0 => v.swap(i, i - 1),
        ("bajar", Some(i)) if i + 1 < v.len() => v.swap(i, i + 1),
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
            if w.pagina.get() == FONDO && w.panel.get_abierto() {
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
    panel.show()?;
    let debil = panel.as_weak();
    let v = Rc::new(Ventana {
        panel,
        mons: mons.to_vec(),
        tx,
        barras: barras.iter().map(|b| b.as_weak()).collect(),
        secciones,
        pagina: Cell::new(APARIENCIA),
        medidas: (cfg.medidas, Cell::new(cfg.medidas)),
        tamano: (cfg.tamano, Cell::new(cfg.tamano)),
        glaze: cfg.glazewm.abrir,
        apps: RefCell::default(),
        agarre: Cell::default(),
        cierre: slint::Timer::default(),
    });
    let p = &v.panel;
    let yo = v.clone();
    p.on_cerrar(move || yo.cerrar());
    let yo = v.clone();
    p.on_elegir_pagina(move |i| {
        yo.pagina.set(i as usize);
        yo.pintar(true);
    });
    let yo = v.clone();
    p.on_alternar(move |c, v| yo.alternar(&c, v));
    let yo = v.clone();
    p.on_numero(move |c, v| yo.numero(&c, v));
    let yo = v.clone();
    p.on_elegir(move |c, id| yo.elegir(&c, &id));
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

    /// Dibuja los extras, instalados y sin instalar, y la bienvenida, afuera de la pantalla, en la carpeta
    /// FERRARIA_VOLCAR (CAE-137): `cargo test dibuja_los_extras -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_extras() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let mut dibujos = Vec::new();
        for (nombre, pagina) in [
            ("hay", EXTRAS),
            ("faltan", EXTRAS),
            ("bienvenida", BIENVENIDA),
        ] {
            let (tx, _) = std::sync::mpsc::channel();
            armar(&[], &config::interna(), tx, &[]).unwrap();
            let v = ventana().unwrap();
            let w = v.panel.window();
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            v.pagina.set(pagina);
            v.pintar(true);
            v.panel.set_abierto(true);
            if nombre == "faltan" {
                let filas = de_extras(&[true, false, false, false, false]);
                v.secciones.set_vec(vec![seccion("Programs", filas)]);
            }
            if nombre == "bienvenida" {
                let v = v.clone();
                let ms = Duration::from_millis(500);
                slint::Timer::single_shot(ms, move || v.panel.invoke_abajo());
            }
            dibujos.push((nombre, v));
        }
        slint::Timer::single_shot(Duration::from_secs(2), move || {
            for (nombre, v) in &dibujos {
                let f = v.panel.window().take_snapshot().unwrap();
                let (an, al) = (f.width(), f.height());
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/extras-{nombre}.png");
                image::save_buffer(ruta, f.as_bytes(), an, al, color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    fn v(t: &str) -> Vec<String> {
        t.split(' ').map(Into::into).collect()
    }

    #[test]
    fn partes_de_la_barra() {
        assert_eq!(reordenar(v("a b c"), "subir", "b"), v("b a c"));
        assert_eq!(reordenar(v("a b c"), "subir", "a"), v("a b c"));
        assert_eq!(reordenar(v("a b c"), "bajar", "c"), v("a b c"));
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
