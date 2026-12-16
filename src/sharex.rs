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
// ponytail: solo donde lo pone su instalador; no mira la version de la Store ni la de Steam
fn programa() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"ShareX\ShareX.exe");
    p.is_file().then_some(p)
}

/// Le pide algo al ShareX abierto; si estaba cerrado, lo abre en la bandeja. false = no esta.
pub fn pedir(que: &str) -> bool {
    programa().is_some_and(|p| {
        let mut c = std::process::Command::new(p);
        c.args([&format!("-{que}"), "-silent"]).spawn().is_ok()
    })
}
