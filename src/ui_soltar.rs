//! Traer un programa adelante con un archivo en la mano (CAE-151): si se arrastra algo desde otro programa y se lo
//! deja un momento sobre un icono de la barra, su ventana pasa adelante sin cortar el arrastre, como en la barra de
//! Windows. En la barra no se suelta nada; en un mail que se escribe si, y queda adjunto (CAE-158).
//!
//! Ese arrastre es de otro programa (OLE): el mouse es suyo y Slint no se entera. Windows avisa por donde pasa a la
//! ventana que se anote. winit ya anota la suya, que no dice el lugar y muestra que se puede soltar: se la cambia.
//!
//! La miniatura de lo que se lleva en la mano no se dibuja aca, a proposito: mide 96 px y tapa el icono que se elige.

use crate::{monitores, ventanas};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Duration;
use windows::core::{implement, Ref, Result};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// Lo que hay que quedarse sobre un icono. La marca que se llena en ui/barra.slint y ui/panel-tareas.slint dura lo mismo.
pub const ESPERA: Duration = Duration::from_millis(500);

/// Por donde va el arrastre, en pixeles del escritorio; None = se fue o se solto.
type Aviso = Box<dyn Fn(Option<(i32, i32)>)>;

/// Una ventana donde se pueden soltar archivos.
#[implement(IDropTarget)]
struct Buzon {
    /// true = hay archivos encima; false = se fueron
    encima: Box<dyn Fn(bool)>,
    deja: Box<dyn Fn(Vec<PathBuf>)>,
    /// Lo que se arrastra son archivos
    sirve: Cell<bool>,
}

thread_local! {
    static BUZONES: RefCell<Vec<(String, Buzon)>> = RefCell::default();
    /// Las ventanas que esperan a existir para anotarse, por su titulo.
    static PENDIENTES: RefCell<Vec<(String, Aviso)>> = RefCell::default();
}

/// Pide que `aviso` se entere de lo que se arrastre sobre la ventana con ese titulo.
pub fn recibir(titulo: String, aviso: impl Fn(Option<(i32, i32)>) + 'static) {
    PENDIENTES.with(|p| p.borrow_mut().push((titulo, Box::new(aviso))));
}

/// Pide que en la ventana con ese titulo se puedan soltar archivos.
pub fn recibir_archivos(
    titulo: &str,
    encima: impl Fn(bool) + 'static,
    deja: impl Fn(Vec<PathBuf>) + 'static,
) {
    let b = Buzon {
        encima: Box::new(encima),
        deja: Box::new(deja),
        sirve: Cell::new(false),
    };
    BUZONES.with(|p| p.borrow_mut().push((titulo.into(), b)));
}

/// Con las ventanas ya creadas, las anota. En el hilo de las ventanas.
pub fn registrar() {
    let mut todos: Vec<(String, IDropTarget)> = Vec::new();
    for (titulo, aviso) in PENDIENTES.take() {
        todos.push((titulo, Destino(aviso).into()));
    }
    for (titulo, b) in BUZONES.take() {
        todos.push((titulo, b.into()));
    }
    for (titulo, destino) in todos {
        let ventana = HWND(monitores::ventana(&titulo) as *mut _);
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

/// Los archivos de lo que se arrastra. Vacio = es otra cosa: un texto, una foto del navegador.
fn archivos(d: Ref<IDataObject>) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let que = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let Some(mut m) = d.ok().ok().and_then(|d| unsafe { d.GetData(&que) }.ok()) else {
        return Vec::new();
    };
    unsafe {
        let h = HDROP(m.u.hGlobal.0);
        let v = (0..DragQueryFileW(h, u32::MAX, None))
            .map(|i| {
                let mut t = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut t)) as usize;
                std::ffi::OsString::from_wide(&t[..n]).into()
            })
            .collect();
        ReleaseStgMedium(&mut m);
        v
    }
}

impl Buzon {
    /// De lo que deja el otro programa, copiar. Nunca mover: el archivo se queda donde estaba.
    fn efecto(&self, efecto: *mut DROPEFFECT) {
        unsafe {
            let deja = *efecto;
            *efecto = match () {
                _ if !self.sirve.get() => DROPEFFECT_NONE,
                _ if deja.0 & DROPEFFECT_COPY.0 != 0 => DROPEFFECT_COPY,
                _ => DROPEFFECT(deja.0 & DROPEFFECT_LINK.0),
            };
        }
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Buzon_Impl {
    fn DragEnter(
        &self,
        d: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        efecto: *mut DROPEFFECT,
    ) -> Result<()> {
        self.sirve.set(!archivos(d).is_empty());
        self.efecto(efecto);
        (self.encima)(self.sirve.get());
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, efecto: *mut DROPEFFECT) -> Result<()> {
        self.efecto(efecto);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        (self.encima)(false);
        Ok(())
    }

    fn Drop(
        &self,
        d: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        efecto: *mut DROPEFFECT,
    ) -> Result<()> {
        self.efecto(efecto);
        (self.encima)(false);
        let v = archivos(d);
        if !v.is_empty() {
            (self.deja)(v);
        }
        Ok(())
    }
}
