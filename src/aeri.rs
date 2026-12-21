//! Aeri con la cara de Ferraria (CAE-138). En la carpeta de datos de Aeri se escriben dos cosas:
//!
//! - `themes/ferraria.json`: el tema (formas, letra, iconos). Sale de `aeri/tema.json`, con los colores del
//!   momento. Aeri lo lee al abrirse.
//! - `theme.conf`: los colores solos. Aeri lo relee cada 2 segundos, asi que sigue al fondo sin reiniciarse.
//!
//! Se eligen una vez en Aeri: Settings, Themes, el tema Ferraria y Accent color "From file". Con Window material
//! "Acrylic", ademas, se ve el escritorio detras.

use crate::tema::Paleta;
use std::path::{Path, PathBuf};

const TEMA: &str = include_str!("../aeri/tema.json");
/// Con este renglon, `theme.conf` es de Ferraria. Sin el, lo escribio la persona y no se toca.
const FIRMA: &str = "# Ferraria writes this file. Delete this line to keep your own colors.";

const COLORES: [(&str, &str); 7] = [
    ("accent", "primary"),
    ("background", "surface"),
    ("surface", "surfaceContainer"),
    ("menu", "surfaceContainerHigh"),
    ("text", "onSurface"),
    ("text-dim", "onSurfaceVariant"),
    ("text-faint", "outline"),
];

/// Los dos archivos, ya con los colores puestos.
pub struct Archivos {
    tema: String,
    colores: String,
    /// Sin color de fondo: con uno, Aeri pinta opaca la barra de lo que suena
    con_vidrio: String,
}

pub fn armar(p: &Paleta) -> Archivos {
    let s = p.de("surface");
    let claro = u32::from(s.red()) + u32::from(s.green()) + u32::from(s.blue()) > 380;
    let colores = colores(p);
    let sin_fondo = |t: &&str| claro || !t.starts_with("background");
    Archivos {
        tema: tema(p, claro),
        con_vidrio: colores.split_inclusive('\n').filter(sin_fondo).collect(),
        colores,
    }
}

/// Los pone si Aeri esta (o sea, si ya se abrio alguna vez) y falta o cambio alguno.
pub fn poner(a: &Archivos) {
    let Some(datos) = std::env::var_os("APPDATA") else {
        return;
    };
    let datos = PathBuf::from(datos).join("ytm-rs").join("data");
    if datos.is_dir() {
        if let Err(e) = en(&datos, a) {
            eprintln!("Aeri: no se pudo escribir su tema: {e}");
        }
    }
}

fn en(datos: &Path, a: &Archivos) -> std::io::Result<()> {
    let ruta = datos.join("themes").join("ferraria.json");
    if std::fs::read_to_string(&ruta).ok().as_ref() != Some(&a.tema) {
        std::fs::create_dir_all(datos.join("themes"))?;
        std::fs::write(&ruta, &a.tema)?;
    }
    // Aeri guarda ahi el material de su ventana (Mica, Acrylic); sin elegir, "none" o nada
    let vidrio = std::fs::read_to_string(datos.join("backdrop"))
        .is_ok_and(|b| !matches!(b.trim(), "" | "none"));
    let colores = if vidrio { &a.con_vidrio } else { &a.colores };
    let ruta = datos.join("theme.conf");
    match std::fs::read(&ruta) {
        Ok(hay) if hay == colores.as_bytes() => Ok(()),
        Ok(hay) if !hay.starts_with(FIRMA.as_bytes()) => Ok(()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => std::fs::write(&ruta, colores),
    }
}

fn colores(p: &Paleta) -> String {
    let mut t = format!("{FIRMA}\n");
    for (nombre, rol) in COLORES {
        t += &format!("{nombre} = {}\n", crate::edge::hex(p.de(rol)));
    }
    t
}

/// El tema con cada "$rol" cambiado por su color. Aeri dibuja siempre oscura la pantalla de lo que suena: con una
/// paleta clara, los de noche son los invertidos.
fn tema(p: &Paleta, claro: bool) -> String {
    let hex = |rol| crate::edge::hex(p.de(rol));
    let segun = |dia, noche| hex(if claro { dia } else { noche });
    let mut partes = TEMA.split("\"$");
    let mut t = partes.next().unwrap_or_default().to_string();
    for parte in partes {
        let (rol, resto) = parte.split_once('"').unwrap_or((parte, ""));
        let color = match rol {
            "noche" => segun("inverseSurface", "surface"),
            "textoDeNoche" => segun("inverseOnSurface", "onSurface"),
            "suaveDeNoche" => segun("outlineVariant", "onSurfaceVariant"),
            "cantada" => segun("inversePrimary", "primary"),
            // Vacio: Aeri la saca de la oscura
            "dia" if !claro => String::new(),
            "dia" => hex("surface"),
            rol => hex(rol),
        };
        t += &format!("\"{color}\"{resto}");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tema;

    fn paleta(modo: &str) -> Paleta {
        tema::paleta(&tema::firma(&tema::Ajustes {
            esquema: "gruvbox/medium".into(),
            modo: modo.into(),
            ..Default::default()
        }))
    }

    #[test]
    fn el_tema_queda_completo() {
        for modo in ["oscuro", "claro"] {
            let a = armar(&paleta(modo));
            let v: serde_json::Value = serde_json::from_str(&a.tema).unwrap();
            assert_eq!(v["id"], "ferraria");
            // Un rol que no existe sale gris
            for t in [&a.tema, &a.colores] {
                assert!(!t.contains("\"$") && !t.contains("#808080"), "{modo}");
            }
            assert_eq!(v["background"]["solid_light"] == "", modo == "oscuro");
        }
    }

    #[test]
    fn no_pisa_los_colores_de_la_persona() {
        let d = std::env::temp_dir().join(format!("ferraria-aeri-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (noche, dia) = (armar(&paleta("oscuro")), armar(&paleta("claro")));
        let conf = d.join("theme.conf");
        en(&d, &noche).unwrap();
        en(&d, &dia).unwrap();
        assert_eq!(std::fs::read_to_string(&conf).unwrap(), dia.colores);
        std::fs::write(d.join("backdrop"), "acrylic").unwrap();
        en(&d, &noche).unwrap();
        let t = std::fs::read_to_string(&conf).unwrap();
        assert!(t.contains("accent") && !t.contains("background"));
        std::fs::write(&conf, "accent = #ff00aa\n").unwrap();
        en(&d, &noche).unwrap();
        assert_eq!(std::fs::read(&conf).unwrap(), b"accent = #ff00aa\n");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Deja los dos archivos en la carpeta FERRARIA_VOLCAR, para mirarlos en un Aeri de prueba.
    #[test]
    #[ignore]
    fn vuelca_el_tema_de_aeri() {
        let d = PathBuf::from(std::env::var_os("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR"));
        en(&d, &armar(&paleta(&std::env::var("MODO").unwrap()))).unwrap();
    }
}
