//! El menu de sesion (CAE-56): bloquear, suspender, cerrar sesion, reiniciar y apagar. Sale del borde derecho (o
//! de donde se elija, CAE-142)
//! con el boton de apagado de la barra o con Win+Alt+P. Es el unico panel que toma el teclado.

use crate::config::{Config, Medidas};
use crate::idioma::frase;
use crate::monitores::{self, Monitor};
use crate::sistema::{self, Energia};
use crate::{ajustes, apagado, lugares, ui_inactividad, Barra, PanelSesion};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

pub const TITULO: &str = "ferraria-sesion";
/// Medidas del panel en px logicos (como en ui/panel-sesion.slint).
/// El ancho es con lo de programar el apagado abierto.
const ANCHO: f32 = 364.0;
const ALTO: f32 = 554.0;
/// Lo que ocupan los botones solos.
const BOTONES: f32 = 114.0;

/// En el orden de los botones.
const ACCIONES: [Accion; 6] = [
    Accion::Sistema(Energia::Bloquear),
    Accion::Inactividad,
    Accion::Sistema(Energia::Suspender),
    Accion::Sistema(Energia::CerrarSesion),
    Accion::Sistema(Energia::Reiniciar),
    Accion::Sistema(Energia::Apagar),
];

#[derive(Clone, Copy)]
enum Accion {
    Sistema(Energia),
    /// La pantalla del reloj, sin esperar (CAE-62)
    Inactividad,
}

struct Sesion {
    panel: PanelSesion,
    /// Para que el boton de la barra diga que hay un apagado programado
    barras: Vec<slint::Weak<Barra>>,
    /// En cuanto se apagaria, en minutos
    minutos: Cell<i64>,
    mons: Vec<Monitor>,
    med: Medidas,
    /// La ventana que tenia el teclado, para devolverselo
    antes: Cell<isize>,
    /// Ya lo tuvo el menu: si lo pierde, es que se hizo clic en otro lado
    tuvo: Cell<bool>,
    vigia: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static LA_SESION: RefCell<Option<Rc<Sesion>>> = const { RefCell::new(None) };
}

/// Lo abre en ese monitor, o lo cierra si estaba abierto. None = donde esta el mouse.
pub fn alternar(i: Option<usize>) {
    let Some(s) = LA_SESION.with_borrow(|s| s.clone()) else {
        return;
    };
    if s.panel.get_abierto() {
        return s.cerrar();
    }
    let i = i.or_else(|| monitores::cual(&s.mons, monitores::mouse()));
    s.abrir(s.mons[i.unwrap_or(0)], true);
}

/// Cambio el apagado programado, o paso un segundo.
pub fn repasar() {
    if let Some(s) = LA_SESION.with_borrow(|s| s.clone()) {
        s.pintar();
    }
}

/// Desde el cartel de los rayos (CAE-189): abierto en la hora, con cinco minutos para guardar. Falta confirmarlo.
pub fn para_apagar() {
    let Some(s) = LA_SESION.with_borrow(|s| s.clone()) else {
        return;
    };
    if apagado::programado().is_none() {
        s.minutos.set(5);
    }
    let i = monitores::cual(&s.mons, monitores::mouse());
    if s.panel.get_abierto() {
        s.pintar();
    } else {
        s.abrir(s.mons[i.unwrap_or(0)], true);
    }
    s.panel.set_programando(true);
}

/// Falta un minuto: sale con el boton de cancelar a mano, sin sacarle el teclado a nadie.
pub fn avisar_apagado() {
    let Some(s) = LA_SESION.with_borrow(|s| s.clone()) else {
        return;
    };
    if s.panel.get_abierto() {
        return s.panel.set_programando(true);
    }
    let i = monitores::cual(&s.mons, monitores::mouse());
    s.abrir(s.mons[i.unwrap_or(0)], false);
    monitores::al_frente(TITULO);
}

impl Sesion {
    fn pintar(&self) {
        let (p, hay) = (&self.panel, apagado::programado());
        let ayuda = (hay.as_ref()).map_or(String::new(), |h| frase("Shuts down at {}", &[&h.0]));
        for b in self.barras.iter().filter_map(|b| b.upgrade()) {
            b.set_apagado_ayuda(ayuda.as_str().into());
        }
        p.set_programado(hay.is_some());
        p.set_urgente(apagado::ya_casi());
        let (hora, falta) = hay.unwrap_or_else(|| apagado::seria(self.minutos.get()));
        p.set_hora(hora.into());
        p.set_falta(falta.into());
        p.set_minutos(self.minutos.get() as i32);
    }

    fn abrir(self: &Rc<Self>, m: Monitor, con_teclado: bool) {
        let p = &self.panel;
        let s = ajustes::sitio(lugares::Panel::Sesion);
        p.set_lado(s.lado() as i32);
        p.set_esquina(s.esquina());
        // En el medio crece para un solo lado, pero la ventana lo tiene en el centro
        let en_el_medio = s.lado().acostado() && s.esquina() == 0;
        let ancho = if en_el_medio {
            2.0 * ANCHO - BOTONES
        } else {
            ANCHO
        };
        let t = s.con_curvas((ancho, ALTO), self.med.cajones);
        crate::tamano::medir(p.window(), t.0, t.1);
        p.window().set_position(s.donde(&m, &self.med, t));
        self.cierre.stop();
        self.tuvo.set(false);
        p.set_elegido(0);
        self.pintar();
        p.set_programando(p.get_programado());
        monitores::mostrar(TITULO, true);
        self.antes.set(unsafe { GetForegroundWindow() } as isize);
        if con_teclado {
            unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
        }
        p.invoke_enfocar();
        p.set_abierto(true);
        let yo = self.clone();
        let ms = Duration::from_millis(80);
        self.vigia
            .start(slint::TimerMode::Repeated, ms, move || yo.vigilar());
    }

    /// Mientras esta abierto: un clic en otro lado lo cierra.
    fn vigilar(self: &Rc<Self>) {
        let activa = unsafe { GetForegroundWindow() } as isize;
        if activa == monitores::ventana(TITULO) {
            self.tuvo.set(true);
            return;
        }
        // Si Windows no le dio el teclado, alcanza con un clic afuera
        let clic = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
        let (x, y) = monitores::mouse();
        let w = self.panel.window();
        let (o, t) = (w.position(), w.size());
        let afuera =
            !(o.x..o.x + t.width as i32).contains(&x) || !(o.y..o.y + t.height as i32).contains(&y);
        if self.tuvo.get() || (clic && afuera) {
            self.cerrar();
        }
    }

    fn cerrar(self: &Rc<Self>) {
        self.vigia.stop();
        self.panel.set_abierto(false);
        unsafe {
            // Solo si todavia lo tiene el menu: si no, ya se eligio otra ventana
            if GetForegroundWindow() as isize == monitores::ventana(TITULO) {
                SetForegroundWindow(self.antes.get() as HWND);
            }
        }
        let ms = Duration::from_millis(380);
        self.cierre.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(TITULO, false)
        });
    }
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    barras: &[Barra],
) -> Result<slint::Weak<PanelSesion>, slint::PlatformError> {
    let panel = PanelSesion::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.show()?;
    let debil = panel.as_weak();
    let s = Rc::new(Sesion {
        panel,
        barras: barras.iter().map(|b| b.as_weak()).collect(),
        minutos: Cell::new(60),
        mons: mons.to_vec(),
        med: cfg.medidas,
        antes: Cell::new(0),
        tuvo: Cell::new(false),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
    });
    let yo = s.clone();
    s.panel.on_cerrar(move || yo.cerrar());
    let yo = s.clone();
    s.panel.on_accion(move |i| {
        // Un doble clic no lo pide dos veces
        if !yo.panel.get_abierto() {
            return;
        }
        yo.cerrar();
        let Some(&a) = ACCIONES.get(i as usize) else {
            return;
        };
        // Cuando el menu ya se fue
        slint::Timer::single_shot(Duration::from_millis(420), move || match a {
            Accion::Sistema(e) => sistema::energia(e),
            Accion::Inactividad => ui_inactividad::empezar(),
        });
    });
    let yo = s.clone();
    s.panel.on_elegir_minutos(move |m| {
        yo.minutos.set(m.into());
        yo.pintar();
    });
    let yo = s.clone();
    s.panel.on_paso(move |mas| {
        yo.minutos.set(apagado::paso(yo.minutos.get(), mas));
        yo.pintar();
    });
    let yo = s.clone();
    s.panel
        .on_programar(move || apagado::programar(yo.minutos.get()));
    s.panel.on_demorar(|| apagado::demorar(30));
    let yo = s.clone();
    s.panel.on_cancelar(move || {
        apagado::cancelar();
        yo.cerrar();
    });
    LA_SESION.set(Some(s));
    apagado::arrancar();
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja el menu como siempre, eligiendo la hora, programado y en el ultimo minuto:
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_la_sesion -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_sesion() {
        crate::pruebas::motor_de_dibujo();
        let casos = [(false, false), (true, false), (true, true), (true, true)];
        let paneles: Vec<_> = (casos.iter().enumerate())
            .map(|(i, (programando, programado))| {
                let p = PanelSesion::new().unwrap();
                p.set_programando(*programando);
                p.set_programado(*programado);
                p.set_urgente(i == 3);
                p.set_hora("23:45".into());
                p.set_falta(if i == 3 { "in 52 s" } else { "in 1 h 30 min" }.into());
                p.set_minutos(120);
                p.set_elegido(if i == 0 { 1 } else { 5 });
                p.set_animar(false);
                p.set_abierto(true);
                let w = p.window();
                w.set_position(slint::PhysicalPosition::new(-30000, -30000));
                w.set_size(slint::LogicalSize::new(ANCHO, ALTO + 50.0));
                p.show().unwrap();
                p
            })
            .collect();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            for (i, p) in paneles.iter().enumerate() {
                let f = p.window().take_snapshot().unwrap();
                if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                    let color = image::ColorType::Rgba8;
                    let ruta = format!("{c}/sesion-{i}.png");
                    image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    /// Mantener apretado Apagar (CAE-192), con el mouse y con el teclado. No apaga nada: solo anota lo que pediria.
    /// `cargo test mantener_apagar -- --ignored`
    #[test]
    #[ignore]
    fn mantener_apagar() {
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        crate::pruebas::motor_de_dibujo();
        let p = PanelSesion::new().unwrap();
        p.set_abierto(true);
        let pidio = Rc::new(RefCell::new(Vec::new()));
        let anota = pidio.clone();
        p.on_accion(move |i| anota.borrow_mut().push(i));
        let w = p.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(ANCHO, ALTO + 50.0));
        p.show().unwrap();
        let foto = |p: &PanelSesion, nombre: &str| {
            let f = p.window().take_snapshot().unwrap();
            if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                let color = image::ColorType::Rgba8;
                let ruta = format!("{c}/mantener-{nombre}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
        };
        let button = PointerEventButton::Left;
        let en = |y: f32| slint::LogicalPosition::new(ANCHO - 57.0, y);
        let (boton, otro) = (en(ALTO + 25.0 - 57.0), en(150.0));
        let baja = WindowEvent::PointerPressed {
            position: boton,
            button,
        };
        let suelta = WindowEvent::PointerReleased {
            position: boton,
            button,
        };
        let suelta_otro = WindowEvent::PointerReleased {
            position: otro,
            button,
        };
        let va = |position| WindowEvent::PointerMoved { position };
        let (abajo, enter): (slint::SharedString, slint::SharedString) =
            (Key::DownArrow.into(), Key::Return.into());
        let aprieta = |text: &slint::SharedString| WindowEvent::KeyPressed { text: text.clone() };
        let deja = |text: &slint::SharedString| WindowEvent::KeyReleased { text: text.clone() };
        // Lo que se hace, cuanto se espera despues, cuantas veces se pidio apagar hasta ahi y si se abrio lo otro
        let pasos = [
            ("nada", vec![], 700, 0, false),
            ("mouse", vec![va(boton)], 300, 0, false),
            ("a-medias", vec![baja.clone()], 300, 0, false),
            ("corto", vec![suelta.clone()], 300, 1, false),
            ("se-va", vec![baja.clone()], 200, 1, false),
            ("se-fue", vec![va(otro)], 600, 1, false),
            ("afuera", vec![suelta_otro, va(boton)], 200, 1, false),
        ];
        let mut pasos: std::collections::VecDeque<_> = pasos.into();
        pasos.extend([
            ("lleno", vec![baja], 700, 1, true),
            ("suelto", vec![suelta], 300, 1, true),
            ("cierra", vec![], 50, 1, false),
            ("tecla", vec![aprieta(&enter)], 200, 1, false),
            ("tecla-corta", vec![deja(&enter)], 100, 2, false),
            ("tecla-larga", vec![aprieta(&enter)], 700, 2, true),
            ("tecla-suelta", vec![deja(&enter)], 100, 2, true),
            ("otra-vez", vec![], 50, 2, false),
            (
                "cambia",
                vec![aprieta(&enter), aprieta(&abajo)],
                700,
                2,
                false,
            ),
            ("cambio", vec![deja(&enter)], 100, 2, false),
        ]);
        p.invoke_enfocar();
        type Paso = (&'static str, Vec<WindowEvent>, u64, usize, bool);
        type Mira = Rc<dyn Fn(&PanelSesion, &str, usize, bool)>;
        fn seguir(p: PanelSesion, mut pasos: std::collections::VecDeque<Paso>, mira: Mira) {
            let Some((nombre, eventos, ms, veces, abre)) = pasos.pop_front() else {
                return slint::quit_event_loop().unwrap();
            };
            if nombre == "cierra" || nombre == "otra-vez" {
                p.set_programando(false);
            }
            for e in eventos {
                p.window().dispatch_event(e);
            }
            slint::Timer::single_shot(Duration::from_millis(ms), move || {
                mira(&p, nombre, veces, abre);
                seguir(p, pasos, mira);
            });
        }
        let mira = move |p: &PanelSesion, nombre: &str, veces: usize, abre: bool| {
            foto(p, nombre);
            assert_eq!(*pidio.borrow(), vec![5; veces], "{nombre}");
            assert_eq!(p.get_programando(), abre, "{nombre}");
        };
        seguir(p, pasos, Rc::new(mira));
        slint::run_event_loop().unwrap();
    }
}
