//! Los perfiles de Edge, Chrome y los otros navegadores de esa familia, para abrirlos desde el lanzador (CAE-163).
//! De la carpeta del navegador se lee solo "Local State", donde estan los nombres, y el icono que el mismo navegador le
//! hizo a cada perfil. Las contrasenas, las cookies y el historial estan en otros archivos, que no se abren.

use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub struct Perfil {
    /// La carpeta, que es como lo llama el navegador: "Profile 2"
    pub carpeta: String,
    pub nombre: String,
    /// La cuenta, si tiene una
    pub cuenta: String,
    pub icono: Option<String>,
}

/// Los de ese navegador, el ultimo usado primero. Vacio si no es un navegador o tiene uno solo: no hay que elegir.
pub fn de(id: &str, programa: &str) -> Vec<Perfil> {
    // Las paginas instaladas como app usan el mismo programa, con su perfil ya puesto
    if id.contains("_crx_") {
        return Vec::new();
    }
    let exe = Path::new(programa).file_stem().unwrap_or_default();
    let datos = match exe.to_string_lossy().to_lowercase().as_str() {
        "msedge" => r"Microsoft\Edge\User Data",
        "chrome" => r"Google\Chrome\User Data",
        "brave" => r"BraveSoftware\Brave-Browser\User Data",
        "vivaldi" => r"Vivaldi\User Data",
        _ => return Vec::new(),
    };
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let datos = PathBuf::from(local).join(datos);
    let texto = std::fs::read_to_string(datos.join("Local State")).unwrap_or_default();
    let mut v = leer(&texto);
    for p in &mut v {
        let carpeta = datos.join(&p.carpeta);
        p.icono = (["Edge Profile.ico", "Google Profile.ico"].iter())
            .map(|i| carpeta.join(i))
            .find(|i| i.is_file())
            .map(|i| i.to_string_lossy().into_owned());
    }
    v
}

fn leer(texto: &str) -> Vec<Perfil> {
    let v: Value = serde_json::from_str(texto).unwrap_or_default();
    let Some(todos) = v["profile"]["info_cache"].as_object() else {
        return Vec::new();
    };
    let mut v: Vec<(f64, Perfil)> = (todos.iter())
        .map(|(carpeta, p)| {
            let texto = |c: &str| p[c].as_str().unwrap_or_default().trim().to_string();
            let nombre = Some(texto("name")).filter(|n| !n.is_empty());
            let perfil = Perfil {
                nombre: nombre.unwrap_or_else(|| carpeta.clone()),
                cuenta: texto("user_name"),
                carpeta: carpeta.clone(),
                icono: None,
            };
            (p["active_time"].as_f64().unwrap_or_default(), perfil)
        })
        .collect();
    if v.len() < 2 {
        return Vec::new();
    }
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().map(|(_, p)| p).collect()
}

/// Abre el navegador con ese perfil.
pub fn abrir(programa: &str, carpeta: &str) -> std::io::Result<()> {
    std::process::Command::new(programa)
        .arg(format!("--profile-directory={carpeta}"))
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_los_perfiles() {
        let t = r#"{"profile":{"info_cache":{
            "Default":{"name":"Casa","active_time":10.5,"user_name":"nadia@roldan.example"},
            "Profile 2":{"name":"Taller","active_time":99.0},
            "Profile 3":{"name":" "}}}}"#;
        let v = leer(t);
        let nombres: Vec<_> = v.iter().map(|p| p.nombre.as_str()).collect();
        assert_eq!(nombres, ["Taller", "Casa", "Profile 3"]);
        assert_eq!(v[1].carpeta, "Default");
        assert_eq!(v[1].cuenta, "nadia@roldan.example");
        // Con uno solo no hay que elegir, y lo que no se entiende no rompe nada
        assert!(leer(r#"{"profile":{"info_cache":{"Default":{"name":"Casa"}}}}"#).is_empty());
        assert!(leer("").is_empty() && leer("{}").is_empty());
        // Ni otro programa ni una pagina instalada como app
        assert!(de("Paint", r"C:\Windows\mspaint.exe").is_empty());
        assert!(de("MSEdge._crx_abc", r"C:\x\msedge.exe").is_empty());
    }
}
