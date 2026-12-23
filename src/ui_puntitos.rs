//! YouTube sin bordes (CAE-168): la ventana sigue siendo la de Edge, con su sesion, pero se ve solo la pagina. Lo que
//! hacian el titulo y sus botones lo hacen tres puntitos que aparecen al acercar el mouse al borde de arriba.
//!
//! El recorte es de Windows (SetWindowRgn) y Edge lo pierde cuando cambia de tamano: se lo mira varias veces por
//! segundo mientras la ventana esta abierta. Con un video a pantalla completa se lo saca.

use crate::monitores::{self, Monitor};
use crate::{ajustes, ventanas, PanelPuntitos};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::time::Duration;
use windows_sys::w;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMNCRP_USEWINDOWSTYLE,
    DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE,
    DWMWA_NCRENDERING_POLICY, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DEFAULT, DWMWCP_DONOTROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateRectRgn, CreateRoundRectRgn, GetMonitorInfoW, GetWindowRgnBox, MonitorFromWindow,
    SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowLongPtrW, GetWindowRect, IsHungAppWindow, IsWindowVisible,
    SetWindowPos, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, WS_EX_TOPMOST,
};

/// En las pruebas, otro: se la busca por el titulo y encontraria la de la Ferraria abierta.
pub const TITULO: &str = if cfg!(test) {
    "ferraria-puntitos-prueba"
} else {
    "ferraria-puntitos"
};
/// Medidas en px logicos; las mismas que ui/panel-puntitos.slint.
const TAMANO: (f32, f32) = (168.0, 66.0);
/// Lo que mide el titulo de Edge, si la ventana no dice donde empieza la pagina.
const FRANJA: f32 = 34.0;
/// Que tan cerca del borde de arriba tiene que estar el mouse, y cuanto hacia los costados del medio.
const CERCA: (f32, f32) = (150.0, 30.0);
const CURVA: f32 = 12.0;

/// La ventana sin bordes; 0 = ninguna.
static LA: AtomicIsize = AtomicIsize::new(0);
/// Se la esta recortando.
static RECORTANDO: AtomicBool = AtomicBool::new(false);

type Caja = (i32, i32, i32, i32);

fn caja(h: isize) -> Option<Caja> {
    // SAFETY: solo lee; si la ventana ya no existe, falla.
    unsafe {
        let mut r: RECT = zeroed();
        (GetWindowRect(h as HWND, &mut r) != 0).then_some((r.left, r.top, r.right, r.bottom))
    }
}

/// Cual de las cajas de adentro es la pagina: entra en la ventana y la ocupa casi toda. Las que Edge tiene guardadas
/// quedan afuera de la pantalla.
fn la_pagina(r: Caja, adentro: &[Caja], escala: f32) -> Caja {
    let (ancho, alto) = (r.2 - r.0, r.3 - r.1);
    let sirve = |c: &&Caja| {
        c.0 >= r.0
            && c.1 >= r.1
            && c.2 <= r.2
            && c.3 <= r.3
            && (c.2 - c.0) * 10 >= ancho * 8
            && (c.3 - c.1) * 10 >= alto * 6
    };
    let borde = (7.0 * escala).round() as i32;
    let franja = (FRANJA * escala).round() as i32;
    let sola = (r.0 + borde, r.1 + franja, r.2 - borde, r.3 - borde);
    adentro.iter().find(sirve).copied().unwrap_or(sola)
}

/// La ventana y su pagina, en pixeles del escritorio.
fn medidas(h: isize, escala: f32) -> Option<(Caja, Caja)> {
    let r = caja(h)?;
    let mut v = Vec::new();
    let mut hija = std::ptr::null_mut();
    loop {
        // SAFETY: solo busca; con una ventana que ya no existe no encuentra nada.
        unsafe {
            hija = FindWindowExW(
                h as HWND,
                hija,
                w!("Chrome_RenderWidgetHostHWND"),
                std::ptr::null(),
            );
            if hija.is_null() {
                break;
            }
            if IsWindowVisible(hija) != 0 {
                v.extend(caja(hija as isize));
            }
        }
    }
    Some((r, la_pagina(r, &v, escala)))
}

/// Un video a pantalla completa: la pagina llega hasta arriba de la ventana.
fn completa((r, p): (Caja, Caja), escala: f32) -> bool {
    p.1 - r.1 < (10.0 * escala) as i32
}

fn monitor(h: isize) -> Monitor {
    let mons = monitores::lista();
    let i = ventanas::centro(h).and_then(|c| monitores::cual(&mons, c));
    i.and_then(|i| mons.get(i).copied())
        .or(mons.first().copied())
        .unwrap_or(Monitor {
            x: 0,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        })
}

/// La pagina, medida desde la esquina de la ventana; None = sin recorte.
fn recorte(m: (Caja, Caja), escala: f32) -> Option<Caja> {
    let (r, p) = m;
    (!completa(m, escala)).then_some((p.0 - r.0, p.1 - r.1, p.2 - r.0, p.3 - r.1))
}

/// El fondo que Edge le pide a Windows para su titulo, para devolverselo.
static FONDO: AtomicI32 = AtomicI32::new(0);

/// Windows dibuja el marco y el fondo del titulo aparte de la ventana: recortada, quedaba una franja en su lugar.
/// La sombra tambien, y es la de la ventana entera: se va al pedirle que no le redondee las esquinas.
fn con_marco(h: isize, con: bool) {
    let poner = |cual: i32, v: u32| {
        // SAFETY: lee un numero de 4 bytes; con una ventana que ya no existe, falla.
        unsafe { DwmSetWindowAttribute(h as HWND, cual as u32, (&v as *const u32).cast(), 4) };
    };
    if con {
        poner(DWMWA_NCRENDERING_POLICY, DWMNCRP_USEWINDOWSTYLE as u32);
        poner(DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT);
        poner(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT as u32);
        poner(
            DWMWA_SYSTEMBACKDROP_TYPE,
            FONDO.load(Ordering::Relaxed) as u32,
        );
        return;
    }
    let mut antes = DWMSBT_NONE;
    // SAFETY: escribe un numero de 4 bytes.
    let r = unsafe {
        let a = (&mut antes as *mut i32).cast();
        DwmGetWindowAttribute(h as HWND, DWMWA_SYSTEMBACKDROP_TYPE as u32, a, 4)
    };
    if r == 0 && antes != DWMSBT_NONE {
        FONDO.store(antes, Ordering::Relaxed);
    }
    poner(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE as u32);
    poner(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    poner(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32);
    poner(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED as u32);
}

/// Espera a Edge: va en un hilo aparte.
fn recortar(h: isize, c: Option<Caja>, escala: f32) {
    // SAFETY: con una ventana ajena; si ya no existe, falla. Windows se queda con la region.
    unsafe {
        if IsHungAppWindow(h as HWND) != 0 {
            return;
        }
        if c.is_some() {
            con_marco(h, false);
        }
        let region = match c {
            Some(c) => {
                let d = (2.0 * CURVA * escala).round() as i32;
                // La de Windows deja afuera el ultimo pixel
                CreateRoundRectRgn(c.0, c.1, c.2 + 1, c.3 + 1, d, d)
            }
            None => std::ptr::null_mut(),
        };
        SetWindowRgn(h as HWND, region, 1);
    }
}

/// Si el recorte que tiene es ese.
fn esta(h: isize, c: Option<Caja>) -> bool {
    // SAFETY: solo lee.
    let tiene = unsafe {
        let mut r: RECT = zeroed();
        (GetWindowRgnBox(h as HWND, &mut r) != 0).then_some((r.left, r.top, r.right, r.bottom))
    };
    match (tiene, c) {
        (None, None) => true,
        // Sin el marco de Windows, Edge a veces se pone el suyo, del tamano de la ventana
        (Some(a), None) => caja(h).is_none_or(|r| a == (0, 0, r.2 - r.0, r.3 - r.1)),
        (Some(a), Some(b)) => [a.0 - b.0, a.1 - b.1, a.2 - b.2, a.3 - b.3]
            .iter()
            .all(|d| d.abs() <= 1),
        _ => false,
    }
}

/// Le saca el borde a la ventana de YouTube, si asi se eligio en los ajustes. Desde cualquier hilo.
pub fn sacar_borde(h: isize) {
    if ajustes::agenda().sin_bordes && LA.swap(h, Ordering::Relaxed) != h {
        let _ = slint::invoke_from_event_loop(arrancar);
    }
}

/// Lo que sobra alrededor de la pagina, si esa es la ventana sin bordes: para ponerla en un lugar cuenta la pagina.
pub fn sobra(h: isize) -> Option<Caja> {
    if h == 0 || LA.load(Ordering::Relaxed) != h {
        return None;
    }
    let k = monitor(h).escala;
    let (r, p) = medidas(h, k)?;
    Some((p.0 - r.0, p.1 - r.1, r.2 - p.2, r.3 - p.3))
}

struct Puntitos {
    panel: PanelPuntitos,
    reloj: slint::Timer,
    /// Se ven, y con el menu
    visible: Cell<Option<bool>>,
    /// Mientras se la lleva: donde estaban el mouse y la ventana
    mano: Cell<Option<((i32, i32), Caja)>>,
    /// Como estaba antes de agrandarla
    antes: Cell<Option<Caja>>,
}

thread_local! {
    static LOS: RefCell<Option<std::rc::Rc<Puntitos>>> = const { RefCell::new(None) };
}

fn arrancar() {
    let Some(p) = LOS.with_borrow(|p| p.clone()) else {
        return;
    };
    p.antes.set(None);
    // Una que quedo recortada de antes no se vuelve a recortar, y le puede faltar algo de esto
    let h = LA.load(Ordering::Relaxed);
    std::thread::spawn(move || con_marco(h, false));
    let yo = p.clone();
    p.reloj.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(80),
        move || yo.mirar(),
    );
}

impl Puntitos {
    fn mirar(&self) {
        let h = LA.load(Ordering::Relaxed);
        let queda = ajustes::agenda().sin_bordes;
        if h == 0 || !ventanas::existe(h) || !queda {
            if h != 0 && !queda {
                std::thread::spawn(move || {
                    recortar(h, None, 1.0);
                    con_marco(h, true);
                });
            }
            LA.store(0, Ordering::Relaxed);
            self.mano.set(None);
            self.ver(None);
            self.reloj.stop();
            return;
        }
        if ventanas::minimizada(h) {
            return self.ver(None);
        }
        let k = monitor(h).escala;
        let Some(m) = medidas(h, k) else { return };
        let c = recorte(m, k);
        if !esta(h, c) && !RECORTANDO.swap(true, Ordering::Relaxed) {
            std::thread::spawn(move || {
                recortar(h, c, k);
                RECORTANDO.store(false, Ordering::Relaxed);
            });
        }
        if self.mano.get().is_some() {
            return;
        }
        if c.is_none() {
            return self.ver(None);
        }
        // Donde van: arriba al medio de la pagina
        let (_, p) = m;
        // Su tamano puede no ser el del monitor: se elige en los ajustes (CAE-92)
        let suyo = self.panel.window().scale_factor();
        let (ancho, alto) = ((TAMANO.0 * suyo) as i32, (TAMANO.1 * suyo) as i32);
        let (x, y) = ((p.0 + p.2 - ancho) / 2, p.1);
        let (mx, my) = mouse();
        let mia = monitores::ventana(TITULO);
        let encima = bajo(mouse());
        let en_ellos = self.visible.get().is_some()
            && (x..x + ancho).contains(&mx)
            && (y..y + alto).contains(&my)
            && [h, mia].contains(&encima);
        let cerca = cerca((mx, my), p, k) && [h, mia].contains(&encima);
        self.ver(match (en_ellos, cerca) {
            // El menu baja al tocarlos con el mouse y queda mientras siga encima
            (true, _) => Some(encima == mia || self.visible.get() == Some(true)),
            (_, true) => Some(false),
            _ => None,
        });
        if self.visible.get().is_some() {
            let w = self.panel.window();
            w.set_position(slint::PhysicalPosition::new(x, y));
            // SAFETY: solo lee.
            let ex = unsafe { GetWindowLongPtrW(h as HWND, GWL_EXSTYLE) } as u32;
            self.panel.set_fija(ex & WS_EX_TOPMOST != 0);
            self.panel.set_grande(self.antes.get().is_some());
        }
    }

    fn ver(&self, como: Option<bool>) {
        if self.visible.replace(como) == como {
            return;
        }
        self.panel.set_menu(como == Some(true));
        if let Some(menu) = como {
            // Sin el menu, lo de abajo sigue siendo de YouTube
            let k = self.panel.window().scale_factor();
            let px = |v: f32| (v * k).round() as i32;
            // SAFETY: es una ventana nuestra; Windows se queda con la region.
            unsafe {
                let r = match menu {
                    true => CreateRectRgn(0, 0, px(TAMANO.0), px(TAMANO.1)),
                    false => CreateRectRgn(px(58.0), 0, px(110.0), px(22.0)),
                };
                SetWindowRgn(monitores::ventana(TITULO) as HWND, r, 1);
            }
            monitores::al_frente(TITULO);
        }
        monitores::mostrar(TITULO, como.is_some());
    }

    fn tomar(&self) {
        let h = LA.load(Ordering::Relaxed);
        self.mano.set(caja(h).map(|r| (mouse(), r)));
    }

    fn llevar(&self) {
        let (h, Some((de, r))) = (LA.load(Ordering::Relaxed), self.mano.get()) else {
            return;
        };
        let a = mouse();
        let (x, y) = (r.0 + a.0 - de.0, r.1 + a.1 - de.1);
        poner(h, (x, y, 0, 0), SWP_NOSIZE);
        // Los puntitos van con ella
        let k = monitor(h).escala;
        if let Some((r, p)) = medidas(h, k) {
            let ancho = (TAMANO.0 * self.panel.window().scale_factor()) as i32;
            let x = x + p.0 - r.0 + (p.2 - p.0 - ancho) / 2;
            let w = self.panel.window();
            w.set_position(slint::PhysicalPosition::new(x, y + p.1 - r.1));
        }
    }

    fn hacer(&self, que: &str) {
        let h = LA.load(Ordering::Relaxed);
        match que {
            "minimizar" => ventanas::minimizar(h),
            "cerrar" => ventanas::cerrar(h),
            "fijar" => {
                let capa = match self.panel.get_fija() {
                    true => HWND_NOTOPMOST,
                    false => HWND_TOPMOST,
                };
                let f = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS;
                // SAFETY: con una ventana ajena; si ya no existe, falla sin mas.
                unsafe { SetWindowPos(h as HWND, capa, 0, 0, 0, 0, f) };
                // Los puntitos tienen que seguir adelante de ella
                slint::Timer::single_shot(Duration::from_millis(120), || {
                    monitores::al_frente(TITULO)
                });
            }
            _ => self.agrandar(h),
        }
    }

    /// Que la pagina ocupe todo lo libre del monitor; otra vez, como estaba. No se la maximiza: ahi el borde recortado
    /// dejaria un hueco arriba.
    fn agrandar(&self, h: isize) {
        if let Some(r) = self.antes.take() {
            return poner(h, r, 0);
        }
        let k = monitor(h).escala;
        let Some((r, p)) = medidas(h, k) else { return };
        // SAFETY: solo lee en `m`, que dice su tamano.
        let t = unsafe {
            let mut m: MONITORINFO = zeroed();
            m.cbSize = size_of::<MONITORINFO>() as u32;
            let mon = MonitorFromWindow(h as HWND, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(mon, &mut m) == 0 {
                return;
            }
            m.rcWork
        };
        self.antes.set(Some(r));
        let nueva = (
            t.left - (p.0 - r.0),
            t.top - (p.1 - r.1),
            t.right + (r.2 - p.2),
            t.bottom + (r.3 - p.3),
        );
        poner(h, nueva, 0);
    }
}

/// Si el mouse esta contra el borde de arriba de la pagina, por el medio.
fn cerca((x, y): (i32, i32), p: Caja, escala: f32) -> bool {
    let medio = (p.0 + p.2) / 2;
    let (a, b) = ((CERCA.0 * escala) as i32, (CERCA.1 * escala) as i32);
    (x - medio).abs() <= a && (p.1..p.1 + b).contains(&y)
}

fn poner(h: isize, c: Caja, mas: u32) {
    let f = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS | mas;
    let nada = std::ptr::null_mut();
    // SAFETY: con una ventana ajena; si ya no existe, falla sin mas.
    unsafe { SetWindowPos(h as HWND, nada, c.0, c.1, c.2 - c.0, c.3 - c.1, f) };
}

pub fn armar() -> Result<slint::Weak<PanelPuntitos>, slint::PlatformError> {
    let panel = PanelPuntitos::new()?;
    panel.set_nombre(TITULO.into());
    let debil = panel.as_weak();
    let p = std::rc::Rc::new(Puntitos {
        panel,
        reloj: slint::Timer::default(),
        visible: Cell::new(None),
        mano: Cell::new(None),
        antes: Cell::new(None),
    });
    let yo = p.clone();
    p.panel.on_tomar(move || yo.tomar());
    let yo = p.clone();
    p.panel.on_llevar(move || yo.llevar());
    let yo = p.clone();
    p.panel.on_soltar(move || yo.mano.set(None));
    let yo = p.clone();
    p.panel.on_hacer(move |q| yo.hacer(&q));
    p.panel.show()?;
    LOS.set(Some(p));
    Ok(debil)
}

#[cfg(not(test))]
fn mouse() -> (i32, i32) {
    monitores::mouse()
}

#[cfg(not(test))]
fn bajo(_: (i32, i32)) -> isize {
    monitores::bajo_el_mouse()
}

/// En la prueba con Edge, uno de mentira: el lugar lo dice el archivo FERRARIA_MOUSE, si esta. No usa el de quien esta en la PC.
#[cfg(test)]
fn mouse() -> (i32, i32) {
    let lee = || {
        let t = std::fs::read_to_string(std::env::var("FERRARIA_MOUSE").ok()?).ok()?;
        let (x, y) = t.trim().split_once(' ')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    };
    lee().unwrap_or_else(monitores::mouse)
}

#[cfg(test)]
fn bajo((x, y): (i32, i32)) -> isize {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
    // SAFETY: solo lee.
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) as isize }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encuentra_la_pagina() {
        let r = (100, 100, 1214, 760);
        // Lo que Edge tiene guardado queda lejos; una caja chica es otra cosa
        let v = [
            (-11877, 7, -10950, 928),
            (300, 200, 500, 300),
            (107, 133, 1207, 753),
        ];
        assert_eq!(la_pagina(r, &v, 1.0), v[2]);
        // Sin ninguna, lo que mide el borde de Edge
        assert_eq!(la_pagina(r, &[], 1.0), (107, 134, 1207, 753));
        assert_eq!(la_pagina(r, &[], 1.5).1, 151);
    }

    #[test]
    fn a_pantalla_completa_no_se_recorta() {
        let r = (0, 0, 1920, 1080);
        assert_eq!(recorte((r, r), 1.0), None);
        assert_eq!(
            recorte((r, (7, 33, 1913, 1073)), 1.0),
            Some((7, 33, 1913, 1073))
        );
    }

    #[test]
    fn aparecen_contra_el_borde() {
        let p = (100, 100, 1200, 700);
        assert!(cerca((650, 100), p, 1.0) && cerca((520, 125), p, 1.0));
        // En el buscador de YouTube, mas abajo o afuera, no
        assert!(!cerca((650, 140), p, 1.0) && !cerca((650, 99), p, 1.0));
        assert!(!cerca((300, 105), p, 1.0));
    }

    /// Con una ventana de Edge de verdad, la de FERRARIA_VENTANA, hasta que se la cierre.
    #[test]
    #[ignore]
    fn con_una_de_verdad() {
        crate::pruebas::motor_de_dibujo();
        let h: isize = std::env::var("FERRARIA_VENTANA").unwrap().parse().unwrap();
        ajustes::agenda_de_prueba(|a| a.sin_bordes = true);
        let _p = armar().unwrap();
        let reloj = slint::Timer::default();
        slint::Timer::single_shot(Duration::from_millis(500), move || {
            monitores::ubicar(TITULO, monitores::Capa::Arriba);
            monitores::mostrar(TITULO, false);
            sacar_borde(h);
        });
        let fin = std::time::Instant::now() + Duration::from_secs(45);
        reloj.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(300),
            move || {
                if !ventanas::existe(h) || std::time::Instant::now() > fin {
                    slint::quit_event_loop().unwrap();
                }
            },
        );
        slint::run_event_loop_until_quit().unwrap();
        assert!(!ventanas::existe(h), "la X no la cerro");
    }

    /// Los dibuja con y sin el menu, en la carpeta FERRARIA_VOLCAR.
    #[test]
    #[ignore]
    fn dibuja_los_puntitos() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let v: Vec<_> = [(false, false), (true, false), (true, true)]
            .into_iter()
            .map(|(menu, fija)| {
                let p = PanelPuntitos::new().unwrap();
                p.set_menu(menu);
                p.set_fija(fija);
                p.set_grande(fija);
                p.window()
                    .set_position(slint::PhysicalPosition::new(-30000, 200));
                p.show().unwrap();
                p
            })
            .collect();
        slint::Timer::single_shot(Duration::from_millis(800), move || {
            for (i, p) in v.iter().enumerate() {
                let b = p.window().take_snapshot().unwrap();
                let r = format!("{carpeta}/puntitos-{i}.png");
                image::save_buffer(
                    r,
                    b.as_bytes(),
                    b.width(),
                    b.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
