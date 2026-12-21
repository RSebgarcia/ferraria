//! El panel de volumen, microfono y brillo (CAE-56), el "OSD" de Stellaria: sale del borde derecho al llevar
//! el mouse ahi o al cambiar el volumen, y se va solo. Hay uno, que va al monitor donde hace falta.

use crate::ajustes::{si, Opcion};
use crate::brillo::{self, Pedido};
use crate::config::Config;
use crate::monitores::{self, Monitor};
use crate::nocturna;
use crate::sistema::{self, Niveles, Orden};
use crate::PanelOsd;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

pub const TITULO: &str = "ferraria-osd";
/// Alto del panel en px logicos, y ancho con dos y con tres deslizadores (como en ui/panel-osd.slint).
const ALTO: f32 = 212.0;
/// Lo que suma el boton de la luz nocturna.
const NOCTURNA: f32 = 46.0;
const ANCHO: (f32, f32) = (112.0, 158.0);
/// Si salio solo, cuanto se queda.
const SOLO: Duration = Duration::from_millis(1600);

struct Osd {
    panel: PanelOsd,
    mons: Vec<Monitor>,
    borde: f32,
    radio: f32,
    /// En que monitor esta
    donde: Cell<usize>,
    brillos: RefCell<Vec<Option<i32>>>,
    a_brillo: RefCell<Option<Sender<Pedido>>>,
    niveles: RefCell<Option<Niveles>>,
    /// Salio por el mouse, o el mouse ya le paso por encima: se va apenas sale
    con_mouse: Cell<bool>,
    desde: Cell<Instant>,
    adentro: Cell<Instant>,
    vigia: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static EL_OSD: RefCell<Option<Rc<Osd>>> = const { RefCell::new(None) };
}

fn osd() -> Option<Rc<Osd>> {
    EL_OSD.with_borrow(|o| o.clone())
}

/// Lo abre en ese monitor. `mouse`: lo pidio el mouse desde el borde.
pub fn abrir(i: usize, mouse: bool) {
    if let Some(o) = osd() {
        o.abrir(i, mouse);
    }
}

/// Llegaron los niveles de sonido: los pinta y, si cambiaron, lo muestra.
pub fn niveles(n: &Niveles) {
    let Some(o) = osd() else { return };
    if o.niveles.borrow().as_ref() == Some(n) {
        return;
    }
    let p = &o.panel;
    let (v, mudo) = n.salida.as_ref().map_or((0, true), |s| (s.1, s.2));
    p.set_volumen(if mudo { 0 } else { v });
    p.set_mudo(mudo);
    p.set_volumen_icono(sistema::icono_volumen(v, mudo).into());
    let (v, mudo) = n.entrada.unwrap_or((0, true));
    p.set_microfono(if mudo { 0 } else { v });
    p.set_mic_mudo(mudo);

    // Mover solo el nivel del microfono no lo muestra: hay programas que lo ajustan todo el tiempo
    let firma = |n: &Niveles| (n.salida.clone(), n.entrada.map(|e| e.1));
    let antes = o.niveles.replace(Some(n.clone()));
    let otro = antes.is_some_and(|a| a.salida.is_some() && firma(&a) != firma(n));
    if otro && n.salida.is_some() && si(Opcion::AlCambiarVolumen) {
        if let Some(i) = monitores::cual(&o.mons, monitores::mouse()) {
            if !monitores::tapado(&o.mons[i]) {
                o.abrir(i, false);
            }
        }
    }
}

impl Osd {
    fn abrir(self: &Rc<Self>, i: usize, mouse: bool) {
        let ahora = Instant::now();
        let estaba = self.panel.get_abierto() && self.donde.get() == i;
        self.desde.set(ahora);
        self.adentro.set(ahora);
        if estaba {
            return;
        }
        self.donde.set(i);
        self.con_mouse.set(mouse);
        self.cierre.stop();
        self.acomodar();
        if mouse {
            // Se pudo cambiar con los botones del monitor
            if let Some(tx) = &*self.a_brillo.borrow() {
                let _ = tx.send(Pedido::Leer(i));
            }
        }
        monitores::mostrar(TITULO, true);
        self.panel.set_abierto(true);
        let yo = self.clone();
        self.vigia.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || yo.vigilar(),
        );
    }

    /// El tamano (con o sin brillo) y el lugar, pegado al marco.
    fn acomodar(&self) {
        let i = self.donde.get();
        let (p, m) = (&self.panel, self.mons[i]);
        let b = self.brillos.borrow()[i];
        p.set_con_brillo(b.is_some());
        if let Some(b) = b {
            p.set_brillo(b);
        }
        // Se pudo cambiar desde Windows
        let n = nocturna::leer();
        p.set_con_nocturna(n.is_some());
        p.set_nocturna(n == Some(true));
        let (ancho, alto) = self.tamano();
        let k = m.escala;
        let w = p.window();
        crate::tamano::medir(w, ancho, alto);
        w.set_position(slint::PhysicalPosition::new(
            m.x + m.ancho - ((self.borde + ancho) * k).round() as i32,
            m.y + ((m.alto as f32 - alto * k) / 2.0) as i32,
        ));
    }

    fn tamano(&self) -> (f32, f32) {
        let con = self.panel.get_con_brillo();
        let abajo = if self.panel.get_con_nocturna() {
            NOCTURNA
        } else {
            0.0
        };
        (
            if con { ANCHO.1 } else { ANCHO.0 },
            ALTO + abajo + 2.0 * self.radio,
        )
    }

    /// Cada 50 ms mientras esta abierto: se va como en Stellaria.
    fn vigilar(self: &Rc<Self>) {
        let (m, ahora) = (self.mons[self.donde.get()], Instant::now());
        let (x, y) = monitores::mouse();
        let (ancho, alto) = self.tamano();
        let k = m.escala;
        // Con el marco y un poco de aire alrededor
        let izquierda = m.x + m.ancho - ((self.borde + ancho + self.radio) * k) as i32;
        let encima = (izquierda..m.x + m.ancho).contains(&x)
            && (y - m.y - m.alto / 2).abs() as f32 <= alto * k / 2.0;
        // Arrastrando un deslizador se puede ir lejos
        let arrastra = self.con_mouse.get() && unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
        if encima || arrastra {
            self.adentro.set(ahora);
            self.con_mouse.set(true);
            return;
        }
        let se_va = if self.con_mouse.get() {
            ahora - self.adentro.get() > Duration::from_millis(150)
        } else {
            ahora - self.desde.get() > SOLO
        };
        if se_va || monitores::tapado(&m) {
            self.vigia.stop();
            self.panel.set_abierto(false);
            let ms = Duration::from_millis(380);
            self.cierre.start(slint::TimerMode::SingleShot, ms, || {
                monitores::mostrar(TITULO, false)
            });
        }
    }
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    tx: Sender<Orden>,
) -> Result<slint::Weak<PanelOsd>, slint::PlatformError> {
    let panel = PanelOsd::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.show()?;
    let debil = panel.as_weak();

    let t = tx.clone();
    panel.on_poner_volumen(move |v| {
        let _ = t.send(Orden::Poner(v));
    });
    panel.on_poner_microfono(move |v| {
        let _ = tx.send(Orden::PonerMicrofono(v));
    });
    panel.on_poner_brillo(|v| {
        let Some(o) = osd() else { return };
        let i = o.donde.get();
        o.brillos.borrow_mut()[i] = Some(v);
        o.panel.set_brillo(v);
        if let Some(tx) = &*o.a_brillo.borrow() {
            let _ = tx.send(Pedido::Poner(i, v));
        };
    });

    panel.on_cambiar_nocturna(|| {
        let Some(o) = osd() else { return };
        let v = !o.panel.get_nocturna();
        if nocturna::poner(v) {
            o.panel.set_nocturna(v);
        } else {
            eprintln!("luz nocturna: Windows no dejo cambiarla");
        }
    });

    let o = Rc::new(Osd {
        panel,
        mons: mons.to_vec(),
        borde: cfg.medidas.borde,
        radio: cfg.medidas.cajones,
        donde: Cell::new(0),
        brillos: RefCell::new(vec![None; mons.len()]),
        a_brillo: RefCell::default(),
        niveles: RefCell::default(),
        con_mouse: Cell::new(false),
        desde: Cell::new(Instant::now()),
        adentro: Cell::new(Instant::now()),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
    });
    EL_OSD.set(Some(o.clone()));
    let a_brillo = brillo::arrancar(mons.to_vec(), |i, v| {
        let _ = slint::invoke_from_event_loop(move || {
            let Some(o) = osd() else { return };
            let antes = std::mem::replace(&mut o.brillos.borrow_mut()[i], v);
            if antes != v && o.panel.get_abierto() && o.donde.get() == i {
                o.acomodar();
            }
        });
    });
    o.a_brillo.replace(Some(a_brillo));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja el panel afuera de la pantalla, en la carpeta FERRARIA_VOLCAR (CAE-106):
    /// `cargo test dibuja_el_osd -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_el_osd() {
        crate::pruebas::motor_de_dibujo();
        let casos = [(true, false), (true, true), (false, false)];
        let paneles = casos.map(|(brillo, prendida)| {
            let p = PanelOsd::new().unwrap();
            p.set_volumen(60);
            p.set_microfono(80);
            p.set_con_brillo(brillo);
            p.set_brillo(45);
            p.set_con_nocturna(true);
            p.set_nocturna(prendida);
            p.set_animar(false);
            p.set_abierto(true);
            let w = p.window();
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            let ancho = if brillo { ANCHO.1 } else { ANCHO.0 };
            w.set_size(slint::LogicalSize::new(ancho, ALTO + NOCTURNA + 50.0));
            p.show().unwrap();
            p
        });
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            for (i, p) in paneles.iter().enumerate() {
                let f = p.window().take_snapshot().unwrap();
                if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                    let color = image::ColorType::Rgba8;
                    let (an, al) = (f.width(), f.height());
                    image::save_buffer(format!("{c}/osd-{i}.png"), f.as_bytes(), an, al, color)
                        .unwrap();
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
