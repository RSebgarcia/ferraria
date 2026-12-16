//! Las capturas con ShareX, si esta instalado (CAE-107).

use std::path::PathBuf;

/// Los modos que Windows no tiene, o tiene a medias: icono, nombre, que hace y como le dice ShareX. En la tarjeta
/// de capturas son del 5 en adelante, en este orden.
pub const MODOS: [(&str, &str, &str, &str); 4] = [
    (
        "\u{eb51}",
        "Scrolling capture",
        "A long page, scrolled and joined by ShareX",
        "ScrollingCapture",
    ),
    (
        "\u{e069}",
        "Capture the window",
        "The active window, with ShareX",
        "ActiveWindow",
    ),
    (
        "\u{e30c}",
        "Capture the full screen",
        "Every monitor, with ShareX",
        "PrintScreen",
    ),
    (
        "\u{e7a3}",
        "Record a GIF",
        "An area of the screen, with ShareX",
        "ScreenRecorderGIF",
    ),
];

pub fn esta() -> bool {
    programa().is_some()
}

/// Si no esta, se usa lo de Windows.
// ponytail: donde lo pone su instalador o Steam (en su carpeta principal); no mira la version de la Store
fn programa() -> Option<PathBuf> {
    let instalador =
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join(r"ShareX\ShareX.exe"));
    let steam = carpeta_de_steam().map(|s| s.join(r"steamapps\common\ShareX\ShareX\ShareX.exe"));
    [instalador, steam]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

/// Donde esta instalado Steam, como lo anota el mismo Steam.
fn carpeta_de_steam() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let a = |t: &str| -> Vec<u16> { t.encode_utf16().chain([0]).collect() };
    let mut d = [0u16; 512];
    let mut n = size_of::<[u16; 512]>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            a(r"Software\Valve\Steam").as_ptr(),
            a("SteamPath").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            d.as_mut_ptr().cast(),
            &mut n,
        )
    };
    let largo = d.iter().position(|&c| c == 0).unwrap_or(d.len());
    (r == 0 && largo > 0).then(|| PathBuf::from(String::from_utf16_lossy(&d[..largo])))
}

/// Le pide algo al ShareX abierto; si estaba cerrado, lo abre en la bandeja. false = no esta.
pub fn pedir(que: &str) -> bool {
    programa().is_some_and(|p| {
        let mut c = std::process::Command::new(p);
        c.args([&format!("-{que}"), "-silent"]).spawn().is_ok()
    })
}
