//! La tarjeta de pendientes de las utilidades y los avisos de los que tienen hora (CAE-102).

use crate::idioma::frase;
use crate::pendientes::{self, Lista, Pendiente};
use crate::ui_avisos::{self, avisar, Tipo};
use crate::{config, ui_utilidades, PanelUtilidades, PendienteFila};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Sin tocar la PC tanto tiempo, puede que no haya nadie: se vuelve a avisar cuando vuelva.
const AUSENTE: u32 = 60_000;

struct Pendientes {
    panel: slint::Weak<PanelUtilidades>,
    lista: RefCell<Lista>,
    /// La hora de los botones rapidos. Si se escribe una, gana esa
    elegida: Cell<Option<i64>>,
    texto: RefCell<String>,
    /// Los que ya salieron sin nadie delante
    salidos: RefCell<Vec<u64>>,
    /// Solo mientras alguno espera su hora
    reloj: slint::Timer,
}

fn ahora() -> i64 {
    unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        pendientes::momento(
            t.wYear.into(),
            t.wMonth.into(),
            t.wDay.into(),
            t.wHour.into(),
            t.wMinute.into(),
        )
    }
}

fn hay_alguien() -> bool {
    unsafe {
        let mut l = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        GetLastInputInfo(&mut l) == 0 || GetTickCount().wrapping_sub(l.dwTime) < AUSENTE
    }
}

impl Pendientes {
    /// Despues de cada cambio. `bien`: si se pudo guardar.
    fn cambio(self: &Rc<Self>, bien: bool) {
        if !bien {
            let que = "It could not be saved on this PC";
            avisar("\u{e6b1}", "To-do", que, Tipo::Alerta);
        }
        self.pintar();
        if !self.lista.borrow().esperando() {
            return self.reloj.stop();
        }
        if !self.reloj.running() {
            let yo = self.clone();
            let ms = Duration::from_secs(5);
            self.reloj
                .start(slint::TimerMode::Repeated, ms, move || yo.mirar());
        }
    }

    fn pintar(&self) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        let ahora = ahora();
        let v = self.lista.borrow().ver();
        p.set_pendientes_faltan(v.iter().filter(|p| !p.hecho).count() as i32);
        p.set_pendientes_hechos(v.iter().filter(|p| p.hecho).count() as i32);
        let fila = |p: Pendiente| PendienteFila {
            id: p.id as i32,
            vencido: p.vencido(ahora),
            hora: p
                .hora
                .map(|h| pendientes::decir(h, ahora))
                .unwrap_or_default()
                .into(),
            texto: p.texto.into(),
            hecho: p.hecho,
        };
        let v: Vec<_> = v.into_iter().map(fila).collect();
        p.set_pendientes(ModelRc::new(VecModel::from(v)));
        // Despues: todavia puede estar armandose
        let ya = std::time::Duration::ZERO;
        slint::Timer::single_shot(ya, ui_utilidades::repasar_cabecera);
        self.pintar_hora();
    }

    /// La hora que va a tener lo que se esta escribiendo.
    fn pintar_hora(&self) {
        let ahora = ahora();
        let hora = pendientes::entender(&self.texto.borrow(), ahora).1;
        if let Some(p) = self.panel.upgrade() {
            let hora = hora.or(self.elegida.get());
            let dicha = hora
                .map(|h| pendientes::decir(h, ahora))
                .unwrap_or_default();
            p.set_pendiente_hora(dicha.into());
        }
    }

    fn anotar(self: &Rc<Self>, texto: &str) {
        let (texto, hora) = pendientes::entender(texto, ahora());
        let hora = hora.or(self.elegida.take());
        self.texto.borrow_mut().clear();
        let bien = self.lista.borrow_mut().anotar(&texto, hora);
        self.cambio(bien);
    }

    fn mirar(self: &Rc<Self>) {
        let mut v = self.lista.borrow().por_avisar(ahora());
        // Con todas las pantallas tapadas por un juego o un video no se veria: espera
        if v.is_empty() || !ui_avisos::se_ve() {
            return;
        }
        let alguien = hay_alguien();
        if !alguien {
            v.retain(|p| !self.salidos.borrow().contains(&p.id));
        }
        if v.is_empty() {
            return;
        }
        if let [uno] = &v[..] {
            let cuando = pendientes::decir(uno.hora.unwrap_or_default(), ahora());
            avisar("\u{e855}", &uno.texto, &cuando, Tipo::Pedido);
        } else {
            let textos: Vec<&str> = v.iter().map(|p| p.texto.as_str()).collect();
            let titulo = frase("{} reminders", &[&v.len()]);
            avisar("\u{e855}", &titulo, &textos.join(" · "), Tipo::Pedido);
        }
        let ids: Vec<u64> = v.iter().map(|p| p.id).collect();
        if alguien {
            let bien = self.lista.borrow_mut().avisados(&ids);
            self.cambio(bien);
        } else {
            self.salidos.borrow_mut().extend(ids);
            self.pintar();
        }
    }
}

thread_local! {
    static ELLOS: RefCell<Option<Rc<Pendientes>>> = const { RefCell::new(None) };
}

/// Al abrir el panel: "Today" pudo pasar a "Yesterday".
pub fn repasar() {
    if let Some(p) = ELLOS.with_borrow(|p| p.clone()) {
        p.pintar();
    }
}

/// El que sigue: que es y para cuando (vacio = sin hora). Es para la pantalla de inactividad (CAE-62).
pub fn proximo() -> Option<(String, String)> {
    let p = ELLOS.with_borrow(|p| p.clone())?;
    let v = p.lista.borrow().ver();
    let p = v.into_iter().find(|p| !p.hecho)?;
    let cuando = p.hora.map(|h| pendientes::decir(h, ahora()));
    Some((p.texto, cuando.unwrap_or_default()))
}

pub fn armar(panel: &PanelUtilidades) {
    let ruta = config::carpeta().join("ferraria-pendientes.json");
    let yo = Rc::new(Pendientes {
        panel: panel.as_weak(),
        lista: RefCell::new(Lista::abrir(&ruta)),
        elegida: Cell::new(None),
        texto: RefCell::default(),
        salidos: RefCell::default(),
        reloj: slint::Timer::default(),
    });
    let p = yo.clone();
    panel.on_pendiente_anotar(move |t| p.anotar(&t));
    let p = yo.clone();
    panel.on_pendiente_tildar(move |id| {
        let bien = p.lista.borrow_mut().tildar(id as u64);
        p.cambio(bien);
    });
    let p = yo.clone();
    panel.on_pendiente_borrar(move |id| {
        let bien = p.lista.borrow_mut().borrar(id as u64);
        p.cambio(bien);
    });
    let p = yo.clone();
    panel.on_pendientes_limpiar(move || {
        let bien = p.lista.borrow_mut().borrar_hechos();
        p.cambio(bien);
    });
    let p = yo.clone();
    panel.on_pendiente_escribe(move |t| {
        p.texto.replace(t.into());
        p.pintar_hora();
    });
    let p = yo.clone();
    panel.on_pendiente_rapida(move |cual| {
        p.elegida.set(match cual {
            0 => Some(ahora() + 15),
            1 => Some(ahora() + 60),
            2 => Some(pendientes::manana(ahora())),
            _ => None,
        });
        p.pintar_hora();
    });
    yo.cambio(true);
    ELLOS.set(Some(yo));
}
