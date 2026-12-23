//! El historial del portapapeles de Windows (CAE-58), el de Win+V. Ferraria no guarda nada: lo lee al abrir ese
//! modo. Windows ya deja afuera lo que las apps piden no guardar (los gestores de contrasenas).

use crate::idioma::tr;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{Result, HSTRING};
use windows::ApplicationModel::DataTransfer::{
    Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackage,
    SetHistoryItemAsContentStatus, StandardDataFormats,
};
use windows::Foundation::EventHandler;
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;

/// Cuantas veces Windows aviso que cambio el historial: tambien al borrarlo, que no cambia el portapapeles.
static CAMBIOS: AtomicU32 = AtomicU32::new(0);

pub fn mirar() {
    let _ = Clipboard::HistoryChanged(&EventHandler::new(|_, _| {
        CAMBIOS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }));
}

/// Un numero que es otro si se copio o se borro algo.
pub fn cambio() -> u32 {
    unsafe { GetClipboardSequenceNumber() }.wrapping_add(CAMBIOS.load(Ordering::Relaxed))
}

pub fn prendido() -> bool {
    Clipboard::IsHistoryEnabled().unwrap_or(false)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Clase {
    Texto,
    Imagen,
    Archivos,
    Otro,
}

#[derive(Clone)]
pub struct Copiado {
    pub clase: Clase,
    pub texto: String,
    /// En la hora de Windows (100 ns desde 1601)
    pub hora: i64,
    item: ClipboardHistoryItem,
}

/// De lo ultimo a lo mas viejo. None = el historial esta apagado en Windows. Windows solo contesta si la
/// ventana de Ferraria tiene el teclado, y solo en el hilo de las ventanas (como todo lo de aca).
pub async fn leer() -> Result<Option<Vec<Copiado>>> {
    if !Clipboard::IsHistoryEnabled()? {
        return Ok(None);
    }
    let r = Clipboard::GetHistoryItemsAsync()?.await?;
    match r.Status()? {
        ClipboardHistoryItemsResultStatus::Success => {}
        ClipboardHistoryItemsResultStatus::ClipboardHistoryDisabled => return Ok(None),
        _ => {
            return Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_ACCESSDENIED,
            ))
        }
    }
    let mut v = Vec::new();
    for item in r.Items()? {
        let c = item.Content()?;
        let tiene = |f: Result<HSTRING>| f.and_then(|f| c.Contains(&f)).unwrap_or(false);
        let (clase, texto) = if tiene(StandardDataFormats::Text()) {
            let t = match c.GetTextAsync() {
                Ok(t) => t.await.unwrap_or_default(),
                Err(_) => HSTRING::new(),
            };
            (Clase::Texto, t.to_string())
        } else if tiene(StandardDataFormats::Bitmap()) {
            (Clase::Imagen, String::new())
        } else if tiene(StandardDataFormats::StorageItems()) {
            (Clase::Archivos, String::new())
        } else {
            (Clase::Otro, String::new())
        };
        v.push(Copiado {
            clase,
            texto,
            hora: item.Timestamp()?.UniversalTime,
            item,
        });
    }
    Ok(Some(v))
}

impl Copiado {
    /// El icono, y el primer renglon o que es.
    pub fn decir(&self) -> (&'static str, String) {
        let linea = self.texto.lines().map(str::trim).find(|l| !l.is_empty());
        let (icono, titulo) = match self.clase {
            Clase::Texto => ("\u{e26c}", linea.unwrap_or(tr("Empty text"))),
            Clase::Imagen => ("\u{e3f4}", tr("Image")),
            Clase::Archivos => ("\u{e873}", tr("Files")),
            Clase::Otro => ("\u{e14f}", tr("Content")),
        };
        // Puede ser un archivo entero en una linea
        (icono, titulo.chars().take(200).collect())
    }

    /// Lo pone como lo ultimo copiado.
    pub fn poner(&self) -> bool {
        // Sin el teclado, Windows contesta bien pero con AccessDenied
        Clipboard::SetHistoryItemAsContent(&self.item)
            .is_ok_and(|r| r == SetHistoryItemAsContentStatus::Success)
    }
}

/// Copia un texto. Queda aunque Ferraria se cierre.
pub fn copiar(t: &str) -> bool {
    let hacer = || {
        let p = DataPackage::new()?;
        p.SetText(&HSTRING::from(t))?;
        Clipboard::SetContent(&p)?;
        Clipboard::Flush()
    };
    // Otro programa lo puede tener agarrado un instante
    (0..4).any(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        hacer().is_ok()
    })
}
