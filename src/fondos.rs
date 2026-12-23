//! Los fondos para elegir (CAE-58): los de Wallpaper Engine si esta abierto; si no, las imagenes de una carpeta.

use crate::{config, medios, tema};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Fondo {
    pub nombre: String,
    /// Lo que se aplica: el project.json de Wallpaper Engine, o la imagen
    pub ruta: PathBuf,
    pub vista: PathBuf,
}

impl Fondo {
    /// Si es el que tiene esa vista previa (la que devuelve `actual`).
    pub fn es(&self, vista: &Path) -> bool {
        let igual = |a: &Path, b: &Path| {
            let t = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
            t(a) == t(b)
        };
        match (self.ruta.ends_with("project.json"), vista.parent()) {
            (true, Some(c)) => self.ruta.parent().is_some_and(|r| igual(r, c)),
            _ => igual(&self.ruta, vista),
        }
    }
}

/// El codigo de Wallpaper Engine en Steam: asi se llama la carpeta de lo suscripto.
const TALLER: &str = r"workshop\content\431960";

/// Todos, por nombre. Lee muchos archivos: va en un hilo aparte.
pub fn lista(carpeta: &str) -> Vec<Fondo> {
    let mut v = match tema::programa_de_fondos() {
        Some(exe) => de_wallpaper_engine(&exe),
        None => de_carpeta(Path::new(&config::expandir(carpeta))),
    };
    v.sort_by_cached_key(|f| crate::lanzador::normal(&f.nombre));
    v
}

fn de_wallpaper_engine(exe: &Path) -> Vec<Fondo> {
    let Some(casa) = exe.parent() else {
        return Vec::new();
    };
    // ...\steamapps\common\wallpaper_engine
    let taller = casa.ancestors().nth(2).map(|s| s.join(TALLER));
    let propios = casa.join(r"projects\myprojects");
    taller
        .into_iter()
        .chain([propios])
        .filter_map(|c| std::fs::read_dir(c).ok())
        .flatten()
        .filter_map(|d| proyecto(&d.ok()?.path()))
        .collect()
}

fn proyecto(carpeta: &Path) -> Option<Fondo> {
    let ruta = carpeta.join("project.json");
    let t = std::fs::read_to_string(&ruta).ok()?;
    let j: serde_json::Value = serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()?;
    // Los que no tienen tipo son agregados (efectos, partes de otros), no fondos
    j["type"].as_str().filter(|t| !t.is_empty())?;
    let vista = carpeta.join(j["preview"].as_str().filter(|p| !p.is_empty())?);
    vista.is_file().then(|| Fondo {
        nombre: j["title"]
            .as_str()
            .unwrap_or(crate::idioma::tr("Untitled"))
            .trim()
            .into(),
        ruta,
        vista,
    })
}

fn de_carpeta(c: &Path) -> Vec<Fondo> {
    let Ok(d) = std::fs::read_dir(c) else {
        return Vec::new();
    };
    d.filter_map(|e| {
        let ruta = e.ok()?.path();
        tema::es_imagen(&ruta).then(|| Fondo {
            nombre: ruta
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            vista: ruta.clone(),
            ruta,
        })
    })
    .collect()
}

/// El que se ve ahora: se reconoce por su vista previa, que es de donde salen los colores.
pub fn actual() -> Option<PathBuf> {
    tema::imagen_del_fondo()
}

/// Las miniaturas de esas medidas en pixeles, con las esquinas redondas.
pub fn miniaturas<const N: usize>(
    vista: &Path,
    medidas: [(u32, u32); N],
    radio: f32,
) -> Option<[SharedPixelBuffer<Rgba8Pixel>; N]> {
    // Algunas vistas tienen otra extension que la suya: se mira el contenido
    let i = image::ImageReader::open(vista)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    Some(medidas.map(|m| medios::recortar(&i, m, radio)))
}

/// Lo pone en los `monitores`. Espera un poco entre uno y otro: va en un hilo aparte.
pub fn aplicar(f: &Fondo, monitores: usize) {
    if std::env::var_os("FERRARIA_ENSAYO").is_some() {
        return;
    }
    if f.ruta.ends_with("project.json") {
        // "-control" le habla al Wallpaper Engine que ya corre. Si se cerro, no se lo abre (AGENTS.md)
        for i in 0..monitores {
            let Some(exe) = tema::programa_de_fondos() else {
                return;
            };
            let _ = std::process::Command::new(exe)
                .args(["-control", "openWallpaper", "-file"])
                .arg(&f.ruta)
                .args(["-monitor", &i.to_string()])
                .spawn();
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        return;
    }
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
    };
    let mut r: Vec<u16> = f.ruta.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            r.as_mut_ptr().cast(),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_un_proyecto() {
        let d = std::env::temp_dir().join("ferraria-fondo");
        let _ = std::fs::create_dir_all(&d);
        std::fs::write(d.join("v.jpg"), "").unwrap();
        let poner = |t: &str| std::fs::write(d.join("project.json"), t).unwrap();
        poner("\u{feff}{\"title\":\" Mar \",\"type\":\"scene\",\"preview\":\"v.jpg\"}");
        let f = proyecto(&d).unwrap();
        assert_eq!(f.nombre, "Mar");
        assert!(f.es(&d.join("preview.gif")));
        assert!(!f.es(Path::new(r"C:\otro\preview.gif")));
        poner(r#"{"title":"Efecto","preview":"v.jpg"}"#);
        assert_eq!(proyecto(&d), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn los_de_esta_pc() {
        let v = lista("");
        println!("{} fondos", v.len());
        for f in v.iter().take(3) {
            let [m] = miniaturas(&f.vista, [(165, 93)], 12.0).unwrap();
            assert_eq!((m.width(), m.height()), (165, 93));
        }
    }
}
