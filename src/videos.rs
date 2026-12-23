//! YouTube y Spotify en el Inicio de la agenda (CAE-90), como en la "Mesa de trabajo": una ventana de Edge sin
//! pestanas y la app de Spotify, acomodadas en el lugar libre de abajo a la izquierda. Son sus ventanas de siempre: se
//! las pone en su lugar al abrirlas y despues se pueden mover. Lo unico que se acomoda solo es la ventanita de "Imagen
//! con imagen" de Edge, que ocupa ese lugar mientras la grande se minimiza.

use crate::idioma::frase;
use crate::monitores::Monitor;
use crate::ui_avisos::{avisar, Tipo};
use crate::{apps, sistema, ventanas};
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::thread::sleep;
use std::time::Duration;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, IsWindowVisible, SetWindowPos,
    ShowWindowAsync, HWND_NOTOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SW_RESTORE,
};

/// El tamano que tenian en la Mesa, en pixeles.
const TAMANO: (i32, i32) = (1100, 616);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sitio {
    YouTube,
    Spotify,
}

impl Sitio {
    fn nombre(self) -> &'static str {
        match self {
            Sitio::YouTube => "YouTube",
            Sitio::Spotify => "Spotify",
        }
    }
}

/// Un rectangulo en pixeles del escritorio: x, y, ancho y alto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lugar {
    pub x: i32,
    pub y: i32,
    pub ancho: i32,
    pub alto: i32,
}

impl Lugar {
    /// Entre la cabecera (`arriba`), la columna de la derecha y el pie, contra abajo a la izquierda y con la forma de
    /// un video.
    pub fn entre(izquierda: i32, arriba: i32, derecha: i32, abajo: i32) -> Lugar {
        let alto = TAMANO.1.min(abajo - arriba).max(1);
        let ancho = (alto * TAMANO.0 / TAMANO.1).min(derecha - izquierda).max(1);
        Lugar {
            x: izquierda,
            y: abajo - alto,
            ancho,
            alto,
        }
    }

    fn tiene(&self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.ancho).contains(&x) && (self.y..self.y + self.alto).contains(&y)
    }
}

/// De quien es una ventana, por su programa y su titulo.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Quien {
    Sitio(Sitio),
    /// La ventanita de "Imagen con imagen" de Edge
    Ventanita,
}

fn quien(programa: &str, titulo: &str) -> Option<Quien> {
    match programa {
        "spotify.exe" => Some(Quien::Sitio(Sitio::Spotify)),
        "msedge.exe" => {
            let t = titulo.to_lowercase();
            let ventanita = [
                "imagen con imagen",
                "imagen en imagen",
                "picture in picture",
                "picture-in-picture",
            ];
            if ventanita.iter().any(|v| t.starts_with(v)) {
                return Some(Quien::Ventanita);
            }
            // Las ventanas comunes de Edge, con sus pestanas, terminan en "Edge"
            (t.contains("youtube") && !t.contains("youtube music") && !t.ends_with("edge"))
                .then_some(Quien::Sitio(Sitio::YouTube))
        }
        _ => None,
    }
}

/// Las que estan abiertas, de adelante hacia atras.
fn abiertas() -> Vec<(isize, Quien)> {
    unsafe extern "system" fn juntar(h: HWND, v: LPARAM) -> BOOL {
        // SAFETY: `v` es el Vec de abajo, que vive mientras dura EnumWindows.
        let v = unsafe { &mut *(v as *mut Vec<(isize, Quien)>) };
        let mut t = [0u16; 256];
        // SAFETY: los textos se copian en `t`, con su largo.
        let (visible, clase) = unsafe {
            let n = GetClassNameW(h, t.as_mut_ptr(), t.len() as i32);
            let clase = String::from_utf16_lossy(&t[..n.max(0) as usize]);
            (IsWindowVisible(h) != 0, clase)
        };
        // Edge y Spotify estan hechos con Chromium: asi no se pregunta por el programa de todas las demas
        if !visible || clase != "Chrome_WidgetWin_1" {
            return 1;
        }
        // SAFETY: idem.
        let n = unsafe { GetWindowTextW(h, t.as_mut_ptr(), t.len() as i32) };
        if n > 0 {
            let titulo = String::from_utf16_lossy(&t[..n as usize]);
            let ruta = apps::ruta_del_exe(h).unwrap_or_default().to_lowercase();
            let programa = ruta.rsplit('\\').next().unwrap_or_default();
            if let Some(q) = quien(programa, &titulo) {
                v.push((h as isize, q));
            }
        }
        1
    }
    let mut v: Vec<(isize, Quien)> = Vec::new();
    // SAFETY: `juntar` solo usa el Vec mientras dura la llamada.
    unsafe { EnumWindows(Some(juntar), &mut v as *mut _ as LPARAM) };
    v
}

/// Si esta puesta en el lugar, a la vista.
fn puesta(h: isize, l: Lugar) -> bool {
    !ventanas::minimizada(h)
        && !ventanas::maximizada(h)
        && ventanas::centro(h).is_some_and(|c| l.tiene(c))
}

/// El que se ve en el lugar: si estan los dos, el de adelante.
fn a_la_vista(v: &[(isize, Quien)], l: Lugar) -> Option<Sitio> {
    let (_, q) = v.iter().find(|(h, _)| puesta(*h, l))?;
    Some(match q {
        Quien::Sitio(s) => *s,
        Quien::Ventanita => Sitio::YouTube,
    })
}

/// La lleva al lugar. El borde invisible que Windows le deja alrededor queda afuera de la cuenta.
fn acomodar(h: isize, l: Lugar) {
    let w = h as HWND;
    // SAFETY: son llamadas sobre una ventana ajena; si ya no existe, fallan sin mas.
    unsafe {
        if ventanas::maximizada(h) {
            ShowWindowAsync(w, SW_RESTORE);
            sleep(Duration::from_millis(250));
        }
        let (mut r, mut v): (RECT, RECT) = (zeroed(), zeroed());
        let bien = GetWindowRect(w, &mut r) != 0
            && DwmGetWindowAttribute(
                w,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut v as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            ) == 0;
        let (a, b, c, d) = if bien {
            (
                v.left - r.left,
                v.top - r.top,
                r.right - v.right,
                r.bottom - v.bottom,
            )
        } else {
            (0, 0, 0, 0)
        };
        SetWindowPos(
            w,
            // La de Edge viene siempre adelante de todo: asi la tapa cualquier programa que se abra
            HWND_NOTOPMOST,
            l.x - a,
            l.y - b,
            l.ancho + a + c,
            l.alto + b + d,
            SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

/// Uno a la vez: abrir un programa tarda unos segundos.
static OCUPADO: AtomicBool = AtomicBool::new(false);
/// La ventanita que ya se acomodo: si despues se la mueve, queda donde se la dejo.
static VENTANITA: AtomicIsize = AtomicIsize::new(0);

/// El boton: si se ve, lo cierra; si no, lo abre (o trae el que ya estaba) y lo pone en su lugar.
pub fn tocar(s: Sitio, l: Lugar) {
    if OCUPADO.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        if a_la_vista(&abiertas(), l) == Some(s) {
            cerrar(s);
        } else if !abrir(s, l) {
            let que = frase("{} could not be opened", &[&s.nombre()]);
            avisar("\u{e000}", "Agenda", &que, Tipo::Alerta);
        }
        OCUPADO.store(false, Ordering::Relaxed);
    });
}

fn cerrar(s: Sitio) {
    for (h, q) in abiertas() {
        if q == Quien::Sitio(s) || (q == Quien::Ventanita && s == Sitio::YouTube) {
            ventanas::cerrar(h);
        }
    }
}

fn abrir(s: Sitio, l: Lugar) -> bool {
    let buscar = || {
        (abiertas().iter())
            .find(|v| v.1 == Quien::Sitio(s))
            .map(|v| v.0)
    };
    let mut h = buscar();
    if h.is_none() {
        match s {
            Sitio::YouTube => sistema::abrir_con("msedge.exe", "--app=https://www.youtube.com/"),
            Sitio::Spotify => sistema::abrir("spotify:"),
        }
        for _ in 0..80 {
            sleep(Duration::from_millis(250));
            h = buscar();
            if h.is_some() {
                break;
            }
        }
    }
    let Some(h) = h else {
        return false;
    };
    ventanas::activar(h);
    acomodar(h, l);
    // Recien abiertos, los dos vuelven solos a donde estaban la ultima vez
    sleep(Duration::from_millis(700));
    if !puesta(h, l) {
        acomodar(h, l);
    }
    true
}

/// Cada 2 s: acomoda la ventanita de Edge si aparecio una, y dice cual de los dos se ve.
pub fn mirar(l: Lugar) -> Option<Sitio> {
    let v = abiertas();
    let ventanita = v.iter().find(|x| x.1 == Quien::Ventanita).map(|x| x.0);
    let grande = v.iter().find(|x| x.1 == Quien::Sitio(Sitio::YouTube));
    // Solo la de YouTube: la de otra pagina queda donde la ponga Edge
    if let (Some(h), Some(&(g, _))) = (ventanita, grande) {
        if VENTANITA.swap(h, Ordering::Relaxed) != h {
            std::thread::spawn(move || {
                acomodar(h, l);
                ventanas::minimizar(g);
            });
        }
    } else if ventanita.is_none() {
        VENTANITA.store(0, Ordering::Relaxed);
    }
    a_la_vista(&v, l)
}

/// El lugar libre de ese monitor. Las medidas, en px logicos desde sus bordes.
pub fn lugar(m: &Monitor, izquierda: f32, arriba: f32, derecha: f32, abajo: f32) -> Lugar {
    let px = |v: f32| (v * m.escala).round() as i32;
    Lugar::entre(
        m.x + px(izquierda),
        m.y + px(arriba),
        m.x + m.ancho - px(derecha),
        m.y + m.alto - px(abajo),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_quien_es() {
        let yt = Some(Quien::Sitio(Sitio::YouTube));
        assert_eq!(quien("msedge.exe", "YouTube"), yt);
        assert_eq!(quien("msedge.exe", "(3) Un video - YouTube"), yt);
        assert_eq!(
            quien("msedge.exe", "Un video - YouTube - Microsoft\u{200b} Edge"),
            None
        );
        assert_eq!(quien("msedge.exe", "YouTube Music"), None);
        assert_eq!(quien("chrome.exe", "YouTube"), None);
        let ventanita = Some(Quien::Ventanita);
        assert_eq!(quien("msedge.exe", "Imagen con imagen"), ventanita);
        assert_eq!(quien("msedge.exe", "Picture in picture"), ventanita);
        let spotify = Some(Quien::Sitio(Sitio::Spotify));
        assert_eq!(quien("spotify.exe", "Spotify Premium"), spotify);
    }

    #[test]
    fn entra_en_lo_libre() {
        // Con lugar de sobra, el tamano de la Mesa
        let l = Lugar::entre(40, 1200, 1900, 2100);
        assert_eq!((l.x, l.y, l.ancho, l.alto), (40, 1484, 1100, 616));
        // Si falta alto, se achica con la misma forma
        let l = Lugar::entre(40, 1800, 1900, 2108);
        assert_eq!((l.y, l.ancho, l.alto), (1800, 550, 308));
        // Y nunca pisa la columna
        assert_eq!(Lugar::entre(40, 1200, 640, 2100).ancho, 600);
        assert!(l.tiene((41, 1801)) && !l.tiene((41, 1799)));
    }
}
