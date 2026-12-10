//! El clima de la barra (CAE-53), con los mismos servicios que Stellaria: Open-Meteo y, si no se puso
//! la ubicacion en ferraria.toml, ipinfo.io para saber la ciudad aproximada. Se apaga en [clima].

use serde::Deserialize;
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
};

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
                    "/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,is_day,weather_code",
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
    let v = &v["current"];
    let grados = v["temperature_2m"].as_f64()?.round() as i32;
    let (nombre, icono) = describir(v["weather_code"].as_i64()?, v["is_day"].as_i64() != Some(0));
    let ciudad = if ciudad.is_empty() { "Weather" } else { ciudad };
    Some(Clima {
        icono,
        temperatura: format!("{grados}°"),
        ayuda: format!("{ciudad}: {nombre}, {grados} °C"),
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

/// GET por HTTPS con lo que trae Windows. Como mucho 256 KB.
fn pedir(servidor: *const u16, ruta: &str) -> Option<String> {
    struct Manija(*mut std::ffi::c_void);
    impl Drop for Manija {
        fn drop(&mut self) {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
    let abierta = |h: *mut std::ffi::c_void| (!h.is_null()).then_some(Manija(h));
    let ruta: Vec<u16> = ruta.encode_utf16().chain([0]).collect();
    let nada = std::ptr::null();
    unsafe {
        let sesion = abierta(WinHttpOpen(
            w!("Ferraria"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            nada,
            nada,
            0,
        ))?;
        WinHttpSetTimeouts(sesion.0, 10_000, 10_000, 10_000, 10_000);
        let conexion = abierta(WinHttpConnect(sesion.0, servidor, 443, 0))?;
        let pedido = abierta(WinHttpOpenRequest(
            conexion.0,
            w!("GET"),
            ruta.as_ptr(),
            nada,
            nada,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        if WinHttpSendRequest(pedido.0, nada, 0, std::ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(pedido.0, std::ptr::null_mut()) == 0
        {
            return None;
        }
        let mut todo = Vec::new();
        let mut parte = [0u8; 4096];
        loop {
            let mut n = 0;
            if WinHttpReadData(pedido.0, parte.as_mut_ptr().cast(), 4096, &mut n) == 0 {
                return None;
            }
            if n == 0 || todo.len() > 256 * 1024 {
                break;
            }
            todo.extend_from_slice(&parte[..n as usize]);
        }
        String::from_utf8(todo).ok()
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
        assert_eq!(leer(r#"{"error":true}"#, ""), None);
    }

    #[test]
    fn lee_la_ubicacion() {
        let l = ubicacion(r#"{"city":"Rosario","loc":"-32.95,-60.64"}"#).unwrap();
        assert_eq!((l.latitud, l.longitud), (-32.95, -60.64));
        assert!(ubicacion(r#"{"error":{}}"#).is_none());
    }
}
