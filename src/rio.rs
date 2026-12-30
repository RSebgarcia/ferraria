//! La altura del rio (CAE-188), de la tabla publica de la Prefectura Naval Argentina. Solo interesa donde hay un puerto
//! cerca con sus niveles de alerta y de evacuacion, y cuando el rio llego a alguno de los dos.

use crate::web::pedir;
use windows_sys::core::w;

const SERVIDOR: *const u16 = w!("contenidosweb.prefecturanaval.gob.ar");
/// Hasta donde un puerto es el de la ciudad.
const CERCA_KM: f64 = 15.0;

/// El numero de cada puerto en la tabla y donde esta: latitud y longitud, segun el Instituto Nacional del Agua.
#[rustfmt::skip]
const PUERTOS: [(u32, f64, f64); 75] = [
    (10, -25.583, -53.983), (20, -25.583, -54.567), (30, -25.917, -54.621), (40, -26.383, -54.700),
    (50, -26.800, -55.033), (60, -27.106, -55.522), (70, -27.335, -55.588), (80, -27.367, -55.883),
    (90, -27.583, -56.700), (100, -27.423, -57.333), (110, -27.267, -58.244), (120, -27.333, -58.583),
    (130, -27.464, -58.839), (140, -27.483, -58.933), (150, -27.954, -58.819), (160, -28.518, -59.059),
    (170, -29.144, -59.273), (180, -29.238, -59.581), (190, -30.019, -59.537), (200, -30.734, -59.638),
    (210, -30.950, -59.783), (220, -31.227, -59.992), (230, -31.718, -60.523), (240, -31.651, -60.700),
    (250, -32.072, -60.643), (260, -32.656, -60.220), (270, -32.734, -60.726), (280, -32.943, -60.631),
    (290, -33.235, -60.309), (300, -33.342, -60.190), (310, -33.478, -59.996), (320, -33.675, -59.650),
    (330, -33.801, -59.496), (340, -34.099, -59.011), (350, -34.156, -58.958), (360, -34.300, -58.733),
    (380, -33.863, -58.660), (390, -33.217, -59.367), (400, -33.762, -59.180), (405, -34.017, -58.400),
    (410, -34.190, -58.253), (430, -34.416, -58.578), (440, -34.352, -58.686), (450, -34.200, -58.483),
    (460, -34.433, -58.550), (470, -34.457, -58.507), (480, -34.507, -58.476), (490, -25.367, -57.650),
    (500, -25.452, -57.568), (510, -26.183, -58.183), (531, -27.300, -54.200), (540, -27.883, -55.133),
    (550, -28.119, -55.581), (560, -28.183, -55.650), (570, -28.550, -56.033), (580, -29.100, -56.550),
    (590, -29.181, -56.634), (600, -29.470, -56.811), (610, -29.717, -57.083), (620, -29.873, -57.333),
    (630, -30.250, -57.633), (640, -30.716, -57.818), (650, -30.993, -57.915), (660, -30.995, -57.899),
    (670, -31.275, -57.937), (680, -31.275, -57.937), (700, -31.400, -58.017), (710, -32.233, -58.117),
    (720, -32.483, -58.233), (730, -32.701, -58.183), (740, -33.014, -58.504), (750, -33.067, -58.417),
    (765, -33.700, -58.650), (770, -34.561, -58.399), (780, -34.824, -57.874),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Rio {
    pub nombre: String,
    pub altura: f64,
    pub alerta: f64,
    pub evacuacion: f64,
    /// Metros que cambio en las ultimas `horas`
    pub variacion: f64,
    pub horas: i64,
    /// "2026-12-30T15:00", hora argentina
    pub cuando: String,
    /// De la mas vieja a la mas nueva, los ultimos dos dias
    pub historia: Vec<f64>,
}

impl Rio {
    /// 0 normal, 1 alerta, 2 evacuacion.
    pub fn nivel(&self) -> i32 {
        i32::from(self.altura >= self.alerta) + i32::from(self.altura >= self.evacuacion)
    }
}

/// Los puertos de la ciudad, el mas cercano primero.
pub fn cerca(lat: f64, lon: f64) -> Vec<u32> {
    let km = |a: f64, b: f64| {
        let (x, y) = ((b - lon) * lat.to_radians().cos(), a - lat);
        x.hypot(y) * 111.2
    };
    let mut v: Vec<_> = (PUERTOS.iter().map(|p| (km(p.1, p.2), p.0)))
        .filter(|p| p.0 <= CERCA_KM)
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|p| p.1).collect()
}

/// El del primer puerto que publica sus niveles. None = no se pudo saber; Some(None) = no publica.
pub fn mirar(puertos: &[u32]) -> Option<Option<Rio>> {
    let tabla = pedir(SERVIDOR, "/alturas/")?;
    if !tabla.contains("data-label=\"Puerto:\"") {
        return None;
    }
    let Some((id, mut rio)) = puertos.iter().find_map(|id| Some((id, leer(&tabla, *id)?))) else {
        return Some(None);
    };
    // El recorrido solo se dibuja si se va a ver
    if rio.nivel() > 0 {
        let ruta = format!("/alturas/?page=historico&tiempo=7&id={id}");
        rio.historia = pedir(SERVIDOR, &ruta).map_or(Vec::new(), |h| historia(&h));
        // El grafico de ellos se atrasa: la ultima altura es la de la tabla
        if rio.historia.last().is_some_and(|h| *h != rio.altura) {
            rio.historia.push(rio.altura);
        }
    }
    Some(Some(rio))
}

fn leer(tabla: &str, id: u32) -> Option<Rio> {
    let fin = format!("&id={id}");
    let fila = tabla.split("<tr").find(|f| {
        f.split_once(&fin)
            .is_some_and(|(_, r)| !r.starts_with(|c: char| c.is_ascii_digit()))
    })?;
    let celda = |rotulo: &str| {
        let t = fila.split_once(&format!("data-label=\"{rotulo}\""))?.1;
        let t = t.split_once('>')?.1;
        Some(t.strip_prefix("<b>").unwrap_or(t).split('<').next()?.trim())
    };
    let numero = |r: &str| celda(r)?.parse::<f64>().ok().filter(|n| n.is_finite());
    let (alerta, evacuacion) = (numero("Alerta:")?, numero("Evacuación:")?);
    if alerta <= 0.0 || evacuacion < alerta {
        return None;
    }
    Some(Rio {
        nombre: con_acentos(celda("Río:")?),
        altura: numero("Ultimo Registro:")?,
        alerta,
        evacuacion,
        variacion: numero("Variacion").unwrap_or(0.0),
        horas: numero("Periodo").unwrap_or(0.0) as i64,
        cuando: fecha(celda("Fecha Hora:")?)?,
        historia: Vec::new(),
    })
}

/// "30/DEC/26 - 1500" -> "2026-12-30T15:00".
fn fecha(t: &str) -> Option<String> {
    const MESES: [&str; 12] = [
        "JAN ENE", "FEB", "MAR", "APR ABR", "MAY", "JUN", "JUL", "AUG AGO", "SEP SET", "OCT",
        "NOV", "DEC DIC",
    ];
    let (dia, hora) = t.split_once(" - ")?;
    let mut p = dia.split('/');
    let (d, m, a) = (p.next()?, p.next()?.to_uppercase(), p.next()?);
    let m = MESES.iter().position(|n| n.split(' ').any(|n| n == m))? + 1;
    let f = format!(
        "20{a}-{m:02}-{d:0>2}T{}:{}",
        hora.get(..2)?,
        hora.get(2..4)?
    );
    crate::alertas::segundos(&f).map(|_| f)
}

/// El grafico de la pagina: "data: [[1798632000000,3.98],[1798621200000,3.96]", de la mas nueva a la mas vieja.
fn historia(h: &str) -> Vec<f64> {
    let datos = h.split_once("data: [[").map_or("", |p| p.1);
    let datos = datos.split("]]").next().unwrap_or("");
    let mut v: Vec<(i64, f64)> = (datos.split("],["))
        .filter_map(|p| {
            let (t, a) = p.split_once(',')?;
            Some((t.trim().parse().ok()?, a.trim().parse().ok()?))
        })
        .collect();
    v.sort_by_key(|p| p.0);
    let desde = v.last().map_or(0, |p| p.0 - 48 * 3_600_000);
    v.retain(|p| p.0 >= desde);
    v.into_iter().map(|p| p.1).collect()
}

/// "PARANA" -> "Paraná": la tabla los trae en mayusculas y sin acentos.
fn con_acentos(t: &str) -> String {
    let palabra = |p: &str| match p {
        "GUALEGUAYCHU" => "Gualeguaychú".into(),
        "PARANA" => "Paraná".into(),
        "IGUAZU" => "Iguazú".into(),
        "DE" | "LA" => p.to_lowercase(),
        p => crate::idioma::mayuscula(&p.to_lowercase()),
    };
    (t.split_whitespace().map(palabra).collect::<Vec<_>>()).join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLA: &str = r##"<tr class="row-evac" >
        <th data-label="Puerto:">PARANA</th><td data-label="Río:">PARANA</td>
        <td data-label="Ultimo Registro:" class="warning">4.00</td><td data-label="Variacion">-0.05</td>
        <td data-label="Periodo">3</td><td data-label="Fecha Hora:"><b>30/DEC/26 - 1500</b></td>
        <td data-label="Alerta:">3.50</td><td data-label="Evacuación:">3.80</td>
        <td><a href="/alturas/?page=historico&tiempo=7&id=230
" target="_blank"></a></td></tr>
        <tr><td data-label="Alerta:">-</td><td><a href="?id=1&id=8
"></a></td></tr>"##;

    #[test]
    fn lee_la_tabla() {
        let r = leer(TABLA, 230).unwrap();
        assert_eq!((r.altura, r.alerta, r.evacuacion), (4.0, 3.5, 3.8));
        assert_eq!((r.nivel(), r.variacion, r.horas), (2, -0.05, 3));
        assert_eq!(
            (r.nombre.as_str(), r.cuando.as_str()),
            ("Paraná", "2026-12-30T15:00")
        );
        assert!(leer(TABLA, 8).is_none() && leer(TABLA, 23).is_none());
        assert_eq!(fecha("02/ENE/27 - 0600").unwrap(), "2027-01-02T06:00");
        let h = "series: [{ data: [[1798632000000,3.98],[1798621200000,3.96],[1,2.0]]}]";
        assert_eq!(historia(h), [3.96, 3.98]);
        assert_eq!(con_acentos("DE LA PLATA"), "de la Plata");
    }

    #[test]
    fn el_puerto_de_la_ciudad() {
        assert_eq!(cerca(-27.48, -58.83), [130, 140]);
        // Cordoba y Madrid
        assert!(cerca(-31.42, -64.18).is_empty() && cerca(40.4, -3.7).is_empty());
    }

    /// El de verdad: `cargo test rio_de_verdad -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn rio_de_verdad() {
        let r = mirar(&cerca(-31.39, -58.02)).expect("no contesto");
        println!("{r:#?}");
        assert!(r.is_some());
    }
}
