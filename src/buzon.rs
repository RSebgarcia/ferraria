//! Lo que se elige de los mails en los ajustes (CAE-155), y lo que se sabe de un mail sin abrirlo: su codigo.
//! Se guarda en ferraria-estado.toml con el resto de lo elegido; de los mails, nada.

use crate::lanzador::normal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Los iconos para las cuentas, y como se llaman.
pub const ICONOS: [(&str, &str); 6] = [
    ("\u{e853}", "Person"),
    ("\u{e8f9}", "Work"),
    ("\u{e40a}", "Palette"),
    ("\u{e88a}", "Home"),
    ("\u{e86f}", "Code"),
    ("\u{ea12}", "Shop"),
];
/// Los segundos para arrepentirse y los minutos entre una revision y otra que se pueden elegir.
pub const DESHACER: [u64; 4] = [6, 10, 20, 30];
pub const CADA: [u64; 3] = [1, 5, 15];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opciones {
    /// La bandeja sin las promociones ni lo social
    pub principal: bool,
    /// Cuando queda leido: 0 al abrirlo, 1 al segundo, 2 a mano
    pub leido: u8,
    pub deshacer: u64,
    pub firma_al_responder: bool,
    /// El sobre en la barra
    pub sobre: bool,
    /// Avisa cuando llega uno; `avisa_todo`: tambien de las promociones y lo social
    pub avisa: bool,
    pub avisa_todo: bool,
    pub cada: u64,
    /// En el orden en que se ven
    pub cuentas: Vec<DeCuenta>,
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            principal: false,
            leido: 1,
            deshacer: DESHACER[0],
            firma_al_responder: true,
            sobre: true,
            avisa: true,
            avisa_todo: false,
            cada: CADA[0],
            cuentas: Vec::new(),
        }
    }
}

/// Lo elegido para una cuenta. Vacio = como viene.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeCuenta {
    pub correo: String,
    pub nombre: String,
    pub icono: usize,
    /// La direccion desde la que salen los nuevos
    pub desde: String,
    /// No avisa cuando le llega uno
    pub callada: bool,
    /// La firma de cada direccion
    pub firmas: BTreeMap<String, String>,
}

impl Opciones {
    pub fn cuenta(&self, correo: &str) -> Option<&DeCuenta> {
        self.cuentas.iter().find(|c| c.correo == correo)
    }

    /// Para cambiarla; si no estaba, la suma al final.
    pub fn de(&mut self, correo: &str) -> &mut DeCuenta {
        let i = (self.cuentas.iter().position(|c| c.correo == correo)).unwrap_or_else(|| {
            self.cuentas.push(DeCuenta {
                correo: correo.into(),
                ..Default::default()
            });
            self.cuentas.len() - 1
        });
        &mut self.cuentas[i]
    }

    pub fn firma(&self, cuenta: &str, direccion: &str) -> &str {
        let c = self.cuenta(cuenta);
        c.and_then(|c| c.firmas.get(direccion)).map_or("", |f| f)
    }
}

/// Un mail con otra firma: cambia la que tenia o, si no tenia, la suma arriba de lo citado. Si se la cambio a mano,
/// queda como esta.
pub fn con_firma(texto: &str, cita: &str, vieja: &str, nueva: &str) -> String {
    let bloque = |f: &str| match f {
        "" => String::new(),
        f => format!("\n\n{f}"),
    };
    let (vieja, nueva) = (bloque(vieja), bloque(nueva));
    let fin = if cita.is_empty() {
        texto.len()
    } else {
        texto.rfind(cita).unwrap_or(texto.len())
    };
    let (mio, resto) = texto.split_at(fin);
    match mio.strip_suffix(&vieja) {
        Some(m) => format!("{m}{nueva}{resto}"),
        None => texto.into(),
    }
}

const PISTAS: [&str; 13] = [
    "code",
    "codes",
    "codigo",
    "codigos",
    "clave",
    "otp",
    "pin",
    "passcode",
    "token",
    "verification",
    "verificacion",
    "verify",
    "verifica",
];

/// Si habla de un codigo, aunque no lo muestre.
pub fn habla_de_un_codigo(t: &str) -> bool {
    palabras(t).iter().any(|p| es_pista(p))
}

fn es_pista(p: &str) -> bool {
    PISTAS.contains(&normal(p).trim_matches(|c: char| !c.is_alphanumeric()))
}

fn palabras(t: &str) -> Vec<&str> {
    t.split_whitespace().collect()
}

/// El codigo de verificacion que trae, como para pegarlo: "482 913" -> "482913".
pub fn codigo(t: &str) -> Option<String> {
    let v = palabras(t);
    let pistas: Vec<usize> = (0..v.len()).filter(|i| es_pista(v[*i])).collect();
    // Solo numeros, sin lo que los rodea: "482913." o "(482913)"
    let numero = |i: usize| -> Option<&str> {
        let p = v
            .get(i)?
            .trim_matches(|c: char| ".,:;()[]\"'*<>".contains(c));
        // "G-482913", como los de Google
        let p = p.strip_prefix("G-").unwrap_or(p);
        (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).then_some(p)
    };
    // Ni telefonos ni precios: al lado no puede haber otro numero ni un signo
    let suelto = |desde: usize, hasta: usize| {
        let antes = desde.checked_sub(1);
        let toca = |i: usize| v.get(i).is_some_and(|p| "$€£+".contains(*p)) || numero(i).is_some();
        !antes.is_some_and(toca) && numero(hasta + 1).is_none()
    };
    let mut hallados: Vec<(usize, String)> = Vec::new();
    for (i, palabra) in v.iter().enumerate() {
        let uno = match numero(i) {
            Some(a) if a.len() == 3 && suelto(i, i + 1) => {
                (numero(i + 1).filter(|b| b.len() == 3)).map(|b| format!("{a}{b}"))
            }
            Some(a) if (4..=8).contains(&a.len()) && suelto(i, i) => {
                let ano = a.len() == 4 && (a.starts_with("19") || a.starts_with("20"));
                (!ano).then(|| a.to_string())
            }
            Some(_) => None,
            // "482-913"
            None => (palabra
                .trim_matches(|c: char| !c.is_ascii_digit())
                .split_once('-'))
            .filter(|(a, b)| {
                let tres = |t: &str| t.len() == 3 && t.bytes().all(|b| b.is_ascii_digit());
                tres(a) && tres(b) && suelto(i, i)
            })
            .map(|(a, b)| format!("{a}{b}")),
        };
        if let Some(c) = uno {
            // El mas cercano a la palabra que lo nombra
            let lejos = pistas.iter().map(|p| p.abs_diff(i)).min()?;
            hallados.push((lejos, c));
        }
    }
    hallados.into_iter().min_by_key(|h| h.0).map(|h| h.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encuentra_el_codigo() {
        let c = |t| codigo(t);
        for t in [
            "Your verification code Use 482 913 to finish signing in.",
            "Tu código de verificación es 482913.",
            "G-482913 is your Google verification code",
            "Code: 482-913",
            "Order 5521 from 2026. Your code is (482913), valid 10 minutes",
        ] {
            assert_eq!(c(t).as_deref(), Some("482913"), "{t}");
        }
        for t in [
            "Your shipping number 482913",
            "The code of conduct changed in 2026",
            "Call +54 11 4321 5678 with your code",
            "Use the code SUMMER and pay $ 4500",
            "",
        ] {
            assert_eq!(c(t), None, "{t}");
        }
        assert!(habla_de_un_codigo("Tu CÓDIGO, adentro"));
        assert!(!habla_de_un_codigo("Shipping update"));
    }

    #[test]
    fn cambia_la_firma() {
        let cita = "\n\nIvan wrote:\n> Hola";
        let con = con_firma(&format!("Va{cita}"), cita, "", "Marina");
        assert_eq!(con, format!("Va\n\nMarina{cita}"));
        let otra = con_firma(&con, cita, "Marina", "Ventas\nQuiroga");
        assert_eq!(otra, format!("Va\n\nVentas\nQuiroga{cita}"));
        assert_eq!(
            con_firma(&otra, cita, "Ventas\nQuiroga", ""),
            format!("Va{cita}")
        );
        assert_eq!(con_firma("", "", "", "Marina"), "\n\nMarina");
        // La cambio a mano: no se toca
        assert_eq!(con_firma("Va\n\nMari", "", "Marina", "Otra"), "Va\n\nMari");
    }

    #[test]
    fn lo_guardado_se_vuelve_a_leer() {
        let mut o = Opciones::default();
        o.de("a@x.example")
            .firmas
            .insert("b@x.example".into(), "Ma\nQ".into());
        o.principal = true;
        let t = toml::to_string(&o).unwrap();
        assert!(toml::from_str::<Opciones>(&t).unwrap() == o);
        assert!(toml::from_str::<Opciones>("").unwrap() == Opciones::default());
        assert_eq!(o.firma("a@x.example", "b@x.example"), "Ma\nQ");
        assert_eq!(o.firma("z@x.example", "b@x.example"), "");
    }
}
