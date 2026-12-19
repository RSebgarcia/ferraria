//! Los juegos instalados, para el lanzador (CAE-127): los de Steam y los del Riot Client, que no dejan acceso
//! directo en el menu Inicio.

use crate::{apps, steam, ventanas};
use std::path::{Path, PathBuf};

pub struct Juego {
    pub nombre: String,
    /// De donde es: "Steam", "Riot"
    pub de: &'static str,
    /// Lo que se abre, y con que parametros
    pub abre: String,
    pub args: String,
    /// Donde esta instalado, y como va la instalacion segun Steam: cambia al terminar de bajarse
    pub carpeta: PathBuf,
    pub estado: String,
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
                carpeta: c.path(),
                estado: String::new(),
                foto: None,
            });
        }
    }
    v
}

/// Si la ventana de adelante es de un juego, por la carpeta de su programa (CAE-128).
pub fn adelante() -> bool {
    apps::ruta_del_exe(ventanas::activa() as _).is_some_and(|r| es_de_juego(&r))
}

fn es_de_juego(exe: &str) -> bool {
    let r = exe.to_lowercase().replace('/', "\\");
    let nombre = r.rsplit('\\').next().unwrap_or_default();
    (r.contains(r"\steamapps\common\") || r.contains(r"\riot games\"))
        && !r.contains(r"\wallpaper_engine\")
        && !nombre.contains("launcher")
}

/// Lo que viene con los juegos y no es el juego. dotnet (con el que corre tModLoader) lo usan otros programas.
const NO_SON: [&str; 14] = [
    "crash",
    "launcher",
    "redist",
    "setup",
    "install",
    "helper",
    "handler",
    "subprocess",
    "clientux",
    "runtime",
    "dotnet",
    "ffmpeg",
    "createdump",
    "busybox",
];

/// Los nombres de los programas de esos juegos, sin el .exe (CAE-128). Recorre sus carpetas: va en un hilo aparte.
pub fn programas(juegos: &[Juego]) -> Vec<String> {
    let mut v = Vec::new();
    for j in juegos {
        // Sin carpeta propia seria la de todos
        if j.carpeta.file_name().is_some_and(|n| n != "common") {
            juntar(&j.carpeta, 0, &mut v);
        }
    }
    v.sort();
    v.dedup();
    v
}

fn juntar(carpeta: &Path, hondo: u32, v: &mut Vec<String>) {
    for f in std::fs::read_dir(carpeta).into_iter().flatten().flatten() {
        let Ok(tipo) = f.file_type() else { continue };
        let ruta = f.path();
        if tipo.is_dir() {
            // El mas hondo es el de Unreal: Juego/Juego/Binaries/Win64
            if hondo < 4 {
                juntar(&ruta, hondo + 1, v);
            }
        } else if ruta
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            let nombre = ruta.file_stem().unwrap_or_default().to_string_lossy();
            let chico = nombre.to_lowercase();
            if !NO_SON.iter().any(|n| chico.contains(n)) {
                v.push(nombre.into_owned());
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_un_juego_por_su_carpeta() {
        let s = r"E:\SteamLibrary\steamapps\common\";
        assert!(es_de_juego(&format!(r"{s}Baldurs Gate 3\bin\bg3.exe")));
        assert!(es_de_juego(
            r"E:\Riot Games\League of Legends\Game\League of Legends.exe"
        ));
        assert!(!es_de_juego(&format!(
            r"{s}Baldurs Gate 3\Launcher\LariLauncher.exe"
        )));
        assert!(!es_de_juego(&format!(
            r"{s}wallpaper_engine\wallpaper64.exe"
        )));
        assert!(!es_de_juego(r"C:\Windows\explorer.exe"));
    }
}
