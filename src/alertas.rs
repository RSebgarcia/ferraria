//! Las alertas del Servicio Meteorologico Nacional (CAE-188), de sus archivos CAP. Se baja la lista entera, igual para
//! todos, y esta PC mira cuales cubren el lugar: la ubicacion no se manda.
//!
//! El SMN escribe las horas en UTC pero las rotula "-03:00". Se nota en que sus cortes (0, 6, 12 y 18) aparecen como 3,
//! 9, 15 y 21. Aca se corrige, y si algun dia lo arreglan ellos, tambien se entiende.

use crate::web::Servidor;
use std::collections::{hash_map::Entry, HashMap};
use windows_sys::core::w;

const CARPETA: &str = "/feeds/CAP/";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Nivel {
    Amarilla = 1,
    Naranja,
    Roja,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Alerta {
    pub nivel: Nivel,
    /// Como la llama el SMN: "Tormentas", "Viento"
    pub que: String,
    /// En segundos desde 1970
    pub desde: i64,
    pub hasta: i64,
    pub texto: String,
    pub consejo: String,
    /// Un aviso a muy corto plazo: la tormenta ya se ve en el radar
    pub corto: bool,
}

type Zona = Vec<(f64, f64)>;

/// Lo que se sabe de cada archivo. Solo se bajan los nuevos.
#[derive(Default)]
pub struct Smn {
    leidas: HashMap<String, Option<(Alerta, Vec<Zona>)>>,
}

/// Si el lugar puede estar en la Argentina. Alcanza con un recuadro: afuera, ninguna alerta lo cubre.
pub fn hay_en(lat: f64, lon: f64) -> bool {
    (-56.0..=-21.0).contains(&lat) && (-74.0..=-53.0).contains(&lon)
}

impl Smn {
    /// Las que cubren el lugar y no terminaron, la peor primero. None = no se pudo saber.
    pub fn mirar(&mut self, lat: f64, lon: f64, ahora: i64) -> Option<Vec<Alerta>> {
        let s = Servidor::nuevo(w!("ssl.smn.gob.ar"))?;
        let pedir = |ruta: &str| {
            let (codigo, b) = s.pedir(ruta, "", None, 2 * 1024 * 1024)?;
            Some((codigo, String::from_utf8_lossy(&b).into_owned()))
        };
        let lista = enlaces(&pedir("/CAP/AR.php")?.1)?;
        self.leidas.retain(|u, _| lista.contains(u));
        for u in lista {
            if let Entry::Vacant(v) = self.leidas.entry(u) {
                let (codigo, xml) = pedir(v.key())?;
                match codigo {
                    200 => v.insert(leer(&xml)),
                    // Esta en la lista pero ya la sacaron
                    404 => continue,
                    // Si falta alguna no se sabe si es la de aca: queda lo de antes y se prueba de nuevo
                    _ => return None,
                };
            }
        }
        let cubren = (self.leidas.values().flatten())
            .filter(|(_, zonas)| zonas.iter().any(|z| adentro(z, lat, lon)));
        Some(juntar(cubren.map(|(a, _)| a.clone()).collect(), ahora))
    }
}

/// Los archivos de la lista. A veces viene como una pagina y a veces como RSS: se buscan las direcciones, este como
/// este. None si no es la lista: una vacia de verdad es otra cosa.
fn enlaces(lista: &str) -> Option<Vec<String>> {
    let es_ella = lista.contains("RSS CAP") && lista.contains("</html>")
        || lista.contains("<rss") && lista.contains("</rss>");
    if !es_ella {
        return None;
    }
    // Siempre se le piden al mismo servidor, diga lo que diga la direccion
    let mut v: Vec<String> = (lista.split(CARPETA).skip(1))
        .filter_map(|t| t.split(['"', '<', '\'', ' ', '\n']).next())
        .filter(|u| u.ends_with(".xml") && !u.contains(".."))
        .map(|u| format!("{CARPETA}{u}"))
        .collect();
    v.sort();
    v.dedup();
    Some(v)
}

/// Lo de adentro de <tag> o <cap:tag>, cada vez que aparece.
fn todos<'a>(xml: &'a str, tag: &'a str) -> impl Iterator<Item = &'a str> {
    xml.split('<').filter_map(move |t| {
        let t = t.strip_prefix("cap:").unwrap_or(t);
        t.strip_prefix(tag)?.strip_prefix('>').map(str::trim)
    })
}

fn leer(xml: &str) -> Option<(Alerta, Vec<Zona>)> {
    let uno = |tag| todos(xml, tag).next().unwrap_or("");
    if uno("status") != "Actual" || uno("msgType") == "Cancel" {
        return None;
    }
    let titulo = entidades(uno("headline"));
    let corto = titulo.contains("AVISO");
    let nivel = match uno("severity") {
        _ if titulo.contains("ROJ") => Nivel::Roja,
        _ if titulo.contains("NARANJA") => Nivel::Naranja,
        _ if titulo.contains("AMARILL") => Nivel::Amarilla,
        "Extreme" => Nivel::Roja,
        "Severe" => Nivel::Naranja,
        "Moderate" => Nivel::Amarilla,
        _ => return None,
    };
    let hasta = uno("expires");
    // Sus turnos terminan a las 5:59, 11:59, 17:59 y 23:59 de aca. Si ya vienen asi, la hora esta bien rotulada
    let bien = !corto && ["05:59", "11:59", "17:59", "23:59"].contains(&hasta.get(11..16)?);
    let hora = |t: &str| Some(segundos(t)? + if bien { 3 * 3600 } else { 0 });
    let desde = ["onset", "effective", "sent"].map(uno);
    let desde = desde.into_iter().find(|t| !t.is_empty())?;
    let zonas: Vec<Zona> = todos(xml, "polygon").map(zona).collect();
    // Los de calor vienen sin texto: " --- "
    let limpio = |tag| entidades(uno(tag).trim_matches('-'));
    let texto = limpio("description");
    // "TEMPERATURAS EXTREMAS CALOR - ALERTA AMARILLA"
    let que = uno("event").split(" - ALERTA").next().unwrap_or("");
    Some((
        Alerta {
            nivel,
            que: oracion(&entidades(que)),
            desde: hora(desde)?,
            hasta: hora(hasta)?,
            texto: if corto { oracion(&texto) } else { texto },
            consejo: sin_numeros(&limpio("instruction")),
            corto,
        },
        zonas,
    ))
}

/// "2026-12-30T18:49:13-03:00", sin mirar el huso, en segundos desde 1970.
pub fn segundos(t: &str) -> Option<i64> {
    let n = |d: std::ops::Range<usize>| t.get(d)?.parse::<i64>().ok();
    let dia = crate::agenda::dia_de(t.get(..10)?)? - crate::agenda::dia_de("1970-01-01")?;
    Some(
        dia * 86400
            + n(11..13)? * 3600
            + n(14..16)? * 60
            + t.get(17..19).map_or(Some(0), |_| n(17..19))?,
    )
}

/// "-33.82,-59.24 -33.82,-59.3"
fn zona(t: &str) -> Zona {
    t.split_whitespace()
        .filter_map(|p| {
            let (a, b) = p.split_once(',')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect()
}

/// Cuenta cuantos bordes cruza una linea desde el punto: impar es adentro.
fn adentro(z: &Zona, lat: f64, lon: f64) -> bool {
    let cruza = |(a, b): (&(f64, f64), &(f64, f64))| {
        (a.0 > lat) != (b.0 > lat) && lon < (b.1 - a.1) * (lat - a.0) / (b.0 - a.0) + a.1
    };
    let siguientes = z.iter().cycle().skip(1);
    z.iter().zip(siguientes).filter(|p| cruza(*p)).count() % 2 == 1
}

/// Saca las terminadas y une los turnos seguidos de lo mismo con el mismo color.
fn juntar(mut v: Vec<Alerta>, ahora: i64) -> Vec<Alerta> {
    v.retain(|a| a.hasta > ahora);
    v.sort_by(|a, b| (&a.que, a.corto, a.desde).cmp(&(&b.que, b.corto, b.desde)));
    let mut r: Vec<Alerta> = Vec::new();
    for a in v {
        match r.last_mut() {
            Some(u)
                if u.que == a.que
                    && u.corto == a.corto
                    && u.nivel == a.nivel
                    && a.desde <= u.hasta + 120 =>
            {
                u.hasta = u.hasta.max(a.hasta);
            }
            _ => r.push(a),
        }
    }
    r.sort_by_key(|a| (std::cmp::Reverse(a.nivel), a.desde, !a.corto));
    r
}

/// "&#xE1;" es una "á".
fn entidades(t: &str) -> String {
    let mut r = String::new();
    let mut partes = t.split('&');
    r.push_str(partes.next().unwrap_or(""));
    for p in partes {
        let letra = p.split_once(';').and_then(|(e, resto)| {
            let c = match e {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let e = e.strip_prefix('#')?;
                    char::from_u32(match e.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => e.parse().ok()?,
                    })?
                }
            };
            Some((c, resto))
        });
        match letra {
            Some((c, resto)) => {
                r.push(c);
                r.push_str(resto);
            }
            None => {
                r.push('&');
                r.push_str(p);
            }
        }
    }
    r
}

/// Los avisos cortos vienen a los gritos y sin acentos.
fn oracion(t: &str) -> String {
    if t.chars().any(|c| c.is_lowercase()) {
        return t.into();
    }
    let t = t.to_lowercase();
    let t = t.replace("rafagas", "ráfagas").replace("caida", "caída");
    crate::idioma::mayuscula(&t)
}

/// "1- Evitá salir. 2- Retirá" -> "Evitá salir. Retirá".
fn sin_numeros(t: &str) -> String {
    let numero = |p: &&str| {
        (p.strip_suffix('-'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let v: Vec<&str> = t.split_whitespace().filter(|p| !numero(p)).collect();
    v.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIENTO: &str = r#"<?xml version="1.0"?><alert xmlns="urn:oasis:names:tc:emergency:cap:1.2"><sent>2026-12-30T18:49:13-03:00</sent><status>Actual</status><msgType>Update</msgType><info><event>Viento</event><severity>Moderate</severity><onset>2026-12-30T21:00:00-03:00</onset><expires>2026-12-31T02:59:59-03:00</expires><headline>Viento</headline><description>El &#xE1;rea ser&#xE1; afectada.</description><instruction>1- Evit&#xE1; salir. 2- Cerr&#xE1; puertas.</instruction><area><polygon>-33,-59 -33,-58 -34,-58 -34,-59 -33,-59</polygon></area></info></alert>"#;

    #[test]
    fn lee_una_alerta() {
        let (a, z) = leer(VIENTO).unwrap();
        assert_eq!((a.nivel, a.que.as_str()), (Nivel::Amarilla, "Viento"));
        assert_eq!(a.texto, "El área será afectada.");
        assert_eq!(a.consejo, "Evitá salir. Cerrá puertas.");
        // Las 21:00 que dice son las 18:00 de aca, o sea las 21:00 UTC
        assert_eq!(a.desde % 86400, 21 * 3600);
        assert!(adentro(&z[0], -33.5, -58.5) && !adentro(&z[0], -32.5, -58.5));
        // Si un dia rotulan bien, las 18:00 de aca vienen como 18:00
        let bien = VIENTO
            .replace("30T21:00", "30T18:00")
            .replace("31T02:59", "30T23:59");
        let b = leer(&bien).unwrap().0;
        assert_eq!((b.desde, b.hasta), (a.desde, a.hasta));
        assert!(leer(&VIENTO.replace("Actual", "Test")).is_none());
    }

    #[test]
    fn lee_un_aviso_corto() {
        let x = "<cap:alert><cap:sent>2026-12-30T19:10:00-03:00</cap:sent><cap:status>Actual</cap:status><cap:event>TORMENTAS FUERTES</cap:event><cap:severity>Severe</cap:severity><cap:expires>2026-12-30T22:10:00-03:00</cap:expires><cap:headline>AVISO NARANJA POR TORMENTAS</cap:headline><cap:description>TORMENTAS CON RAFAGAS</cap:description><cap:polygon>-23.22,-61.74 -23.99,-59.99 -25.03,-58.94</cap:polygon></cap:alert>";
        let (a, z) = leer(x).unwrap();
        assert!(a.corto && a.nivel == Nivel::Naranja && z[0].len() == 3);
        assert_eq!(a.que, "Tormentas fuertes");
        assert_eq!(a.texto, "Tormentas con ráfagas");
        assert_eq!(a.hasta - a.desde, 3 * 3600);
    }

    #[test]
    fn lee_uno_de_calor() {
        let x = "<cap:alert><cap:sent>2026-12-30T21:05:00-03:00</cap:sent><cap:status>Actual</cap:status><cap:msgType>Alert</cap:msgType><cap:event>TEMPERATURAS EXTREMAS CALOR - ALERTA AMARILLA</cap:event><cap:severity>Moderate</cap:severity><cap:expires>2026-12-31T21:05:00-03:00</cap:expires><cap:headline>ALERTA AMARILLA POR TEMPERATURAS EXTREMAS CALOR</cap:headline><cap:description> --- </cap:description><cap:instruction> --- </cap:instruction><cap:polygon>-46,-69.66 -46,-71.22 -45.92,-71.22</cap:polygon></cap:alert>";
        let (a, _) = leer(x).unwrap();
        assert_eq!((a.nivel, a.corto), (Nivel::Amarilla, false));
        assert_eq!(a.que, "Temperaturas extremas calor");
        assert!(a.texto.is_empty() && a.consejo.is_empty());
        let roja = leer(&x.replace("AMARILLA", "ROJA")).unwrap().0;
        assert_eq!(roja.nivel, Nivel::Roja);
    }

    #[test]
    fn junta_los_turnos() {
        let a = leer(VIENTO).unwrap().0;
        let con = |nivel, desde: i64, hasta: i64| Alerta {
            nivel,
            desde,
            hasta,
            ..a.clone()
        };
        use Nivel::*;
        let v = vec![
            con(Amarilla, 0, 99),
            con(Naranja, 500, 900),
            con(Amarilla, 100, 499),
        ];
        let r = juntar(v.clone(), 10);
        assert_eq!(r, [con(Naranja, 500, 900), con(Amarilla, 0, 499)]);
        assert_eq!(juntar(v, 600), [con(Naranja, 500, 900)]);
    }

    #[test]
    fn la_lista() {
        let van = ["/feeds/CAP/a/b.xml", "/feeds/CAP/calor/1_cap_es.xml"];
        let html = "<title>RSS CAP SMN</title><a href=\"https://ssl.smn.gob.ar/feeds/CAP/a/b.xml\"><a href=\"https://ssl.smn.gob.ar/feeds/CAP/a/b.xml\"><a href=\"http://forms.smn.gob.ar/feeds/CAP/calor/1_cap_es.xml\"><a href=\"https://otro.com/c.xml\"></html>";
        assert_eq!(enlaces(html).unwrap(), van);
        let rss = "<rss version=\"2.0\"><item><link>https://ssl.smn.gob.ar/feeds/CAP/a/b.xml</link><guid>http://forms.smn.gob.ar/feeds/CAP/calor/1_cap_es.xml</guid></item></rss>";
        assert_eq!(enlaces(rss).unwrap(), van);
        assert!(enlaces("<html>Mantenimiento</html>").is_none());
        assert!(enlaces("RSS CAP</html>").unwrap().is_empty());
        assert_eq!(entidades("a & b &nada; &#225;"), "a & b &nada; á");
    }

    /// Las de verdad, ahora, en Concordia: `cargo test alertas_de_verdad -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn alertas_de_verdad() {
        let ahora = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
        let mut s = Smn::default();
        let v = s.mirar(-31.39, -58.02, ahora).expect("no contesto");
        println!(
            "{} archivos, {} entendidos",
            s.leidas.len(),
            s.leidas.values().flatten().count()
        );
        println!("{v:#?}");
        assert!(s.leidas.values().all(|l| l.is_some()));
    }
}
