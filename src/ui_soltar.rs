//! Traer un programa adelante con un archivo en la mano (CAE-151): si se arrastra algo desde otro programa y se lo
//! deja un momento sobre un icono de la barra, su ventana pasa adelante sin cortar el arrastre, como en la barra de
//! Windows. En la barra no se suelta nada.
//!
//! Ese arrastre es de otro programa (OLE): el mouse es suyo y Slint no se entera. Windows avisa por donde pasa a la
//! ventana que se anote. winit ya anota la suya, que no dice el lugar y muestra que se puede soltar: se la cambia.
//!
//! La miniatura de lo que se lleva en la mano no se dibuja aca, a proposito: mide 96 px y tapa el icono que se elige.

use crate::{monitores, ventanas};
use std::cell::RefCell;
use std::time::Duration;
use windows::core::{implement, Ref, Result};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, RevokeDragDrop, DROPEFFECT, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;

/// Lo que hay que quedarse sobre un icono. La marca que se llena en ui/barra.slint y ui/panel-tareas.slint dura lo mismo.
pub const ESPERA: Duration = Duration::from_millis(500);

/// Por donde va el arrastre, en pixeles del escritorio; None = se fue o se solto.
type Aviso = Box<dyn Fn(Option<(i32, i32)>)>;

thread_local! {
    /// Las ventanas que esperan a existir para anotarse, por su titulo.
    static PENDIENTES: RefCell<Vec<(String, Aviso)>> = RefCell::default();
}

/// Pide que `aviso` se entere de lo que se arrastre sobre la ventana con ese titulo.
pub fn recibir(titulo: String, aviso: impl Fn(Option<(i32, i32)>) + 'static) {
    PENDIENTES.with(|p| p.borrow_mut().push((titulo, Box::new(aviso))));
}

/// Con las ventanas ya creadas, las anota. En el hilo de las ventanas.
pub fn registrar() {
    for (titulo, aviso) in PENDIENTES.take() {
        let ventana = HWND(monitores::ventana(&titulo) as *mut _);
        let destino: IDropTarget = Destino(aviso).into();
        let r = unsafe {
            let _ = RevokeDragDrop(ventana);
            RegisterDragDrop(ventana, &destino)
        };
        if let Err(e) = r {
            crate::registro::anotar(&format!("arrastrar archivos sobre {titulo}: {e}"));
        }
    }
}

#[implement(IDropTarget)]
struct Destino(Aviso);

#[allow(non_snake_case)]
impl IDropTarget_Impl for Destino_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        efecto: *mut DROPEFFECT,
    ) -> Result<()> {
        ventanas::empezo_un_arrastre();
        unsafe { *efecto = DROPEFFECT_NONE };
        (self.0)(Some((pt.x, pt.y)));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, efecto: *mut DROPEFFECT) -> Result<()> {
        unsafe { *efecto = DROPEFFECT_NONE };
        (self.0)(Some((pt.x, pt.y)));
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        (self.0)(None);
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        efecto: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe { *efecto = DROPEFFECT_NONE };
        (self.0)(None);
        Ok(())
    }
}
