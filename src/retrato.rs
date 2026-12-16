//! Las fotos de perfil de las notitas (CAE-110): se achican a un JPEG chico para mandarlas, y se recortan redondas
//! para mostrarlas. Van como texto hexadecimal, que entra en los mensajes y en el cuaderno sin vueltas.

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use slint::Image;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

/// Lado con que viaja, en pixeles: se muestra a 66 como mucho, y alcanza para un monitor con escala.
const LADO: u32 = 160;
/// Lo mas que puede pesar, en bytes.
const TOPE: usize = 20 * 1024;

/// La foto de ese archivo, lista para mandar. None = no es una imagen que se entienda.
pub fn de_archivo(ruta: &Path) -> Option<String> {
    // La extension no siempre dice la verdad: se mira el contenido
    let lector = ImageReader::open(ruta).ok()?.with_guessed_format().ok()?;
    let mut d = lector.into_decoder().ok()?;
    // Las del celular vienen acostadas, con una marca de como girarlas
    let giro = d.orientation().ok()?;
    let mut i = DynamicImage::from_decoder(d).ok()?;
    i.apply_orientation(giro);
    preparar(&i)
}

fn preparar(i: &DynamicImage) -> Option<String> {
    let i = i.resize_to_fill(LADO, LADO, image::imageops::FilterType::Triangle);
    // El JPEG no tiene transparencia: lo transparente queda gris
    let mut fondo = DynamicImage::from(image::RgbaImage::from_pixel(
        LADO,
        LADO,
        image::Rgba([128, 128, 128, 255]),
    ));
    image::imageops::overlay(&mut fondo, &i, 0, 0);
    let i = fondo.into_rgb8();
    [85, 70, 50, 30].into_iter().find_map(|calidad| {
        let mut b = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, calidad)
            .encode_image(&i)
            .ok()?;
        (b.len() <= TOPE).then(|| b.iter().map(|b| format!("{b:02x}")).collect())
    })
}

/// La que mando la otra PC, o la propia. None = no es una foto.
fn abrir(hexa: &str) -> Option<DynamicImage> {
    if hexa.is_empty() || hexa.len() > TOPE * 2 || !hexa.len().is_multiple_of(2) {
        return None;
    }
    let cifra = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let b: Vec<u8> = (hexa.as_bytes().chunks(2))
        .map(|p| Some(cifra(p[0])? << 4 | cifra(p[1])?))
        .collect::<Option<_>>()?;
    let mut l = ImageReader::with_format(Cursor::new(b), ImageFormat::Jpeg);
    let mut limites = Limits::default();
    limites.max_image_width = Some(1024);
    limites.max_image_height = Some(1024);
    l.limits(limites);
    l.decode().ok()
}

pub fn sirve(hexa: &str) -> bool {
    hexa.is_empty() || abrir(hexa).is_some()
}

thread_local! {
    /// Las ya recortadas, por persona y tamano, con la foto de donde salieron
    static HECHAS: RefCell<HashMap<(bool, u32), (String, Image)>> = RefCell::default();
}

/// Redonda, de ese lado en pixeles. Vacia si no hay foto. Solo desde el hilo de las ventanas.
pub fn redonda(mia: bool, hexa: &str, lado: u32) -> Image {
    HECHAS.with_borrow_mut(|h| {
        if let Some((_, i)) = h.get(&(mia, lado)).filter(|(de, _)| de == hexa) {
            return i.clone();
        }
        let i = abrir(hexa).map(|i| {
            Image::from_rgba8(crate::medios::recortar(&i, (lado, lado), lado as f32 / 2.0))
        });
        let i = i.unwrap_or_default();
        h.insert((mia, lado), (hexa.into(), i.clone()));
        i
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_foto_va_y_vuelve() {
        // Ruido, que es lo que peor se comprime, apaisado y con transparencia
        let i = image::RgbaImage::from_fn(900, 500, |x, y| {
            let v = x.wrapping_mul(7919) ^ y.wrapping_mul(104_729);
            image::Rgba([v as u8, (v >> 5) as u8, (v >> 9) as u8, (x % 256) as u8])
        });
        let t = preparar(&i.into()).unwrap();
        assert!(t.len() <= TOPE * 2 && sirve(&t));
        let v = abrir(&t).unwrap();
        assert_eq!((v.width(), v.height()), (LADO, LADO));
        assert!(sirve(""));
        for mala in ["hola", "ffd", "ffd8ff", &t[..100]] {
            assert!(abrir(mala).is_none(), "{mala}");
        }
    }
}
