//! Edge con los colores de Ferraria (CAE-119). Edge no deja cambiar la forma de su ventana, solo los colores, asi
//! que Ferraria le arma dos extensiones en la carpeta `edge-ferraria`, al lado de su configuracion:
//!
//! - `tema`: un tema con la paleta de Ferraria. Edge lo lee al cargarlo: con otra paleta hay que volver a cargarlo.
//! - `pestana`: la pestana nueva con la cara de Ferraria (ver `edge/pestana`). Lee los colores y el fondo cada vez
//!   que se abre, asi que sigue sola a la paleta.
//!
//! Se cargan una vez en Edge, con "Cargar desempaquetada" en edge://extensions (con el modo de desarrollador).

use crate::tema::Paleta;
use std::path::{Path, PathBuf};

/// Lo fijo de la pestana nueva, tal como esta en `edge/pestana` y en `ui/fuentes`.
const PESTANA: [(&str, &[u8]); 9] = [
    (
        "manifest.json",
        include_bytes!("../edge/pestana/manifest.json"),
    ),
    ("nueva.html", include_bytes!("../edge/pestana/nueva.html")),
    ("nueva.css", include_bytes!("../edge/pestana/nueva.css")),
    ("nueva.js", include_bytes!("../edge/pestana/nueva.js")),
    (
        "fuentes/Rubik-Bold.ttf",
        include_bytes!("../ui/fuentes/Rubik-Bold.ttf"),
    ),
    (
        "fuentes/Rubik-Medium.ttf",
        include_bytes!("../ui/fuentes/Rubik-Medium.ttf"),
    ),
    (
        "fuentes/Rubik-Regular.ttf",
        include_bytes!("../ui/fuentes/Rubik-Regular.ttf"),
    ),
    (
        "fuentes/GoogleSansFlex-Regular.ttf",
        include_bytes!("../ui/fuentes/GoogleSansFlex-Regular.ttf"),
    ),
    (
        "fuentes/GoogleSansFlex-Medium.ttf",
        include_bytes!("../ui/fuentes/GoogleSansFlex-Medium.ttf"),
    ),
];

/// Los roles que usa la pestana nueva.
const ROLES: [&str; 11] = [
    "surface",
    "surfaceContainer",
    "surfaceContainerHigh",
    "onSurface",
    "onSurfaceVariant",
    "outlineVariant",
    "primary",
    "secondary",
    "tertiary",
    "onPrimary",
    "primaryContainer",
];

/// Lo que va en cada parte de la ventana de Edge.
const TEMA: [(&str, &str); 12] = [
    ("frame", "surface"),
    ("frame_inactive", "surface"),
    ("toolbar", "surfaceContainer"),
    ("tab_text", "onSurface"),
    ("tab_background_text", "onSurfaceVariant"),
    ("toolbar_text", "onSurface"),
    ("toolbar_button_icon", "onSurfaceVariant"),
    ("bookmark_text", "onSurfaceVariant"),
    ("omnibox_background", "surfaceContainerHigh"),
    ("omnibox_text", "onSurface"),
    ("ntp_background", "surface"),
    ("ntp_text", "onSurface"),
];

pub fn carpeta() -> PathBuf {
    crate::config::carpeta().join("edge-ferraria")
}

/// Escribe las dos extensiones con esta paleta y este fondo.
pub fn escribir(p: &Paleta, fondo: Option<&Path>) {
    if let Err(e) = intentar(&carpeta(), p, fondo) {
        eprintln!("Edge: no se pudo escribir la carpeta de Ferraria: {e}");
    }
}

fn intentar(dir: &Path, p: &Paleta, fondo: Option<&Path>) -> std::io::Result<()> {
    let pestana = dir.join("pestana");
    std::fs::create_dir_all(pestana.join("fuentes"))?;
    for (nombre, datos) in PESTANA {
        let ruta = pestana.join(nombre);
        // Solo si cambio: Edge mira estos archivos
        if std::fs::read(&ruta).ok().as_deref() != Some(datos) {
            std::fs::write(ruta, datos)?;
        }
    }
    let fondo = copiar_fondo(&pestana, fondo);
    std::fs::write(pestana.join("colores.js"), colores_js(p, fondo.as_deref()))?;

    let tema = dir.join("tema");
    std::fs::create_dir_all(&tema)?;
    std::fs::write(tema.join("manifest.json"), tema_json(p))
}

/// Copia el fondo al lado de la pestana (Edge no deja leer otras carpetas). Devuelve como pedirlo.
fn copiar_fondo(pestana: &Path, fondo: Option<&Path>) -> Option<String> {
    let fondo = fondo?;
    let ext = fondo.extension()?.to_str()?.to_ascii_lowercase();
    let nombre = format!("fondo.{ext}");
    // Los fondos de antes, con otra extension
    for viejo in ["jpg", "jpeg", "png", "gif"].map(|e| pestana.join(format!("fondo.{e}"))) {
        let _ = std::fs::remove_file(viejo);
    }
    std::fs::copy(fondo, pestana.join(&nombre)).ok()?;
    // Con la hora en el nombre que se pide, Edge no muestra el de antes guardado
    let cuando = (std::fs::metadata(fondo).and_then(|m| m.modified()).ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!("{nombre}?v={cuando}"))
}

pub fn hex(c: slint::Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

fn rgb(c: slint::Color) -> String {
    format!("{}, {}, {}", c.red(), c.green(), c.blue())
}

fn colores_js(p: &Paleta, fondo: Option<&str>) -> String {
    let mut colores = serde_json::Map::new();
    for rol in ROLES {
        let c = p.de(rol);
        colores.insert(rol.into(), hex(c).into());
        colores.insert(format!("{rol}-rgb"), rgb(c).into());
    }
    let datos = serde_json::json!({ "colores": colores, "fondo": fondo });
    format!(
        "// Lo escribe Ferraria cuando cambia su paleta (CAE-119).\nwindow.FERRARIA = {datos};\n"
    )
}

fn tema_json(p: &Paleta) -> String {
    let colores: serde_json::Map<String, serde_json::Value> = TEMA
        .iter()
        .map(|(parte, rol)| {
            let c = p.de(rol);
            (
                parte.to_string(),
                serde_json::json!([c.red(), c.green(), c.blue()]),
            )
        })
        .collect();
    let m = serde_json::json!({
        "manifest_version": 3,
        "name": "Ferraria - Colors",
        "version": "1.0",
        "description": "The colors of Ferraria, taken from your wallpaper. Reload it here after the colors change.",
        "theme": { "colors": colores },
    });
    serde_json::to_string_pretty(&m).unwrap_or_default()
}
