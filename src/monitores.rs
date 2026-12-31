//! Monitores y ubicacion de ventanas, directo con la API de Windows.
//! Slint no lista monitores ni sabe de "ventana de herramientas", asi que eso se hace aca.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::w;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow, GetPropW,
    GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, IsZoomed,
    SetLayeredWindowAttributes, SetPropW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WindowFromPoint, GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, HWND_BOTTOM, HWND_NOTOPMOST,
    HWND_TOPMOST, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, WINDOWPOS, WM_NCACTIVATE, WM_NCPAINT,
    WM_WINDOWPOSCHANGING, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_VISIBLE,
};

/// La marca de las ventanas que van siempre arriba: el estilo de Windows lo pueden perder.
const VA_ARRIBA: *const u16 = w!("FerrariaArriba");

/// Un monitor, en pixeles fisicos.
#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub ancho: i32,
    pub alto: i32,
    /// 1.0 = 96 ppp
    pub escala: f32,
}

unsafe extern "system" fn agregar(hm: HMONITOR, _: HDC, _: *mut RECT, datos: LPARAM) -> BOOL {
    let lista = &mut *(datos as *mut Vec<Monitor>);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(hm, &mut mi);
    let (mut dx, mut dy) = (96u32, 96u32);
    GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    let r = mi.rcMonitor;
    lista.push(Monitor {
        x: r.left,
        y: r.top,
        ancho: r.right - r.left,
        alto: r.bottom - r.top,
        escala: dx as f32 / 96.0,
    });
    1
}

/// Donde esta el mouse, en pixeles fisicos de todo el escritorio.
pub fn mouse() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// La ventana que recibiria un clic ahora (0 si ninguna).
pub fn bajo_el_mouse() -> isize {
    let (x, y) = mouse();
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) as isize }
}

/// En cual de esos monitores cae ese punto.
pub fn cual(mons: &[Monitor], (x, y): (i32, i32)) -> Option<usize> {
    mons.iter()
        .position(|m| (m.x..m.x + m.ancho).contains(&x) && (m.y..m.y + m.alto).contains(&y))
}

pub fn lista() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(agregar),
            &mut v as *mut Vec<Monitor> as LPARAM,
        );
    }
    v
}

/// Donde va una ventana respecto de las de los programas.
#[derive(Clone, Copy, PartialEq)]
pub enum Capa {
    /// Siempre arriba, pero un clic le da el teclado: queda abierta mientras se usa otra cosa (CAE-150).
    Escrita,
    /// Siempre arriba (la barra).
    Arriba,
    /// Siempre arriba, pero los clics la atraviesan (los avisos, CAE-55).
    Aire,
    /// Detras de todas las ventanas y sin atrapar clics (el marco).
    Fondo,
    /// Como la de cualquier programa: se puede escribir en ella y otra la puede tapar (los ajustes, CAE-60).
    Comun,
    /// Detras de todas las ventanas, como un widget del escritorio, pero se le hace clic y se escribe en ella (el
    /// Inicio de la agenda, CAE-90).
    Escritorio,
}

/// Busca la ventana por su titulo, la saca de la barra de tareas y la pone en su capa.
/// (La posicion y el tamano los pone Slint: si se los cambia desde aca, Slint los pisa.)
pub fn ubicar(titulo: &str, capa: Capa) -> bool {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), t.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        // Nunca toma el foco: tocar la barra o un panel no le saca el teclado a tu programa
        let mut ex = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
            | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize)
            & !(WS_EX_APPWINDOW as isize);
        if matches!(capa, Capa::Comun | Capa::Escritorio | Capa::Escrita) {
            ex &= !(WS_EX_NOACTIVATE as isize);
        }
        let pasan = matches!(capa, Capa::Aire | Capa::Fondo);
        if pasan {
            // Los clics la atraviesan (si no, tapa el clic derecho del escritorio) y nunca toma el foco
            ex |= (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
        }
        ShowWindow(hwnd, SW_HIDE);
        // El marco ocupa el monitor entero: sin esta marca, Windows lo toma por un programa en pantalla completa y
        // deja de mostrar notificaciones (CAE-117)
        SetPropW(hwnd, w!("NonRudeHWND"), hwnd);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowSubclass(hwnd, Some(sin_marco), 3, 0);
        if matches!(capa, Capa::Arriba | Capa::Aire) {
            SetPropW(hwnd, VA_ARRIBA, hwnd);
        }
        if matches!(capa, Capa::Fondo | Capa::Escritorio) {
            // Que nunca suba: cada vez que Windows la quiera mover en la pila, va al fondo
            SetWindowSubclass(hwnd, Some(siempre_al_fondo), 1, 0);
        }
        // Recien con la ventana visible se la manda a su capa: si se la muestra despues, Windows la sube.
        if pasan {
            // Una ventana "layered" no se ve hasta que se le da opacidad
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
        SetWindowPos(
            hwnd,
            match capa {
                Capa::Fondo | Capa::Escritorio => HWND_BOTTOM,
                Capa::Comun => HWND_NOTOPMOST,
                Capa::Arriba | Capa::Aire | Capa::Escrita => HWND_TOPMOST,
            },
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
    true
}

/// Si hay un juego o un video ocupando ese monitor entero, sin el marco (CAE-55, CAE-61).
pub fn tapado(m: &Monitor) -> bool {
    cubre(unsafe { GetForegroundWindow() } as isize, m) || crate::completa::tapado(m)
}

/// Si esa ventana ocupa el monitor entero. Maximizada no cuenta, aunque no haya bordes reservados (CAE-61); un
/// video puede seguir maximizado, pero pierde la barra de titulo.
pub fn cubre(h: isize, m: &Monitor) -> bool {
    unsafe {
        let h = h as HWND;
        let mut r: RECT = zeroed();
        if h.is_null() || GetWindowRect(h, &mut r) == 0 {
            return false;
        }
        // El escritorio tambien ocupa todo
        // Con 2 px de tolerancia: Edge deja un video en 1079 de 1080
        r.left <= m.x + 2
            && r.top <= m.y + 2
            && r.right >= m.x + m.ancho - 2
            && r.bottom >= m.y + m.alto - 2
            && !(IsZoomed(h) != 0
                && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION)
            && !["Progman", "WorkerW"].contains(&clase(h).as_str())
    }
}

/// Si la ventana activa es la Vista de tareas (o Alt+Tab, que es la misma).
pub fn en_vista_de_tareas() -> bool {
    let c = clase(unsafe { GetForegroundWindow() });
    ["XamlExplorerHostIslandWindow", "MultitaskingViewFrame"].contains(&c.as_str())
}

fn clase(h: HWND) -> String {
    let mut c = [0u16; 64];
    let n = unsafe { GetClassNameW(h, c.as_mut_ptr(), c.len() as i32) };
    String::from_utf16_lossy(&c[..n.max(0) as usize])
}

/// La ventana nuestra con ese titulo (0 si no esta).
pub fn ventana(titulo: &str) -> isize {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe { FindWindowW(null(), t.as_ptr()) as isize }
}

/// Muestra o esconde una ventana sin darle el foco (Slint la sigue dibujando igual).
pub fn mostrar(titulo: &str, visible: bool) {
    let t: Vec<u16> = titulo.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), t.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            if visible && hundida(hwnd) {
                al_frente(titulo);
            }
        }
    }
}

/// Si una de las que van siempre arriba quedo debajo de una ventana comun. No se sabe que las hunde, pero sin esto
/// quedan asi hasta reiniciar (CAE-126). Solo entonces se la sube: si no, cambiaria el orden entre las nuestras.
unsafe fn hundida(hwnd: HWND) -> bool {
    let va_arriba = |h| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
    if GetPropW(hwnd, VA_ARRIBA).is_null() && !va_arriba(hwnd) {
        return false;
    }
    // Con un tope: la pila puede cambiar mientras se la recorre
    let encima = std::iter::successors(Some(hwnd), |h| {
        Some(GetWindow(*h, GW_HWNDPREV)).filter(|h| !h.is_null())
    });
    (encima.skip(1).take(2000)).any(|h| IsWindowVisible(h) != 0 && !va_arriba(h))
}

/// La pone delante de las demas de su capa, sin darle el teclado.
pub fn al_frente(titulo: &str) {
    let f = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    unsafe { SetWindowPos(ventana(titulo) as HWND, HWND_TOPMOST, 0, 0, 0, 0, f) };
}

/// Deja una ventana de la capa Aire siempre justo debajo de otra: el marco pinta la franja de la barra y, arriba de
/// ella, la taparia (CAE-83).
pub fn debajo_de(titulo: &str, de: &str) {
    let (h, d) = (ventana(titulo) as HWND, ventana(de) as HWND);
    if h.is_null() || d.is_null() {
        return;
    }
    unsafe {
        SetWindowSubclass(h, Some(siempre_debajo), 2, d as usize);
        SetWindowPos(h, d, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
    }
}

/// A una ventana recortada, Windows le pinta encima su marco de antes cuando recibe un clic: dos franjas blancas a los
/// costados, y se pierden las curvas (CAE-171). Las nuestras no tienen marco: que no lo dibuje nunca.
unsafe extern "system" fn sin_marco(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    /// Los que usa Windows por dentro para dibujar el titulo y el borde
    const DIBUJA_TITULO: u32 = 0xAE;
    const DIBUJA_BORDE: u32 = 0xAF;
    match msg {
        WM_NCPAINT | DIBUJA_TITULO | DIBUJA_BORDE => 0,
        // Al activarse o dejar de estarlo, Windows lo pinta igual y directo sobre la ventana. A una que no se ve no le
        // dibuja nada: por ese instante dice que no se ve
        WM_NCACTIVATE => {
            let como = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let se_ve = como & WS_VISIBLE as isize != 0;
            if se_ve {
                SetWindowLongPtrW(hwnd, GWL_STYLE, como & !(WS_VISIBLE as isize));
            }
            let r = DefSubclassProc(hwnd, msg, wp, -1);
            if se_ve {
                let como = GetWindowLongPtrW(hwnd, GWL_STYLE);
                SetWindowLongPtrW(hwnd, GWL_STYLE, como | WS_VISIBLE as isize);
            }
            r
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn siempre_debajo(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    de: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        let pos = &mut *(lp as *mut WINDOWPOS);
        if pos.flags & SWP_NOZORDER == 0 {
            pos.hwndInsertAfter = de as HWND;
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// Ve cada cambio de posicion de la ventana del marco antes de que pase y la deja al fondo.
unsafe extern "system" fn siempre_al_fondo(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING {
        let pos = &mut *(lp as *mut WINDOWPOS);
        pos.hwndInsertAfter = HWND_BOTTOM;
        pos.flags &= !SWP_NOZORDER;
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::ComponentHandle;
    use std::time::Duration;

    /// Al activarse, la barra queda como estaba: Windows le pintaba su marco encima (CAE-175).
    #[test]
    #[ignore]
    fn el_marco_de_la_barra() {
        use windows_sys::Win32::Graphics::Gdi::{GetPixel, GetWindowDC, ReleaseDC};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SendMessageW, WM_CONTEXTMENU, WM_RBUTTONDOWN, WM_RBUTTONUP,
        };
        const NOMBRE: &str = "ferraria-prueba-barra";
        crate::pruebas::motor_de_dibujo();
        let p = crate::Barra::new().unwrap();
        p.set_nombre(NOMBRE.into());
        crate::tamano::medir(p.window(), 50.0, 900.0);
        let lejos = slint::PhysicalPosition::new(-30000, 100);
        p.window().set_position(lejos);
        p.show().unwrap();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            ubicar(NOMBRE, Capa::Arriba);
            slint::Timer::single_shot(Duration::from_millis(500), move || {
                let _viva = &p;
                let h = ventana(NOMBRE) as HWND;
                let mirar = || unsafe {
                    let dc = GetWindowDC(h);
                    let v = [1, 4, 25, 46].map(|x| GetPixel(dc, x, 500));
                    ReleaseDC(h, dc);
                    v
                };
                let antes = mirar();
                for (m, a) in [
                    (WM_RBUTTONDOWN, 2),
                    (WM_RBUTTONUP, 0),
                    (WM_CONTEXTMENU, h as usize),
                    (WM_NCACTIVATE, 1),
                    (WM_NCACTIVATE, 0),
                    (WM_NCPAINT, 1),
                ] {
                    unsafe { SendMessageW(h, m, a, 500 << 16 | 25) };
                    assert_eq!(antes, mirar(), "{m:#x}");
                }
                assert!(unsafe { IsWindowVisible(h) } != 0);
                slint::quit_event_loop().unwrap();
            });
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Hundida a la fuerza, al mostrarla vuelve adelante; si no estaba hundida, no cambia de lugar (CAE-126).
    #[test]
    #[ignore]
    fn vuelve_adelante() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_TOP, WS_POPUP,
        };
        const NOMBRES: [&str; 3] = [
            "ferraria-prueba-a",
            "ferraria-prueba-b",
            "ferraria-prueba-c",
        ];
        let nada = null_mut();
        let v = NOMBRES.map(|t| unsafe {
            let t: Vec<u16> = t.encode_utf16().chain(Some(0)).collect();
            let (clase, lejos) = (w!("Static"), -30000);
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                clase,
                t.as_ptr(),
                WS_POPUP,
                lejos,
                0,
                50,
                50,
                nada,
                nada,
                nada,
                null(),
            )
        });
        let [a, b, comun] = v;
        ubicar(NOMBRES[0], Capa::Arriba);
        ubicar(NOMBRES[1], Capa::Arriba);
        mostrar(NOMBRES[2], true);
        let encima = |x: HWND, y: HWND| unsafe {
            let mut h = GetWindow(y, GW_HWNDPREV);
            while !h.is_null() && h != x {
                h = GetWindow(h, GW_HWNDPREV);
            }
            h == x
        };
        assert!(encima(b, a) && encima(a, comun));
        // Mostrarla de nuevo no la pasa delante de la otra
        mostrar(NOMBRES[0], false);
        mostrar(NOMBRES[0], true);
        assert!(encima(b, a));
        let f = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        unsafe { SetWindowPos(comun, HWND_TOP, 0, 0, 0, 0, f) };
        mostrar(NOMBRES[0], false);
        unsafe { SetWindowPos(a, comun, 0, 0, 0, 0, f) };
        assert!(encima(comun, a), "no se pudo hundir");
        mostrar(NOMBRES[0], true);
        assert!(encima(a, comun) && !unsafe { hundida(a) });
        // Una comun se queda en su lugar
        assert!(!unsafe { hundida(comun) });
        v.iter().for_each(|h| unsafe {
            DestroyWindow(*h);
        });
    }
}
