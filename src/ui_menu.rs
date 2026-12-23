//! El menu de los iconos de la bandeja (CAE-116): un cajon que sale de la barra con lo que ofrece el programa
//! (lo trae `menu_nativo`) y la opcion de ocultar el icono. Los submenus se abren en el mismo cajon.

use crate::bandeja::{Accion, Icono};
use crate::config::Config;
use crate::idioma::tr;
use crate::menu_nativo::{self, Menu, Opcion};
use crate::monitores::{self, Monitor};
use crate::ui_tareas::Lugar;
use crate::{apps, estado, sistema, steam, ui_bandeja, Barra, FilaMenu, PanelMenu};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};

pub const TITULO: &str = "ferraria-menu";
/// Medidas en px logicos, las mismas que ui/panel-menu.slint.
const ANCHO: f32 = 272.0;
const CABECERA: f32 = 46.0;
const FILA: f32 = 34.0;
const LINEA: f32 = 9.0;
const PIE: f32 = 10.0;

/// Lo que hace cada renglon.
#[derive(Clone, Copy)]
enum Hacer {
    Nada,
    /// El renglon de ese lugar en el menu del programa
    Suyo(usize),
    Abrir,
    AbrirSuMenu,
    Ocultar,
}

struct MenuBandeja {
    panel: PanelMenu,
    lugares: Vec<Lugar>,
    tx: RefCell<Option<UnboundedSender<Accion>>>,
    icono: RefCell<Option<Icono>>,
    lugar: Cell<usize>,
    y: Cell<f32>,
    /// None = el programa dibuja el suyo
    suyo: RefCell<Option<Vec<Opcion>>>,
    /// Los submenus en los que se entro
    camino: RefCell<Vec<usize>>,
    filas: RefCell<Vec<Hacer>>,
    /// Los iconos que dibujan su menu: no se prueba cada vez
    propios: RefCell<HashSet<String>>,
    /// Cual apertura es: lo que llega de una vieja no cuenta
    serie: Cell<u32>,
    vigia: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static EL_MENU: RefCell<Option<Rc<MenuBandeja>>> = const { RefCell::new(None) };
}

fn el_menu() -> Option<Rc<MenuBandeja>> {
    EL_MENU.with_borrow(|m| m.clone())
}

/// Desde otro hilo: hace algo con el menu si sigue siendo esa apertura.
fn si_sigue(serie: u32, f: impl FnOnce(&Rc<MenuBandeja>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(m) = el_menu().filter(|m| m.serie.get() == serie) {
            f(&m);
        }
    });
}

/// Abre el menu de ese icono al lado de la barra `i`; `y`: donde esta, a lo largo (en px de la barra).
pub fn abrir(i: usize, y: f32, icono: Icono, tx: &UnboundedSender<Accion>) {
    let Some(m) = el_menu() else { return };
    m.cerrar();
    let serie = m.serie.get() + 1;
    m.serie.set(serie);
    m.lugar.set(i);
    m.y.set(y);
    *m.tx.borrow_mut() = Some(tx.clone());
    let (pid, id, clave) = (icono.pid(), icono.id.clone(), icono.clave.clone());
    let propio = icono.de_windows().is_some() || m.propios.borrow().contains(&clave);
    *m.icono.borrow_mut() = Some(icono);
    if let Some(v) = pid.and_then(steam::menu) {
        return m.mostrar(Some(v));
    }
    let Some(pid) = pid.filter(|_| !propio) else {
        return m.mostrar(None);
    };
    let tx = tx.clone();
    menu_nativo::pedir(
        pid,
        move || drop(tx.send(Accion::ClicDerecho(id))),
        move |menu| {
            si_sigue(serie, move |m| match menu {
                Menu::Suyo(v) => m.mostrar(Some(v)),
                Menu::Propio => {
                    estado::cambiar(|e| e.bandeja_propios.push(clave.clone()));
                    m.propios.borrow_mut().insert(clave);
                    m.mostrar(None);
                }
            })
        },
    );
}

impl MenuBandeja {
    fn mostrar(self: &Rc<Self>, suyo: Option<Vec<Opcion>>) {
        *self.suyo.borrow_mut() = suyo;
        self.camino.borrow_mut().clear();
        self.pintar();
        self.cierre.stop();
        // Lo apretado hasta ahora no cuenta como un clic afuera
        tocado();
        monitores::mostrar(TITULO, true);
        self.panel.set_abierto(true);
        let yo = self.clone();
        let ms = Duration::from_millis(40);
        self.vigia
            .start(slint::TimerMode::Repeated, ms, move || yo.vigilar());
    }

    /// No tiene el teclado: un clic en otro lado o Escape lo cierran.
    fn vigilar(self: &Rc<Self>) {
        let (clic, escape) = tocado();
        if escape || (clic && monitores::bajo_el_mouse() != monitores::ventana(TITULO)) {
            self.cerrar();
        }
    }

    fn cerrar(self: &Rc<Self>) {
        self.vigia.stop();
        if !self.panel.get_abierto() {
            return;
        }
        self.panel.set_abierto(false);
        let ms = Duration::from_millis(380);
        self.cierre.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(TITULO, false)
        });
    }

    fn pintar(&self) {
        let (p, icono) = (&self.panel, self.icono.borrow());
        let Some(icono) = icono.as_ref() else { return };
        let suyo = self.suyo.borrow();
        let camino = self.camino.borrow();
        let mut filas: Vec<(FilaMenu, Hacer)> = Vec::new();
        let mut titulo = icono.nombre.clone();
        if let Some(mut lista) = suyo.as_ref() {
            for &i in camino.iter() {
                titulo = lista[i].texto.clone();
                lista = &lista[i].hijos;
            }
            let suyas = lista.iter().enumerate();
            filas.extend(suyas.map(|(i, o)| (del_programa(o), Hacer::Suyo(i))));
        } else {
            filas.push((nuestra("\u{e89e}", tr("Open")), Hacer::Abrir)); // open_in_new
            if icono.de_windows().is_none() {
                let f = nuestra("\u{e5d2}", tr("Open app menu")); // menu
                filas.push((f, Hacer::AbrirSuMenu));
            }
        }
        if camino.is_empty() {
            let linea = FilaMenu {
                linea: true,
                ..Default::default()
            };
            filas.push((linea, Hacer::Nada));
            let f = nuestra("\u{e8f5}", tr("Hide from the bar")); // visibility_off
            filas.push((f, Hacer::Ocultar));
        }
        let alto: f32 = filas
            .iter()
            .map(|(f, _)| if f.linea { LINEA } else { FILA })
            .sum();
        p.set_adentro(!camino.is_empty());
        p.set_titulo(titulo.into());
        p.set_icono(apps::para(icono.imagen.clone(), 20.0, p.window()));
        p.set_largo(alto);
        let (f, h): (Vec<_>, Vec<_>) = filas.into_iter().unzip();
        p.set_filas(ModelRc::new(VecModel::from(f)));
        p.invoke_arriba();
        *self.filas.borrow_mut() = h;
        if let Some(l) = self.lugares.get(self.lugar.get()) {
            l.poner(p.window(), ANCHO, CABECERA + alto + PIE, self.y.get());
        }
    }

    fn elegir(self: &Rc<Self>, fila: usize) {
        let hacer = self.filas.borrow().get(fila).copied();
        let icono = self.icono.borrow().clone();
        let (Some(hacer), Some(icono)) = (hacer, icono) else {
            return;
        };
        let mandar = |a: Accion| {
            if let Some(tx) = &*self.tx.borrow() {
                let _ = tx.send(a);
            }
        };
        match hacer {
            Hacer::Nada => return,
            Hacer::Suyo(i) => {
                let mut camino = self.camino.borrow().clone();
                camino.push(i);
                if self.tiene_hijos(&camino) {
                    *self.camino.borrow_mut() = camino;
                    return self.pintar();
                }
                let textos =
                    (self.suyo.borrow().as_ref()).and_then(|v| menu_nativo::recorrer(v, &camino));
                let tx = self.tx.borrow().clone();
                let abre = (self.suyo.borrow().as_ref())
                    .and_then(|v| v.get(i).filter(|_| camino.len() == 1))
                    .map(|o| o.abre.clone())
                    .unwrap_or_default();
                if !abre.is_empty() {
                    sistema::abrir(&abre);
                } else if let (Some(textos), Some(tx), Some(pid)) = (textos, tx, icono.pid()) {
                    let clic = move || drop(tx.send(Accion::ClicDerecho(icono.id)));
                    menu_nativo::elegir(pid, clic, camino, textos);
                }
            }
            Hacer::Abrir => match icono.de_windows() {
                Some(uri) => sistema::abrir(uri),
                None => mandar(Accion::ClicIzquierdo(icono.id)),
            },
            Hacer::AbrirSuMenu => mandar(Accion::ClicDerecho(icono.id)),
            Hacer::Ocultar => ui_bandeja::ocultar(&icono.clave, true),
        }
        self.cerrar();
    }

    fn tiene_hijos(&self, camino: &[usize]) -> bool {
        let suyo = self.suyo.borrow();
        let Some(v) = suyo.as_ref() else { return false };
        let fin = camino
            .iter()
            .try_fold(v, |v, &i| v.get(i).map(|o| &o.hijos));
        fin.is_some_and(|v| !v.is_empty())
    }
}

fn nuestra(icono: &str, texto: &str) -> FilaMenu {
    FilaMenu {
        icono: icono.into(),
        texto: texto.into(),
        activa: true,
        ..Default::default()
    }
}

fn del_programa(o: &Opcion) -> FilaMenu {
    let icono = match (o.tildada, o.redonda) {
        (false, _) => "",
        (_, true) => "\u{e061}", // fiber_manual_record
        _ => "\u{e5ca}",         // check
    };
    FilaMenu {
        icono: icono.into(),
        texto: o.texto.clone().into(),
        atajo: o.atajo.clone().into(),
        linea: o.linea,
        activa: !o.apagada,
        submenu: !o.hijos.is_empty(),
    }
}

/// Si desde la ultima vez se apreto algun boton del mouse, y Escape.
fn tocado() -> (bool, bool) {
    // El bit de abajo dice si se apreto desde la ultima pregunta: un clic corto no se pierde
    let t = |v: u16| unsafe { GetAsyncKeyState(v as i32) } != 0;
    let (a, b, c) = (t(VK_LBUTTON), t(VK_RBUTTON), t(VK_MBUTTON));
    (a || b || c, t(VK_ESCAPE))
}

pub fn armar(
    barras: &[Barra],
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelMenu>, slint::PlatformError> {
    let panel = PanelMenu::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.set_lado(cfg.medidas.lado as i32);
    panel.show()?;
    let debil = panel.as_weak();
    let m = Rc::new(MenuBandeja {
        panel,
        lugares: (mons.iter().zip(barras))
            .map(|(m, b)| Lugar::nuevo(*m, cfg, b))
            .collect(),
        tx: RefCell::default(),
        icono: RefCell::default(),
        lugar: Cell::new(0),
        y: Cell::new(0.0),
        suyo: RefCell::default(),
        camino: RefCell::default(),
        filas: RefCell::default(),
        propios: RefCell::new(estado::leer().bandeja_propios.into_iter().collect()),
        serie: Cell::new(0),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
    });
    let yo = m.clone();
    m.panel.on_elegir(move |i| yo.elegir(i as usize));
    let yo = m.clone();
    m.panel.on_volver(move || {
        yo.camino.borrow_mut().pop();
        yo.pintar();
    });
    EL_MENU.set(Some(m));
    Ok(debil)
}
