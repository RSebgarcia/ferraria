//! El historial del portapapeles de Windows (CAE-58), el de Win+V. Ferraria no guarda nada: lo lee al abrir ese
//! modo. Windows ya deja afuera lo que las apps piden no guardar (los gestores de contrasenas).

use windows::core::{Result, HSTRING};
use windows::ApplicationModel::DataTransfer::{
    Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackage,
    StandardDataFormats,
};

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
    /// Lo pone como lo ultimo copiado.
    pub fn poner(&self) -> bool {
        Clipboard::SetHistoryItemAsContent(&self.item).is_ok()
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
