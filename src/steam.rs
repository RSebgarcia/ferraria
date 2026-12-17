//! El menu de Steam en la bandeja (CAE-116). El suyo lo dibuja como una pagina web y no se puede leer: se arma uno
//! igual con los accesos que Steam publica (`steam://`) y los ultimos juegos de sus bibliotecas.

use crate::apps;
use crate::menu_nativo::Opcion;
use std::path::{Path, PathBuf};

/// Cuantos juegos se muestran, como en su menu.
const JUEGOS: usize = 5;
/// Wallpaper Engine esta en la biblioteca pero no es un juego, y lo arranca su servicio.
const NO_ES_JUEGO: &str = "431960";

/// El menu, si ese proceso es Steam.
pub fn menu(pid: u32) -> Option<Vec<Opcion>> {
    let exe = PathBuf::from(apps::ruta_del_proceso(pid)?);
    if !exe.file_name()?.eq_ignore_ascii_case("steam.exe") {
        return None;
    }
    let opcion = |texto: &str, abre: &str| Opcion {
        texto: texto.into(),
        abre: abre.into(),
        ..Default::default()
    };
    let linea = || Opcion {
        linea: true,
        ..Default::default()
    };
    let mut v: Vec<Opcion> = ultimos(exe.parent()?)
        .iter()
        .map(|(id, nombre)| opcion(nombre, &format!("steam://rungameid/{id}")))
        .collect();
    if !v.is_empty() {
        v.push(linea());
    }
    v.extend([
        opcion("Store", "steam://store"),
        opcion("Library", "steam://open/games"),
        opcion("Community", "steam://openurl/https://steamcommunity.com/"),
        opcion("Friends", "steam://open/friends"),
        opcion("Big Picture", "steam://open/bigpicture"),
        opcion("Settings", "steam://open/settings"),
        linea(),
        opcion("Exit Steam", "steam://exit"),
    ]);
    Some(v)
}

/// Codigo y nombre de los ultimos jugados, el mas reciente primero.
fn ultimos(steam: &Path) -> Vec<(String, String)> {
    let bibliotecas =
        std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut v: Vec<(u64, String, String)> = valores(&bibliotecas, "path")
        .filter_map(|b| std::fs::read_dir(Path::new(&b).join("steamapps")).ok())
        .flat_map(|d| d.flatten())
        .filter(|f| f.file_name().to_string_lossy().starts_with("appmanifest_"))
        .filter_map(|f| jugado(&std::fs::read_to_string(f.path()).ok()?))
        .collect();
    v.sort_by_key(|j| std::cmp::Reverse(j.0));
    (v.into_iter().take(JUEGOS))
        .map(|(_, id, nombre)| (id, nombre))
        .collect()
}

/// Cuando se jugo por ultima vez, el codigo y el nombre. None = nunca, o no es un juego.
fn jugado(ficha: &str) -> Option<(u64, String, String)> {
    let cuando = valores(ficha, "LastPlayed").next()?.parse().ok()?;
    let id = valores(ficha, "appid").next()?;
    let es_numero = id.bytes().all(|b| b.is_ascii_digit());
    if cuando == 0 || id == NO_ES_JUEGO || !es_numero {
        return None;
    }
    Some((cuando, id, valores(ficha, "name").next()?))
}

/// Los valores de esa clave en un archivo de Steam: renglones `"clave"  "valor"`.
fn valores<'a>(texto: &'a str, clave: &'a str) -> impl Iterator<Item = String> + 'a {
    texto.lines().filter_map(move |l| {
        let (k, v) = l.trim().strip_prefix('"')?.split_once('"')?;
        let v = v.trim().strip_prefix('"')?.strip_suffix('"')?;
        k.eq_ignore_ascii_case(clave)
            .then(|| v.replace("\\\\", "\\").replace("\\\"", "\""))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_la_ficha_de_un_juego() {
        let f = |id: &str, t: &str| {
            format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"PEAK\"\n\t\"LastPlayed\"\t\t\"{t}\"\n}}")
        };
        let peak = Some((17, "3527290".into(), "PEAK".into()));
        assert_eq!(jugado(&f("3527290", "17")), peak);
        assert_eq!(jugado(&f("3527290", "0")), None);
        assert_eq!(jugado(&f(NO_ES_JUEGO, "17")), None);
        let b = "\t\"path\"\t\t\"E:\\\\SteamLibrary\"";
        assert_eq!(valores(b, "path").next().unwrap(), r"E:\SteamLibrary");
    }
}
