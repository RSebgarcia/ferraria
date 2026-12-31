//! El idioma de Ferraria (CAE-161). Todo se escribe en ingles, y la traduccion sale de un solo archivo por idioma:
//! traducciones/es/LC_MESSAGES/ferraria.po. Las pantallas (`@tr` en los .slint) lo usan al compilar, y lo que se arma
//! aca, con `tr` y `frase`. Se elige en los ajustes y vale desde que se abre Ferraria.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

/// Los que hay: como se guardan y como se llaman a si mismos. El primero es el original.
pub const IDIOMAS: [(&str, &str); 2] = [("en", "English"), ("es", "Español")];

const ES: &str = include_str!("../traducciones/es/LC_MESSAGES/ferraria.po");

type Textos = HashMap<String, String>;

static PUESTO: OnceLock<(&'static str, Textos)> = OnceLock::new();

/// Al arrancar, antes de mostrar nada. Lo que no se conoce es ingles.
pub fn arrancar(cual: &str) {
    let hay = de_los_que_hay(cual);
    let textos = match hay {
        "es" => leer(ES),
        _ => Textos::new(),
    };
    let _ = PUESTO.set((hay, textos));
}

/// Lo que no se conoce es ingles.
pub fn de_los_que_hay(cual: &str) -> &'static str {
    let i = IDIOMAS.iter().find(|i| i.0 == cual);
    i.unwrap_or(&IDIOMAS[0]).0
}

/// Con el que se abrio Ferraria.
pub fn actual() -> &'static str {
    PUESTO.get().map_or("en", |p| p.0)
}

/// Un texto en el idioma elegido. Si no tiene traduccion, queda como esta.
pub fn tr(texto: &str) -> &str {
    let Some((_, textos)) = PUESTO.get() else {
        return texto;
    };
    textos.get(texto).map_or(texto, String::as_str)
}

/// Lo mismo, con datos en el lugar de cada {}: `frase("{} of {}", &[&2, &5])`. La traduccion los puede dar vuelta
/// con {0}, {1}…
pub fn frase(texto: &str, datos: &[&dyn Display]) -> String {
    let mut sale = String::new();
    let (mut resto, mut proximo) = (tr(texto), 0);
    while let Some((antes, despues)) = resto.split_once('{') {
        sale += antes;
        let Some((cual, sigue)) = despues.split_once('}') else {
            break;
        };
        let n = cual.parse().unwrap_or_else(|_| {
            proximo += 1;
            proximo - 1
        });
        if let Some(d) = datos.get(n) {
            sale += &d.to_string();
        }
        resto = sigue;
    }
    sale + resto
}

/// Desde el lunes, y desde enero.
pub const DIAS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
pub const MESES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// El nombre de un dia o de un mes con tres letras: "Wed", "mié".
pub fn corto(nombre: &str) -> String {
    tr(nombre).chars().take(3).collect()
}

/// Con la primera letra en mayuscula: en castellano los dias y los meses van en minuscula.
pub fn mayuscula(t: &str) -> String {
    let mut letras = t.chars();
    let primera = letras.next().into_iter().flat_map(char::to_uppercase);
    primera.chain(letras).collect()
}

/// Las entradas de un .po, cada una en un renglon.
fn leer(po: &str) -> Textos {
    let entre = |r: &str, que: &str| {
        let t = r.strip_prefix(que)?.trim().strip_prefix('"')?;
        Some(
            t.strip_suffix('"')?
                .replace("\\n", "\n")
                .replace("\\\"", "\""),
        )
    };
    let mut v = Textos::new();
    let mut id = String::new();
    for r in po.lines() {
        if let Some(t) = entre(r, "msgid ") {
            id = t;
        } else if let Some(t) = entre(r, "msgstr ") {
            if !id.is_empty() && !t.is_empty() {
                v.insert(std::mem::take(&mut id), t);
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn se_pueden_dar_vuelta_los_datos() {
        assert_eq!(frase("{} de {}", &[&2, &5]), "2 de 5");
        assert_eq!(frase("{1} de {0}", &[&"mayo", &4]), "4 de mayo");
        assert_eq!(mayuscula("miércoles"), "Miércoles");
    }

    /// Lo que se ve y no se traduce: nombres, ventanas de otros programas y los datos inventados de la prueba.
    const SIN_TRADUCIR: [&str; 29] = [
        "Ferraria - Restore the taskbar",
        "Ferraria - Colors",
        "Segoe UI Emoji",
        "The colors of Ferraria, taken from",
        "Ferraria - Editor",
        "Windows no dio",
        "No se va a saber",
        "GTA - YouTube",
        "Notas: plan",
        "Steam Linux",
        "Google Sans Flex Medium",
        "Rust, Slint,",
        "Xbox Game Bar",
        "The lights go out",
        "I hear the radio",
        "You said the rain",
        "And here it is",
        "The gallery opens",
        "Changes to the sales",
        "Quote for the website",
        "Photos from Saturday",
        "December bill",
        "Good morning. We changed",
        "Biblioteca del Sur",
        "The book you borrowed",
        "Meeting notes and",
        "I'm sending the notes",
        "Your bike is ready",
        "Your book is due",
    ];

    /// Las frases de un archivo que no estan marcadas: van en listas que se traducen al mostrarlas.
    fn sueltas(codigo: &str) -> Vec<String> {
        let renglones = codigo.lines().filter(|r| {
            let r = r.trim_start();
            !r.starts_with("//") && !["anotar(", "expect("].iter().any(|x| r.contains(x))
        });
        let comillas = |r: &str| -> Vec<String> {
            let v: Vec<&str> = r.split('"').collect();
            v.into_iter().skip(1).step_by(2).map(Into::into).collect()
        };
        renglones
            .filter(|r| !r.contains("\\\"") && !r.contains("'\"'"))
            .flat_map(comillas)
            .filter(|t| {
                t.starts_with(|c: char| c.is_ascii_uppercase())
                    && t.split(' ').count() > 2
                    && !t.contains(['{', '\\', '=', '+', '%'])
                    && !SIN_TRADUCIR.iter().any(|s| t.starts_with(s))
            })
            .collect()
    }

    /// Nombres propios, y los datos de muestra que src/ cambia antes de mostrar nada.
    const DE_MUESTRA: [&str; 20] = [
        "Google Sans Flex",
        "Material Symbols Rounded",
        "Ferraria Symbols Fill",
        "Thursday, December 10",
        "Thu, Dec 10",
        "Consolas",
        "Rubik",
        "Ink Free",
        "Spotify",
        "Jira",
        "YouTube",
        "Google Search",
        "Microsoft Edge",
        "Ethernet",
        "Bluetooth",
        "Wallpaper Engine",
        "Change Wallpaper",
        "Recent Wallpapers",
        "Mute",
        "Quit",
    ];

    /// Los textos de un .slint que se verian siempre en ingles: les falta el @tr (CAE-193).
    fn sin_marcar(codigo: &str) -> Vec<String> {
        let mut v = Vec::new();
        for r in codigo.lines() {
            let r = r.split("//").next().unwrap();
            if r.contains("\\\"") || r.trim_start().starts_with("import ") {
                continue;
            }
            let partes: Vec<&str> = r.split('"').collect();
            for i in (1..partes.len()).step_by(2) {
                let (antes, t) = (partes[i - 1].trim_end(), partes[i]);
                let mut letras = t.chars();
                let palabra = letras.next().is_some_and(|c| c.is_ascii_uppercase())
                    && letras.take(2).filter(|c| c.is_ascii_lowercase()).count() == 2;
                if palabra && !antes.ends_with("@tr(") && !DE_MUESTRA.contains(&t) {
                    v.push(t.to_string());
                }
            }
        }
        v
    }

    /// Los textos marcados de un archivo: lo que va entre comillas despues de cada `marca`.
    fn marcados(codigo: &str, marca: &str) -> Vec<String> {
        let mut v = Vec::new();
        for (i, _) in codigo.match_indices(marca) {
            // "str(" no es "tr("
            let antes = codigo[..i].chars().next_back();
            if marca != "@tr(" && antes.is_some_and(|c| c.is_alphanumeric() || "_@".contains(c)) {
                continue;
            }
            let Some(t) = codigo[i + marca.len()..].trim_start().strip_prefix('"') else {
                continue;
            };
            let (mut texto, mut letras) = (String::new(), t.chars());
            while let Some(c) = letras.next().filter(|c| *c != '"') {
                match c {
                    '\\' => match letras.next() {
                        Some('n') => texto.push('\n'),
                        // Un renglon partido
                        Some('\n' | '\r') => {
                            let resto = letras.as_str().trim_start();
                            letras = resto.chars();
                        }
                        Some(c) => texto.push(c),
                        None => {}
                    },
                    c => texto.push(c),
                }
            }
            v.push(texto);
        }
        v
    }

    fn archivos(carpeta: &Path, v: &mut Vec<std::path::PathBuf>) {
        for a in std::fs::read_dir(carpeta).unwrap().flatten() {
            match a.path() {
                p if p.is_dir() => archivos(&p, v),
                p => v.push(p),
            }
        }
    }

    /// Si falla, falta escribir ese texto en traducciones/es/LC_MESSAGES/ferraria.po
    #[test]
    fn no_falta_traducir_nada() {
        let es = leer(ES);
        let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut v = Vec::new();
        archivos(&raiz.join("src"), &mut v);
        archivos(&raiz.join("ui"), &mut v);
        let mut faltan = Vec::new();
        let mut hay = 0;
        for a in v.iter().filter(|a| !a.ends_with("idioma.rs")) {
            let Ok(codigo) = std::fs::read_to_string(a) else {
                continue;
            };
            let codigo = codigo.replace('\r', "");
            let codigo = codigo.split("#[cfg(test)]\nmod tests").next().unwrap();
            let marcas: &[&str] = match a.extension().and_then(|e| e.to_str()) {
                Some("slint") => &["@tr("],
                _ => &["tr(", "frase("],
            };
            // El conector de la agenda habla en castellano, y de_windows.rs ya trae cada nombre en los dos
            let nombre = a.file_name().unwrap().to_string_lossy();
            let con_sueltas = nombre.ends_with(".rs")
                && nombre != "ferraria-agenda.rs"
                && nombre != "de_windows.rs";
            let sueltas = if con_sueltas {
                sueltas(codigo)
            } else {
                Default::default()
            };
            let todos = marcas.iter().flat_map(|m| marcados(codigo, m));
            for t in todos.chain(sueltas) {
                hay += 1;
                if !es.contains_key(&t) {
                    faltan.push(format!("{}: {t}", a.display()));
                }
            }
        }
        assert!(hay > 600, "solo encontro {hay} textos");
        assert!(faltan.is_empty(), "sin traducir:\n{}", faltan.join("\n"));
    }

    /// Si falla, a ese texto le falta el @tr. Si es un nombre propio o un dato de muestra, va en DE_MUESTRA
    #[test]
    fn no_queda_nada_en_ingles_en_las_pantallas() {
        let mut v = Vec::new();
        archivos(&Path::new(env!("CARGO_MANIFEST_DIR")).join("ui"), &mut v);
        let mut faltan = Vec::new();
        for a in v
            .iter()
            .filter(|a| a.extension().is_some_and(|e| e == "slint"))
        {
            let codigo = std::fs::read_to_string(a).unwrap();
            faltan.extend((sin_marcar(&codigo).iter()).map(|t| format!("{}: {t}", a.display())));
        }
        assert!(faltan.is_empty(), "sin @tr:\n{}", faltan.join("\n"));
        assert_eq!(
            sin_marcar(r#"a: @tr("Uno"); b: c ? "Dos" : "tres"; // "Que""#),
            ["Dos"]
        );
    }

    /// Cada traduccion usa los mismos datos que el original, y no lleva rayas largas.
    #[test]
    fn las_traducciones_estan_bien_escritas() {
        for (en, es) in &leer(ES) {
            let huecos = |t: &str| t.matches('{').count();
            assert_eq!(huecos(en), huecos(es), "{en}");
            assert!(!es.contains(['—', '–']), "{es}");
        }
    }
}
