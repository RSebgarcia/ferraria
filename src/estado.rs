//! Lo que Ferraria recuerda entre reinicios (CAE-21, CAE-65: el orden de la bandeja).
//! Vive en ferraria-estado.toml, al lado de ferraria.toml. No va al repo: es de cada PC.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
pub struct Estado {
    /// Orden elegido de los iconos de la bandeja (por clave); los que no estan van al final.
    #[serde(default)]
    pub orden: Vec<String>,
}

fn ruta() -> PathBuf {
    crate::config::carpeta().join("ferraria-estado.toml")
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
