//! La vista previa de una ventana (CAE-54): la dibuja Windows, en vivo, encima de la nuestra. No hay foto
//! que guardar, asi que no gasta memoria.

use std::mem::zeroed;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
};

pub struct Miniatura(isize);

impl Miniatura {
    /// `donde` es una ventana nuestra; `de` es la que se quiere ver. Nace invisible.
    pub fn nueva(donde: isize, de: isize) -> Option<Miniatura> {
        let mut id = 0;
        let r = unsafe { DwmRegisterThumbnail(donde as HWND, de as HWND, &mut id) };
        (r == 0).then_some(Miniatura(id))
    }

    /// La muestra entera y centrada dentro del recuadro (x, y, ancho, alto), en pixeles de pantalla.
    pub fn poner(&self, (x, y, ancho, alto): (f32, f32, f32, f32), opacidad: f32) {
        unsafe {
            let mut t = zeroed();
            if DwmQueryThumbnailSourceSize(self.0, &mut t) != 0 || t.cx <= 0 || t.cy <= 0 {
                return;
            }
            let k = (ancho / t.cx as f32).min(alto / t.cy as f32).min(1.0);
            let (w, h) = (t.cx as f32 * k, t.cy as f32 * k);
            let (l, a) = (x + (ancho - w) / 2.0, y + (alto - h) / 2.0);
            let mut p: DWM_THUMBNAIL_PROPERTIES = zeroed();
            p.dwFlags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY;
            p.rcDestination = RECT {
                left: l.round() as i32,
                top: a.round() as i32,
                right: (l + w).round() as i32,
                bottom: (a + h).round() as i32,
            };
            p.fVisible = (opacidad > 0.0) as i32;
            p.opacity = (opacidad.clamp(0.0, 1.0) * 255.0) as u8;
            DwmUpdateThumbnailProperties(self.0, &p);
        }
    }
}

impl Drop for Miniatura {
    fn drop(&mut self) {
        unsafe {
            DwmUnregisterThumbnail(self.0);
        }
    }
}
