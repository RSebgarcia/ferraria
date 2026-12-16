//! La lista de pendientes (CAE-102). Uno con hora es ademas un recordatorio. Vive en ferraria-pendientes.json, al
//! lado de ferraria.toml: no va al repo ni sale de la PC.
//!
//! Las horas son minutos del reloj de pared desde el 1/1/1970: "a las 18:30" es a las 18:30, pase lo que pase con el
//! huso horario.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const DIA: i64 = 1440;
/// Lo mas largo que puede ser uno, en letras.
const LARGO: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pendiente {
    pub id: u64,
    pub texto: String,
    #[serde(default)]
    pub hecho: bool,
    /// Cuando avisar
    #[serde(default)]
    pub hora: Option<i64>,
    /// Ya se aviso con alguien delante de la PC
    #[serde(default)]
    pub avisado: bool,
}

impl Pendiente {
    pub fn vencido(&self, ahora: i64) -> bool {
        !self.hecho && self.hora.is_some_and(|h| h <= ahora)
    }

    fn espera(&self) -> bool {
        !self.hecho && !self.avisado && self.hora.is_some()
    }
}

pub struct Lista {
    ruta: PathBuf,
    v: Vec<Pendiente>,
}

impl Lista {
    pub fn abrir(ruta: &Path) -> Self {
        let v = match std::fs::read(ruta) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                // Si no se entiende se aparta, para no pisarlo
                let _ = std::fs::rename(ruta, ruta.with_extension("roto"));
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        Lista {
            ruta: ruta.into(),
            v,
        }
    }

    /// Escribe al lado y despues cambia el nombre: si se corta en el medio, queda la de antes.
    fn guardar(&self) -> bool {
        let nuevo = self.ruta.with_extension("nuevo");
        serde_json::to_vec_pretty(&self.v).is_ok_and(|b| {
            std::fs::write(&nuevo, b).is_ok() && std::fs::rename(&nuevo, &self.ruta).is_ok()
        })
    }

    pub fn anotar(&mut self, texto: &str, hora: Option<i64>) -> bool {
        let texto: String = texto.trim().chars().take(LARGO).collect();
        if texto.is_empty() {
            return true;
        }
        let id = self.v.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        self.v.push(Pendiente {
            id,
            texto,
            hecho: false,
            hora,
            avisado: false,
        });
        self.guardar()
    }

    pub fn tildar(&mut self, id: u64) -> bool {
        if let Some(p) = self.v.iter_mut().find(|p| p.id == id) {
            p.hecho = !p.hecho;
        }
        self.guardar()
    }

    pub fn borrar(&mut self, id: u64) -> bool {
        self.v.retain(|p| p.id != id);
        self.guardar()
    }

    pub fn borrar_hechos(&mut self) -> bool {
        self.v.retain(|p| !p.hecho);
        self.guardar()
    }

    pub fn avisados(&mut self, ids: &[u64]) -> bool {
        for p in self.v.iter_mut().filter(|p| ids.contains(&p.id)) {
            p.avisado = true;
        }
        self.guardar()
    }

    /// Como se muestran: primero los que tienen hora, despues los demas, y al final los hechos.
    pub fn ver(&self) -> Vec<Pendiente> {
        let mut v = self.v.clone();
        v.sort_by_key(|p| (p.hecho, p.hora.is_none(), p.hora));
        v
    }

    /// Los que hay que avisar ahora.
    pub fn por_avisar(&self, ahora: i64) -> Vec<Pendiente> {
        let toca = |p: &&Pendiente| p.espera() && p.vencido(ahora);
        self.v.iter().filter(toca).cloned().collect()
    }

    /// Si queda alguno que va a avisar.
    pub fn esperando(&self) -> bool {
        self.v.iter().any(Pendiente::espera)
    }
}

// --- Fechas ---

/// Los dias desde el 1/1/1970 (la cuenta de Howard Hinnant).
fn dia_de(a: i64, m: i64, d: i64) -> i64 {
    let a = if m <= 2 { a - 1 } else { a };
    let era = a.div_euclid(400);
    let del_era = a - era * 400;
    let del_ano = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + del_era * 365 + del_era / 4 - del_era / 100 + del_ano - 719_468
}

/// (mes, dia) de un dia contado desde el 1/1/1970.
fn fecha_de(dia: i64) -> (i64, i64) {
    let z = dia + 719_468;
    let del_era = z.rem_euclid(146_097);
    let ano = (del_era - del_era / 1460 + del_era / 36_524 - del_era / 146_096) / 365;
    let del_ano = del_era - (365 * ano + ano / 4 - ano / 100);
    let mp = (5 * del_ano + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m, del_ano - (153 * mp + 2) / 5 + 1)
}

/// 0 = lunes. El 1/1/1970 fue jueves.
fn de_la_semana(dia: i64) -> i64 {
    (dia + 3).rem_euclid(7)
}

pub fn momento(a: i64, m: i64, d: i64, hora: i64, min: i64) -> i64 {
    dia_de(a, m, d) * DIA + hora * 60 + min
}

/// Manana a las 9.
pub fn manana(ahora: i64) -> i64 {
    (ahora.div_euclid(DIA) + 1) * DIA + 9 * 60
}

/// "Today 18:30", "Fri 10:00", "Dec 28, 9:00"
pub fn decir(hora: i64, ahora: i64) -> String {
    const SEMANA: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MESES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let dia = hora.div_euclid(DIA);
    let min = hora.rem_euclid(DIA);
    let reloj = format!("{}:{:02}", min / 60, min % 60);
    match dia - ahora.div_euclid(DIA) {
        0 => format!("Today {reloj}"),
        1 => format!("Tomorrow {reloj}"),
        -1 => format!("Yesterday {reloj}"),
        2..=6 => format!("{} {reloj}", SEMANA[de_la_semana(dia) as usize]),
        _ => {
            let (m, d) = fecha_de(dia);
            format!("{} {d}, {reloj}", MESES[m as usize - 1])
        }
    }
}

// --- Lo que se escribe ---

/// "18:30", "18hs", "6pm", "6:30pm"
fn reloj(t: &str) -> Option<i64> {
    let (t, tarde) = match (t.strip_suffix("pm"), t.strip_suffix("am")) {
        (Some(t), _) => (t, Some(true)),
        (_, Some(t)) => (t, Some(false)),
        _ => (t, None),
    };
    let con_hs = t.strip_suffix("hs").or(t.strip_suffix('h'));
    let t = con_hs.unwrap_or(t);
    let numero = |s: &str| {
        let bien = (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        bien.then(|| s.parse::<i64>().ok()).flatten()
    };
    let (h, m) = match t.split_once(':') {
        Some((h, m)) if m.len() == 2 => (numero(h)?, numero(m)?),
        // Un numero suelto no es una hora: "comprar 6 huevos"
        None if tarde.is_some() || con_hs.is_some() => (numero(t)?, 0),
        _ => return None,
    };
    let h = match tarde {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(true) => h % 12 + 12,
        Some(false) => h % 12,
        None => h,
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Cuantos dias faltan, si la palabra es un dia.
fn dia_dicho(t: &str, hoy: i64) -> Option<i64> {
    const SEMANA: [[&str; 2]; 7] = [
        ["lunes", "monday"],
        ["martes", "tuesday"],
        ["miercoles", "wednesday"],
        ["jueves", "thursday"],
        ["viernes", "friday"],
        ["sabado", "saturday"],
        ["domingo", "sunday"],
    ];
    match t {
        "hoy" | "today" => return Some(0),
        "mañana" | "manana" | "tomorrow" => return Some(1),
        _ => {}
    }
    let t = t.replace('á', "a").replace('é', "e");
    let n = SEMANA.iter().position(|d| d.contains(&t.as_str()))? as i64;
    Some((n - de_la_semana(hoy)).rem_euclid(7))
}

/// Separa la hora de lo que se escribio: "Dentista el viernes a las 10:00" es "Dentista", y el viernes a las 10.
/// Sin una hora queda todo como texto, aunque nombre un dia.
pub fn entender(texto: &str, ahora: i64) -> (String, Option<i64>) {
    let entero = || (texto.trim().to_string(), None);
    let mut palabras: Vec<&str> = texto.split_whitespace().collect();
    let limpia = |p: &str| {
        let p = p.trim_matches(|c: char| !c.is_alphanumeric());
        p.to_lowercase()
    };
    // Saca la palabra y lo que la une a lo de antes
    let sacar = |v: &mut Vec<&str>, i: usize| {
        v.remove(i);
        let mut i = i;
        while i > 0 && ["a", "las", "la", "at", "on", "el", "del"].contains(&&*limpia(v[i - 1])) {
            i -= 1;
            v.remove(i);
        }
    };
    let Some(i) = palabras.iter().rposition(|p| reloj(&limpia(p)).is_some()) else {
        return entero();
    };
    let Some(min) = reloj(&limpia(palabras[i])) else {
        return entero();
    };
    sacar(&mut palabras, i);
    let hoy = ahora.div_euclid(DIA);
    let dicho = palabras
        .iter()
        .rposition(|p| dia_dicho(&limpia(p), hoy).is_some());
    let faltan = dicho.and_then(|i| dia_dicho(&limpia(palabras[i]), hoy));
    let mut hora = (hoy + faltan.unwrap_or(0)) * DIA + min;
    if hora <= ahora {
        // Ya paso: es la proxima vez
        let semana = dicho.is_some_and(|i| !["hoy", "today"].contains(&&*limpia(palabras[i])));
        hora += if semana { 7 * DIA } else { DIA };
    }
    if let Some(i) = dicho {
        sacar(&mut palabras, i);
    }
    let texto = palabras.join(" ");
    let texto = texto.trim_end_matches([',', '-', ' ']);
    let texto = if texto.is_empty() { "Reminder" } else { texto };
    (texto.into(), Some(hora))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El martes 15 de diciembre de 2026 a las 17:00
    fn ahora() -> i64 {
        momento(2026, 12, 15, 17, 0)
    }

    #[test]
    fn entiende_la_hora() {
        let (a, hoy) = (ahora(), ahora() - 17 * 60);
        let e = |t: &str| entender(t, a);
        let en =
            |t: &str, dia: i64, h: i64, m: i64| (t.to_string(), Some(hoy + dia * DIA + h * 60 + m));
        assert_eq!(e("Llamar a mamá 18:30"), en("Llamar a mamá", 0, 18, 30));
        assert_eq!(e("llamar a las 9:00"), en("llamar", 1, 9, 0));
        assert_eq!(
            e("Dentista el viernes a las 10:00"),
            en("Dentista", 3, 10, 0)
        );
        assert_eq!(e("Pagar la luz mañana 9hs"), en("Pagar la luz", 1, 9, 0));
        assert_eq!(e("Gym tuesday 7pm"), en("Gym", 0, 19, 0));
        assert_eq!(e("Gym martes 8:15"), en("Gym", 7, 8, 15));
        assert_eq!(e("18:30"), en("Reminder", 0, 18, 30));
        assert_eq!(e("12am dormir"), en("dormir", 1, 0, 0));
        for t in [
            "Comprar 6 huevos",
            "Salió 3:2",
            "Ver el viernes",
            "Son las 25:00",
        ] {
            assert_eq!(e(t), (t.to_string(), None));
        }
    }

    #[test]
    fn dice_la_hora() {
        let a = ahora();
        assert_eq!(decir(a + 90, a), "Today 18:30");
        assert_eq!(decir(manana(a), a), "Tomorrow 9:00");
        assert_eq!(decir(a + 3 * DIA, a), "Fri 17:00");
        assert_eq!(decir(a - DIA, a), "Yesterday 17:00");
        assert_eq!(decir(momento(2027, 3, 1, 8, 5), a), "Mar 1, 8:05");
        assert_eq!(dia_de(1970, 1, 1), 0);
        assert_eq!(fecha_de(dia_de(2028, 2, 29)), (2, 29));
    }

    #[test]
    fn se_guarda_y_avisa_una_vez() {
        let ruta = std::env::temp_dir().join(format!("ferraria-p-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&ruta);
        let a = ahora();
        let mut l = Lista::abrir(&ruta);
        assert!(l.anotar("sin hora", None) && l.anotar("tarde", Some(a + 10)));
        assert!(l.anotar("  ", None) && l.anotar("ya", Some(a - 10)));
        // Vuelta a abrir, como despues de reiniciar
        let mut l = Lista::abrir(&ruta);
        let textos: Vec<String> = l.ver().into_iter().map(|p| p.texto).collect();
        assert_eq!(textos, ["ya", "tarde", "sin hora"]);
        let v = l.por_avisar(a);
        assert_eq!((v.len(), v[0].texto.as_str()), (1, "ya"));
        assert!(l.avisados(&[v[0].id]));
        let mut l = Lista::abrir(&ruta);
        assert!(l.por_avisar(a).is_empty() && l.esperando());
        // Hecho antes de la hora, ya no avisa
        assert!(l.tildar(2));
        assert!(!l.esperando() && l.por_avisar(a + 60).is_empty());
        assert_eq!(l.ver()[2].texto, "tarde");
        assert!(l.borrar_hechos() && l.borrar(1));
        assert_eq!(Lista::abrir(&ruta).ver().len(), 1);
        // Un archivo roto se aparta
        std::fs::write(&ruta, "{").unwrap();
        assert!(Lista::abrir(&ruta).ver().is_empty());
        assert!(std::fs::remove_file(ruta.with_extension("roto")).is_ok());
    }
}
