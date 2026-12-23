//! Buscar canciones en YouTube Music y ponerlas (CAE-136). No hay una via oficial: se le pregunta lo mismo que su
//! pagina, sin cuenta (la idea salio de Aeri, github.com/grapedjuice/ytm-rs). Si Google lo cambia, `buscar` da
//! None y queda abrir la busqueda en el navegador.

use crate::{medios, sistema, web};
use serde_json::{json, Value};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows_sys::core::w;

/// Solo canciones: ni videos, ni albumes, ni artistas.
const CANCIONES: &str = "EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D";

#[derive(Clone, Debug, PartialEq)]
pub struct Cancion {
    pub id: String,
    pub titulo: String,
    /// "Daft Punk · Discovery · 5:21"
    pub detalle: String,
    /// La direccion de la tapa, sin su tamano
    tapa: String,
}

/// Las primeras, de la que mejor coincide. None = no se pudo preguntar o no se entendio la respuesta.
pub fn buscar(que: &str, cuantas: usize) -> Option<Vec<Cancion>> {
    let pedido = json!({
        "context": { "client": {
            "clientName": "WEB_REMIX", "clientVersion": "1.20261201.01.00", "hl": "en"
        } },
        "query": que,
        "params": CANCIONES,
    });
    let ruta = "/youtubei/v1/search?prettyPrint=false";
    let r = web::enviar(w!("music.youtube.com"), ruta, &pedido.to_string())?;
    leer(&r, cuantas)
}

fn leer(respuesta: &str, cuantas: usize) -> Option<Vec<Cancion>> {
    let v: Value = serde_json::from_str(respuesta).ok()?;
    // Otra cosa con forma de respuesta (un error, por ejemplo) no es "no hay ninguna"
    let v = v.get("contents")?;
    let mut filas = Vec::new();
    juntar(v, &mut filas);
    Some(filas.into_iter().filter_map(una).take(cuantas).collect())
}

/// Las filas de canciones, esten donde esten: la pagina cambia seguido lo que las envuelve.
fn juntar<'a>(v: &'a Value, filas: &mut Vec<&'a Value>) {
    match v {
        Value::Object(o) => match o.get("musicResponsiveListItemRenderer") {
            Some(f) => filas.push(f),
            None => o.values().for_each(|v| juntar(v, filas)),
        },
        Value::Array(a) => a.iter().for_each(|v| juntar(v, filas)),
        _ => {}
    }
}

fn una(f: &Value) -> Option<Cancion> {
    let texto = |columna: usize| -> Option<String> {
        let c = &f["flexColumns"][columna]["musicResponsiveListItemFlexColumnRenderer"];
        let partes = c["text"]["runs"].as_array()?;
        Some(partes.iter().filter_map(|p| p["text"].as_str()).collect())
    };
    let id = f["playlistItemData"]["videoId"].as_str()?;
    // Va en una linea de comandos: solo lo que un id puede tener
    let vale = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if id.is_empty() || !id.chars().all(vale) {
        return None;
    }
    let tapas = &f["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"];
    Some(Cancion {
        id: id.into(),
        titulo: texto(0)?,
        detalle: texto(1).unwrap_or_default().replace('•', "·"),
        tapa: tapas[0]["url"].as_str().unwrap_or_default().into(),
    })
}

impl Cancion {
    /// La tapa, cuadrada, con las puntas redondeadas.
    pub fn tapa(&self, lado: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        let sin_https = self.tapa.strip_prefix("https://")?;
        let (servidor, ruta) = sin_https.split_once('/')?;
        if ![".googleusercontent.com", ".ytimg.com"]
            .iter()
            .any(|s| servidor.ends_with(s))
        {
            return None;
        }
        // "...=w60-h60-l90-rj": el tamano lo elige quien pide
        let ruta = match ruta.split_once("=w") {
            Some((r, _)) => format!("/{r}=w{lado}-h{lado}-l90-rj"),
            None => format!("/{ruta}"),
        };
        let servidor: Vec<u16> = servidor.encode_utf16().chain([0]).collect();
        let bytes = web::bajar(servidor.as_ptr(), &ruta, 1024 * 1024)?;
        let i = image::load_from_memory(&bytes).ok()?;
        Some(medios::recortar(&i, (lado, lado), lado as f32 * 0.2))
    }

    /// En Aeri si esta instalado (la que ya este abierta toma el enlace); si no, en el navegador.
    pub fn poner(&self) {
        let url = format!("https://music.youtube.com/watch?v={}", self.id);
        match aeri() {
            Some(exe) => sistema::abrir_con(&exe, &url),
            None => sistema::abrir_con(&url, ""),
        }
    }
}

/// El programa que atiende los enlaces "aeri://".
pub fn aeri() -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};
    let mut t = [0u16; 1024];
    let mut n = std::mem::size_of_val(&t) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            w!("aeri\\shell\\open\\command"),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            t.as_mut_ptr().cast(),
            &mut n,
        )
    };
    if r != 0 {
        return None;
    }
    let t = String::from_utf16_lossy(&t[..(n as usize / 2).saturating_sub(1)]);
    entre_comillas(&t).filter(|e| std::path::Path::new(e).is_file())
}

/// El programa de `"C:\...\ytm-rs.exe" "%1"`.
fn entre_comillas(orden: &str) -> Option<String> {
    Some(orden.strip_prefix('"')?.split_once('"')?.0.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_las_canciones() {
        let fila = |id: &str| {
            json!({ "musicResponsiveListItemRenderer": {
                "playlistItemData": { "videoId": id },
                "flexColumns": [
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "One More Time" }] } } },
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [
                        { "text": "Daft Punk" }, { "text": " • " }, { "text": "5:21" }
                    ] } } }
                ],
            } })
        };
        let r = json!({ "contents": { "x": [fila("a-B_1"), fila("a b\" --x"), fila("c")] } });
        let v = leer(&r.to_string(), 5).unwrap();
        assert_eq!(v.len(), 2, "un id raro no pasa");
        assert_eq!(
            (v[0].id.as_str(), v[0].titulo.as_str()),
            ("a-B_1", "One More Time")
        );
        assert_eq!(v[0].detalle, "Daft Punk · 5:21");
        assert_eq!(leer(&r.to_string(), 1).unwrap().len(), 1);
        assert_eq!(leer(r#"{"contents":{}}"#, 5), Some(Vec::new()));
        assert_eq!(leer(r#"{"error":{"code":400}}"#, 5), None);
        assert_eq!(leer("<html>", 5), None);
    }

    #[test]
    fn el_programa_de_la_orden() {
        let e = entre_comillas(r#""C:\Mis cosas\ytm-rs.exe" "%1""#);
        assert_eq!(e.as_deref(), Some(r"C:\Mis cosas\ytm-rs.exe"));
        assert_eq!(entre_comillas("ytm-rs.exe %1"), None);
    }

    /// Contra YouTube Music: `cargo test musica_en_vivo -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn musica_en_vivo() {
        for que in ["daft punk one more time", "charly garcía & león"] {
            let t = std::time::Instant::now();
            let v = buscar(que, 8).expect("contesta");
            println!("{que}: {} ms, aeri: {:?}", t.elapsed().as_millis(), aeri());
            for c in &v {
                println!("  {} | {} | {}", c.id, c.titulo, c.detalle);
            }
            assert!(v.len() > 3);
            assert_eq!(v[0].tapa(48).expect("la tapa").width(), 48);
        }
    }
}
