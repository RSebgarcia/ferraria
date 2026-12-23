//! El selector de color (CAE-59): una lupa sigue al mouse y el clic copia el color de ese pixel. Win+Alt+C, el
//! panel de utilidades o el lanzador.
//!
//! Mientras esta abierto, un gancho se queda con los clics y la rueda para que no le lleguen al programa de
//! abajo. Corre en su propio hilo y se saca solo al elegir, sin esperar a la ventana: si ella se trabara, el
//! mouse sigue andando.

use crate::idioma::tr;
use crate::monitores::{self, Monitor};
use crate::{estado, portapapeles, ui_arrastre, PanelColor};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PostQuitMessage, PostThreadMessageW, SetCursorPos, SetWindowPos,
    SetWindowsHookExW, UnhookWindowsHookEx, HWND_TOPMOST, MSG, MSLLHOOKSTRUCT, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, WH_MOUSE_LL, WM_HOTKEY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL,
    WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

pub const TITULO: &str = "ferraria-color";
/// Medidas en px logicos; las mismas que ui/panel-color.slint.
const TAMANO: (f32, f32) = (211.0, 258.0);
/// Los pixeles que se ven por lado (impar: el del medio es el elegido) y cuanto mide cada uno.
const LADO: usize = 17;
const CELDA: f32 = 11.0;
const FORMATOS: [&str; 3] = ["HEX", "RGB", "HSL"];

type Rgb = [u8; 3];
type Punto = (i32, i32);

struct Selector {
    panel: PanelColor,
    mons: Vec<Monitor>,
    activo: Cell<bool>,
    formato: Cell<usize>,
    lupa: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static EL: RefCell<Option<Rc<Selector>>> = const { RefCell::new(None) };
    /// En el hilo del gancho: que boton se apreto desde que esta puesto
    static APRETADO: Cell<u32> = const { Cell::new(0) };
}

/// El hilo del gancho (0 = no esta puesto).
static HILO: AtomicU32 = AtomicU32::new(0);

fn selector() -> Option<Rc<Selector>> {
    EL.with_borrow(|s| s.clone())
}

/// Empieza a elegir; si ya estaba, cancela.
pub fn alternar() {
    let Some(s) = selector() else { return };
    if s.activo.get() {
        match HILO.load(Ordering::Relaxed) {
            0 => {}
            h => unsafe {
                PostThreadMessageW(h, WM_QUIT, 0, 0);
            },
        }
        return;
    }
    s.activo.set(true);
    s.cierre.stop();
    s.panel.set_resultado("".into());
    s.seguir();
    monitores::mostrar(TITULO, true);
    unsafe {
        // Arriba tambien de los paneles que ya estaban arriba
        let h = monitores::ventana(TITULO) as HWND;
        let quieta = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, quieta);
    }
    let yo = s.clone();
    let ms = Duration::from_millis(25);
    s.lupa
        .start(slint::TimerMode::Repeated, ms, move || yo.seguir());
    std::thread::spawn(escuchar);
}

impl Selector {
    /// La lupa al lado del mouse, con lo que hay abajo.
    fn seguir(&self) {
        self.mostrar(monitores::mouse());
    }

    fn mostrar(&self, punto: Punto) -> Option<Rgb> {
        let m = self.mons[monitores::cual(&self.mons, punto).unwrap_or(0)];
        let w = self.panel.window();
        w.set_position(ui_arrastre::al_lado(punto, &m, TAMANO));
        let px = mirar(punto)?;
        let c = px[LADO * LADO / 2];
        let celda = (CELDA * m.escala).round().max(1.0) as usize;
        self.panel.set_lupa(Image::from_rgba8(agrandar(&px, celda)));
        self.panel
            .set_elegido(slint::Color::from_rgb_u8(c[0], c[1], c[2]));
        self.panel.set_codigo(texto(self.formato.get(), c).into());
        self.panel.set_formato(FORMATOS[self.formato.get()].into());
        Some(c)
    }

    fn cambiar_formato(&self, adelante: bool) {
        let n = FORMATOS.len();
        let paso = if adelante { 1 } else { n - 1 };
        self.formato.set((self.formato.get() + paso) % n);
        self.seguir();
    }

    /// None = se cancelo.
    fn terminar(self: &Rc<Self>, punto: Option<Punto>) {
        if !self.activo.replace(false) {
            return;
        }
        self.lupa.stop();
        let Some(c) = punto.and_then(|p| self.mostrar(p)) else {
            return monitores::mostrar(TITULO, false);
        };
        let f = self.formato.get();
        let bien = portapapeles::copiar(&texto(f, c));
        self.panel.set_resultado(
            if bien {
                tr("Copied")
            } else {
                tr("Could not copy it")
            }
            .into(),
        );
        estado::cambiar(|e| e.color = f);
        let ms = Duration::from_millis(1100);
        self.cierre.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(TITULO, false)
        });
    }
}

// --- El gancho ---

fn avisar_fin(punto: Option<Punto>) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(s) = selector() {
            s.terminar(punto);
        }
    });
}

fn escuchar() {
    const TECLAS: [(u16, Punto); 6] = [
        (VK_ESCAPE, (0, 0)),
        (VK_RETURN, (0, 0)),
        (VK_LEFT, (-1, 0)),
        (VK_RIGHT, (1, 0)),
        (VK_UP, (0, -1)),
        (VK_DOWN, (0, 1)),
    ];
    unsafe {
        let gancho = SetWindowsHookExW(WH_MOUSE_LL, Some(raton), GetModuleHandleW(null()), 0);
        if gancho.is_null() {
            return avisar_fin(None);
        }
        // Se sueltan solas cuando termina el hilo
        for (i, (tecla, _)) in TECLAS.iter().enumerate() {
            RegisterHotKey(null_mut(), i as i32, 0, *tecla as u32);
        }
        HILO.store(GetCurrentThreadId(), Ordering::Relaxed);
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message != WM_HOTKEY {
                continue;
            }
            let (x, y) = monitores::mouse();
            match TECLAS.get(m.wParam) {
                Some((VK_ESCAPE, _)) => break,
                Some((VK_RETURN, _)) => {
                    avisar_fin(Some((x, y)));
                    break;
                }
                Some((_, (dx, dy))) => {
                    SetCursorPos(x + dx, y + dy);
                }
                None => {}
            }
        }
        UnhookWindowsHookEx(gancho);
        HILO.store(0, Ordering::Relaxed);
        // Si ya se eligio, este no hace nada
        avisar_fin(None);
    }
}

unsafe extern "system" fn raton(codigo: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if codigo >= 0 {
        let d = &*(l as *const MSLLHOOKSTRUCT);
        match w as u32 {
            b @ (WM_LBUTTONDOWN | WM_RBUTTONDOWN) => {
                APRETADO.set(b);
                return 1;
            }
            // Solo si tambien se apreto aca: si no, quedaria apretado para el programa de abajo
            WM_LBUTTONUP if APRETADO.get() == WM_LBUTTONDOWN => {
                avisar_fin(Some((d.pt.x, d.pt.y)));
                PostQuitMessage(0);
                return 1;
            }
            WM_RBUTTONUP if APRETADO.get() == WM_RBUTTONDOWN => {
                PostQuitMessage(0);
                return 1;
            }
            WM_MOUSEWHEEL => {
                let adelante = ((d.mouseData >> 16) as i16) < 0;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(s) = selector().filter(|s| s.activo.get()) {
                        s.cambiar_formato(adelante);
                    }
                });
                return 1;
            }
            _ => {}
        }
    }
    CallNextHookEx(null_mut(), codigo, w, l)
}

// --- Los colores ---

/// Los LADO x LADO pixeles de pantalla alrededor de ese punto.
fn mirar((x, y): Punto) -> Option<Vec<Rgb>> {
    let n = LADO as i32;
    unsafe {
        let pantalla = GetDC(null_mut());
        let dc = CreateCompatibleDC(pantalla);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = n;
        info.bmiHeader.biHeight = -n; // de arriba hacia abajo
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut res = None;
        if !bmp.is_null() && !bits.is_null() {
            let viejo = SelectObject(dc, bmp);
            let (x, y) = (x - n / 2, y - n / 2);
            if BitBlt(dc, 0, 0, n, n, pantalla, x, y, SRCCOPY | CAPTUREBLT) != 0 {
                GdiFlush();
                let px = std::slice::from_raw_parts(bits as *const u8, LADO * LADO * 4);
                res = Some(
                    px.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| [p[2], p[1], p[0]])
                        .collect(),
                );
            }
            SelectObject(dc, viejo);
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        ReleaseDC(null_mut(), pantalla);
        res
    }
}

/// Cada pixel como un cuadrado de `celda`, con el del medio recuadrado y las esquinas redondas.
fn agrandar(px: &[Rgb], celda: usize) -> SharedPixelBuffer<Rgba8Pixel> {
    let lado = LADO * celda;
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(lado as u32, lado as u32);
    let medio = LADO / 2;
    let (desde, hasta) = (medio * celda, (medio + 1) * celda);
    let radio = celda as f32 * 14.0 / CELDA;
    for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % lado, i / lado);
        let [r, g, a] = px[y / celda * LADO + x / celda];
        // A cuanto queda del cuadrado del medio: 0 adentro, 1 el primer pixel de afuera...
        let lejos = |v: usize| desde.saturating_sub(v).max((v + 1).saturating_sub(hasta));
        let c = match lejos(x).max(lejos(y)) {
            1 | 2 => [255; 3],
            3 => [0; 3],
            _ => [r, g, a],
        };
        let afuera = |v: usize| {
            let v = v as f32 + 0.5;
            (radio - v).max(v - (lado as f32 - radio)).max(0.0)
        };
        let borde = radio - afuera(x).hypot(afuera(y)) + 0.5;
        *p = Rgba8Pixel::new(c[0], c[1], c[2], (borde.clamp(0.0, 1.0) * 255.0) as u8);
    }
    b
}

fn texto(formato: usize, [r, g, b]: Rgb) -> String {
    match formato {
        1 => format!("rgb({r}, {g}, {b})"),
        2 => {
            let [h, s, l] = hsl([r, g, b]);
            format!("hsl({h}, {s}%, {l}%)")
        }
        _ => format!("#{r:02X}{g:02X}{b:02X}"),
    }
}

/// El color que dice ese texto, si es solo un color: #RGB, #RRGGBB, rgb() o hsl() (CAE-109).
pub fn leer(t: &str) -> Option<slint::Color> {
    let t = t.trim();
    // Lo copiado puede ser un archivo entero
    if t.len() > 32 {
        return None;
    }
    let t = t.to_ascii_lowercase();
    if let Some(h) = t.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        // En los cortos cada cifra vale por dos
        let corto = |i: u32| ((v >> i & 15) * 17) as u8;
        return match h.len() {
            3 => Some(slint::Color::from_rgb_u8(corto(8), corto(4), corto(0))),
            6 => Some(slint::Color::from_rgb_u8(
                (v >> 16) as u8,
                (v >> 8) as u8,
                v as u8,
            )),
            _ => None,
        };
    }
    let (que, n) = t.strip_suffix(')')?.split_once('(')?;
    let n: Vec<&str> = n.split(',').map(str::trim).collect();
    let [a, b, c] = n[..] else { return None };
    match que {
        "rgb" => Some(slint::Color::from_rgb_u8(
            a.parse().ok()?,
            b.parse().ok()?,
            c.parse().ok()?,
        )),
        "hsl" => {
            let por_ciento = |s: &str| {
                let v: f32 = s.strip_suffix('%')?.parse().ok()?;
                (0.0..=100.0).contains(&v).then_some(v / 100.0)
            };
            let h: f32 = a.parse().ok()?;
            let (s, l) = (por_ciento(b)?, por_ciento(c)?);
            let canal = |n: f32| {
                let k = (n + h.rem_euclid(360.0) / 30.0) % 12.0;
                let v = l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
                (v * 255.0).round() as u8
            };
            Some(slint::Color::from_rgb_u8(
                canal(0.0),
                canal(8.0),
                canal(4.0),
            ))
        }
        _ => None,
    }
}

fn hsl(c: Rgb) -> [u32; 3] {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.0);
    let (h, s) = if d == 0.0 {
        (0.0, 0.0)
    } else {
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h * 60.0, d / (1.0 - (2.0 * l - 1.0).abs()))
    };
    [
        h.round() as u32 % 360,
        (s * 100.0).round() as u32,
        (l * 100.0).round() as u32,
    ]
}

pub fn armar(mons: &[Monitor]) -> Result<slint::Weak<PanelColor>, slint::PlatformError> {
    let panel = PanelColor::new()?;
    panel.show()?;
    let debil = panel.as_weak();
    EL.set(Some(Rc::new(Selector {
        panel,
        mons: mons.to_vec(),
        activo: Cell::new(false),
        formato: Cell::new(estado::leer().color.min(FORMATOS.len() - 1)),
        lupa: slint::Timer::default(),
        cierre: slint::Timer::default(),
    })));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_tres_formatos() {
        let c = [255, 184, 10];
        assert_eq!(texto(0, c), "#FFB80A");
        assert_eq!(texto(1, c), "rgb(255, 184, 10)");
        assert_eq!(texto(2, c), "hsl(43, 100%, 52%)");
        assert_eq!(texto(2, [0, 0, 0]), "hsl(0, 0%, 0%)");
        assert_eq!(texto(2, [255, 255, 255]), "hsl(0, 0%, 100%)");
        assert_eq!(texto(2, [0, 0, 255]), "hsl(240, 100%, 50%)");
        assert_eq!(texto(2, [255, 0, 1]), "hsl(0, 100%, 50%)");
    }

    #[test]
    fn se_leen_los_colores_copiados() {
        let es = |t: &str| leer(t).map(|c| [c.red(), c.green(), c.blue()]);
        for c in [[255, 184, 10], [0, 0, 0], [255, 255, 255], [18, 52, 86]] {
            assert_eq!(es(&texto(0, c)), Some(c));
            assert_eq!(es(&texto(1, c)), Some(c));
            // HSL redondea: puede quedar a un pelo
            let h = es(&texto(2, c)).unwrap();
            assert!(
                h.iter().zip(c).all(|(a, b)| a.abs_diff(b) <= 3),
                "{c:?} {h:?}"
            );
        }
        assert_eq!(es(" #fb0\n"), Some([255, 187, 0]));
        for t in [
            "#12345",
            "#+12345",
            "# fondo",
            "rgb(1, 2)",
            "rgb(300, 0, 0)",
            "hsl(10, 20, 30)",
            "hsl(1, 200%, 3%)",
            "color #FFB80A",
            "#ñandu",
            "",
            "f(1,2,3)",
        ] {
            assert_eq!(es(t), None, "{t}");
        }
    }

    #[test]
    fn el_del_medio_es_el_elegido() {
        let mut px = vec![[9, 9, 9]; LADO * LADO];
        px[LADO * LADO / 2] = [1, 2, 3];
        let b = agrandar(&px, 11);
        let l = LADO * 11;
        let p = b.as_slice()[l * l / 2];
        assert_eq!((p.r, p.g, p.b, p.a), (1, 2, 3, 255));
        assert_eq!(b.as_slice()[0].a, 0);
    }
}
