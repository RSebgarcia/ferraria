//! Lo que Caelestia recuerda entre reinicios (CAE-21: los iconos ocultos de la bandeja).
//! Vive en caelestia-estado.toml, al lado de caelestia.toml. No va al repo: es de cada PC.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
pub struct Estado {
    /// Claves de los iconos de la bandeja que no se muestran en la barra.
    #[serde(default)]
    pub ocultos: Vec<String>,
    /// Orden elegido de los iconos de la bandeja (por clave); los que no estan van al final.
    #[serde(default)]
    pub orden: Vec<String>,
}

fn ruta() -> PathBuf {
    crate::config::carpeta().join("caelestia-estado.toml")
}

pub fn leer() -> Estado {
    std::fs::read_to_string(ruta())
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn guardar(e: &Estado) {
    if let Ok(t) = toml::to_string(e) {
        let _ = std::fs::write(ruta(), t);
    }
}
