//! Los juegos instalados, para el lanzador (CAE-127): los de Steam y los del Riot Client, que no dejan acceso
//! directo en el menu Inicio.

use crate::steam;
use std::path::{Path, PathBuf};

pub struct Juego {
    pub nombre: String,
    /// De donde es: "Steam", "Riot"
    pub de: &'static str,
    /// Lo que se abre, y con que parametros
    pub abre: String,
    pub args: String,
    /// Una foto para el icono, o el programa del que sacarlo
    pub foto: Option<PathBuf>,
    pub icono_de: Option<PathBuf>,
}

/// Todos, por orden alfabetico. Lee archivos: va en un hilo aparte.
pub fn instalados() -> Vec<Juego> {
    let mut v = steam::juegos();
    v.extend(riot());
    v.sort_by_key(|j| j.nombre.to_lowercase());
    v
}

/// Los del Riot Client: una carpeta por juego al lado de la suya, en "Riot Games" de cualquier disco.
fn riot() -> Vec<Juego> {
    let mut v = Vec::new();
    for letra in 'C'..='Z' {
        let raiz = PathBuf::from(format!(r"{letra}:\Riot Games"));
        let cliente = raiz.join(r"Riot Client\RiotClientServices.exe");
        if !cliente.is_file() {
            continue;
        }
        let Ok(d) = std::fs::read_dir(&raiz) else {
            continue;
        };
        for c in d.flatten().filter(|c| c.path().is_dir()) {
            let nombre = c.file_name().to_string_lossy().into_owned();
            if nombre.eq_ignore_ascii_case("Riot Client") {
                continue;
            }
            let producto = nombre.to_lowercase().replace(' ', "_");
            v.push(Juego {
                icono_de: programa(&c.path()).or_else(|| programa(&c.path().join("Live"))),
                nombre,
                de: "Riot",
                abre: cliente.to_string_lossy().into_owned(),
                args: format!("--launch-product={producto} --launch-patchline=live"),
                foto: None,
            });
        }
    }
    v
}

/// El programa principal de esa carpeta, para su icono: no el que reporta errores ni el de la interfaz.
fn programa(carpeta: &Path) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(carpeta)
        .ok()?
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .filter(|p| {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            !["crash", "ux", "handler", "helper"]
                .iter()
                .any(|x| n.contains(x))
        })
        .collect();
    v.sort();
    v.into_iter().next()
}
