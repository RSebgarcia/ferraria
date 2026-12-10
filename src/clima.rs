//! El clima de la barra (CAE-53), con los mismos servicios que Stellaria: Open-Meteo y, si no se puso
//! la ubicacion en ferraria.toml, ipinfo.io para saber la ciudad aproximada. Se apaga en [clima].

use crate::web::pedir;
use serde::Deserialize;
use std::time::{Duration, Instant};
use windows_sys::core::w;

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Ajustes {
    pub activo: bool,
    /// [latitud, longitud]; vacio = se averigua por la conexion a internet
    pub lugar: Vec<f64>,
    /// El nombre que se muestra si se puso el lugar
    pub ciudad: String,
}

impl Default for Ajustes {
    fn default() -> Self {
        Ajustes {
            activo: true,
            lugar: Vec::new(),
            ciudad: String::new(),
        }
    }
}

#[derive(Clone)]
struct Lugar {
    ciudad: String,
    latitud: f64,
    longitud: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clima {
    pub icono: &'static str,
    pub temperatura: String,
    pub ayuda: String,
    pub ciudad: String,
    pub estado: &'static str,
    /// "06:12"; vacio si no vino
    pub amanecer: String,
    pub atardecer: String,
    pub humedad: i32,
    pub sensacion: i32,
    pub viento: i32,
    pub dias: Vec<Dia>,
}

/// El pronostico de un dia (CAE-57).
#[derive(Clone, Debug, PartialEq)]
pub struct Dia {
    /// "2026-12-10"
    pub fecha: String,
    pub icono: &'static str,
    pub minima: i32,
    pub maxima: i32,
}

/// Lo pide cada 15 minutos. Si falla, deja lo ultimo que se supo y prueba de nuevo en 2.
pub fn arrancar(a: Ajustes, pintar: impl Fn(Clima) + Send + 'static) {
    if !a.activo {
        return;
    }
    std::thread::spawn(move || {
        let mut sabido: Option<(Lugar, Instant)> = None;
        loop {
            let lugar = match (&a.lugar[..], &sabido) {
                (&[latitud, longitud], _) => Some(Lugar {
                    ciudad: a.ciudad.clone(),
                    latitud,
                    longitud,
                }),
                (_, Some((l, t))) if t.elapsed() < Duration::from_secs(6 * 3600) => Some(l.clone()),
                _ => {
                    if let Some(l) = pedir(w!("ipinfo.io"), "/json").and_then(|t| ubicacion(&t)) {
                        sabido = Some((l, Instant::now()));
                    }
                    sabido.as_ref().map(|s| s.0.clone())
                }
            };
            let clima = lugar.and_then(|l| {
                // Con dos decimales (1 km) alcanza para el clima
                let ruta = format!(
                    "/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,is_day,weather_code,relative_humidity_2m,apparent_temperature,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset&timezone=auto&forecast_days=7",
                    l.latitud, l.longitud
                );
                leer(&pedir(w!("api.open-meteo.com"), &ruta)?, &l.ciudad)
            });
            let espera = if clima.is_some() { 15 } else { 2 };
            if let Some(c) = clima {
                pintar(c);
            }
            std::thread::sleep(Duration::from_secs(espera * 60));
        }
    });
}

fn ubicacion(json: &str) -> Option<Lugar> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let (la, lo) = v["loc"].as_str()?.split_once(',')?;
    Some(Lugar {
        ciudad: v["city"].as_str().unwrap_or_default().into(),
        latitud: la.parse().ok()?,
        longitud: lo.parse().ok()?,
    })
}

fn leer(json: &str, ciudad: &str) -> Option<Clima> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let (v, d) = (&v["current"], &v["daily"]);
    let entero = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0).round() as i32;
    let grados = v["temperature_2m"].as_f64()?.round() as i32;
    // "2026-12-10T05:34"
    let hora = |v: &serde_json::Value| {
        v[0].as_str()
            .and_then(|t| t.get(11..16))
            .unwrap_or("")
            .into()
    };
    let dias = d["time"].as_array().into_iter().flatten().enumerate();
    let (nombre, icono) = describir(v["weather_code"].as_i64()?, v["is_day"].as_i64() != Some(0));
    let ciudad = if ciudad.is_empty() { "Weather" } else { ciudad };
    Some(Clima {
        icono,
        temperatura: format!("{grados}°"),
        ayuda: format!("{ciudad}: {nombre}, {grados} °C"),
        ciudad: ciudad.into(),
        estado: nombre,
        amanecer: hora(&d["sunrise"]),
        atardecer: hora(&d["sunset"]),
        humedad: entero(&v["relative_humidity_2m"]),
        sensacion: entero(&v["apparent_temperature"]),
        viento: entero(&v["wind_speed_10m"]),
        dias: dias
            .filter_map(|(i, f)| {
                Some(Dia {
                    fecha: f.as_str()?.into(),
                    icono: describir(d["weather_code"][i].as_i64()?, true).1,
                    minima: entero(&d["temperature_2m_min"][i]),
                    maxima: entero(&d["temperature_2m_max"][i]),
                })
            })
            .collect(),
    })
}

/// Los codigos de la OMM, con los nombres e iconos de Stellaria.
fn describir(codigo: i64, de_dia: bool) -> (&'static str, &'static str) {
    const LLUVIZNA: &str = "\u{f61e}";
    const LLUVIA: &str = "\u{f176}";
    const FUERTE: &str = "\u{f61f}";
    const MEZCLA: &str = "\u{f60b}";
    const NIEVE: &str = "\u{e2cd}";
    const NEVADA: &str = "\u{f61c}";
    const TORMENTA: &str = "\u{ebdb}";
    let algo = if de_dia { "\u{f172}" } else { "\u{f174}" };
    match codigo {
        0 => ("clear sky", if de_dia { "\u{e81a}" } else { "\u{f159}" }),
        1 => ("mostly clear", algo),
        2 => ("partly cloudy", algo),
        3 => ("overcast", "\u{f15c}"),
        45 => ("fog", "\u{e818}"),
        48 => ("freezing fog", "\u{e818}"),
        51 => ("light drizzle", LLUVIZNA),
        53 => ("drizzle", LLUVIZNA),
        55 => ("heavy drizzle", LLUVIA),
        56 | 57 => ("freezing drizzle", MEZCLA),
        61 => ("light rain", LLUVIZNA),
        63 => ("rain", LLUVIA),
        65 => ("heavy rain", FUERTE),
        66 | 67 => ("freezing rain", MEZCLA),
        71 => ("light snow", NIEVE),
        73 => ("snow", NIEVE),
        75 => ("heavy snow", NEVADA),
        77 => ("snow grains", NIEVE),
        80 | 81 => ("showers", LLUVIA),
        82 => ("violent showers", FUERTE),
        85 => ("snow showers", NIEVE),
        86 => ("heavy snow showers", NEVADA),
        95 => ("thunderstorm", TORMENTA),
        96 | 99 => ("thunderstorm with hail", TORMENTA),
        _ => ("unknown weather", "\u{f15c}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_la_respuesta_de_open_meteo() {
        let j = r#"{"current":{"temperature_2m":21.6,"is_day":0,"weather_code":0}}"#;
        let c = leer(j, "Rosario").unwrap();
        assert_eq!(
            (c.icono, c.temperatura.as_str(), c.ayuda.as_str()),
            ("\u{f159}", "22°", "Rosario: clear sky, 22 °C")
        );
        assert!(c.dias.is_empty());
        assert_eq!(leer(r#"{"error":true}"#, ""), None);
        let j = r#"{"current":{"temperature_2m":9,"is_day":1,"weather_code":3,"relative_humidity_2m":71},
            "daily":{"time":["2026-12-10"],"weather_code":[61],"temperature_2m_max":[24.6],
            "temperature_2m_min":[-0.4],"sunrise":["2026-12-10T05:34"],"sunset":["2026-12-10T19:58"]}}"#;
        let c = leer(j, "").unwrap();
        assert_eq!(
            (c.amanecer.as_str(), c.atardecer.as_str(), c.humedad),
            ("05:34", "19:58", 71)
        );
        assert_eq!((c.dias[0].minima, c.dias[0].maxima), (0, 25));
    }

    #[test]
    fn lee_la_ubicacion() {
        let l = ubicacion(r#"{"city":"Rosario","loc":"-32.95,-60.64"}"#).unwrap();
        assert_eq!((l.latitud, l.longitud), (-32.95, -60.64));
        assert!(ubicacion(r#"{"error":{}}"#).is_none());
    }
}
