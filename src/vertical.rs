//! El titulo de la ventana en la barra, como imagen. A la izquierda va escrito de arriba hacia abajo, como en Stellaria (CAE-20, CAE-50). El dibujado por software de Slint no gira texto,
//! asi que Windows lo dibuja ya girado en una imagen chica y la barra muestra esa imagen.

use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::Once;
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC,
    DeleteObject, GetTextExtentPoint32W, SelectObject, SetBkMode, SetTextColor, TextOutW,
    ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, OUT_DEFAULT_PRECIS, TRANSPARENT,
};

/// Google Sans Flex (CAE-48) va dentro del programa; Windows la conoce recien cuando se la pasamos.
/// Queda registrada solo para este proceso, no se instala.
static FUENTE: &[u8] = include_bytes!("../ui/fuentes/GoogleSansFlex-Medium.ttf");
static REGISTRAR: Once = Once::new();

/// Dibuja `texto` del color dado: girado 90 grados (se lee de arriba hacia abajo) o, `acostado`, derecho
/// (para la barra de abajo, CAE-130).
/// `alto_letra` y `maximo` van en pixeles de pantalla; si no entra, se corta con "…".
pub fn dibujar(
    texto: &str,
    alto_letra: i32,
    maximo: i32,
    color: [u8; 4],
    acostado: bool,
) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    unsafe {
        REGISTRAR.call_once(|| {
            let cuantas = 0u32;
            AddFontMemResourceEx(
                FUENTE.as_ptr() as _,
                FUENTE.len() as u32,
                null_mut(),
                &cuantas,
            );
        });
        let dc = CreateCompatibleDC(null_mut());
        let familia: Vec<u16> = "Google Sans Flex Medium"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        // Escapement 2700 = girado 90 grados en el sentido del reloj
        let giro = if acostado { 0 } else { 2700 };
        let fuente = CreateFontW(
            -alto_letra,
            0,
            giro,
            giro,
            500,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            DEFAULT_PITCH as u32,
            familia.as_ptr(),
        );
        let vieja = SelectObject(dc, fuente);

        // Lo que entra: se van sacando letras hasta que el texto con "…" no pase el maximo
        let medir = |s: &[u16]| {
            let mut t: SIZE = zeroed();
            GetTextExtentPoint32W(dc, s.as_ptr(), s.len() as i32, &mut t);
            t
        };
        let mut letras: Vec<u16> = texto.encode_utf16().collect();
        if medir(&letras).cx > maximo {
            let puntos = '…' as u16;
            while !letras.is_empty() {
                letras.pop();
                let mut prueba = letras.clone();
                prueba.push(puntos);
                if medir(&prueba).cx <= maximo {
                    letras = prueba;
                    break;
                }
            }
        }
        let t = medir(&letras);
        let (largo, grueso) = (t.cx.max(1), t.cy.max(1));
        let (ancho, alto) = if acostado {
            (largo, grueso)
        } else {
            (grueso, largo)
        };

        let mut info: BITMAPINFO = zeroed();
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
            // Blanco sobre negro: el brillo de cada pixel es cuanto tapa la letra
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            // Girado asi, el texto crece hacia abajo y hacia la izquierda del punto de partida
            let x = if acostado { 0 } else { ancho };
            TextOutW(dc, x, 0, letras.as_ptr(), letras.len() as i32);
            SelectObject(dc, viejo);
            let px = std::slice::from_raw_parts(bits as *const u8, (ancho * alto * 4) as usize);
            let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(ancho as u32, alto as u32);
            for (d, c) in buf.make_mut_slice().iter_mut().zip(px.chunks(4)) {
                let cubre = c[0].max(c[1]).max(c[2]) as u32;
                *d = Rgba8Pixel {
                    r: color[0],
                    g: color[1],
                    b: color[2],
                    a: (cubre * color[3] as u32 / 255) as u8,
                };
            }
            res = Some(buf);
            DeleteObject(bmp);
        }
        SelectObject(dc, vieja);
        DeleteObject(fuente);
        DeleteDC(dc);
        res
    }
}

#[cfg(test)]
mod pruebas {
    /// El nombre girado tiene que tener letras (antes de CAE-50 se dibujaba en otro sentido).
    #[test]
    fn dibuja_algo_visible() {
        let img = super::dibujar("Desktop", 13, 400, [255, 255, 255, 255], false).expect("imagen");
        assert!(img.height() > img.width(), "tiene que quedar parada");
        let derecha =
            super::dibujar("Desktop", 13, 400, [255, 255, 255, 255], true).expect("imagen");
        assert!(
            derecha.width() > derecha.height(),
            "tiene que quedar acostada"
        );
        let tapados = img.as_slice().iter().filter(|p| p.a > 128).count();
        assert!(tapados > 20, "no se dibujo nada: {tapados} pixeles");
        if let Ok(ruta) = std::env::var("FERRARIA_VOLCAR") {
            let px: Vec<u8> = img
                .as_slice()
                .iter()
                .flat_map(|p| [p.a, p.a, p.a, 255])
                .collect();
            image::save_buffer(
                ruta,
                &px,
                img.width(),
                img.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}
