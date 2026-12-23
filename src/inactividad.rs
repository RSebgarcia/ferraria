//! La pantalla de inactividad (CAE-62), sin ventanas: su diseno, cuando corresponde, la foto del fondo y las
//! tarjetas del reloj. La ventana esta en `ui_inactividad`.

use crate::idioma::tr;
use image::RgbImage;
use serde::{Deserialize, Serialize};
use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::collections::BTreeMap;
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::System::Power::{
    CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, GetWindowRect};

/// Las piezas, en el orden en que se apilan si comparten lugar. El numero es el de ui/panel-inactividad.slint.
pub const PIEZAS: [&str; 8] = [
    "clock", "greeting", "weather", "music", "lyrics", "todo", "other", "system",
];
pub const MUSICA: usize = 3;
pub const LETRA: usize = 4;
pub const SISTEMA: usize = 7;
/// Los minutos de "Appears after"; 0 = nunca.
pub const ESPERAS: [i32; 4] = [5, 10, 20, 0];
/// El reloj de tarjetas.
pub const TARJETAS: i32 = 3;

/// Todos enteros: asi no hay valor que el archivo no sepa volver a leer.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Diseno {
    /// De que punto de partida salio, para volver a el
    pub base: String,
    pub cara: i32,
    pub apilado: bool,
    pub tamano: i32,
    pub blur: i32,
    pub dim: i32,
    pub negro: bool,
    pub minutos: i32,
    pub con_musica: bool,
    /// Cada pieza que se ve y su lugar: fila * 3 + columna
    pub piezas: BTreeMap<String, i32>,
}

impl Default for Diseno {
    fn default() -> Self {
        let mut d = Diseno {
            base: String::new(),
            cara: 0,
            apilado: false,
            tamano: 30,
            blur: 8,
            dim: 35,
            negro: false,
            minutos: 10,
            con_musica: true,
            piezas: BTreeMap::new(),
        };
        d.partir("Quiet");
        d
    }
}

impl Diseno {
    /// Lo deja como uno de los puntos de partida, sin tocar cuando sale.
    pub fn partir(&mut self, base: &str) {
        let (cara, apilado, tamano, blur, dim, negro, piezas): (_, _, _, _, _, _, &[(&str, i32)]) =
            match base {
                "Centered" => (
                    1,
                    false,
                    26,
                    38,
                    45,
                    false,
                    &[
                        ("greeting", 1),
                        ("clock", 4),
                        ("weather", 6),
                        ("music", 7),
                        ("todo", 8),
                    ],
                ),
                "Poster" => (
                    0,
                    true,
                    46,
                    0,
                    25,
                    false,
                    &[("clock", 5), ("greeting", 0), ("music", 6)],
                ),
                "Lyrics" => (
                    0,
                    false,
                    14,
                    30,
                    50,
                    false,
                    &[("clock", 0), ("lyrics", 3), ("music", 6)],
                ),
                "Flip" => (TARJETAS, false, 46, 0, 0, true, &[("clock", 4)]),
                _ => (
                    0,
                    false,
                    30,
                    8,
                    35,
                    false,
                    &[("clock", 6), ("weather", 8), ("music", 8)],
                ),
            };
        self.base = base.into();
        self.cara = cara;
        self.apilado = apilado;
        self.tamano = tamano;
        self.blur = blur;
        self.dim = dim;
        self.negro = negro;
        self.piezas = piezas.iter().map(|p| (p.0.into(), p.1)).collect();
    }

    pub fn tiene(&self, pieza: usize) -> bool {
        PIEZAS
            .get(pieza)
            .is_some_and(|p| self.piezas.contains_key(*p))
    }

    /// Un lugar (0 a 8), o un paso desde el suyo: -1 izquierda, -2 derecha, -3 arriba, -4 abajo.
    pub fn mover(&mut self, pieza: usize, a: i32) {
        let Some(l) = PIEZAS.get(pieza).and_then(|p| self.piezas.get_mut(*p)) else {
            return;
        };
        *l = match a {
            -1 if *l % 3 > 0 => *l - 1,
            -2 if *l % 3 < 2 => *l + 1,
            -3 if *l > 2 => *l - 3,
            -4 if *l < 6 => *l + 3,
            0..=8 => a,
            _ => *l,
        };
    }

    /// La muestra en el primer lugar libre, o la saca.
    pub fn alternar(&mut self, pieza: usize) {
        let Some(&p) = PIEZAS.get(pieza) else { return };
        if self.piezas.remove(p).is_none() {
            let libre = |l: &i32| !self.piezas.values().any(|v| v == l);
            let l = [6, 8, 0, 2, 7, 1, 3, 5, 4].into_iter().find(libre);
            self.piezas.insert(p.into(), l.unwrap_or(6));
        }
    }

    /// Que piezas van en cada lugar, de las que tienen algo para mostrar.
    pub fn lugares(&self, hay: impl Fn(usize) -> bool) -> Vec<Vec<i32>> {
        let mut v = vec![Vec::new(); 9];
        for (i, p) in PIEZAS.iter().enumerate() {
            if let Some(&l) = self.piezas.get(*p).filter(|_| hay(i)) {
                v[l.clamp(0, 8) as usize].push(i as i32);
            }
        }
        v
    }

    pub fn espera(&self) -> usize {
        let i = ESPERAS.iter().position(|m| *m == self.minutos);
        i.unwrap_or(1)
    }

    /// Si con ese rato sin tocar nada ya tiene que salir.
    pub fn toca(&self, quieta: u32) -> bool {
        self.minutos > 0 && quieta >= self.minutos as u32 * 60_000
    }
}

pub fn saludo(hora: u16) -> &'static str {
    match hora {
        0..=5 => tr("Good night"),
        6..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        _ => tr("Good evening"),
    }
}

// --- Si hay alguien ---

/// Cuando se toco el mouse o el teclado por ultima vez, en ms desde que se prendio la PC.
pub fn ultimo_toque() -> Option<u32> {
    let mut l = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    (unsafe { GetLastInputInfo(&mut l) } != 0).then_some(l.dwTime)
}

/// Hace cuantos ms que nadie toca la PC.
pub fn quieta() -> u32 {
    ultimo_toque().map_or(0, |t| unsafe { GetTickCount() }.wrapping_sub(t))
}

/// Un video (el navegador, un reproductor) le pide a Windows que no apague la pantalla: mirando no es irse.
pub fn con_video() -> bool {
    let mut estado: u32 = 0;
    let r = unsafe {
        CallNtPowerInformation(
            SystemExecutionState,
            null(),
            0,
            (&mut estado as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    r == 0 && estado & ES_DISPLAY_REQUIRED != 0
}

// --- El fondo ---

/// Lo que se ve en el escritorio sin ninguna ventana, y donde empieza. Sirve igual con Wallpaper Engine, que dibuja
/// en una ventana de Windows y no deja un archivo de ese tamano. Puede tardar: va en un hilo aparte.
pub fn escritorio() -> Option<((i32, i32), RgbImage)> {
    unsafe {
        let p = FindWindowW(w!("Progman"), null());
        // La de adentro no tiene los iconos
        let fondo = FindWindowExW(p, null_mut(), w!("WorkerW"), null());
        foto(fondo).or_else(|| foto(p))
    }
}

fn foto(h: HWND) -> Option<((i32, i32), RgbImage)> {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        if h.is_null() || GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        let (ancho, alto) = (r.right - r.left, r.bottom - r.top);
        if ancho < 320 || alto < 200 {
            return None;
        }
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = ancho;
        info.bmiHeader.biHeight = -alto;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut res = None;
        if !bmp.is_null() && !bits.is_null() {
            let viejo = SelectObject(dc, bmp);
            // 2 = PW_RENDERFULLCONTENT: tambien lo que dibuja la placa de video
            if PrintWindow(h, dc, 2) != 0 {
                GdiFlush();
                let n = (ancho * alto) as usize;
                let px = std::slice::from_raw_parts(bits as *const u8, n * 4);
                let mut v = Vec::with_capacity(n * 3);
                (px.as_chunks::<4>().0.iter()).for_each(|p| v.extend([p[2], p[1], p[0]]));
                // Algunas ventanas no se dejan fotografiar y salen negras
                if v.iter().step_by(97).any(|&c| c > 12) {
                    res = RgbImage::from_raw(ancho as u32, alto as u32, v);
                }
            }
            SelectObject(dc, viejo);
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        res.map(|i| ((r.left, r.top), i))
    }
}

/// La foto, de ese tamano y borrosa. `blur` va de 0 a 60 y depende del alto, asi en chico se ve igual.
pub fn preparar(i: &RgbImage, ancho: u32, alto: u32, blur: i32) -> SharedPixelBuffer<Rgb8Pixel> {
    use image::imageops::{fast_blur, resize, FilterType::Triangle};
    let (ancho, alto) = (ancho.max(1), alto.max(1));
    let sigma = blur as f32 * 0.0012 * alto as f32;
    let listo = if sigma < 0.5 {
        resize(i, ancho, alto, Triangle)
    } else {
        // Borroso no se nota que se hizo en chico, y tarda mucho menos
        let k = (sigma / 4.0).clamp(1.0, 10.0);
        let chica = |l: u32| ((l as f32 / k) as u32).max(8);
        let b = fast_blur(&resize(i, chica(ancho), chica(alto), Triangle), sigma / k);
        resize(&b, ancho, alto, Triangle)
    };
    SharedPixelBuffer::clone_from_slice(listo.as_raw(), ancho, alto)
}

// --- Las tarjetas ---

type Mitad = SharedPixelBuffer<Rgba8Pixel>;

/// Un digito del reloj de tarjetas, en sus dos mitades. `s` es el alto de la tarjeta entera.
pub fn tarjeta(digito: char, s: f32) -> Option<[Mitad; 2]> {
    use swash::scale::{Render, ScaleContext, Source};
    static LETRA: &[u8] = include_bytes!("../ui/fuentes/Rubik-Bold.ttf");
    const ARRIBA: [f32; 3] = [38.0, 35.0, 34.0];
    const ABAJO: [f32; 3] = [33.0, 30.0, 30.0];
    const TINTA: [f32; 3] = [233.0, 228.0, 227.0];

    let f = swash::FontRef::from_index(LETRA, 0)?;
    let mut c = ScaleContext::new();
    let mut e = c.builder(f).size(s * 0.86).build();
    let g = Render::new(&[Source::Outline]).render(&mut e, f.charmap().map(digito))?;
    let (gw, gh) = (g.placement.width as i32, g.placement.height as i32);
    let (ancho, alto) = ((s * 0.7).round() as i32, s.round() as i32);
    let h = (s * 0.494).round() as i32;
    let (gx, gy) = ((ancho - gw) / 2, (alto - gh) / 2);
    let tapa = |x: i32, y: i32| {
        let (x, y) = (x - gx, y - gy);
        if !(0..gw).contains(&x) || !(0..gh).contains(&y) {
            return 0.0;
        }
        f32::from(g.data[(y * gw + x) as usize]) / 255.0
    };
    let radio = s * 0.09;
    let mitad = |desde: i32, fondo: [f32; 3]| {
        let mut b = Mitad::new(ancho.max(1) as u32, h.max(1) as u32);
        for (n, p) in b.make_mut_slice().iter_mut().enumerate() {
            let (x, y) = (n as i32 % ancho.max(1), desde + n as i32 / ancho.max(1));
            let k = tapa(x, y);
            let c = |i: usize| (fondo[i] + (TINTA[i] - fondo[i]) * k) as u8;
            // Las cuatro esquinas de la tarjeta entera
            let falta = |v: i32, lado: i32| {
                let v = v as f32 + 0.5;
                (radio - v).max(v - (lado as f32 - radio)).max(0.0)
            };
            let ve = radio + 0.5 - falta(x, ancho).hypot(falta(y, alto));
            *p = Rgba8Pixel::new(c(0), c(1), c(2), (ve.clamp(0.0, 1.0) * 255.0) as u8);
        }
        b
    };
    Some([mitad(0, ARRIBA), mitad(alto - h, ABAJO)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_guarda_y_se_lee_igual() {
        for base in ["Quiet", "Centered", "Poster", "Lyrics", "Flip"] {
            let mut d = Diseno::default();
            d.partir(base);
            let t = toml::to_string(&d).unwrap();
            assert_eq!(toml::from_str::<Diseno>(&t).unwrap(), d);
        }
        // Un archivo de otra version, con cosas de menos
        let d: Diseno = toml::from_str("minutos = 5").unwrap();
        assert_eq!((d.minutos, d.base.as_str()), (5, "Quiet"));
    }

    #[test]
    fn las_piezas_se_mueven_sin_salirse() {
        let mut d = Diseno::default();
        d.mover(0, -1);
        assert_eq!(d.piezas["clock"], 6);
        d.mover(0, -3);
        d.mover(0, -2);
        assert_eq!(d.piezas["clock"], 4);
        d.mover(0, 2);
        d.mover(0, -2);
        d.mover(0, -3);
        assert_eq!(d.piezas["clock"], 2);
        // La que no se ve no se mueve
        d.mover(LETRA, 4);
        assert!(!d.tiene(LETRA));
    }

    #[test]
    fn mostrar_una_busca_un_lugar_libre() {
        let mut d = Diseno::default();
        d.alternar(LETRA);
        assert_eq!(d.piezas["lyrics"], 0);
        d.alternar(LETRA);
        assert!(!d.tiene(LETRA));
        // El clima y la musica comparten lugar; sin musica queda solo el clima
        assert_eq!(d.lugares(|_| true)[8], [2, 3]);
        assert_eq!(d.lugares(|p| p != MUSICA)[8], [2]);
    }

    #[test]
    fn sale_solo_cuando_toca() {
        let mut d = Diseno::default();
        assert!(!d.toca(599_999));
        assert!(d.toca(600_000));
        d.minutos = 0;
        assert!(!d.toca(u32::MAX));
    }

    #[test]
    fn las_tarjetas_tienen_su_numero() {
        let [a, b] = tarjeta('4', 200.0).unwrap();
        assert_eq!((a.width(), a.height()), (140, 99));
        // Las puntas de afuera son redondas y las del medio no
        assert_eq!(a.as_slice()[0].a, 0);
        assert_eq!(b.as_slice()[0].a, 255);
        for m in [&a, &b] {
            let claros = m.as_slice().iter().filter(|p| p.r > 200).count();
            assert!(claros > 500, "{claros}");
        }
    }

    #[test]
    fn el_fondo_queda_del_tamano_pedido() {
        let i = RgbImage::from_fn(320, 180, |x, _| {
            image::Rgb([if x < 160 { 0 } else { 255 }; 3])
        });
        let b = preparar(&i, 640, 360, 40);
        assert_eq!((b.width(), b.height()), (640, 360));
        let medio = b.as_slice()[180 * 640 + 320].r;
        assert!((90..170).contains(&medio), "{medio}");
    }

    /// Saca la foto del escritorio de verdad: `cargo test foto_del_escritorio -- --ignored`
    #[test]
    #[ignore]
    fn foto_del_escritorio() {
        let ((x, y), i) = escritorio().expect("una foto");
        println!("{x},{y} {}x{}", i.width(), i.height());
        if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
            i.save(format!("{c}/escritorio.png")).unwrap();
        }
    }
}
