//! Los archivos recientes de cada app del lanzador (CAE-94). Son los mismos que muestra Windows con clic derecho en el menu Inicio.

use windows::core::HSTRING;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{
    ApplicationDocumentLists, IApplicationDocumentLists, IShellItem, IShellLinkW, ADLT_RECENT,
    SIGDN_FILESYSPATH,
};

/// Las rutas de los ultimos archivos, el mas nuevo primero. Los que ya no estan en un disco de esta PC no van; los de
/// la red no se miran, porque con el servidor apagado tardaria. Hilo aparte, con COM iniciado.
pub fn archivos(id: &str, cuantos: usize) -> Vec<String> {
    leer(id, cuantos).unwrap_or_default()
}

fn leer(id: &str, cuantos: usize) -> windows::core::Result<Vec<String>> {
    let mut v: Vec<String> = Vec::new();
    unsafe {
        let l: IApplicationDocumentLists =
            CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_ALL)?;
        l.SetAppID(&HSTRING::from(id))?;
        let todos: IObjectArray = l.GetList(ADLT_RECENT, 0)?;
        for i in 0..todos.GetCount()? {
            if v.len() == cuantos {
                break;
            }
            let ruta = match todos.GetAt::<IShellItem>(i) {
                Ok(i) => i.GetDisplayName(SIGDN_FILESYSPATH).ok().and_then(|p| {
                    let t = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    t
                }),
                Err(_) => todos.GetAt::<IShellLinkW>(i).ok().and_then(|l| {
                    let mut b = [0u16; 1024];
                    l.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
                    let fin = b.iter().position(|c| *c == 0)?;
                    Some(String::from_utf16_lossy(&b[..fin]))
                }),
            };
            let Some(r) = ruta.filter(|r| !r.is_empty() && !v.contains(r)) else {
                continue;
            };
            if r.starts_with(r"\\") || std::path::Path::new(&r).exists() {
                v.push(r);
            }
        }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn da_los_que_hay() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        assert!(archivos("Ferraria.NoExiste", 6).is_empty());
        let v = archivos("Microsoft.Windows.Explorer", 3);
        assert!(v.len() <= 3 && v.iter().all(|r| !r.is_empty()));
    }
}
