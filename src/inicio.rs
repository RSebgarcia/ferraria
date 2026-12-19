//! Las apps del menu Inicio (CAE-58): programas y apps de la Tienda, sus iconos y como abrirlas.

use crate::apps;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::core::{Interface, HSTRING};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SHCreateItemFromParsingName, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

pub struct App {
    /// Como la conoce Windows (AppUserModelID)
    pub id: String,
    pub nombre: String,
}

/// Todas, por orden alfabetico. Tarda: va en un hilo aparte, con COM iniciado.
pub fn lista() -> Vec<App> {
    let mut v: Vec<App> = (de_carpeta("shell:AppsFolder").unwrap_or_default())
        .into_iter()
        .filter(|(nombre, id)| !sobra(nombre, id))
        .map(|(nombre, id)| App { id, nombre })
        .collect();
    v.sort_by_cached_key(|a| crate::lanzador::normal(&a.nombre));
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// Lo que hay en una carpeta de Windows: (nombre, como la conoce la carpeta).
pub fn de_carpeta(ruta: &str) -> windows::core::Result<Vec<(String, String)>> {
    let mut v = Vec::new();
    unsafe {
        let carpeta: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(ruta), None)?;
        let todos: IEnumShellItems = carpeta.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut i = [None];
            let mut cuantos = 0;
            if todos.Next(&mut i, Some(&mut cuantos)).is_err() || cuantos == 0 {
                break;
            }
            let Some(i) = &i[0] else { break };
            let (Some(nombre), Some(id)) = (
                texto(i, SIGDN_NORMALDISPLAY),
                texto(i, SIGDN_PARENTRELATIVEPARSING),
            ) else {
                continue;
            };
            v.push((nombre, id));
        }
    }
    Ok(v)
}

unsafe fn texto(i: &IShellItem, cual: SIGDN) -> Option<String> {
    let p = i.GetDisplayName(cual).ok()?;
    let t = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    t.filter(|t| !t.is_empty())
}

/// Los desinstaladores, manuales y paginas web que los programas dejan en el menu Inicio.
fn sobra(nombre: &str, id: &str) -> bool {
    let (n, id) = (crate::lanzador::normal(nombre), id.to_lowercase());
    n.starts_with("uninstall")
        || n.starts_with("desinstalar")
        || id.starts_with("http:")
        || id.starts_with("https:")
        || [".url", ".chm", ".txt", ".html", ".htm", ".pdf"]
            .iter()
            .any(|e| id.ends_with(e))
}

/// De `lado` pixeles.
pub fn icono(id: &str, lado: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let ruta = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    let i: IShellItem = unsafe { SHCreateItemFromParsingName(&ruta, None) }.ok()?;
    apps::imagen(&i, lado)
}

/// Si es de la Tienda.
pub fn de_la_tienda(id: &str) -> bool {
    id.contains('!')
}

/// El archivo del programa (CAE-95). None en las apps de la Tienda y en lo que no es un archivo.
pub fn programa(id: &str) -> Option<String> {
    let ruta = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    unsafe {
        let i: IShellItem = SHCreateItemFromParsingName(&ruta, None).ok()?;
        let i: IShellItem2 = i.cast().ok()?;
        let p = i.GetString(&PKEY_Link_TargetParsingPath).ok()?;
        let t = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        t.filter(|t| std::path::Path::new(t).is_file())
    }
}

/// La pagina de Windows donde se desinstala: lo hace y lo confirma Windows, nunca Ferraria (CAE-95). None en lo
/// que es parte de Windows y en lo que no es un programa instalado.
pub fn desinstalar(id: &str, programa: Option<&str>) -> Option<String> {
    if let Some((familia, _)) = id.split_once('!') {
        // Con esa firma van los componentes de Windows
        return (!familia.ends_with("_cw5n1h2txyewy"))
            .then(|| format!("ms-settings:appsfeatures-app?{familia}"));
    }
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let de_windows = format!("{}\\", windows.to_lowercase());
    (!programa?.to_lowercase().starts_with(&de_windows)).then(|| "ms-settings:appsfeatures".into())
}

pub fn abrir(id: &str) {
    crate::sistema::abrir(&format!(r"shell:AppsFolder\{id}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_lo_que_sobra() {
        assert!(sobra("Uninstall Git", "x"));
        assert!(sobra("Manual", r"{GUID}\Cosa\manual.pdf"));
        assert!(!sobra("Microsoft Edge", "MSEdge"));
    }

    #[test]
    fn que_se_desinstala() {
        let tienda = desinstalar("Claude_pzs8sxrjxfjjc!Claude", None);
        assert_eq!(
            tienda.as_deref(),
            Some("ms-settings:appsfeatures-app?Claude_pzs8sxrjxfjjc")
        );
        assert!(desinstalar("windows.immersivecontrolpanel_cw5n1h2txyewy!x", None).is_none());
        assert!(desinstalar("x", Some(r"C:\Program Files\Git\git.exe")).is_some());
        assert!(desinstalar("steam://rungameid/1", None).is_none());
        let w = std::env::var("WINDIR").unwrap();
        assert!(desinstalar("x", Some(&format!(r"{w}\System32\cmd.exe"))).is_none());
    }

    #[test]
    fn lee_el_menu_inicio() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let v = lista();
        println!("{} apps", v.len());
        assert!(v.len() > 10);
        assert!(v.iter().any(|a| de_la_tienda(&a.id)));
        assert!(v.iter().take(5).any(|a| icono(&a.id, 32).is_some()));
    }
}
