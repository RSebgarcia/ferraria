//! El menu de sesion (CAE-56): bloquear, suspender, cerrar sesion, reiniciar y apagar. Sale del borde derecho
//! con el boton de apagado de la barra o con Win+Alt+P. Es el unico panel que toma el teclado.

use crate::config::Config;
use crate::monitores::{self, Monitor};
use crate::sistema::{self, Energia};
use crate::PanelSesion;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, MOD_ALT, MOD_NOREPEAT, MOD_WIN, VK_LBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageW, SetForegroundWindow, MSG, WM_HOTKEY,
};

pub const TITULO: &str = "ferraria-sesion";
/// Medidas del panel en px logicos (como en ui/panel-sesion.slint).
const ANCHO: f32 = 120.0;
const ALTO: f32 = 504.0;

/// En el orden de los botones.
const ACCIONES: [Energia; 5] = [
    Energia::Bloquear,
    Energia::Suspender,
    Energia::CerrarSesion,
    Energia::Reiniciar,
    Energia::Apagar,
];

struct Sesion {
    panel: PanelSesion,
    mons: Vec<Monitor>,
    borde: f32,
    radio: f32,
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
    s.abrir(s.mons[i.unwrap_or(0)]);
}

impl Sesion {
    fn abrir(self: &Rc<Self>, m: Monitor) {
        let (p, k) = (&self.panel, m.escala);
        let alto = ALTO + 2.0 * self.radio;
        let w = p.window();
        w.set_size(slint::LogicalSize::new(ANCHO, alto));
        w.set_position(slint::PhysicalPosition::new(
            m.x + m.ancho - ((self.borde + ANCHO) * k).round() as i32,
            m.y + ((m.alto as f32 - alto * k) / 2.0) as i32,
        ));
        self.cierre.stop();
        self.tuvo.set(false);
        p.set_elegido(0);
        monitores::mostrar(TITULO, true);
        unsafe {
            self.antes.set(GetForegroundWindow() as isize);
            SetForegroundWindow(monitores::ventana(TITULO) as HWND);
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
) -> Result<slint::Weak<PanelSesion>, slint::PlatformError> {
    let panel = PanelSesion::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.show()?;
    let debil = panel.as_weak();
    let s = Rc::new(Sesion {
        panel,
        mons: mons.to_vec(),
        borde: cfg.medidas.borde,
        radio: cfg.medidas.cajones,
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
        slint::Timer::single_shot(Duration::from_millis(420), move || sistema::energia(a));
    });
    LA_SESION.set(Some(s));
    std::thread::spawn(escuchar_atajo);
    Ok(debil)
}

/// Win+Alt+P. Si lo tiene otro programa (Stellaria), se insiste hasta que lo suelte.
fn escuchar_atajo() {
    unsafe {
        let teclas = MOD_WIN | MOD_ALT | MOD_NOREPEAT;
        while RegisterHotKey(std::ptr::null_mut(), 1, teclas, b'P' as u32) == 0 {
            std::thread::sleep(Duration::from_secs(10));
        }
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            if m.message == WM_HOTKEY {
                let _ = slint::invoke_from_event_loop(|| alternar(None));
            }
        }
    }
}
