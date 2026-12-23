//! Lo que se escribe de corrido, con su dia y su hora: "dentista el viernes a las 10". Un solo lector para la agenda
//! (/agenda) y para los pendientes, asi lo mismo se entiende igual en los dos (CAE-170).

use crate::agenda;

pub struct Dicho {
    /// Lo que queda al sacarle el dia y la hora; puede quedar vacio
    pub texto: String,
    /// AAAA-MM-DD
    pub fecha: Option<String>,
    /// HH:MM
    pub hora: Option<String>,
    /// Cada cuantos dias (0 = una vez)
    pub repetir: u32,
}

/// Entiende castellano e ingles, y la fecha va al final o al principio. `ahora`, "14:05": una hora que ya paso, sin
/// fecha, es para mañana.
pub fn leer(texto: &str, hoy: &str, ahora: &str) -> Dicho {
    const SEMANA: [&str; 14] = [
        "lunes",
        "martes",
        "miercoles",
        "jueves",
        "viernes",
        "sabado",
        "domingo",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    let limpia = |p: &str| {
        crate::lanzador::normal(p)
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string()
    };
    let numero = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let mut p: Vec<&str> = texto.split_whitespace().collect();
    // Las palabritas que quedan colgadas al sacar lo que venia despues
    let sin_colgadas = |p: &mut Vec<&str>, hasta: usize, cuales: &[&str]| {
        let mut i = hasta;
        while i > 0 && cuales.contains(&limpia(p[i - 1]).as_str()) {
            i -= 1;
            p.remove(i);
        }
    };

    // La hora: "15:00", "9hs", "6 pm", "a las 9"
    let mut hora = None;
    for i in (0..p.len()).rev() {
        let esta = limpia(p[i]);
        let sigue = p.get(i + 1).map(|s| limpia(s)).unwrap_or_default();
        let antes = i.checked_sub(1).map(|j| limpia(p[j])).unwrap_or_default();
        let tras = ["las", "at"].contains(&antes.as_str());
        // "Salio 3:2" no es una hora, y "estudiar 2h" es cuanto dura
        let con_puntos = |x: &str| {
            let x = x.trim_end_matches(char::is_alphabetic);
            x.split_once(':').is_none_or(|(_, m)| m.len() == 2)
        };
        let con_h = |x: &str| {
            let n = x.strip_suffix('h');
            n.is_some_and(|n| tras || n.contains(':') || n.parse().is_ok_and(|n: u8| n > 12))
        };
        let sola = numero(esta.trim_end_matches(char::is_alphabetic)) || esta.contains(':');
        let sola = sola
            && (esta.contains(':') && numero(&esta.replace(':', ""))
                || con_h(&esta)
                || ["hs", "am", "pm"]
                    .iter()
                    .any(|s| esta.strip_suffix(s).is_some_and(|n| !n.is_empty())));
        let con_otra = numero(&esta) && ["hs", "am", "pm"].contains(&sigue.as_str());
        let tras = numero(&esta) && tras;
        if !con_puntos(&esta)
            || !esta.starts_with(|c: char| c.is_ascii_digit())
            || !(sola || con_otra || tras)
        {
            continue;
        }
        let dicha = if con_otra {
            format!("{esta}{sigue}")
        } else {
            esta
        };
        if let Ok(Some(h)) = agenda::entender_hora(&dicha) {
            hora = Some(h);
            p.drain(i..=i + usize::from(con_otra));
            sin_colgadas(&mut p, i, &["las", "la", "a", "at"]);
            break;
        }
    }

    // El dia, al final o al principio; con una hora, en cualquier lado. Los nombres de los dias, enteros: "mar" tambien es el mar
    let es_fecha = |v: &[&str]| -> bool {
        let v: Vec<String> = v.iter().map(|x| limpia(x)).collect();
        let junto = v.join(" ");
        match v.len() {
            1 => {
                let partes: Vec<&str> = junto.split('/').collect();
                ["hoy", "today", "manana", "tomorrow"].contains(&junto.as_str())
                    || SEMANA.contains(&junto.as_str())
                    || agenda::dia_de(&junto).is_some()
                    || ((2..=3).contains(&partes.len()) && partes.iter().all(|x| numero(x)))
            }
            2 => junto == "pasado manana",
            3 => {
                junto == "day after tomorrow"
                    || (["en", "in"].contains(&v[0].as_str())
                        && numero(&v[1])
                        && ["dia", "semana", "day", "week"]
                            .iter()
                            .any(|u| v[2].starts_with(u)))
            }
            _ => false,
        }
    };
    let (mut fecha, mut repetir) = (None, 0);
    'todo: for largo in [3, 2, 1] {
        if p.len() < largo {
            continue;
        }
        let mut lugares = vec![p.len() - largo, 0];
        if hora.is_some() {
            lugares.extend((0..p.len() - largo).rev());
        }
        for desde in lugares {
            if !es_fecha(&p[desde..desde + largo]) {
                continue;
            }
            let antes = desde.checked_sub(1).map(|j| limpia(p[j]));
            let antes = antes.unwrap_or_default();
            let dicha = p[desde..desde + largo]
                .iter()
                .map(|x| limpia(x))
                .collect::<Vec<_>>()
                .join(" ");
            // "a la mañana", "esta mañana": no es el dia que viene
            if dicha == "manana" && ["la", "esta", "una"].contains(&antes.as_str()) {
                continue;
            }
            if let Ok(Some(f)) = agenda::entender_fecha(&dicha, hoy) {
                // "martes 19:00" un martes a la tarde es hoy; sin hora, o si ya paso, el que viene
                let falta = hora.as_deref().is_some_and(|h| h > ahora);
                let una = SEMANA.contains(&dicha.as_str()) && f == agenda::sumar(hoy, 7);
                fecha = Some(if una && falta { hoy.into() } else { f });
                if SEMANA.contains(&dicha.as_str()) && ["cada", "every"].contains(&antes.as_str()) {
                    repetir = 7;
                }
                p.drain(desde..desde + largo);
                let cuales = [
                    "el", "para", "on", "for", "by", "este", "this", "cada", "every",
                ];
                sin_colgadas(&mut p, desde, &cuales);
                break 'todo;
            }
        }
    }
    let titulo = p.join(" ");
    let titulo = titulo.trim_matches([',', '-', ' ']);
    if fecha.is_none() && hora.is_some() {
        let paso = hora.as_deref().is_some_and(|h| h <= ahora);
        fecha = Some(agenda::sumar(hoy, paso.into()));
    }
    Dicho {
        texto: titulo.into(),
        fecha,
        hora,
        repetir,
    }
}
