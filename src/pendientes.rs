//! La lista de pendientes (CAE-102). Uno con hora es ademas un recordatorio. Vive en ferraria-pendientes.json, al
//! lado de ferraria.toml: no va al repo ni sale de la PC.
//!
//! Las horas son minutos del reloj de pared desde el 1/1/1970: "a las 18:30" es a las 18:30, pase lo que pase con el
//! huso horario.

use crate::agenda::{civil, dia_civil, dia_de, fecha};
use crate::dicho;
use crate::idioma::{corto, frase, tr, DIAS, MESES};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const DIA: i64 = 1440;
/// A que hora avisa lo que tiene dia y no hora.
const NUEVE: i64 = 9 * 60;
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

/// 0 = lunes. El 1/1/1970 fue jueves.
fn de_la_semana(dia: i64) -> i64 {
    (dia + 3).rem_euclid(7)
}

pub fn momento(a: i64, m: i64, d: i64, hora: i64, min: i64) -> i64 {
    dia_civil(a, m, d) * DIA + hora * 60 + min
}

/// Manana a las 9.
pub fn manana(ahora: i64) -> i64 {
    (ahora.div_euclid(DIA) + 1) * DIA + NUEVE
}

/// "Today 18:30", "Fri 10:00", "Dec 28, 9:00"
pub fn decir(hora: i64, ahora: i64) -> String {
    let dia = hora.div_euclid(DIA);
    let min = hora.rem_euclid(DIA);
    let reloj = format!("{}:{:02}", min / 60, min % 60);
    match dia - ahora.div_euclid(DIA) {
        0 => frase("Today {}", &[&reloj]),
        1 => frase("Tomorrow {}", &[&reloj]),
        -1 => frase("Yesterday {}", &[&reloj]),
        2..=6 => format!("{} {reloj}", corto(DIAS[de_la_semana(dia) as usize])),
        _ => {
            let (_, m, d) = civil(dia);
            frase("{} {}, {}", &[&corto(MESES[m as usize - 1]), &d, &reloj])
        }
    }
}

// --- Lo que se escribe ---

/// Separa la hora de lo que se escribio: "Dentista el viernes a las 10:00" es "Dentista", y el viernes a las 10.
/// Un dia sin hora avisa a las 9, como el boton de mañana; "hoy" sin hora queda como texto.
pub fn entender(texto: &str, ahora: i64) -> (String, Option<i64>) {
    let entero = || texto.trim().to_string();
    let hoy = ahora.div_euclid(DIA);
    let min = ahora.rem_euclid(DIA);
    let reloj = format!("{:02}:{:02}", min / 60, min % 60);
    let d = dicho::leer(texto, &fecha(hoy), &reloj);
    let Some(dia) = d.fecha.as_deref().and_then(dia_de) else {
        return (entero(), None);
    };
    let en_minutos = |h: &str| {
        let (h, m) = h.split_once(':')?;
        Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
    };
    let mut hora = match d.hora.as_deref().and_then(en_minutos) {
        Some(m) => dia * DIA + m,
        None if dia == hoy || d.texto.is_empty() => return (entero(), None),
        None => dia * DIA + NUEVE,
    };
    if hora <= ahora {
        // Ya paso: es la proxima vez
        hora = (hoy + 1) * DIA + hora.rem_euclid(DIA);
    }
    let texto = if d.repetir > 0 {
        // Estos no se repiten: que se siga leyendo "cada jueves"
        entero()
    } else if d.texto.is_empty() {
        tr("Reminder").into()
    } else {
        d.texto
    };
    (texto, Some(hora))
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
        // Un dia sin hora: a las 9, como el boton de mañana (CAE-170)
        assert_eq!(e("Ver el viernes"), en("Ver", 3, 9, 0));
        assert_eq!(e("Pagar la luz 28/12"), en("Pagar la luz", 13, 9, 0));
        assert_eq!(e("Regar cada jueves"), en("Regar cada jueves", 2, 9, 0));
        assert_eq!(e("12am dormir"), en("dormir", 1, 0, 0));
        for t in [
            "Comprar 6 huevos",
            "Salió 3:2",
            "Son las 25:00",
            "Estudiar 2h",
            "Comprar pan hoy",
            "mañana",
        ] {
            assert_eq!(e(t), (t.to_string(), None));
        }
    }

    /// Lo mismo escrito en los dos lados cae el mismo dia, a la misma hora
    #[test]
    fn se_entiende_igual_que_en_la_agenda() {
        let a = ahora();
        for t in [
            "Ver el viernes",
            "Dentista el viernes a las 10:00 con Ana",
            "Gym martes 19:00",
            "Gym martes 8:15",
            "Llamar 9:00",
            "Renovar en 2 semanas",
            "Call the bank tomorrow 3 pm",
            "Comprar 6 huevos",
            "Salió 3:2",
        ] {
            let n = crate::ui_agenda::entender(t, "2026-12-15", "17:00");
            let (texto, h) = entender(t, a);
            assert_eq!(texto, n.titulo, "{t}");
            assert_eq!(h.map(|h| fecha(h.div_euclid(DIA))), n.fecha, "{t}");
            if let (Some(h), Some(suya)) = (h, n.hora) {
                let m = h.rem_euclid(DIA);
                assert_eq!(format!("{:02}:{:02}", m / 60, m % 60), suya, "{t}");
            }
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
        assert_eq!(dia_civil(1970, 1, 1), 0);
        assert_eq!(civil(dia_civil(2028, 2, 29)), (2028, 2, 29));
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
