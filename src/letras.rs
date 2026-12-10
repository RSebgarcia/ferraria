//! La letra de lo que suena (CAE-57), de LRCLIB, como Stellaria. Solo sale de esta PC el titulo y el artista,
//! y solo con la pestana Media a la vista. Se apaga en [tablero].

use crate::web;
use windows_sys::core::w;

/// Una linea y el segundo en que se canta.
pub type Linea = (f64, String);

/// None = no se pudo preguntar; vacia = no la tienen.
pub fn buscar(titulo: &str, artista: &str, largo: f64) -> Option<Vec<Linea>> {
    let mut pude = false;
    for (artista, titulo) in candidatos(titulo, artista) {
        let mut ruta = format!("/api/search?track_name={}", web::escapar(&titulo));
        if !artista.is_empty() {
            ruta += &format!("&artist_name={}", web::escapar(&artista));
        }
        let Some(r) = web::pedir(w!("lrclib.net"), &ruta) else {
            continue;
        };
        pude = true;
        if let Some(l) = elegir(&r, largo) {
            return Some(l);
        }
    }
    pude.then(Vec::new)
}

/// De las respuestas, la que dura mas parecido (hasta 20 s de diferencia).
fn elegir(json: &str, largo: f64) -> Option<Vec<Linea>> {
    let v: Vec<serde_json::Value> = serde_json::from_str(json).ok()?;
    let lejos = |v: &serde_json::Value| (v["duration"].as_f64().unwrap_or(0.0) - largo).abs();
    let mejor = v
        .iter()
        .filter(|v| v["syncedLyrics"].as_str().is_some_and(|l| !l.is_empty()))
        .min_by(|a, b| lejos(a).total_cmp(&lejos(b)))?;
    if largo > 0.0 && lejos(mejor) > 20.0 {
        return None;
    }
    Some(leer(mejor["syncedLyrics"].as_str()?)).filter(|l| !l.is_empty())
}

/// Como buscarla: (artista, titulo). En los videos, el titulo suele traer los dos.
fn candidatos(titulo: &str, artista: &str) -> Vec<(String, String)> {
    let artista = artista.trim();
    let artista = artista.strip_suffix("- Topic").unwrap_or(artista);
    let artista = artista.strip_suffix("VEVO").unwrap_or(artista).trim();
    let titulo = limpiar(titulo);
    let mut v = Vec::new();
    for raya in [" - ", " – ", " — "] {
        if let Some((a, t)) = titulo.split_once(raya) {
            v.push((a.trim().to_string(), t.trim().to_string()));
            break;
        }
    }
    if !titulo.is_empty() {
        v.push((artista.to_string(), titulo));
    }
    v
}

/// Saca "(Official Video)", "[4K]", "ft. Tal" y parecidos.
fn limpiar(titulo: &str) -> String {
    const SOBRA: [&str; 14] = [
        "official", "oficial", "video", "vídeo", "clip", "audio", "lyric", "letra", "visuali",
        "hd", "4k", "remaster", "live", "explicit",
    ];
    let mut t = String::new();
    let mut resto = titulo;
    while let Some(i) = resto.find(['(', '[']) {
        let Some(f) = resto[i..].find([')', ']']).map(|f| i + f + 1) else {
            break;
        };
        t += &resto[..i];
        let adentro = resto[i..f].to_lowercase();
        if !SOBRA.iter().any(|s| adentro.contains(s)) {
            t += &resto[i..f];
        }
        resto = &resto[f..];
    }
    t += resto;
    let invitados = ["ft", "ft.", "feat", "feat.", "featuring"];
    let palabras = t
        .split_whitespace()
        .enumerate()
        .take_while(|(i, p)| *i == 0 || !invitados.contains(&p.to_lowercase().as_str()));
    palabras.map(|p| p.1).collect::<Vec<_>>().join(" ")
}

/// El formato LRC: "[01:23.45]texto", a veces con varias marcas en la misma linea.
fn leer(lrc: &str) -> Vec<Linea> {
    let mut v = Vec::new();
    for linea in lrc.lines() {
        let mut resto = linea.trim();
        let mut marcas = Vec::new();
        while let Some((m, r)) = resto.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some((min, seg)) = m.split_once(':') {
                if let (Ok(min), Ok(seg)) = (min.parse::<f64>(), seg.parse::<f64>()) {
                    marcas.push(min * 60.0 + seg);
                }
            }
            resto = r.trim_start();
        }
        let texto = if resto.is_empty() { "♪" } else { resto };
        v.extend(marcas.into_iter().map(|m| (m, texto.to_string())));
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limpia_los_titulos_de_videos() {
        assert_eq!(
            limpiar("Tema (Official Video) [4K] ft. Alguien"),
            "Tema".to_string()
        );
        assert_eq!(limpiar("Tema (Parte 2)"), "Tema (Parte 2)");
        assert_eq!(
            candidatos("Banda - Tema (Lyrics)", "BandaVEVO"),
            [
                ("Banda".to_string(), "Tema".to_string()),
                ("Banda".to_string(), "Banda - Tema".to_string())
            ]
        );
    }

    #[test]
    fn lee_las_marcas_de_tiempo() {
        let l = leer("[ar:Banda]\n[00:10.50]dos\n[00:01.00][01:00.00]uno\n[00:20]");
        let t: Vec<(f64, &str)> = l.iter().map(|l| (l.0, l.1.as_str())).collect();
        assert_eq!(t, [(1.0, "uno"), (10.5, "dos"), (20.0, "♪"), (60.0, "uno")]);
    }

    #[test]
    fn elige_la_que_dura_parecido() {
        let j = r#"[{"duration":300,"syncedLyrics":"[00:01]larga"},
                    {"duration":181,"syncedLyrics":"[00:01]justa"},
                    {"duration":180,"syncedLyrics":null}]"#;
        assert_eq!(elegir(j, 180.0).unwrap()[0].1, "justa");
        assert!(elegir(j, 600.0).is_none());
    }
}
