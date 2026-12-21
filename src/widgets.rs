//! Que se ve en el tablero y en las utilidades, y en que orden (CAE-96). Lo elegido se guarda con los ajustes.
//!
//! El tablero se reacomoda solo: las tarjetas bajas van en un renglon arriba, las altas en otro abajo, y la musica
//! ocupa todo el alto en una punta. Lo que falta de ancho en un renglon lo cubren sus vecinas. Las utilidades se apilan.

use crate::SitioWidget;
use serde::{Deserialize, Serialize};

/// Que tan alto es el encabezado de un panel (CAE-145). El numero es el de `cabecera` en los .slint.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Forma {
    Alto,
    #[default]
    Bajo,
    Sin,
}

impl Forma {
    pub const TODAS: [(Forma, &'static str); 3] = [
        (Forma::Alto, "Full"),
        (Forma::Bajo, "Slim"),
        (Forma::Sin, "Hidden"),
    ];
}

/// Los encabezados de los paneles y lo que muestra el de las utilidades.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Encabezados {
    pub utilidades: Forma,
    /// Las pestanas del tablero no se esconden: con ellas se cambia de pagina
    pub tablero: Forma,
    pub lanzador: Forma,
    /// La fecha va siempre; de estos, hasta dos
    pub muestra: Vec<String>,
    pub linea_del_dia: bool,
    pub sol_y_luna: bool,
    /// El nombre de Shortcuts y de Screen capture
    pub titulos: bool,
}

impl Default for Encabezados {
    fn default() -> Self {
        Encabezados {
            utilidades: Forma::Bajo,
            tablero: Forma::Bajo,
            lanzador: Forma::Bajo,
            muestra: vec!["clima".into(), "botones".into()],
            linea_del_dia: true,
            sol_y_luna: true,
            titulos: false,
        }
    }
}

/// Lo que se puede elegir para el encabezado: (id, icono, nombre).
pub const MUESTRA: [(&str, &str, &str); 5] = [
    ("clima", "\u{f172}", "Weather"),
    ("pendiente", "\u{e6b1}", "Next to-do"),
    ("musica", "\u{e405}", "Now playing"),
    ("despierta", "\u{efef}", "Keep awake"),
    ("botones", "\u{e5d3}", "Quick buttons"),
];

impl Encabezados {
    pub fn tiene(&self, id: &str) -> bool {
        self.muestra.iter().any(|m| m == id)
    }

    /// Lo saca o lo suma. Entran dos: el tercero toma el lugar del primero que se eligio.
    pub fn alternar(&mut self, id: &str) {
        if self.tiene(id) {
            self.muestra.retain(|m| m != id);
            return;
        }
        self.muestra.push(id.into());
        while self.muestra.len() > 2 {
            self.muestra.remove(0);
        }
    }

    /// Donde empiezan las tarjetas de las utilidades.
    fn arriba(&self) -> f32 {
        match self.utilidades {
            Forma::Alto => 138.0,
            Forma::Bajo => 74.0,
            Forma::Sin => 16.0,
        }
    }

    /// Lo que mide esa tarjeta: sin el titulo, estas dos son mas bajas.
    fn alto(&self, i: usize) -> f32 {
        let (w, alto) = &UTILES[i];
        let baja = !self.titulos && ["atajos", "capturas"].contains(&w.id);
        alto - if baja { 42.0 } else { 0.0 }
    }
}

pub struct Widget {
    pub id: &'static str,
    pub icono: &'static str,
    pub nombre: &'static str,
    pub detalle: &'static str,
}

const fn w(
    id: &'static str,
    icono: &'static str,
    nombre: &'static str,
    detalle: &'static str,
) -> Widget {
    Widget {
        id,
        icono,
        nombre,
        detalle,
    }
}

/// En este orden los recibe el tablero (`sitios` en ui/panel-tablero.slint); despues va la charla de las notitas.
pub const DEL_TABLERO: [Widget; 6] = [
    w("clima", "\u{f172}", "Weather", "Now, at a glance"),
    w(
        "persona",
        "\u{e7fd}",
        "You",
        "Your picture, and the notes or this PC",
    ),
    w("reloj", "\u{efd6}", "Clock", "Hours and minutes"),
    w(
        "calendario",
        "\u{e935}",
        "Calendar",
        "The month, scroll to change it",
    ),
    w(
        "medidas",
        "\u{e9e4}",
        "Usage",
        "Processor, memory and disk C:",
    ),
    w(
        "musica",
        "\u{e405}",
        "Music",
        "What is playing. Always on the left or on the right",
    ),
];
const PERSONA: usize = 1;
const CALENDARIO: usize = 3;
const MEDIDAS: usize = 4;
const MUSICA: usize = 5;
const CHARLA: usize = 6;

/// El ancho de cada una cuando esta en su lugar de siempre, en px logicos.
const ANCHOS: [f32; 7] = [275.0, 328.0, 110.0, 388.0, 93.0, 200.0, 493.0];
const AIRE: f32 = 12.0;
const BAJA: f32 = 98.0;
const ALTA: f32 = 239.0;
/// Lo que estira un mes de seis semanas.
const SEMANA: f32 = 18.0;
/// Menos que esto no alcanza para los nombres de las pestanas.
const MINIMO: f32 = 480.0;

/// En el orden en que las recibe el panel (`lugares` en ui/panel-utilidades.slint), con su alto.
pub const UTILES: [(Widget, f32); 6] = [
    (
        w(
            "atajos",
            "\u{ea0b}",
            "Shortcuts",
            "Wi-Fi, Bluetooth, microphone, game mode",
        ),
        124.0,
    ),
    (
        w(
            "despierta",
            "\u{efef}",
            "Keep awake",
            "The PC does not go to sleep",
        ),
        74.0,
    ),
    (
        w("timer", "\u{e425}", "Timer", "Focus time and breaks"),
        220.0,
    ),
    (
        w(
            "capturas",
            "\u{f7d2}",
            "Screen capture",
            "An area, its text, a recording and the folder",
        ),
        142.0,
    ),
    (
        w(
            "pendientes",
            "\u{e6b1}",
            "To-do",
            "A list, with reminders at a time",
        ),
        248.0,
    ),
    (
        w(
            "copiado",
            "\u{e14f}",
            "Clipboard",
            "What you copied last, one click to copy it again",
        ),
        212.0,
    ),
];
/// El ancho de una tarjeta de las utilidades.
const UTIL: f32 = 368.0;

fn numero(id: &str) -> Option<usize> {
    DEL_TABLERO.iter().position(|w| w.id == id)
}

/// Las bajas, las altas y la musica no se mezclan.
fn clase(id: &str) -> i32 {
    match numero(id) {
        Some(0 | PERSONA) => 0,
        Some(MUSICA) => 2,
        _ => 1,
    }
}

pub fn todos<'a>(ids: impl Iterator<Item = &'a Widget>) -> Vec<String> {
    ids.map(|w| w.id.to_string()).collect()
}

/// Sin repetidos ni desconocidos, en el orden en que se ven: la musica queda primera o ultima.
pub fn en_orden(v: &[String]) -> Vec<String> {
    let mut limpia: Vec<String> = Vec::new();
    for id in v {
        if numero(id).is_some() && !limpia.contains(id) {
            limpia.push(id.clone());
        }
    }
    let izquierda = limpia.first().is_some_and(|p| clase(p) == 2);
    limpia.sort_by_key(|id| match clase(id) {
        2 if izquierda => -1,
        c => c,
    });
    limpia
}

/// Hasta donde se puede mover esa: (primer lugar, ultimo). Con `true`, solo a uno de los dos.
pub fn donde(v: &[String], i: usize) -> (usize, usize, bool) {
    if clase(&v[i]) == 2 {
        return (0, v.len() - 1, true);
    }
    let igual = |o: &String| clase(o) == clase(&v[i]);
    let primero = v.iter().position(igual).unwrap_or(i);
    (primero, v.iter().rposition(igual).unwrap_or(i), false)
}

/// Lleva una del tablero a ese lugar.
pub fn mover(v: &[String], id: &str, a: usize) -> Vec<String> {
    let mut v = en_orden(v);
    if let Some(i) = v.iter().position(|w| w == id) {
        let (primero, ultimo, _) = donde(&v, i);
        let w = v.remove(i);
        v.insert(a.clamp(primero, ultimo), w);
    }
    en_orden(&v)
}

/// Esconde o muestra una del tablero.
pub fn reordenar(v: &[String], que: &str, id: &str) -> Vec<String> {
    let mut v = en_orden(v);
    match (que, v.iter().position(|w| w == id)) {
        ("esconder", Some(i)) => drop(v.remove(i)),
        ("mostrar", None) => v.push(id.into()),
        _ => {}
    }
    en_orden(&v)
}

/// Donde va cada una, y cuanto mide la pagina. `seis`: el mes tiene seis semanas.
pub fn tablero(v: &[String], charla: bool, seis: bool) -> ([SitioWidget; 7], f32, f32) {
    let v = en_orden(v);
    let musica = v.iter().position(|id| clase(id) == 2);
    let de = |c: i32| {
        let ids = v.iter().filter(move |id| clase(id) == c);
        ids.filter_map(|id| numero(id)).collect::<Vec<_>>()
    };
    let (bajas, mut altas) = (de(0), de(1));
    if charla {
        // Ocupa el lugar del calendario y las medidas
        let tapa = |n: &usize| [CALENDARIO, MEDIDAS].contains(n);
        let lugar = altas.iter().position(tapa).unwrap_or(altas.len());
        altas.retain(|n| !tapa(n));
        altas.insert(lugar, CHARLA);
    }

    let mes = altas.iter().any(|n| [CALENDARIO, CHARLA].contains(n));
    let alta = ALTA + if seis && mes { SEMANA } else { 0.0 };
    let entero = BAJA + AIRE + alta;
    let alto = match (bajas.is_empty(), altas.is_empty()) {
        _ if musica.is_some() => entero,
        (false, false) => entero,
        (true, false) => alta,
        _ => BAJA,
    };
    // Las bajas solas al lado de la musica van una arriba de la otra
    let solo_bajas = altas.is_empty() && musica.is_some();
    let renglones: Vec<Vec<usize>> = if solo_bajas {
        bajas.iter().map(|n| vec![*n]).collect()
    } else {
        let v = [bajas, altas].into_iter();
        v.filter(|r| !r.is_empty()).collect()
    };
    let natural = |r: &Vec<usize>| {
        r.iter().map(|n| ANCHOS[*n]).sum::<f32>() + AIRE * (r.len().max(1) - 1) as f32
    };
    let mut bloque = renglones.iter().map(natural).fold(0.0, f32::max);
    let mut de_musica = if musica.is_some() {
        ANCHOS[MUSICA]
    } else {
        0.0
    };
    let medio = if bloque > 0.0 && de_musica > 0.0 {
        AIRE
    } else {
        0.0
    };
    let falta = (MINIMO - bloque - medio - de_musica).max(0.0);
    if bloque > 0.0 {
        bloque += falta;
    } else if de_musica > 0.0 {
        de_musica += falta;
    }
    let ancho = (bloque + medio + de_musica).max(MINIMO);

    let mut sitios: [SitioWidget; 7] = Default::default();
    let mut poner = |n: usize, x: f32, y: f32, ancho: f32, alto: f32| {
        sitios[n] = SitioWidget {
            ve: true,
            x,
            y,
            ancho,
            alto,
        }
    };
    let izquierda = musica == Some(0);
    if musica.is_some() {
        let x = if izquierda { 0.0 } else { ancho - de_musica };
        poner(MUSICA, x, 0.0, de_musica, alto);
    }
    let desde = if izquierda { de_musica + medio } else { 0.0 };
    let cuantos = renglones.len();
    let apiladas = ((alto + AIRE) / cuantos.max(1) as f32 - AIRE).floor();
    let mut y = 0.0;
    for (i, r) in renglones.iter().enumerate() {
        let alto_r = if i + 1 == cuantos {
            alto - y
        } else if solo_bajas {
            apiladas
        } else {
            BAJA
        };
        let huecos = AIRE * (r.len() - 1) as f32;
        let crece = (bloque - huecos) / (natural(r) - huecos);
        let mut x = 0.0;
        for (j, n) in r.iter().enumerate() {
            let a = if j + 1 == r.len() {
                bloque - x
            } else {
                (ANCHOS[*n] * crece).round()
            };
            poner(*n, desde + x, y, a, alto_r);
            x += a + AIRE;
        }
        y += alto_r + AIRE;
    }
    (sitios, ancho, alto)
}

/// Donde va cada tarjeta, y cuanto mide el panel (ancho, alto). Si de alto no entra en `tope`, van en dos columnas.
pub fn utiles(v: &[String], tope: f32, e: &Encabezados) -> ([SitioWidget; UTILES.len()], f32, f32) {
    // Arriba queda el encabezado; abajo, 16 px, como a los costados
    let arriba = e.arriba();
    let mut van: Vec<usize> = Vec::new();
    for id in v {
        let i = UTILES.iter().position(|u| u.0.id == id);
        van.extend(i.filter(|i| !van.contains(i)));
    }
    let alto = |v: &[usize]| v.iter().map(|i| e.alto(*i) + AIRE).sum::<f32>();
    let corte = if arriba + alto(&van) + 4.0 <= tope {
        van.len()
    } else {
        // Donde las dos quedan mas parejas
        let mas_alta = |n: &usize| alto(&van[..*n]).max(alto(&van[*n..]));
        (1..=van.len())
            .min_by(|a, b| mas_alta(a).total_cmp(&mas_alta(b)))
            .unwrap_or(0)
    };
    let mut columnas = [van[..corte].to_vec(), van[corte..].to_vec()];
    if arriba + alto(&columnas[0]).max(alto(&columnas[1])) + 4.0 > tope {
        // Ni asi: el reparto mas parejo, cada columna en su orden aunque una tarjeta salte a la otra
        let reparto = |m: u32| {
            let de = |c: u32| {
                let suyas = van.iter().enumerate();
                let suyas = suyas.filter(move |(i, _)| (m >> i) & 1 == c);
                suyas.map(|(_, u)| *u).collect::<Vec<_>>()
            };
            [de(0), de(1)]
        };
        // La primera va siempre a la izquierda
        let todos = (0..1u32 << van.len()).step_by(2).map(reparto);
        let mas_alta = |c: &[Vec<usize>; 2]| alto(&c[0]).max(alto(&c[1]));
        columnas = todos
            .min_by(|a, b| mas_alta(a).total_cmp(&mas_alta(b)))
            .unwrap_or(columnas);
    }
    let mut sitios: [SitioWidget; UTILES.len()] = Default::default();
    for (n, columna) in columnas.iter().enumerate() {
        let mut y = arriba;
        for &i in columna {
            sitios[i] = SitioWidget {
                ve: true,
                x: 16.0 + n as f32 * (UTIL + AIRE),
                y,
                ancho: UTIL,
                alto: e.alto(i),
            };
            y += e.alto(i) + AIRE;
        }
    }
    let cuantas = if columnas[1].is_empty() { 1.0 } else { 2.0 };
    let ancho = 32.0 + cuantas * UTIL + (cuantas - 1.0) * AIRE;
    let alto = arriba + alto(&columnas[0]).max(alto(&columnas[1])) + 4.0;
    (sitios, ancho, alto)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    const TODO: &str = "clima persona reloj calendario medidas musica";

    fn caja(s: &SitioWidget) -> (f32, f32, f32, f32) {
        (s.x, s.y, s.ancho, s.alto)
    }

    #[test]
    fn con_todo_queda_como_siempre() {
        let (s, ancho, alto) = tablero(&v(TODO), false, false);
        assert_eq!((ancho, alto), (827.0, 349.0));
        assert_eq!(caja(&s[0]), (0.0, 0.0, 275.0, 98.0));
        assert_eq!(caja(&s[1]), (287.0, 0.0, 328.0, 98.0));
        assert_eq!(caja(&s[2]), (0.0, 110.0, 110.0, 239.0));
        assert_eq!(caja(&s[3]), (122.0, 110.0, 388.0, 239.0));
        assert_eq!(caja(&s[4]), (522.0, 110.0, 93.0, 239.0));
        assert_eq!(caja(&s[5]), (627.0, 0.0, 200.0, 349.0));
        assert!(!s[6].ve);
        // La charla de las notitas tapa el calendario y las medidas; un mes de seis semanas estira
        let (s, _, alto) = tablero(&v(TODO), true, true);
        assert_eq!(alto, 367.0);
        assert!(!s[3].ve && !s[4].ve);
        assert_eq!(caja(&s[6]), (122.0, 110.0, 493.0, 257.0));
    }

    /// Cualquier combinacion cubre toda la pagina, sin encimarse ni salirse.
    #[test]
    fn nunca_quedan_huecos() {
        for cuales in 1..64 {
            for musica_primero in [false, true] {
                for charla in [false, true] {
                    let mut ids: Vec<String> = (0..6)
                        .filter(|i| cuales & (1 << i) != 0)
                        .map(|i| DEL_TABLERO[i].id.to_string())
                        .collect();
                    if musica_primero {
                        ids.reverse();
                    }
                    let (s, ancho, alto) = tablero(&ids, charla, false);
                    let s: Vec<_> = s.iter().filter(|s| s.ve).map(caja).collect();
                    assert!((480.0..=827.0).contains(&ancho) && alto <= 349.0, "{ids:?}");
                    // Cada una con su aire a la derecha y abajo llena la pagina con el mismo aire
                    let suma: f32 = s.iter().map(|c| (c.2 + AIRE) * (c.3 + AIRE)).sum();
                    let total = (ancho + AIRE) * (alto + AIRE);
                    assert!((suma - total).abs() < 1.0, "{ids:?}: {s:?}");
                    for (i, a) in s.iter().enumerate() {
                        assert!(a.0 >= 0.0 && a.0 + a.2 <= ancho && a.1 + a.3 <= alto);
                        for b in &s[i + 1..] {
                            let pisa = a.0 < b.0 + b.2 && b.0 < a.0 + a.2;
                            assert!(!(pisa && a.1 < b.1 + b.3 && b.1 < a.1 + a.3), "{ids:?}");
                        }
                    }
                }
            }
        }
        assert_eq!(tablero(&[], false, false).1, 480.0);
    }

    #[test]
    fn se_ordenan_dentro_de_su_renglon() {
        let sin = "clima persona reloj calendario medidas";
        let al_frente = v(&format!("musica {sin}"));
        assert_eq!(mover(&v(TODO), "musica", 0), al_frente);
        assert_eq!(mover(&al_frente, "musica", 5), v(TODO));
        // El reloj no pasa al renglon de arriba
        assert_eq!(mover(&v(TODO), "reloj", 0), v(TODO));
        assert_eq!(
            mover(&v(TODO), "reloj", 3),
            v("clima persona calendario reloj medidas musica")
        );
        assert_eq!(donde(&v(TODO), 2), (2, 4, false));
        assert_eq!(donde(&v(TODO), 5), (0, 5, true));
        assert_eq!(
            reordenar(&v("musica reloj"), "mostrar", "clima"),
            v("musica clima reloj")
        );
        assert_eq!(en_orden(&v("reloj nada reloj clima")), v("clima reloj"));
    }

    /// Como eran antes de poder cambiarlos (CAE-145).
    fn enteros() -> Encabezados {
        Encabezados {
            utilidades: Forma::Alto,
            titulos: true,
            ..Default::default()
        }
    }

    #[test]
    fn el_encabezado_y_los_titulos_achican_el_panel() {
        let todas = v("atajos despierta timer capturas");
        let alto = |e: &Encabezados| utiles(&todas, 1000.0, e).2;
        let mut e = enteros();
        assert_eq!(alto(&e), 750.0);
        e.titulos = false;
        assert_eq!(alto(&e), 750.0 - 84.0);
        e.utilidades = Forma::Bajo;
        assert_eq!(alto(&e), 750.0 - 84.0 - 64.0);
        e.utilidades = Forma::Sin;
        assert_eq!(alto(&e), 750.0 - 84.0 - 122.0);
        // Entran dos: el tercero saca al primero
        e.alternar("musica");
        assert_eq!(e.muestra, ["botones", "musica"]);
        e.alternar("botones");
        assert_eq!(e.muestra, ["musica"]);
    }

    #[test]
    fn las_utilidades_se_apilan() {
        let utiles = |v: &[String], tope| utiles(v, tope, &enteros());
        let todas = v("atajos despierta timer capturas");
        let y = |s: &[SitioWidget]| s.iter().map(|s| s.y).collect::<Vec<_>>();
        let (s, ancho, alto) = utiles(&todas, 1000.0);
        assert_eq!(y(&s), [138.0, 274.0, 360.0, 592.0, 0.0, 0.0]);
        assert_eq!((ancho, alto), (400.0, 750.0));
        let (s, _, alto) = utiles(&v("capturas atajos capturas nada"), 1000.0);
        assert_eq!((s[3].y, s[0].y, alto), (138.0, 292.0, 432.0));
        assert_eq!(utiles(&[], 1000.0).2, 142.0);
        // Con los pendientes no entra en una pantalla baja: dos columnas
        let todas = v("atajos pendientes despierta timer capturas");
        assert_eq!(utiles(&todas, 1011.0).2, 1010.0);
        let (s, ancho, alto) = utiles(&todas, 700.0);
        assert_eq!((ancho, alto), (780.0, 614.0));
        assert_eq!((s[0].x, s[4].x, s[1].x, s[2].x), (16.0, 16.0, 396.0, 396.0));
    }

    /// Con cualquier eleccion y cualquier orden, el panel entra al tamano mas grande (tamano.rs, POPUPS).
    #[test]
    fn las_utilidades_entran_siempre() {
        fn ordenes(falta: Vec<String>, va: Vec<String>, mirar: &dyn Fn(&[String])) {
            mirar(&va);
            for i in 0..falta.len() {
                let (mut falta, mut va) = (falta.clone(), va.clone());
                va.push(falta.remove(i));
                ordenes(falta, va, mirar);
            }
        }
        ordenes(todos(UTILES.iter().map(|u| &u.0)), Vec::new(), &|v| {
            let (s, _, alto) = utiles(v, 735.0, &enteros());
            assert!(alto <= 735.0, "{v:?}: {alto}");
            assert_eq!(s.iter().filter(|s| s.ve).count(), v.len());
        });
    }
}
