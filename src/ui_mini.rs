//! Los minipaneles de la barra (CAE-54): al pasar el mouse por el volumen, la red, el teclado o la ventana
//! activa, sale un cajon con sus datos y acciones. Los datos los lee `sistema`, y solo mientras se miran.

use crate::ajustes;
use crate::config::Config;
use crate::idioma::tr;
use crate::miniatura::Miniatura;
use crate::monitores::{self, Monitor};
use crate::sistema::{self, Detalle, Mirada, Orden};
use crate::sonido::{Nivel, Opcion};
use crate::ui_tareas::Lugar;
use crate::{
    apps, avisos, novedades, red, ui_mails, ventanas, AppMini, AvisoMini, Barra, DatoMini,
    GrupoAvisos, OpcionMini, PanelMini,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// La ventana activa de cada monitor, con su titulo.
pub type Activas = Arc<Mutex<Vec<Option<(isize, String)>>>>;

pub fn crear(mons: &[Monitor], cfg: &Config) -> Result<Vec<PanelMini>, slint::PlatformError> {
    mons.iter()
        .enumerate()
        .map(|(i, m)| {
            let p = PanelMini::new()?;
            p.set_nombre(titulo(i).into());
            p.set_radio(cfg.medidas.cajones);
            p.set_animar(cfg.movimiento.animaciones);
            p.set_lado(cfg.medidas.lado as i32);
            p.window()
                .set_position(slint::PhysicalPosition::new(m.x, m.y));
            p.show()?;
            Ok(p)
        })
        .collect()
}

pub fn titulo(i: usize) -> String {
    format!("ferraria-mini-{i}")
}

/// Cambia solo los renglones que cambiaron: rehacer la lista cortaria el arrastre de un deslizador.
fn poner<T: Clone + PartialEq + 'static>(
    ahora: ModelRc<T>,
    nuevos: Vec<T>,
    cambiar: impl FnOnce(ModelRc<T>),
) {
    if ahora.row_count() != nuevos.len() {
        return cambiar(ModelRc::new(VecModel::from(nuevos)));
    }
    for (i, n) in nuevos.into_iter().enumerate() {
        if ahora.row_data(i).as_ref() != Some(&n) {
            ahora.set_row_data(i, n);
        }
    }
}

/// Pone en el panel lo que leyo `sistema` y le avisa que llego.
pub fn pintar(p: &PanelMini, d: Detalle) {
    let tipo = match d {
        Detalle::Sonido(d) => {
            let nada: Nivel = Default::default();
            let s = d.salida.as_ref().unwrap_or(&nada);
            p.set_volumen_icono(sistema::icono_volumen(s.1, s.2).into());
            p.set_volumen(s.1);
            p.set_mudo(s.2);
            p.set_mic_mudo(d.entrada.is_some_and(|e| e.2));
            p.set_volumen_texto(match (&d.salida, s.2) {
                (None, _) => "—".into(),
                (_, true) => tr("Muted").into(),
                _ => format!("{} %", s.1).into(),
            });
            poner(p.get_salidas(), aparatos(d.salidas, false), |m| {
                p.set_salidas(m)
            });
            poner(p.get_entradas(), aparatos(d.entradas, true), |m| {
                p.set_entradas(m)
            });
            // Los iconos no cambian: si el programa ya estaba, queda el que tiene
            let antes: Vec<AppMini> = p.get_apps().iter().collect();
            let todas = d
                .apps
                .into_iter()
                .map(|a| AppMini {
                    icono: match antes.iter().find(|v| v.id == a.ruta.as_str()) {
                        Some(v) => v.icono.clone(),
                        None => {
                            let i = apps::de_ruta(&a.ruta).and_then(|x| x.icono);
                            apps::para(i, 28.0, p.window())
                        }
                    },
                    id: a.ruta.into(),
                    nombre: a.nombre.into(),
                    volumen: a.volumen,
                    mudo: a.mudo,
                })
                .collect();
            poner(p.get_apps(), todas, |m| p.set_apps(m));
            "volumen"
        }
        Detalle::Red(d) => {
            p.set_red_icono(
                match d.tipo {
                    None => "\u{e1da}",
                    Some(red::Tipo::Cable) => "\u{eb2f}",
                    Some(red::Tipo::Vpn) => "\u{e62f}",
                    Some(red::Tipo::Wifi(_)) => "\u{e63e}",
                }
                .into(),
            );
            let sin = d.tipo.is_none();
            p.set_red_nombre(if sin {
                tr("Offline").into()
            } else {
                d.nombre.into()
            });
            let datos = if sin {
                vec![(tr("Status").to_string(), tr("No connection").to_string())]
            } else {
                d.datos
            };
            let datos = datos
                .into_iter()
                .map(|(q, v)| DatoMini {
                    que: q.into(),
                    valor: v.into(),
                })
                .collect();
            poner(p.get_red_datos(), datos, |m| p.set_red_datos(m));
            let o = |s: String| if s.is_empty() { "—".to_string() } else { s };
            p.set_red_baja(o(d.baja).into());
            p.set_red_sube(o(d.sube).into());
            "red"
        }
        Detalle::Teclado(d) => {
            let todos = d
                .into_iter()
                .map(|t| OpcionMini {
                    id: t.id.to_string().into(),
                    icono: "\u{e312}".into(),
                    titulo: t.nombre.into(),
                    detalle: t.idioma.into(),
                    elegida: t.elegida,
                })
                .collect();
            poner(p.get_teclados(), todos, |m| p.set_teclados(m));
            "teclado"
        }
    };
    p.invoke_llego(tipo.into());
}

/// Las notificaciones, juntas por programa; primero el de la mas nueva.
fn pintar_avisos(p: &PanelMini) {
    let todos = avisos::lista();
    p.set_avisos_cuantos(todos.len() as i32);
    p.set_no_molestar(avisos::no_molestar());
    let mut grupos: Vec<(apps::App, Vec<AvisoMini>)> = Vec::new();
    let ahora = avisos::ahora();
    for a in todos {
        let fila = AvisoMini {
            id: a.hora.to_string().into(),
            titulo: a.titulo.into(),
            cuerpo: a.cuerpo.into(),
            hace: avisos::hace(a.hora, ahora).into(),
        };
        match grupos.iter_mut().find(|(g, _)| g.clave == a.app.clave) {
            Some((_, v)) => v.push(fila),
            None => grupos.push((a.app, vec![fila])),
        }
    }
    let grupos: Vec<GrupoAvisos> = grupos
        .into_iter()
        .map(|(a, mut v)| GrupoAvisos {
            cuantos: v.len() as i32,
            avisos: {
                v.truncate(5);
                ModelRc::new(VecModel::from(v))
            },
            app: a.clave.into(),
            nombre: a.nombre.into(),
            icono: apps::para(a.icono, 18.0, p.window()),
        })
        .collect();
    p.set_avisos(ModelRc::new(VecModel::from(grupos)));
}

thread_local! {
    static PANELES: RefCell<Vec<Weak<PanelMini>>> = const { RefCell::new(Vec::new()) };
}

/// Los ultimos mails sin leer (CAE-155).
fn pintar_correo(p: &PanelMini) {
    let Some(b) = ui_mails::bandejita() else {
        return;
    };
    p.set_correos_sin_leer(b.sin_leer);
    p.set_correo_afuera(b.afuera.into());
    poner(p.get_correos(), b.mails, |m| p.set_correos(m));
}

/// Cambiaron los mails: si un panel los esta mostrando, se actualiza.
pub fn repintar_correo() {
    let v = PANELES.with_borrow(|v| v.clone());
    for p in v.iter().filter_map(|p| p.upgrade()) {
        if p.get_abierto() && p.get_tipo() == "correo" {
            pintar_correo(&p);
        }
    }
}

/// Cambiaron las notificaciones: si un panel las esta mostrando, se actualiza.
pub fn repintar_avisos(paneles: &[Weak<PanelMini>]) {
    for p in paneles.iter().filter_map(|p| p.upgrade()) {
        if p.get_abierto() && p.get_tipo() == "avisos" {
            avisos::marcar_vistos();
            pintar_avisos(&p);
        }
    }
}

fn aparatos(lista: Vec<Opcion>, entrada: bool) -> Vec<OpcionMini> {
    lista
        .into_iter()
        .map(|o| OpcionMini {
            icono: if entrada {
                "\u{e029}"
            } else {
                icono_salida(&o.nombre)
            }
            .into(),
            id: o.id.into(),
            titulo: o.nombre.into(),
            detalle: Default::default(),
            elegida: o.elegida,
        })
        .collect()
}

/// Por el nombre: auriculares, pantalla, salida digital o parlante.
fn icono_salida(nombre: &str) -> &'static str {
    let n = nombre.to_lowercase();
    let tiene = |l: &[&str]| l.iter().any(|x| n.contains(x));
    if tiene(&["headset", "headphone", "auricular", "casco"]) {
        "\u{f01f}"
    } else if tiene(&["hdmi", "nvidia", "display"]) {
        "\u{e63b}"
    } else if tiene(&["digital", "spdif", "optic", "óptic"]) {
        "\u{e8c2}"
    } else {
        "\u{e32d}"
    }
}

/// El minipanel de un monitor.
struct Mini {
    panel: Weak<PanelMini>,
    indice: usize,
    lugar: Lugar,
    tx: Sender<Orden>,
    activas: Activas,
    /// El icono que tiene el mouse encima ("" ninguno), y si esta sobre el cajon.
    icono: RefCell<String>,
    en_cajon: Cell<bool>,
    /// Lo que se pidio ("" = cerrado) y donde esta su icono, a lo largo de la barra.
    tipo: RefCell<String>,
    y: Cell<f32>,
    /// La ventana que se mira y su vista previa.
    ventana: Cell<isize>,
    previa: RefCell<Option<Miniatura>>,
    espera: slint::Timer,
}

impl Mini {
    fn despues(self: &Rc<Self>, ms: u64, hacer: impl Fn(&Rc<Self>) + 'static) {
        let yo = self.clone();
        self.espera.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(ms),
            move || hacer(&yo),
        );
    }

    fn adentro(&self) -> bool {
        self.en_cajon.get() || !self.icono.borrow().is_empty()
    }

    fn sobre_icono(self: &Rc<Self>, clave: &str, sobre: bool, y: f32) {
        if sobre {
            // El sobre no tiene otra forma de mostrar lo suyo
            if !ajustes::si(ajustes::Opcion::Minipaneles) && clave != "correo" {
                return;
            }
            *self.icono.borrow_mut() = clave.into();
            let clave = clave.to_string();
            // Un respiro: cruzar la barra con el mouse no abre todo a su paso
            self.despues(120, move |yo| {
                yo.y.set(y);
                yo.pedir(&clave);
            });
        } else if *self.icono.borrow() == clave {
            // Al pasar de un icono a otro, la salida del primero puede llegar despues
            self.icono.borrow_mut().clear();
            if !self.en_cajon.get() {
                self.quizas_cerrar();
            }
        }
    }

    fn sobre_cajon(self: &Rc<Self>, v: bool) {
        self.en_cajon.set(v);
        // Si ya se esta cerrando, sigue
        if self.tipo.borrow().is_empty() {
            return;
        }
        if v {
            self.espera.stop();
        } else if !self.adentro() {
            self.quizas_cerrar();
        }
    }

    /// El mouse se fue: se cierra si no vuelve enseguida.
    fn quizas_cerrar(self: &Rc<Self>) {
        self.despues(250, |yo| {
            if yo.panel.upgrade().is_some_and(|p| p.get_tirando()) {
                yo.quizas_cerrar();
            } else {
                yo.cerrar();
            }
        });
    }

    fn pedir(self: &Rc<Self>, tipo: &str) {
        *self.tipo.borrow_mut() = tipo.into();
        let mirada = match tipo {
            "volumen" => Mirada::Sonido,
            "red" => Mirada::Red,
            "teclado" => Mirada::Teclado,
            "avisos" => {
                avisos::marcar_vistos();
                if let Some(p) = self.panel.upgrade() {
                    p.set_pantalla(self.lugar.m.alto as f32 / self.lugar.m.escala);
                    pintar_avisos(&p);
                }
                let _ = self.tx.send(Orden::Mirar(None));
                return self.llego("avisos");
            }
            "correo" => {
                if let Some(p) = self.panel.upgrade() {
                    p.set_correo_pregunta(false);
                    pintar_correo(&p);
                }
                let _ = self.tx.send(Orden::Mirar(None));
                return self.llego("correo");
            }
            _ => {
                let _ = self.tx.send(Orden::Mirar(None));
                return self.pedir_ventana();
            }
        };
        let _ = self.tx.send(Orden::Mirar(Some((self.indice, mirada))));
    }

    fn pedir_ventana(self: &Rc<Self>) {
        let activa = self
            .activas
            .lock()
            .ok()
            .and_then(|a| a.get(self.indice)?.clone());
        let (Some(p), Some((hwnd, titulo_v))) = (self.panel.upgrade(), activa) else {
            return self.cerrar();
        };
        let app = apps::de_ventana(hwnd);
        self.ventana.set(hwnd);
        p.set_ventana_titulo(titulo_v.into());
        p.set_ventana_maximizada(ventanas::maximizada(hwnd));
        let (nombre, icono) = app.map(|a| (a.nombre, a.icono)).unwrap_or_default();
        p.set_ventana_programa(nombre.into());
        p.set_ventana_icono(apps::para(icono, 32.0, p.window()));
        *self.previa.borrow_mut() =
            Miniatura::nueva(monitores::ventana(&titulo(self.indice)), hwnd);
        self.llego("ventana");
        self.mover_previa();
    }

    /// La vista previa acompana al cajon mientras sale.
    fn mover_previa(&self) {
        if let (Some(p), Some(m)) = (self.panel.upgrade(), &*self.previa.borrow()) {
            let k = self.lugar.m.escala;
            let (x, y) = (p.get_previa_x() * k, p.get_previa_y() * k);
            // El recuadro mide 360 x 225; 8 px de aire para que se vean sus esquinas redondas
            let a = 8.0 * k;
            let caja = (x + a, y + a, 360.0 * k - 2.0 * a, 225.0 * k - 2.0 * a);
            m.poner(caja, p.get_previa_opacidad());
        }
    }

    /// Ya estan los datos: si el mouse sigue ahi, se muestra.
    fn llego(self: &Rc<Self>, tipo: &str) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        let ya = p.get_abierto() && p.get_tipo() == tipo;
        if *self.tipo.borrow() != tipo || ya || !self.adentro() {
            return;
        }
        if tipo != "ventana" {
            self.previa.borrow_mut().take();
        }
        // Si pasa desde otro globo, el contenido viejo se va antes de cambiar (CAE-121)
        if p.get_abierto() {
            p.set_entra(false);
        }
        p.set_tipo(tipo.into());
        // Un cuadro, para que Slint mida el contenido nuevo
        self.despues(16, |yo| {
            yo.acomodar();
            monitores::mostrar(&titulo(yo.indice), true);
            if let Some(p) = yo.panel.upgrade() {
                p.set_abierto(true);
            }
        });
    }

    fn acomodar(&self) {
        if let Some(p) = self.panel.upgrade() {
            let y = self.y.get();
            let caja = self.lugar.caja(p.get_ancho(), p.get_alto(), y);
            crate::pase::ir(
                &titulo(self.indice),
                &p,
                self.lugar,
                caja,
                y,
                p.get_abierto(),
            );
        }
    }

    fn cerrar(self: &Rc<Self>) {
        self.tipo.borrow_mut().clear();
        let _ = self.tx.send(Orden::Mirar(None));
        if let Some(p) = self.panel.upgrade() {
            p.set_abierto(false);
        }
        // El cajon tarda 350 ms en esconderse; recien ahi se va la ventana
        self.despues(360, |yo| {
            crate::pase::olvidar(&titulo(yo.indice));
            yo.previa.borrow_mut().take();
            yo.en_cajon.set(false);
            monitores::mostrar(&titulo(yo.indice), false);
        });
    }

    fn en_ventana(self: &Rc<Self>, que: &str) {
        let h = self.ventana.get();
        match que {
            "izq" => ventanas::acoplar(h, true),
            "der" => ventanas::acoplar(h, false),
            "min" => ventanas::minimizar(h),
            "max" => ventanas::alternar_maximizada(h),
            _ => {
                ventanas::cerrar(h);
                return self.cerrar();
            }
        }
        // Cuando la ventana termina de cambiar, se muestra como quedo (o la que quedo arriba)
        let yo = self.clone();
        slint::Timer::single_shot(Duration::from_millis(500), move || {
            if *yo.tipo.borrow() == "ventana" {
                yo.pedir_ventana();
            }
        });
    }
}

pub fn conectar(
    barras: &[Barra],
    paneles: &[PanelMini],
    mons: &[Monitor],
    cfg: &Config,
    tx: &Sender<Orden>,
    activas: &Activas,
) {
    PANELES.set(paneles.iter().map(|p| p.as_weak()).collect());
    for (i, (b, p)) in barras.iter().zip(paneles).enumerate() {
        let mini = Rc::new(Mini {
            panel: p.as_weak(),
            indice: i,
            lugar: Lugar::nuevo(mons[i], cfg, b),
            tx: tx.clone(),
            activas: activas.clone(),
            icono: RefCell::default(),
            en_cajon: Cell::new(false),
            tipo: RefCell::default(),
            y: Cell::new(0.0),
            ventana: Cell::new(0),
            previa: RefCell::default(),
            espera: slint::Timer::default(),
        });
        let m = mini.clone();
        b.on_mini_encima(move |clave, sobre, y| m.sobre_icono(&clave, sobre, y));
        let m = mini.clone();
        p.on_encima(move |v| m.sobre_cajon(v));
        let m = mini.clone();
        p.on_llego(move |tipo| m.llego(&tipo));
        let m = mini.clone();
        p.on_alto_cambio(move || {
            if !m.tipo.borrow().is_empty() {
                m.acomodar();
            }
        });
        let m = mini.clone();
        p.on_previa_movio(move || m.mover_previa());
        let pw = p.as_weak();
        p.on_caja_movio(move || {
            if let Some(p) = pw.upgrade() {
                crate::pase::recortar(&titulo(i), &p);
            }
        });
        let m = mini.clone();
        p.on_ventana_hacer(move |que| m.en_ventana(&que));
        let m = mini.clone();
        p.on_ajustes(move || {
            sistema::abrir(match m.tipo.borrow().as_str() {
                "volumen" => "ms-settings:sound",
                "red" => "ms-settings:network-status",
                _ => "ms-settings:regionlanguage",
            });
            m.cerrar();
        });

        let (m, t) = (mini.clone(), tx.clone());
        p.on_aviso_descartar(move |id| {
            // Sin id, todas
            avisos::descartar(id.parse().ok());
            let _ = t.send(Orden::Avisos);
            if let Some(p) = m.panel.upgrade() {
                pintar_avisos(&p);
            }
        });
        let m = mini.clone();
        p.on_aviso_abrir(move |app| {
            if let Some(a) = avisos::lista().iter().find(|a| a.app.clave == app.as_str()) {
                novedades::abrir(&a.app);
            }
            m.cerrar();
        });
        let m = mini.clone();
        p.on_correo_abrir(move |id| {
            m.cerrar();
            ui_mails::mostrar((id != 0).then_some(id));
        });
        p.on_correo_leido(ui_mails::todo_leido);
        p.on_correo_leido_uno(ui_mails::uno_leido);
        let (m, t) = (mini.clone(), tx.clone());
        p.on_alternar_no_molestar(move || {
            avisos::poner_no_molestar(!avisos::no_molestar());
            let _ = t.send(Orden::Avisos);
            if let Some(p) = m.panel.upgrade() {
                p.set_no_molestar(avisos::no_molestar());
            }
        });

        let t = tx.clone();
        p.on_poner_volumen(move |v| drop(t.send(Orden::Poner(v))));
        let t = tx.clone();
        p.on_silenciar(move || drop(t.send(Orden::SilenciarSalida)));
        let t = tx.clone();
        p.on_silenciar_mic(move || drop(t.send(Orden::SilenciarMicrofono)));
        let t = tx.clone();
        p.on_elegir_aparato(move |id| drop(t.send(Orden::Elegir(id.into()))));
        let t = tx.clone();
        p.on_poner_app(move |id, v| drop(t.send(Orden::PonerApp(id.into(), v))));
        let t = tx.clone();
        p.on_silenciar_app(move |id| drop(t.send(Orden::SilenciarApp(id.into()))));
        p.on_elegir_teclado(move |id| {
            if let Ok(id) = id.parse() {
                crate::teclado::elegir(id);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_la_bandejita -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_bandejita() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        ui_mails::de_prueba();
        let hojas: Vec<_> = ["llena", "pregunta", "vacia"]
            .into_iter()
            .map(|n| {
                let p = PanelMini::new().unwrap();
                p.set_animar(false);
                p.set_tipo("correo".into());
                pintar_correo(&p);
                match n {
                    "pregunta" => p.set_correo_pregunta(true),
                    "vacia" => {
                        p.set_correos(slint::ModelRc::default());
                        p.set_correos_sin_leer(0);
                        p.set_correo_afuera("".into());
                    }
                    _ => {}
                }
                p.set_abierto(true);
                p.window()
                    .set_position(slint::PhysicalPosition::new(-30000, 200));
                p.show().unwrap();
                (n, p)
            })
            .collect();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            for (n, p) in &hojas {
                let f = p.window().take_snapshot().unwrap();
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/bandejita-{n}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Windows no le pinta su marco a una ventana recortada cuando recibe un clic (CAE-171).
    /// `cargo test el_clic_no_le_pinta_marco -- --ignored`
    #[test]
    #[ignore]
    fn el_clic_no_le_pinta_marco() {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Gdi::{GetPixel, GetWindowDC, ReleaseDC};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SendMessageW, WM_CONTEXTMENU, WM_NCACTIVATE, WM_RBUTTONDOWN, WM_RBUTTONUP,
        };
        crate::pruebas::motor_de_dibujo();
        ui_mails::de_prueba();
        let p = PanelMini::new().unwrap();
        p.set_animar(false);
        p.set_nombre("ferraria-prueba-marco".into());
        p.set_tipo("correo".into());
        pintar_correo(&p);
        p.set_abierto(true);
        p.window()
            .set_position(slint::PhysicalPosition::new(-30000, 200));
        p.show().unwrap();
        let mirar = |h: isize| -> Vec<u32> {
            // El borde izquierdo y el derecho, a media altura
            unsafe {
                let dc = GetWindowDC(h as HWND);
                let v = [2, 5, 100, 376].map(|x| GetPixel(dc, x, 90)).to_vec();
                ReleaseDC(h as HWND, dc);
                v
            }
        };
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            let h = monitores::ventana("ferraria-prueba-marco");
            monitores::ubicar("ferraria-prueba-marco", monitores::Capa::Arriba);
            crate::pase::recortar("ferraria-prueba-marco", &p);
            slint::Timer::single_shot(Duration::from_millis(600), move || {
                let _viva = &p;
                let antes = mirar(h);
                for (m, a) in [
                    (WM_RBUTTONDOWN, 2),
                    (WM_RBUTTONUP, 0),
                    (WM_CONTEXTMENU, h as usize),
                    (WM_NCACTIVATE, 1),
                    (WM_NCACTIVATE, 0),
                ] {
                    unsafe { SendMessageW(h as HWND, m, a, 90 << 16 | 100) };
                    println!("{m:#x}: {:x?} -> {:x?}", antes, mirar(h));
                }
                assert_eq!(antes, mirar(h));
                slint::quit_event_loop().unwrap();
            });
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Un clic derecho corto no hace nada; sostenido, deja leido ese mail y ninguno mas (CAE-172).
    /// `cargo test el_derecho_sostenido_marca_uno -- --ignored`
    #[test]
    #[ignore]
    fn el_derecho_sostenido_marca_uno() {
        use slint::platform::{PointerEventButton, WindowEvent};
        crate::pruebas::motor_de_dibujo();
        ui_mails::de_prueba();
        let p = PanelMini::new().unwrap();
        p.set_animar(false);
        p.set_tipo("correo".into());
        pintar_correo(&p);
        p.set_abierto(true);
        p.window()
            .set_position(slint::PhysicalPosition::new(-30000, 200));
        p.show().unwrap();
        let hechos = Rc::new(RefCell::new(Vec::new()));
        let (h, abiertos) = (hechos.clone(), Rc::new(Cell::new(0)));
        p.on_correo_leido_uno(move |id| h.borrow_mut().push(id));
        let a = abiertos.clone();
        p.on_correo_abrir(move |_| a.set(a.get() + 1));
        let ids: Vec<i32> = slint::Model::iter(&p.get_correos()).map(|c| c.id).collect();
        assert!(ids.len() > 2);
        // El segundo mail
        let position = slint::LogicalPosition::new(400.0, 218.0);
        let button = PointerEventButton::Right;
        let toca = move |p: &PanelMini, baja: bool| {
            p.window().dispatch_event(if baja {
                WindowEvent::PointerPressed { position, button }
            } else {
                WindowEvent::PointerReleased { position, button }
            });
        };
        let en = |ms: u64, f: Box<dyn Fn(&PanelMini)>| {
            let p = p.clone_strong();
            slint::Timer::single_shot(Duration::from_millis(ms), move || f(&p));
        };
        en(1000, Box::new(move |p| toca(p, true)));
        en(1250, Box::new(move |p| toca(p, false)));
        let h = hechos.clone();
        en(2100, Box::new(move |_| assert!(h.borrow().is_empty())));
        en(2200, Box::new(move |p| toca(p, true)));
        en(
            2500,
            Box::new(|p| {
                if let Ok(carpeta) = std::env::var("FERRARIA_VOLCAR") {
                    let f = p.window().take_snapshot().unwrap();
                    let color = image::ColorType::Rgba8;
                    let ruta = format!("{carpeta}/bandejita-sostenido.png");
                    image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
                }
            }),
        );
        // Sigue apretado mucho mas: igual es uno solo
        en(4200, Box::new(move |p| toca(p, false)));
        en(4400, Box::new(|_| slint::quit_event_loop().unwrap()));
        slint::run_event_loop_until_quit().unwrap();
        assert_eq!(*hechos.borrow(), vec![ids[1]]);
        assert_eq!(abiertos.get(), 0);
    }
}
