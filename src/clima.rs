//! El clima de la barra (CAE-53), con los mismos servicios que Stellaria: Open-Meteo y, si no se puso
//! la ubicacion en ferraria.toml, ipinfo.io para saber la ciudad aproximada. Se apaga en [clima]. Desde CAE-188 trae
//! tambien la lluvia por hora, el aire, y en la Argentina las alertas del SMN y la altura del rio.

use crate::ajustes::{self, si, Ciudad, Opcion};
use crate::alertas::{self, Alerta, Smn};
use crate::idioma::tr;
use crate::rayos::{self, Rayos, Satelite};
use crate::rio::{self, Rio};
use crate::web::pedir;
use serde::Deserialize;
use std::sync::OnceLock;
use std::thread::Thread;
use std::time::{Duration, Instant};
use windows_sys::core::w;

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Ajustes {
    pub activo: bool,
    /// Las alertas del SMN y la altura del rio (CAE-188)
    pub alertas: bool,
    pub rio: bool,
    /// Los rayos cerca (CAE-189)
    pub rayos: bool,
    /// [latitud, longitud]; vacio = se averigua por la conexion a internet
    pub lugar: Vec<f64>,
    /// El nombre que se muestra si se puso el lugar
    pub ciudad: String,
}

impl Default for Ajustes {
    fn default() -> Self {
        Ajustes {
            activo: true,
            alertas: true,
            rio: true,
            rayos: true,
            lugar: Vec::new(),
            ciudad: String::new(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Lugar {
    ciudad: String,
    latitud: f64,
    longitud: f64,
    /// Se eligio en los ajustes; si no, salio de la conexion
    fijo: bool,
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
    /// Los siete dias, hora por hora (CAE-188)
    pub horas: Vec<Hora>,
    /// Cual de esas es ahora
    pub ahora: usize,
    pub aire: Option<i32>,
    pub alertas: Vec<Alerta>,
    /// Las alertas no se pudieron mirar hace rato: desde cuando (None, nunca se pudo)
    pub sin_mirar: Option<Option<i64>>,
    pub rio: Option<Rio>,
    pub rayos: Option<Rayos>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hora {
    /// Milimetros
    pub lluvia: f64,
    /// De 0 a 100
    pub probable: i32,
    pub grados: f64,
    pub uv: f64,
    pub rafaga: f64,
    pub codigo: i64,
}

/// El pronostico de un dia (CAE-57).
#[derive(Clone, Debug, PartialEq)]
pub struct Dia {
    /// "2026-12-10"
    pub fecha: String,
    pub icono: &'static str,
    pub minima: i32,
    pub maxima: i32,
    pub amanecer: String,
    pub atardecer: String,
}

static HILO: OnceLock<Thread> = OnceLock::new();

/// Cambio algo en los ajustes (CAE-60): volver a mirar ya.
pub fn despertar() {
    if let Some(h) = HILO.get() {
        h.unpark();
    }
}

/// Busca una ciudad por su nombre. Tarda: va en un hilo aparte.
pub fn buscar(nombre: &str) -> Option<Ciudad> {
    // Todo lo que no es letra o numero, como %XX
    let n: String = nombre
        .bytes()
        .map(|b| match b {
            b if b.is_ascii_alphanumeric() => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect();
    let ruta = format!("/v1/search?name={n}&count=1&language=en&format=json");
    primera(&pedir(w!("geocoding-api.open-meteo.com"), &ruta)?)
}

fn primera(json: &str) -> Option<Ciudad> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let c = v["results"].get(0)?;
    Some(Ciudad {
        nombre: c["name"].as_str()?.into(),
        lugar: vec![c["latitude"].as_f64()?, c["longitude"].as_f64()?],
    })
}

/// Cada cuanto se pide cada cosa. Si algo falla queda lo ultimo que se supo y se prueba de nuevo en 2 minutos.
const PRONOSTICO: Duration = Duration::from_secs(15 * 60);
const AIRE: Duration = Duration::from_secs(60 * 60);
const ALERTAS: Duration = Duration::from_secs(5 * 60);
/// Con tormenta cerca.
const RAYOS: Duration = Duration::from_secs(60);
const RIO: Duration = Duration::from_secs(30 * 60);
/// Desde cuando se avisa que las alertas no se pudieron mirar.
const SIN_ALERTAS: Duration = Duration::from_secs(30 * 60);

/// Lo que se sabe de un lugar y cuando se supo.
struct Sabido {
    lugar: Lugar,
    desde: Instant,
    clima: Option<(Clima, Instant)>,
    aire: Option<(Option<i32>, Instant)>,
    smn: Smn,
    alertas: Option<(Vec<Alerta>, Instant)>,
    rio: Option<(Option<Rio>, Instant)>,
    /// None = apagado, o el satelite no ve ese lugar
    satelite: Option<Satelite>,
}

fn toca<T>(v: &Option<(T, Instant)>, cada: Duration) -> bool {
    // Un poco menos: se despierta justo a esa hora
    v.as_ref()
        .is_none_or(|v| v.1.elapsed() + Duration::from_secs(5) >= cada)
}

pub fn ahora() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |d| d.as_secs() as i64)
}

impl Sabido {
    fn nuevo(lugar: Lugar) -> Self {
        Sabido {
            lugar,
            desde: Instant::now(),
            clima: None,
            aire: None,
            smn: Smn::default(),
            alertas: None,
            rio: None,
            satelite: None,
        }
    }

    /// Se anuncia tormenta para estas horas, o hay una alerta del SMN por eso.
    fn tormenta(&self) -> bool {
        let pronto = self.clima.as_ref().is_some_and(|(c, _)| {
            let horas = c.horas.iter().skip(c.ahora.saturating_sub(1)).take(4);
            horas.into_iter().any(|h| h.codigo >= 95)
        });
        let ahora = ahora();
        pronto
            || self.alertas.iter().flat_map(|a| &a.0).any(|a| {
                let pasa = a.desde <= ahora + 3600 && a.hasta > ahora;
                pasa && a.que.to_lowercase().contains("tormenta")
            })
    }

    /// Pide lo que haga falta. Da si salio todo bien.
    fn mirar(&mut self) -> bool {
        let (lat, lon) = (self.lugar.latitud, self.lugar.longitud);
        let mut bien = true;
        if toca(&self.clima, PRONOSTICO) {
            // Con dos decimales (1 km) alcanza para el clima
            let ruta = format!(
                "/v1/forecast?latitude={lat:.2}&longitude={lon:.2}&current=temperature_2m,is_day,weather_code,relative_humidity_2m,apparent_temperature,wind_speed_10m&hourly=precipitation,precipitation_probability,temperature_2m,uv_index,wind_gusts_10m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset&timezone=auto&forecast_days=7"
            );
            let c = pedir(w!("api.open-meteo.com"), &ruta);
            match c.and_then(|t| leer(&t, &self.lugar.ciudad)) {
                Some(c) => self.clima = Some((c, Instant::now())),
                None => bien = false,
            }
        }
        if toca(&self.aire, AIRE) {
            let ruta = format!(
                "/v1/air-quality?latitude={lat:.2}&longitude={lon:.2}&current=european_aqi&timezone=auto"
            );
            match pedir(w!("air-quality-api.open-meteo.com"), &ruta) {
                Some(t) => self.aire = Some((aire(&t), Instant::now())),
                None => bien = false,
            }
        }
        if !si(Opcion::ClimaAlertas) || !alertas::hay_en(lat, lon) {
            self.alertas = None;
        } else if toca(&self.alertas, ALERTAS) {
            match self.smn.mirar(lat, lon, ahora()) {
                Some(v) => self.alertas = Some((v, Instant::now())),
                None => bien = false,
            }
        }
        let puertos = rio::cerca(lat, lon);
        if !si(Opcion::ClimaRio) || puertos.is_empty() {
            self.rio = None;
        } else if toca(&self.rio, RIO) {
            match rio::mirar(&puertos) {
                Some(r) => self.rio = Some((r, Instant::now())),
                None => bien = false,
            }
        }
        bien
    }

    /// Aparte: con tormenta la primera vez tarda, y lo demas no tiene por que esperar.
    fn mirar_rayos(&mut self) -> bool {
        let (lat, lon) = (self.lugar.latitud, self.lugar.longitud);
        if !si(Opcion::ClimaRayos) || !rayos::hay_en(lat, lon) {
            self.satelite = None;
            return true;
        }
        let anunciada = self.tormenta();
        let mut s = self.satelite.take().unwrap_or_default();
        let bien = s.mirar(lat, lon, anunciada, ahora());
        self.satelite = Some(s);
        bien
    }

    fn junto(&self) -> Option<Clima> {
        let mut c = self.clima.as_ref()?.0.clone();
        c.aire = self.aire.as_ref().and_then(|a| a.0);
        c.rio = self.rio.as_ref().and_then(|r| r.0.clone());
        let ahora = ahora();
        c.rayos = (self.satelite.as_ref()).and_then(|s| s.saber(self.tormenta(), ahora));
        if let Some((v, _)) = &self.alertas {
            c.alertas = (v.iter().filter(|a| a.hasta > ahora).cloned()).collect();
        }
        if si(Opcion::ClimaAlertas) && alertas::hay_en(self.lugar.latitud, self.lugar.longitud) {
            c.sin_mirar = match &self.alertas {
                Some((_, t)) if t.elapsed() < SIN_ALERTAS => None,
                Some((_, t)) => Some(Some(ahora - t.elapsed().as_secs() as i64)),
                None => Some(None),
            };
        }
        Some(c)
    }
}

/// Lo mira cada 5 minutos (cada 15 donde no hay alertas ni rayos para mirar; cada uno con tormenta cerca). None = esta apagado.
pub fn arrancar(pintar: impl Fn(Option<Clima>) + Send + 'static) {
    std::thread::spawn(move || {
        let _ = HILO.set(std::thread::current());
        let mut sabido: Option<Sabido> = None;
        loop {
            if !si(Opcion::Clima) {
                sabido = None;
                pintar(None);
                std::thread::park();
                continue;
            }
            let a = ajustes::otros().ciudad;
            let elegido = match a.lugar[..] {
                [latitud, longitud] => Some(Lugar {
                    ciudad: a.nombre.clone(),
                    latitud,
                    longitud,
                    fijo: true,
                }),
                _ => None,
            };
            match (&elegido, &sabido) {
                (Some(l), Some(s)) if *l == s.lugar => {}
                (Some(l), _) => sabido = Some(Sabido::nuevo(l.clone())),
                (None, Some(s)) if !s.lugar.fijo && s.desde.elapsed().as_secs() < 6 * 3600 => {}
                (None, _) => {
                    let l = pedir(w!("ipinfo.io"), "/json").and_then(|t| ubicacion(&t));
                    match (l, &mut sabido) {
                        (Some(l), Some(s)) if l == s.lugar => s.desde = Instant::now(),
                        (Some(l), _) => sabido = Some(Sabido::nuevo(l)),
                        // Sigue con el que habia, salvo que fuera uno elegido que se saco
                        (None, Some(s)) if !s.lugar.fijo => {}
                        (None, _) => sabido = None,
                    }
                }
            }
            let mut bien = sabido.is_some();
            for mirar in [Sabido::mirar, Sabido::mirar_rayos] {
                bien &= sabido.as_mut().is_none_or(mirar);
                let clima = sabido.as_ref().and_then(Sabido::junto);
                // Se pudo apagar mientras llegaba
                if clima.is_some() && si(Opcion::Clima) {
                    pintar(clima);
                }
            }
            let seguido = (sabido.as_ref())
                .is_some_and(|s| (s.satelite.as_ref()).is_some_and(|r| r.atento(s.tormenta())));
            let cada_tanto =
                (sabido.as_ref()).is_some_and(|s| s.alertas.is_some() || s.satelite.is_some());
            std::thread::park_timeout(match (bien, cada_tanto) {
                _ if seguido => RAYOS,
                (false, _) => Duration::from_secs(2 * 60),
                (_, true) => ALERTAS,
                _ => PRONOSTICO,
            });
        }
    });
}

/// De 0 a 100 y mas, segun el indice europeo. Es un modelo, no una medicion de aca.
fn aire(json: &str) -> Option<i32> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    Some(v["current"]["european_aqi"].as_f64()?.round() as i32)
}

fn ubicacion(json: &str) -> Option<Lugar> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let (la, lo) = v["loc"].as_str()?.split_once(',')?;
    Some(Lugar {
        ciudad: v["city"].as_str().unwrap_or_default().into(),
        latitud: la.parse().ok()?,
        longitud: lo.parse().ok()?,
        fijo: false,
    })
}

fn leer(json: &str, ciudad: &str) -> Option<Clima> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let (v, d, h) = (&v["current"], &v["daily"], &v["hourly"]);
    let entero = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0).round() as i32;
    let grados = v["temperature_2m"].as_f64()?.round() as i32;
    // "2026-12-10T05:34"
    let hora = |v: &serde_json::Value, i: usize| -> String {
        (v[i].as_str().and_then(|t| t.get(11..16)))
            .unwrap_or("")
            .into()
    };
    // "2026-12-10T05": la hora que corre, aunque lo de ahora venga cada cuarto
    let corre = v["time"].as_str().and_then(|t| t.get(..13)).unwrap_or("-");
    let tiempos = h["time"].as_array();
    let dato = |n: &str, i: usize| h[n][i].as_f64().unwrap_or(0.0);
    let dias = d["time"].as_array().into_iter().flatten().enumerate();
    let (nombre, icono) = describir(v["weather_code"].as_i64()?, v["is_day"].as_i64() != Some(0));
    let nombre = tr(nombre);
    let ciudad = if ciudad.is_empty() {
        tr("Weather")
    } else {
        ciudad
    };
    Some(Clima {
        icono,
        temperatura: format!("{grados}°"),
        ayuda: format!("{ciudad}: {nombre}, {grados} °C"),
        ciudad: ciudad.into(),
        estado: nombre,
        amanecer: hora(&d["sunrise"], 0),
        atardecer: hora(&d["sunset"], 0),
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
                    amanecer: hora(&d["sunrise"], i),
                    atardecer: hora(&d["sunset"], i),
                })
            })
            .collect(),
        horas: (0..tiempos.map_or(0, Vec::len))
            .map(|i| Hora {
                lluvia: dato("precipitation", i),
                probable: dato("precipitation_probability", i) as i32,
                grados: dato("temperature_2m", i),
                uv: dato("uv_index", i),
                rafaga: dato("wind_gusts_10m", i),
                codigo: dato("weather_code", i) as i64,
            })
            .collect(),
        ahora: (tiempos.into_iter().flatten())
            .position(|t| t.as_str().is_some_and(|t| t.starts_with(corre)))
            .unwrap_or(0),
        aire: None,
        alertas: Vec::new(),
        sin_mirar: None,
        rio: None,
        rayos: None,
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
    fn encuentra_la_ciudad() {
        let j = r#"{"results":[{"name":"Rosario","latitude":-32.9,"longitude":-60.6}]}"#;
        let c = primera(j).unwrap();
        assert_eq!(
            (c.nombre.as_str(), c.lugar),
            ("Rosario", vec![-32.9, -60.6])
        );
        assert!(primera("{}").is_none());
    }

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
    fn lee_las_horas() {
        let j = r#"{"current":{"time":"2026-12-10T01:45","temperature_2m":9,"is_day":1,"weather_code":3},
            "hourly":{"time":["2026-12-10T00:00","2026-12-10T01:00"],"precipitation":[0,2.4],
            "precipitation_probability":[5,null],"temperature_2m":[10,9.5]}}"#;
        let c = leer(j, "").unwrap();
        assert_eq!((c.horas.len(), c.ahora), (2, 1));
        assert_eq!((c.horas[1].lluvia, c.horas[1].probable), (2.4, 0));
        assert_eq!(aire(r#"{"current":{"european_aqi":28.4}}"#), Some(28));
        assert_eq!(aire(r#"{"current":{"european_aqi":null}}"#), None);
    }

    /// Todo lo de Concordia, de verdad: `cargo test clima_de_verdad -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn clima_de_verdad() {
        ajustes::cargar(&crate::config::interna());
        let mut s = Sabido::nuevo(Lugar {
            ciudad: "Concordia".into(),
            latitud: -31.39,
            longitud: -58.02,
            fijo: true,
        });
        let t = Instant::now();
        assert!(s.mirar());
        println!("la primera vez: {:?}", t.elapsed());
        let t = Instant::now();
        s.alertas = None;
        assert!(s.mirar());
        println!("las alertas de nuevo: {:?}", t.elapsed());
        let mut c = s.junto().unwrap();
        assert_eq!((c.horas.len(), c.dias.len()), (168, 7));
        println!("ahora {}: {:?}", c.ahora, c.horas[c.ahora]);
        c.horas.clear();
        println!("{c:#?}");
    }

    #[test]
    fn lee_la_ubicacion() {
        let l = ubicacion(r#"{"city":"Rosario","loc":"-32.95,-60.64"}"#).unwrap();
        assert_eq!((l.latitud, l.longitud), (-32.95, -60.64));
        assert!(ubicacion(r#"{"error":{}}"#).is_none());
    }
}
