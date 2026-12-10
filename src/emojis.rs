//! Los emojis del lanzador (CAE-58): se buscan en castellano o en ingles. Slint dibuja las letras de un solo
//! color, asi que los dibuja Windows (Direct2D) con su tipografia de colores.

use crate::lanzador::normal;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::core::{w, Result};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

/// Los de Stellaria (de Unicode CLDR), uno por linea: emoji, nombre en ingles y palabras en los dos idiomas.
const TODOS: &str = include_str!("../ui/emojis.txt");

pub struct Emoji {
    pub dibujo: &'static str,
    pub nombre: &'static str,
    pub palabras: &'static str,
}

/// Los primeros `cuantos` que tienen todas las palabras buscadas.
pub fn buscar(texto: &str, cuantos: usize) -> Vec<Emoji> {
    let texto = normal(texto);
    let buscadas: Vec<&str> = texto.split_whitespace().collect();
    TODOS
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            Some(Emoji {
                dibujo: p.next()?,
                nombre: p.next()?,
                palabras: p.next()?,
            })
        })
        .filter(|e| buscadas.iter().all(|b| e.palabras.contains(b)))
        .take(cuantos)
        .collect()
}

/// Los dibuja en cuadrados de `lado` pixeles. Necesita COM iniciado.
pub fn dibujar(cuales: &[&str], lado: u32) -> Result<Vec<SharedPixelBuffer<Rgba8Pixel>>> {
    unsafe {
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let letras: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let lienzo = wic.CreateBitmap(
            lado,
            lado,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let pincel = d2d.CreateWicBitmapRenderTarget(
            &lienzo,
            &D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            },
        )?;
        let forma = letras.CreateTextFormat(
            w!("Segoe UI Emoji"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            lado as f32 * 0.72,
            w!("en-us"),
        )?;
        forma.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        forma.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let tinta = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let tinta = pincel.CreateSolidColorBrush(&tinta, None)?;
        let lugar = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: lado as f32,
            bottom: lado as f32,
        };
        let mut v = Vec::with_capacity(cuales.len());
        let mut px = vec![0u8; (lado * lado * 4) as usize];
        for c in cuales {
            pincel.BeginDraw();
            pincel.Clear(Some(&D2D1_COLOR_F::default()));
            pincel.DrawText(
                &c.encode_utf16().collect::<Vec<u16>>(),
                &forma,
                &lugar,
                &tinta,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            pincel.EndDraw(None, None)?;
            lienzo.CopyPixels(std::ptr::null(), lado * 4, &mut px)?;
            v.push(crate::apps::a_rgba(&px, lado));
        }
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn en_los_dos_idiomas() {
        assert!(TODOS.lines().all(|l| l.split('\t').count() == 3));
        assert!(buscar("fuego", 40).iter().any(|e| e.dibujo == "🔥"));
        assert!(buscar("fire", 40).iter().any(|e| e.dibujo == "🔥"));
        assert!(buscar("corazón rojo", 40).iter().any(|e| e.dibujo == "❤️"));
        assert_eq!(buscar("", 40).len(), 40);
        assert!(buscar("zzzz", 40).is_empty());
    }

    #[test]
    fn salen_de_colores() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let v = dibujar(&["🔥", "❤️"], 36).unwrap();
        let color = |p: &Rgba8Pixel| p.a > 200 && p.r > 150 && p.b < 120;
        assert!(v
            .iter()
            .all(|b| b.as_slice().iter().filter(|p| color(p)).count() > 50));
    }
}
