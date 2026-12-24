//! El panel de la consola (CAE-184). Lo que hace las ordenes esta en `consola`; aca, donde se ve: anclada al borde,
//! como el lanzador agrandado, o suelta en una ventana comun. Es una sola: esta en un lugar o en el otro.

use crate::ajustes;
use crate::config::{Config, Medidas};
use crate::consola;
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::portapapeles;
use crate::ui_avisos::{avisar, Tipo};
use crate::ventanas;
use crate::{BloqueConsola, PanelConsola, TintaMini, VentanaConsola};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

pub const TITULO: &str = if cfg!(test) {
    "ferraria-consola-prueba"
} else {
    "ferraria-consola"
};
/// Lo que mide como mucho, en px logicos, y el aire que deja en el hueco del monitor.
const TAMANO: (f32, f32) = (940.0, 640.0);
const AIRE: (f32, f32) = (64.0, 60.0);

/// La ventana suelta (0 = no hay): la lee la barra desde su hilo.
static SUELTA: AtomicIsize = AtomicIsize::new(0);

pub fn suelta() -> isize {
    SUELTA.load(Ordering::Relaxed)
}

struct Terminal {
    panel: PanelConsola,
    ventana: RefCell<Option<VentanaConsola>>,
    mons: Vec<Monitor>,
    med: Medidas,
    /// Cuanto se agrandan los popups: la ventana suelta tambien (CAE-92)
    k: f32,
    bloques: Rc<VecModel<BloqueConsola>>,
    donde: Cell<Option<(Monitor, f32)>>,
    /// A quien se le devuelve el teclado
    antes: Cell<isize>,
    vuelta: Cell<u32>,
    /// Por donde va el historial
    anterior: Cell<Option<usize>>,
    /// Si en la mirada anterior era la ventana en uso
    en_uso: Cell<bool>,
    vigia: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static LA_TERMINAL: RefCell<Option<Rc<Terminal>>> = const { RefCell::new(None) };
}

fn la_terminal() -> Option<Rc<Terminal>> {
    LA_TERMINAL.with_borrow(|t| t.clone())
}

/// El lanzador, que media `alto`, pasa a ser la consola. Si esta suelta, viene al frente.
pub fn abrir(m: Monitor, escrito: &str, alto: f32, antes: isize) {
    if let Some(t) = la_terminal() {
        t.abrir(m, escrito, alto, antes);
    }
}

/// Si esta anclada y a la vista, la esconde. Lo que este andando sigue.
pub fn ocultar() -> bool {
    la_terminal().is_some_and(|t| t.ocultar(true))
}

/// Lo mismo en el panel y en la ventana.
macro_rules! conectar {
    ($w:expr, $t:expr) => {{
        let (w, t): (_, &Rc<Terminal>) = (&$w, $t);
        w.set_bloques(ModelRc::from(t.bloques.clone()));
        let yo = Rc::downgrade(t);
        w.on_ejecutar(move |o| con(&yo, |t| t.ejecutar(&o, false)));
        let yo = Rc::downgrade(t);
        w.on_aparte(move |o| con(&yo, |t| t.ejecutar(&o, true)));
        let yo = Rc::downgrade(t);
        w.on_recorrer(move |d| con(&yo, |t| t.recorrer(d)));
        w.on_parar(consola::parar);
        w.on_limpiar(consola::limpiar);
        let yo = Rc::downgrade(t);
        w.on_copiar(move |i| {
            let b = yo
                .upgrade()
                .and_then(|t| t.bloques.row_data(i.max(0) as usize));
            b.is_some_and(|b| portapapeles::copiar(&b.salida.replace('\n', "\r\n")))
        });
    }};
}

fn con(t: &std::rc::Weak<Terminal>, f: impl FnOnce(&Rc<Terminal>)) {
    if let Some(t) = t.upgrade() {
        f(&t);
    }
}

fn traer_al_frente(h: isize) {
    unsafe { SetForegroundWindow(h as HWND) };
    if ventanas::activa() != h {
        ventanas::activar(h);
    }
}

impl Terminal {
    fn abrir(self: &Rc<Self>, m: Monitor, escrito: &str, desde: f32, antes: isize) {
        if self.ventana.borrow().is_some() {
            let h = suelta();
            if unsafe { IsIconic(h as HWND) } != 0 {
                unsafe { ShowWindow(h as HWND, SW_RESTORE) };
            }
            traer_al_frente(h);
            self.enfocar();
            if !escrito.is_empty() {
                self.poner(escrito);
            }
            return;
        }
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
        self.poner(escrito);
        self.pintar();
        // Aparece de una, tapando al lanzador, y recien ahi crece
        let animar = p.get_animar();
        p.set_animar(false);
        p.set_crecido(false);
        p.set_abierto(true);
        monitores::mostrar(TITULO, true);
        traer_al_frente(monitores::ventana(TITULO));
        self.enfocar();
        p.invoke_al_final();
        self.vigilar();
        let debil = p.as_weak();
        slint::Timer::single_shot(Duration::from_millis(16), move || {
            if let Some(p) = debil.upgrade() {
                p.set_animar(animar);
                p.set_crecido(true);
            }
        });
    }

    fn poner(&self, t: &str) {
        self.anterior.set(None);
        self.escribir(t);
    }

    fn escribir(&self, t: &str) {
        match &*self.ventana.borrow() {
            Some(v) => v.invoke_poner(t.into()),
            None => self.panel.invoke_poner(t.into()),
        }
    }

    fn enfocar(&self) {
        match &*self.ventana.borrow() {
            Some(v) => v.invoke_enfocar(),
            None => self.panel.invoke_enfocar(),
        }
    }

    fn al_final(&self) {
        match &*self.ventana.borrow() {
            Some(v) => v.invoke_al_final(),
            None => self.panel.invoke_al_final(),
        }
    }

    /// Mientras se ve: trae lo nuevo y, al volver desde otra ventana, las teclas van a lo que se escribe.
    fn vigilar(self: &Rc<Self>) {
        let yo = Rc::downgrade(self);
        let ms = Duration::from_millis(80);
        self.vigia.start(slint::TimerMode::Repeated, ms, move || {
            con(&yo, |t| {
                if t.vuelta.get() != consola::vuelta() {
                    t.pintar();
                }
                t.tenir(false);
                let activa = ventanas::activa();
                let sola = suelta();
                let mia = if sola != 0 {
                    sola
                } else {
                    monitores::ventana(TITULO)
                };
                if t.en_uso.replace(activa == mia) || activa != mia {
                    // Al esconderse, el teclado vuelve a la ultima que se uso
                    let lanzador = monitores::ventana(crate::ui_lanzador::TITULO);
                    if activa != mia && activa != 0 && activa != lanzador {
                        t.antes.set(activa);
                    }
                    return;
                }
                let tiene = match &*t.ventana.borrow() {
                    Some(v) => v.get_con_teclado(),
                    None => t.panel.get_con_teclado(),
                };
                if !tiene {
                    t.enfocar();
                }
            })
        });
    }

    fn pintar(&self) {
        self.vuelta.set(consola::vuelta());
        let bloques = consola::ver().into_iter().map(|b| BloqueConsola {
            orden: b.orden.into(),
            salida: b.salida.into(),
            andando: b.andando,
        });
        let v: Vec<_> = bloques.collect();
        // Solo lo que cambio: volver a armar todo perderia lo que se este eligiendo
        for (i, b) in v.iter().enumerate() {
            match self.bloques.row_data(i) {
                Some(a) if a == *b => {}
                Some(_) => self.bloques.set_row_data(i, b.clone()),
                None => self.bloques.push(b.clone()),
            }
        }
        while self.bloques.row_count() > v.len() {
            self.bloques.remove(self.bloques.row_count() - 1);
        }
        let carpeta: slint::SharedString = consola::carpeta().into();
        self.panel.set_carpeta(carpeta.clone());
        if let Some(v) = &*self.ventana.borrow() {
            v.set_carpeta(carpeta);
        }
    }

    fn ejecutar(&self, orden: &str, aparte: bool) {
        let r = if aparte {
            consola::en_ventana(orden.trim())
        } else {
            consola::escribir(orden)
        };
        self.poner("");
        if let Err(e) = r {
            avisar(
                "\u{eb8e}",
                "The console did not open",
                &e.to_string(),
                Tipo::Alerta,
            );
        }
        self.pintar();
        self.al_final();
    }

    /// Lo que se escribio antes: -1 = mas viejo, 1 = mas nuevo.
    fn recorrer(&self, d: i32) {
        let h = consola::historial();
        let ahora = self.anterior.get().unwrap_or(h.len()).min(h.len());
        let i = if d < 0 {
            ahora.saturating_sub(1)
        } else {
            (ahora + 1).min(h.len())
        };
        self.anterior.set(Some(i));
        self.escribir(h.get(i).map_or("", String::as_str));
    }

    fn ocultar(&self, devolver: bool) -> bool {
        if !self.panel.get_abierto() {
            return false;
        }
        self.vigia.stop();
        self.en_uso.set(false);
        self.panel.set_abierto(false);
        if devolver && ventanas::activa() == monitores::ventana(TITULO) {
            unsafe { SetForegroundWindow(self.antes.get() as HWND) };
        }
        let ms = Duration::from_millis(380);
        self.cierre
            .start(slint::TimerMode::SingleShot, ms, move || {
                monitores::mostrar(TITULO, false)
            });
        true
    }

    /// Pasa del borde a una ventana propia, en el medio del mismo monitor.
    fn soltar(self: &Rc<Self>) -> Result<(), slint::PlatformError> {
        let Some((m, _)) = self.donde.get() else {
            return Ok(());
        };
        let v = VentanaConsola::new()?;
        conectar!(v, self);
        let yo = Rc::downgrade(self);
        v.on_cambiar(move || {
            let yo = yo.clone();
            // Despues del clic: la ventana que lo recibio se va
            slint::Timer::single_shot(Duration::ZERO, move || con(&yo, |t| t.anclar()));
        });
        let w = v.as_weak();
        v.on_ocultar(move || {
            if let Some(v) = w.upgrade() {
                v.invoke_poner("".into());
            }
        });
        let yo = Rc::downgrade(self);
        v.window().on_close_requested(move || {
            let yo = yo.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                con(&yo, |t| {
                    t.sacar_la_ventana();
                    t.vigia.stop();
                    // Como cualquier terminal: al cerrarla no queda nada andando
                    consola::cerrar();
                    consola::limpiar();
                })
            });
            slint::CloseRequestResponse::KeepWindowShown
        });
        let (ancho, alto) = (940.0 * m.escala, 600.0 * m.escala);
        v.window().set_position(slint::PhysicalPosition::new(
            m.x + (m.ancho - ancho as i32) / 2,
            m.y + (m.alto - alto as i32) / 2,
        ));
        *self.ventana.borrow_mut() = Some(v);
        self.tenir(true);
        self.pintar();
        self.ocultar(false);
        if let Some(v) = &*self.ventana.borrow() {
            v.show()?;
        }
        self.presentar(20);
        Ok(())
    }

    /// Windows la crea recien en la vuelta siguiente.
    fn presentar(self: &Rc<Self>, intentos: u32) {
        let yo = Rc::downgrade(self);
        slint::Timer::single_shot(Duration::from_millis(20), move || {
            con(&yo, |t| {
                let h = match &*t.ventana.borrow() {
                    Some(v) => (v.window()).with_winit_window(|w| u64::from(w.id()) as isize),
                    None => return,
                };
                let Some(h) = h else {
                    if intentos > 0 {
                        t.presentar(intentos - 1);
                    }
                    return;
                };
                SUELTA.store(h, Ordering::Relaxed);
                if let Some(v) = &*t.ventana.borrow() {
                    crate::tamano::vestir(v.window(), t.k, false);
                    crate::ui_ayuda::conectar(&v.as_weak());
                }
                t.tenir(true);
                traer_al_frente(h);
                t.enfocar();
                t.al_final();
                t.vigilar();
            })
        });
    }

    fn sacar_la_ventana(&self) {
        SUELTA.store(0, Ordering::Relaxed);
        self.en_uso.set(false);
        if let Some(v) = self.ventana.take() {
            let _ = v.hide();
        }
    }

    fn anclar(self: &Rc<Self>) {
        // Vuelve al borde del monitor donde estaba la ventana
        let medio = (self.ventana.borrow().as_ref()).map(|v| {
            let (p, t) = (v.window().position(), v.window().size());
            (p.x + t.width as i32 / 2, p.y + t.height as i32 / 2)
        });
        let otro = medio.and_then(|x| {
            let i = monitores::cual(&self.mons, x)?;
            self.mons.get(i).copied()
        });
        self.sacar_la_ventana();
        let Some((m, desde)) = self.donde.get() else {
            return;
        };
        let m = otro.unwrap_or(m);
        self.abrir(m, "", desde, self.antes.get());
    }

    /// La ventana suelta nace despues: toma los colores del panel, que los recibe con todos los demas.
    fn tenir(&self, siempre: bool) {
        let Some(v) = &*self.ventana.borrow() else {
            return;
        };
        let (a, b) = (self.panel.global::<TintaMini>(), v.global::<TintaMini>());
        let igual = a.get_superficie() == b.get_superficie()
            && a.get_primario() == b.get_primario()
            && a.get_contenedor() == b.get_contenedor();
        if igual && !siempre {
            return;
        }
        b.set_superficie(a.get_superficie());
        b.set_contenedor(a.get_contenedor());
        b.set_contenedor_alto(a.get_contenedor_alto());
        b.set_primario(a.get_primario());
        b.set_sobre_primario(a.get_sobre_primario());
        b.set_texto(a.get_texto());
        b.set_texto_suave(a.get_texto_suave());
        b.set_contorno(a.get_contorno());
        let h = suelta();
        if h == 0 {
            return;
        }
        // La barra de titulo, del mismo color
        let c = |c: slint::Color| u32::from_le_bytes([c.red(), c.green(), c.blue(), 0]);
        for (cual, v) in [
            (DWMWA_CAPTION_COLOR, c(a.get_superficie())),
            (DWMWA_TEXT_COLOR, c(a.get_texto())),
        ] {
            unsafe { DwmSetWindowAttribute(h as HWND, cual as u32, (&v as *const u32).cast(), 4) };
        }
    }
}

fn nueva(mons: &[Monitor], med: Medidas, k: f32) -> Result<Rc<Terminal>, slint::PlatformError> {
    let panel = PanelConsola::new()?;
    panel.set_titulo(TITULO.into());
    panel.set_radio(med.cajones);
    let t = Rc::new(Terminal {
        panel,
        ventana: RefCell::default(),
        mons: mons.to_vec(),
        med,
        k,
        bloques: Rc::default(),
        donde: Cell::new(None),
        antes: Cell::new(0),
        vuelta: Cell::new(0),
        anterior: Cell::new(None),
        en_uso: Cell::new(false),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
    });
    conectar!(t.panel, &t);
    let yo = Rc::downgrade(&t);
    t.panel.on_ocultar(move || {
        con(&yo, |t| {
            t.ocultar(true);
        })
    });
    let yo = Rc::downgrade(&t);
    t.panel.on_cambiar(move || {
        con(&yo, |t| {
            if let Err(e) = t.soltar() {
                t.sacar_la_ventana();
                avisar(
                    "\u{eb8e}",
                    "The console did not open",
                    &e.to_string(),
                    Tipo::Alerta,
                );
            }
        })
    });
    Ok(t)
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    k: f32,
) -> Result<slint::Weak<PanelConsola>, slint::PlatformError> {
    let t = nueva(mons, cfg.medidas, k)?;
    t.panel.show()?;
    let debil = t.panel.as_weak();
    LA_TERMINAL.set(Some(t));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Paso = Box<dyn Fn(&Rc<Terminal>)>;

    /// La abre de verdad, fuera de la pantalla, anclada y suelta:
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_la_consola -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_consola() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let k = std::env::var("ESCALA").map_or(1.0, |k| k.parse().unwrap());
        let m = Monitor {
            x: -30000,
            ..monitores::lista()[0]
        };
        let t = nueva(&[m], crate::config::interna().medidas, k).unwrap();
        t.panel.show().unwrap();
        let guardar = move |n: &str, w: &slint::Window| {
            let f = w.take_snapshot().unwrap();
            let ruta = format!("{carpeta}/consola-{n}.png");
            let color = image::ColorType::Rgba8;
            image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
        };
        let guardar = Rc::new(guardar);
        let pasos: Vec<(u64, Paso)> = vec![
            (500, Box::new(move |t| t.abrir(m, "", 574.0, 0))),
            (1500, {
                let g = guardar.clone();
                Box::new(move |t| g("vacia", t.panel.window()))
            }),
            (
                1600,
                Box::new(|t| t.ejecutar("cd /d C:\\Windows\\Media", false)),
            ),
            (2200, Box::new(|t| t.ejecutar("dir *.mid", false))),
            (3000, Box::new(|t| t.ejecutar("ping -t 127.0.0.1", false))),
            (5500, {
                let g = guardar.clone();
                Box::new(move |t| {
                    t.recorrer(-1);
                    g("anclada", t.panel.window())
                })
            }),
            (5600, Box::new(|t| t.soltar().unwrap())),
            (7000, {
                let g = guardar.clone();
                Box::new(move |t| {
                    assert!(suelta() != 0 && !t.panel.get_abierto());
                    g("suelta", t.ventana.borrow().as_ref().unwrap().window())
                })
            }),
            (
                7100,
                Box::new(|_| {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{
                        SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
                    };
                    let f = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER;
                    unsafe {
                        SetWindowPos(suelta() as HWND, std::ptr::null_mut(), 0, 0, 620, 420, f)
                    };
                }),
            ),
            (7900, {
                let g = guardar.clone();
                Box::new(move |t| g("chica", t.ventana.borrow().as_ref().unwrap().window()))
            }),
            (8000, Box::new(|t| t.anclar())),
            (9000, {
                let g = guardar.clone();
                Box::new(move |t| {
                    assert!(suelta() == 0 && t.panel.get_abierto());
                    g("de-vuelta", t.panel.window());
                    assert!(t.ocultar(false));
                    // Escondida, lo que anda sigue
                    assert!(consola::andando());
                    consola::cerrar();
                    slint::quit_event_loop().unwrap();
                })
            }),
        ];
        for (ms, f) in pasos {
            let t = t.clone();
            slint::Timer::single_shot(Duration::from_millis(ms), move || f(&t));
        }
        slint::run_event_loop_until_quit().unwrap();
    }
}
