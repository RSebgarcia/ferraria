//! Llevar un archivo del lanzador a otro programa, arrastrandolo (CAE-159).
//!
//! El arrastre de Windows frena el hilo que lo pide hasta que se suelta: en el de las ventanas dejaria quieta a toda
//! Ferraria. Va en otro, que comparte con ese el estado del mouse: si no, no se entera de que el boton esta apretado.

use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    IDropSource, OleInitialize, OleUninitialize, DROPEFFECT_COPY, DROPEFFECT_LINK,
};
use windows::Win32::UI::Shell::{
    BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop,
};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE};

/// Lo que llevan los programas de Windows al arrastrar ese archivo.
fn datos(ruta: &std::path::Path) -> windows::core::Result<IDataObject> {
    unsafe {
        let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(ruta), None)?;
        i.BindToHandler(None, &BHID_DataObject)
    }
}

/// Desde el hilo de las ventanas, con el boton apretado.
pub fn llevar(ruta: PathBuf) {
    let ventanas = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || unsafe {
        if OleInitialize(None).is_err() {
            return;
        }
        if let Ok(d) = datos(&ruta) {
            // Sin su cola de mensajes no se lo puede unir
            let mut m: MSG = std::mem::zeroed();
            PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            let mio = GetCurrentThreadId();
            let unido = AttachThreadInput(mio, ventanas, 1) != 0;
            // Ya lo solto mientras se preparaba: caeria en cualquier lado
            if unido && GetAsyncKeyState(VK_LBUTTON as i32) < 0 {
                // Nunca mover: el original se queda donde esta
                let efectos = DROPEFFECT_COPY | DROPEFFECT_LINK;
                let _ = SHDoDragDrop(None, &d, None::<&IDropSource>, efectos);
            }
            if unido {
                AttachThreadInput(mio, ventanas, 0);
            }
        }
        OleUninitialize();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lleva_el_archivo() {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        let ruta = std::env::temp_dir().join(format!("ferraria-lleva-ñ-{}", std::process::id()));
        std::fs::write(&ruta, "hola").unwrap();
        unsafe { OleInitialize(None).unwrap() };
        let d = datos(&ruta).unwrap();
        let que = FORMATETC {
            cfFormat: windows::Win32::System::Ole::CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        assert!(unsafe { d.QueryGetData(&que) }.is_ok());
        std::fs::remove_file(&ruta).unwrap();
        assert!(datos(&ruta).is_err());
    }
}
