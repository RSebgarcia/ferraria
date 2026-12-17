//! El menu de un icono de la bandeja, tomado del programa (CAE-116): se le manda el clic derecho, se esconde su menu
//! antes de que se vea, se lo lee y despues se le pasa lo elegido. Windows no deja pedirlo sin abrirlo.
//!
//! Solo se puede con el menu comun de Windows (clase #32768). Los que dibujan el suyo (Steam, ShareX, Claude) y los
//! que corren con mas permisos (GlazeWM) quedan como `Menu::Propio`.

use crate::{apps, ventanas};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_RIGHT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetAncestor, GetClassNameW, GetMenuItemCount, GetMenuItemInfoW,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PeekMessageW,
    PostMessageW, SendMessageTimeoutW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, GA_ROOT, GWL_EXSTYLE, HMENU, LWA_ALPHA, MENUITEMINFOW,
    MFS_CHECKED, MFS_DISABLED, MFT_RADIOCHECK, MFT_SEPARATOR, MIIM_FTYPE, MIIM_STATE, MIIM_STRING,
    MIIM_SUBMENU, MSG, OBJID_WINDOW, PM_REMOVE, SMTO_ABORTIFHUNG, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_KEYDOWN, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

/// Mensajes de la ventana de un menu; Windows los usa pero no los nombra en sus cabeceras.
const MN_GETHMENU: u32 = 0x01E1;
const MN_SELECTITEM: u32 = 0x01E5;
/// Cuanto se espera a que el programa conteste el clic.
const ESPERA: Duration = Duration::from_millis(700);

/// Un renglon del menu. Estan todos, tambien las lineas: el lugar en la lista es el que entiende el programa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opcion {
    pub texto: String,
    /// El atajo de teclado que muestra al costado
    pub atajo: String,
    pub linea: bool,
    pub apagada: bool,
    pub tildada: bool,
    /// Es de elegir una entre varias: lleva un punto y no una tilde
    pub redonda: bool,
    pub hijos: Vec<Opcion>,
    /// Una direccion que hace lo mismo (Steam): se abre en vez de elegirlo en el menu del programa
    pub abre: String,
}

pub enum Menu {
    Suyo(Vec<Opcion>),
    /// No se puede leer, o no tiene
    Propio,
}

#[derive(Default)]
struct Visto {
    /// Los menus que se fueron abriendo, ya escondidos (false = no se dejo)
    menus: Vec<(HWND, bool)>,
    otras: Vec<HWND>,
    pid: u32,
}

thread_local! {
    static VISTO: RefCell<Visto> = RefCell::default();
}

fn proceso(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid
}

fn visible(h: HWND) -> bool {
    unsafe { IsWindowVisible(h) != 0 }
}

fn clase(h: HWND) -> String {
    let mut c = [0u16; 64];
    let n = unsafe { GetClassNameW(h, c.as_mut_ptr(), c.len() as i32) };
    String::from_utf16_lossy(&c[..n.max(0) as usize])
}

/// Transparente, sin clics y fuera de la pantalla.
fn esconder(h: HWND) -> bool {
    let f = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) | (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        let a = SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        let b = SetWindowPos(h, null_mut(), -32000, -32000, 0, 0, f);
        a != 0 && b != 0
    }
}

/// Al crearse la ventana del menu, antes de mostrarse, y otra vez al mostrarse: ahi Windows la pone en su lugar.
unsafe extern "system" fn aparecio(
    _: HWINEVENTHOOK,
    que: u32,
    h: HWND,
    objeto: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if objeto != OBJID_WINDOW || h.is_null() {
        return;
    }
    let menu = clase(h) == "#32768";
    VISTO.with_borrow_mut(|v| {
        if menu && proceso(h) == v.pid {
            let pudo = esconder(h);
            match v.menus.iter_mut().find(|m| m.0 == h) {
                Some(m) => m.1 = pudo,
                None => v.menus.push((h, pudo)),
            }
        } else if !menu && que == EVENT_OBJECT_SHOW && GetAncestor(h, GA_ROOT) == h {
            v.otras.push(h);
        }
    });
}

/// Deja pasar ese tiempo atendiendo los avisos de Windows.
fn atender(t: Duration) {
    let fin = Instant::now() + t;
    loop {
        unsafe {
            let mut m: MSG = zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
        }
        if Instant::now() >= fin {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// "&Abrir\tCtrl+A" -> ("Abrir", "Ctrl+A"). El & subraya una letra; "&&" es un & de verdad.
fn separar(t: &str) -> (String, String) {
    let (texto, atajo) = t.split_once('\t').unwrap_or((t, ""));
    let texto = texto.replace("&&", "\u{1}").replace('&', "");
    (
        texto.replace('\u{1}', "&").trim().into(),
        atajo.trim().into(),
    )
}

/// None = algo no se puede leer (lo dibuja el programa, o arma el submenu recien al abrirlo).
fn leer(m: HMENU, nivel: usize) -> Option<Vec<Opcion>> {
    let cuantas = unsafe { GetMenuItemCount(m) };
    if cuantas <= 0 || nivel > 4 {
        return None;
    }
    (0..cuantas as u32).map(|i| renglon(m, i, nivel)).collect()
}

fn renglon(m: HMENU, i: u32, nivel: usize) -> Option<Opcion> {
    let mut t = [0u16; 260];
    let mut x: MENUITEMINFOW = unsafe { zeroed() };
    x.cbSize = size_of::<MENUITEMINFOW>() as u32;
    x.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU;
    x.dwTypeData = t.as_mut_ptr();
    x.cch = t.len() as u32;
    if unsafe { GetMenuItemInfoW(m, i, 1, &mut x) } == 0 {
        return None;
    }
    if x.fType & MFT_SEPARATOR != 0 {
        return Some(Opcion {
            linea: true,
            ..Default::default()
        });
    }
    let largo = t.iter().position(|&c| c == 0).unwrap_or(t.len());
    let (texto, atajo) = separar(&String::from_utf16_lossy(&t[..largo]));
    if texto.is_empty() {
        return None;
    }
    let hijos = if x.hSubMenu.is_null() {
        Vec::new()
    } else {
        leer(x.hSubMenu, nivel + 1)?
    };
    Some(Opcion {
        texto,
        atajo,
        linea: false,
        apagada: x.fState & MFS_DISABLED != 0,
        tildada: x.fState & MFS_CHECKED != 0,
        redonda: x.fType & MFT_RADIOCHECK != 0,
        hijos,
        abre: String::new(),
    })
}

fn preguntar(h: HWND, que: u32, w: usize) -> usize {
    let mut r = 0;
    unsafe { SendMessageTimeoutW(h, que, w, 0, SMTO_ABORTIFHUNG, 300, &mut r) };
    r
}

fn teclear(h: HWND, tecla: u16) {
    unsafe { PostMessageW(h, WM_KEYDOWN, tecla as usize, 0) };
}

/// Se para en cada renglon del camino: los del medio abren su submenu y el ultimo se elige.
fn marcar(raiz: HWND, camino: &[usize]) -> bool {
    let mut h = raiz;
    for (n, &i) in camino.iter().enumerate() {
        preguntar(h, MN_SELECTITEM, i);
        if n + 1 == camino.len() {
            teclear(h, VK_RETURN);
            return true;
        }
        let antes = VISTO.with_borrow(|v| v.menus.len());
        teclear(h, VK_RIGHT);
        let fin = Instant::now() + Duration::from_millis(600);
        h = loop {
            atender(Duration::from_millis(10));
            match VISTO.with_borrow(|v| v.menus.get(antes).map(|m| m.0)) {
                Some(x) if visible(x) => break x,
                _ if Instant::now() > fin => return false,
                _ => {}
            }
        };
    }
    false
}

fn soltar(raiz: HWND) {
    for _ in 0..5 {
        if !visible(raiz) {
            return;
        }
        teclear(raiz, VK_ESCAPE);
        atender(Duration::from_millis(60));
    }
}

/// Si esa ventana es el menu que dibuja el programa: suya, o de otro .exe de su carpeta (Steam), y de un tamano
/// que no es el de un globito.
fn es_su_menu(h: HWND, pid: u32, carpeta: Option<&Path>) -> bool {
    let mut r: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    if !visible(h) || r.right - r.left < 80 || r.bottom - r.top < 60 {
        return false;
    }
    let suyo = proceso(h);
    let de_la_carpeta =
        |c: &Path| apps::ruta_del_proceso(suyo).is_some_and(|ruta| Path::new(&ruta).starts_with(c));
    suyo == pid || carpeta.is_some_and(de_la_carpeta)
}

/// Lee el menu del programa `pid`, que se abre con `clic`, y lo cierra. El nuestro se muestra despues: con los dos
/// abiertos, el primer clic en el nuestro le cierra el suyo.
pub fn pedir(
    pid: u32,
    clic: impl FnOnce() + Send + 'static,
    listo: impl FnOnce(Menu) + Send + 'static,
) {
    std::thread::spawn(move || {
        con_su_menu(pid, clic, |abierto| match abierto {
            Some((raiz, opciones)) => {
                listo(Menu::Suyo(opciones));
                soltar(raiz);
                true
            }
            None => {
                listo(Menu::Propio);
                true
            }
        });
    });
}

/// Vuelve a abrir el menu, sin que se vea, y elige ese renglon. `textos` es lo que decia cada uno del camino: si
/// cambio mientras tanto no se elige nada, antes que elegir otra cosa.
pub fn elegir(
    pid: u32,
    clic: impl FnOnce() + Send + 'static,
    camino: Vec<usize>,
    textos: Vec<String>,
) {
    std::thread::spawn(move || {
        con_su_menu(pid, clic, |abierto| {
            let Some((raiz, opciones)) = abierto else {
                return true;
            };
            if recorrer(&opciones, &camino) == Some(textos) && marcar(raiz, &camino) {
                // Que llegue a cerrarse mientras todavia se lo esconde. El programa se queda con el teclado: lo
                // elegido puede abrir una ventana
                atender(Duration::from_millis(200));
                return false;
            }
            soltar(raiz);
            true
        });
    });
}

/// Lo que dice cada renglon del camino.
pub fn recorrer(opciones: &[Opcion], camino: &[usize]) -> Option<Vec<String>> {
    let mut v = opciones;
    (camino.iter())
        .map(|&i| {
            let o = v.get(i)?;
            v = &o.hijos;
            Some(o.texto.clone())
        })
        .collect()
}

/// Abre el menu escondido y se lo da a `f` ya leido (None = no se puede). Va en su hilo: si el aviso de que
/// aparecio llega tarde, el menu se llega a ver. `f` contesta si hay que devolver el teclado a donde estaba.
fn con_su_menu(pid: u32, clic: impl FnOnce(), f: impl FnOnce(Option<(HWND, Vec<Opcion>)>) -> bool) {
    VISTO.with_borrow_mut(|v| v.pid = pid);
    let gancho = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_SHOW,
            null_mut(),
            Some(aparecio),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    let antes = ventanas::activa();
    clic();
    let raiz = esperar(pid);
    // El que no se deja esconder o dibuja el suyo se cierra al devolver el teclado
    let quedo_a_la_vista = raiz == Err(true);
    let abierto = raiz.ok().and_then(|raiz| {
        let v = leer(preguntar(raiz, MN_GETHMENU, 0) as HMENU, 0);
        if v.is_none() {
            soltar(raiz);
        }
        Some((raiz, v?))
    });
    if quedo_a_la_vista && antes != 0 {
        ventanas::activar(antes);
    }
    // Solo si lo tiene el programa: si no, ya se eligio otra ventana
    if f(abierto) && antes != 0 && proceso(ventanas::activa() as HWND) == pid {
        ventanas::activar(antes);
    }
    unsafe { UnhookWinEvent(gancho) };
}

/// Su menu, ya escondido. Err(true) = salio uno que no se puede esconder; Err(false) = no salio nada.
fn esperar(pid: u32) -> Result<HWND, bool> {
    let ruta = apps::ruta_del_proceso(pid);
    let carpeta = ruta.as_deref().and_then(|r| Path::new(r).parent());
    let fin = Instant::now() + ESPERA;
    loop {
        atender(Duration::from_millis(4));
        let (menu, otras) = VISTO.with_borrow(|v| (v.menus.first().copied(), v.otras.clone()));
        match menu {
            Some((h, pudo)) if visible(h) => return if pudo { Ok(h) } else { Err(true) },
            None if otras.iter().any(|&h| es_su_menu(h, pid, carpeta)) => return Err(true),
            _ if Instant::now() > fin => return Err(false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_texto_queda_sin_marcas() {
        assert_eq!(separar("&Abrir\tCtrl+A"), ("Abrir".into(), "Ctrl+A".into()));
        assert_eq!(
            separar("Support && FAQ"),
            ("Support & FAQ".into(), "".into())
        );
    }

    #[test]
    fn el_camino_dice_lo_que_hay() {
        let o = |t: &str, hijos| Opcion {
            texto: t.into(),
            hijos,
            ..Default::default()
        };
        let v = [o("Abrir", vec![]), o("Mas", vec![o("Uno", vec![])])];
        let textos = Some(vec!["Mas".to_string(), "Uno".to_string()]);
        assert_eq!(recorrer(&v, &[1, 0]), textos);
        assert_eq!(recorrer(&v, &[1, 3]), None);
    }
}
