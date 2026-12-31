//! La pestana del tiempo del tablero (CAE-188) y los carteles de las alertas y del rio. Aca estan las cuentas y los
//! dibujos (como texto, para Path); lo que se ve esta en ui/panel-tiempo.slint, con las mismas medidas.

use crate::alertas::{Alerta, Nivel};
use crate::clima::{self, Clima, Hora};
use crate::idioma::{self, corto, frase, mayuscula, tr, DIAS};
use crate::rayos::Rayos;
use crate::rio::Rio;
use crate::{agenda, avisos, ui_avisos, ui_rayos};
use crate::{AlertaTiempo, DiaTiempo, HoraTiempo, PanelTablero, Tiempo};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

/// Con menos que esto en el dia, no llueve.
const LLUEVE: f64 = 0.3;
/// La hora argentina: las alertas y el rio son solo de aca.
const ARGENTINA: i64 = -3 * 3600;
/// Una alerta que desaparece un rato (el SMN tarda en renovarla) y vuelve igual no se avisa de nuevo.
const OLVIDO: i64 = 6 * 3600;
/// Otra tormenta, un rato despues, si se avisa.
const OTRA_TORMENTA: i64 = 3600;
const AGUA: &str = "\u{f084}";
const RAYO: &str = "\u{ea0b}";

thread_local! {
    static ULTIMO: RefCell<Option<Clima>> = const { RefCell::new(None) };
    /// Lo avisado: hasta que nivel y cuando se vio por ultima vez
    static DICHO: RefCell<HashMap<String, (i32, i64)>> = RefCell::default();
    /// La temperatura como quedo dibujada, y lo que la mueve
    static LINEA: RefCell<Vec<(f64, f64)>> = const { RefCell::new(Vec::new()) };
    static SE_MUEVE: Timer = Timer::default();
}

/// Un numero con `n` decimales, con coma en castellano.
fn numero(x: f64, n: usize) -> String {
    let t = format!("{x:.n$}");
    if idioma::actual() == "es" {
        t.replace('.', ",")
    } else {
        t
    }
}

// --- Las alertas ---

/// El icono y como se dice en medio de una frase.
fn motivo(que: &str) -> (&'static str, String) {
    let q = que.to_lowercase();
    let (icono, nombre) = match &q {
        q if q.contains("tormenta") => ("\u{ebdb}", "storms"),
        q if q.contains("zonda") => ("\u{efd8}", "Zonda wind"),
        q if q.contains("viento") => ("\u{efd8}", "strong wind"),
        q if q.contains("nev") || q.contains("nieve") => ("\u{e2cd}", "snow"),
        q if q.contains("lluvia") => ("\u{f176}", "heavy rain"),
        q if q.contains("calor") => ("\u{f076}", "extreme heat"),
        q if q.contains("fr\u{ed}o") || q.contains("frio") => ("\u{f076}", "extreme cold"),
        // Lo que no se conoce, como lo llama el SMN
        _ => return ("\u{e002}", q),
    };
    (icono, tr(nombre).into())
}

fn titulo(a: &Alerta) -> String {
    let que = motivo(&a.que).1;
    if a.corto {
        return frase("Imminent: {}", &[&que]);
    }
    let forma = match a.nivel {
        Nivel::Amarilla => "Yellow alert for {}",
        Nivel::Naranja => "Orange alert for {}",
        Nivel::Roja => "Red alert for {}",
    };
    frase(forma, &[&que])
}

/// "2026-12-30" y "18:49", en la Argentina.
fn aca(t: i64) -> (String, String) {
    let t = t + ARGENTINA;
    let dia = agenda::dia_de("1970-01-01").unwrap_or(0) + t.div_euclid(86400);
    let m = t.rem_euclid(86400) / 60;
    (agenda::fecha(dia), format!("{:02}:{:02}", m / 60, m % 60))
}

/// "las 18:00", "mañana a las 06:00", "el jueves a las 06:00".
fn momento(t: i64, ahora: i64) -> String {
    let ((dia, hora), (hoy, _)) = (aca(t), aca(ahora));
    let faltan = agenda::dia_de(&dia).unwrap_or(0) - agenda::dia_de(&hoy).unwrap_or(0);
    match faltan {
        0 => frase("{} today", &[&hora]),
        1 => frase("tomorrow at {}", &[&hora]),
        _ => {
            let n = agenda::de_la_semana(&dia).clamp(0, 6) as usize;
            frase("{} at {}", &[&tr(DIAS[n]), &hora])
        }
    }
}

fn cuando(a: &Alerta, ahora: i64) -> String {
    let hasta = momento(a.hasta, ahora);
    if a.desde <= ahora {
        frase("Now, until {}", &[&hasta])
    } else {
        frase("From {} until {}", &[&momento(a.desde, ahora), &hasta])
    }
}

// --- Los rayos (CAE-189) ---

/// Si hay tantos como para avisar: nivel, titulo y detalle.
fn muchos_rayos(c: &Clima) -> Option<(i32, String, String)> {
    let r = c.rayos.as_ref().filter(|r| r.nivel() > 0)?;
    let titulo = match r.nivel() {
        3 => tr("Very high lightning activity"),
        _ if r.de_golpe => tr("Lightning picked up suddenly"),
        _ => tr("High lightning activity"),
    };
    Some((r.nivel(), titulo.into(), cuantos_rayos(r)))
}

fn cuantos_rayos(r: &Rayos) -> String {
    let n = r.por_minuto.round() as i64;
    match r.cerca.map(|k| k.round().max(1.0) as i64) {
        Some(km) if n > 0 => frase("{} flashes per minute, the nearest {} km away", &[&n, &km]),
        Some(km) => frase("Nearest lightning {} km away", &[&km]),
        None => String::new(),
    }
}

/// Lo que no se pudo mirar: los rayos y las alertas.
fn falla(c: &Clima) -> String {
    let rayos = c.rayos.as_ref().and_then(|r| r.sin_mirar);
    match (rayos, c.sin_mirar) {
        (Some(_), Some(_)) => tr("Lightning and the SMN alerts could not be checked").into(),
        (Some(None), _) => tr("Lightning could not be checked").into(),
        (Some(Some(d)), _) => frase("Lightning was last checked at {}", &[&aca(d).1]),
        (_, Some(None)) => tr("The SMN alerts could not be checked").into(),
        (_, Some(Some(d))) => frase("The SMN alerts were last checked at {}", &[&aca(d).1]),
        _ => String::new(),
    }
}

/// Lo peor que pasa, para la barra y la pantalla de inactividad: nivel (1 a 3), icono y titulo.
pub fn lo_peor(c: &Clima) -> Option<(i32, &'static str, String)> {
    let alerta = (c.alertas.first()).map(|a| (a.nivel as i32, motivo(&a.que).0, titulo(a)));
    let rio = (c.rio.as_ref().filter(|r| r.nivel() > 0))
        .map(|r| (nivel_rio(r), AGUA, titulo_rio(r).to_string()));
    let rayos = muchos_rayos(c).map(|r| (r.0, RAYO, r.1));
    // Si empatan, lo que pasa ahora mismo
    let mut todo: Vec<_> = [rayos, alerta, rio].into_iter().flatten().collect();
    todo.sort_by_key(|x| std::cmp::Reverse(x.0));
    todo.into_iter().next()
}

// --- El rio ---

/// Con los colores de las alertas: amarillo en alerta, rojo en evacuacion.
fn nivel_rio(r: &Rio) -> i32 {
    if r.nivel() == 2 {
        3
    } else {
        1
    }
}

fn titulo_rio(r: &Rio) -> &'static str {
    if r.nivel() == 2 {
        tr("The river is at evacuation level")
    } else {
        tr("The river is at alert level")
    }
}

fn metros(x: f64) -> String {
    format!("{} m", numero(x, 2))
}

fn centimetros(x: f64) -> i64 {
    (x.abs() * 100.0).round() as i64
}

fn limite(r: &Rio) -> String {
    let falta = centimetros(r.evacuacion - r.altura);
    match (r.nivel(), falta) {
        (2, 0) => tr("Right at the limit").into(),
        (2, cm) => frase("{} cm above the limit", &[&cm]),
        (_, cm) => frase("Evacuation: {} cm to go", &[&cm]),
    }
}

/// "15:00", con el dia si no es de hoy.
fn leido(r: &Rio, hoy: &str) -> String {
    let (dia, hora) = r.cuando.split_once('T').unwrap_or(("", ""));
    if dia == hoy {
        return hora.into();
    }
    let n = agenda::de_la_semana(dia).clamp(0, 6) as usize;
    format!("{} {hora}", corto(DIAS[n]))
}

/// El recorrido, a lo ancho de la tarjeta y abajo de los datos: (linea, relleno, y de alerta, y de evacuacion).
fn dibujo_rio(r: &Rio, junta: bool) -> (String, String, f64, f64) {
    const ANCHO: f64 = 430.0;
    let (alto, desde) = if junta { (116.0, 64.0) } else { (232.0, 110.0) };
    let v = match r.historia.len() {
        0 | 1 => vec![r.altura; 2],
        _ => r.historia.clone(),
    };
    let arriba = v.iter().copied().fold(r.evacuacion, f64::max);
    let abajo = v.iter().copied().fold(r.alerta, f64::min);
    // Pixeles por metro: que entre todo, pero con lugar entre las dos lineas para escribir. Lo que quede mas abajo no
    // se ve, que es de cuando el rio estaba lejos del limite
    let todo = (alto - 6.0 - desde) / (arriba - abajo).max(0.1);
    let legible = 17.0 / (r.evacuacion - r.alerta).max(0.05);
    let entra = (alto - 18.0 - desde) / (arriba - r.alerta).max(0.1);
    let k = todo.max(legible).min(entra);
    let y = |v: f64| desde + (arriba - v) * k;
    let paso = ANCHO / (v.len() - 1) as f64;
    let puntos: Vec<_> = (v.iter().enumerate())
        .map(|(i, v)| (i as f64 * paso, y(*v)))
        .collect();
    let linea = curva(&puntos);
    let hondo = puntos.iter().map(|p| p.1).fold(alto, f64::max);
    let relleno = format!("{linea}L{ANCHO:.1} {hondo:.1}L0 {hondo:.1}Z");
    (linea, relleno, y(r.alerta), y(r.evacuacion))
}

// --- El sol y la lluvia ---

/// Una linea suave que pasa por todos los puntos, sin pasarse de ninguno.
fn curva(p: &[(f64, f64)]) -> String {
    let pendiente = |i: usize| {
        let entre = |a: usize, b: usize| (p[b].1 - p[a].1) / (p[b].0 - p[a].0).max(0.1);
        if i == 0 || i + 1 >= p.len() {
            return 0.0;
        }
        let (a, b) = (entre(i - 1, i), entre(i, i + 1));
        // En una punta va plana; si no, lo que se parezca a los dos lados
        if a * b <= 0.0 {
            0.0
        } else {
            2.0 * a * b / (a + b)
        }
    };
    let mut s = String::new();
    for (i, (x, y)) in p.iter().enumerate() {
        if i == 0 {
            let _ = write!(s, "M{x:.1} {y:.1}");
        } else {
            let (a, b) = p[i - 1];
            let t = (x - a) / 3.0;
            let (b1, y1) = (b + pendiente(i - 1) * t, y - pendiente(i) * t);
            let (a1, x1) = (a + t, x - t);
            let _ = write!(s, "C{a1:.1} {b1:.1} {x1:.1} {y1:.1} {x:.1} {y:.1}");
        }
    }
    s
}

/// "05:47" -> 5.78.
fn reloj(t: &str) -> Option<f64> {
    let (h, m) = t.split_once(':')?;
    Some(h.parse::<f64>().ok()? + m.parse::<f64>().ok()? / 60.0)
}

struct Arco {
    hecho: String,
    falta: String,
    sol: (f64, f64),
}

/// El camino del sol, mas grueso cuanto mas fuerte: lo que ya paso, lo que falta y donde esta.
fn arco(uv: &[Hora], sale: f64, pone: f64, ahora: f64) -> Arco {
    let (cx, cy, rx, ry, fino, por) = (215.0, 158.0, 176.0, 134.0, 3.0, 1.35);
    let largo = (pone - sale).max(1.0);
    let angulo = |h: f64| std::f64::consts::PI * (1.0 - (h - sale) / largo);
    let fuerza = |h: f64| {
        let de = |i: usize| uv.get(i).map_or(0.0, |h| h.uv);
        let i = h.max(0.0) as usize;
        de(i) + (de(i + 1) - de(i)) * (h - i as f64)
    };
    let banda = |a: f64, b: f64| {
        if b - a < 0.02 {
            return String::new();
        }
        let punto = |i: usize, lado: f64| {
            let h = a + (b - a) * i as f64 / 48.0;
            let (t, d) = (angulo(h), lado * (fino + fuerza(h) * por) / 2.0);
            (cx + (rx + d) * t.cos(), cy - (ry + d) * t.sin())
        };
        let ida = (0..=48).map(|i| punto(i, 1.0));
        let vuelta = (0..=48).rev().map(|i| punto(i, -1.0));
        let mut s = String::new();
        for (i, (x, y)) in ida.chain(vuelta).enumerate() {
            let _ = write!(s, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { "L" });
        }
        s + "Z"
    };
    let va = ahora.clamp(sale, pone);
    let t = angulo(va);
    Arco {
        hecho: banda(sale, va),
        falta: banda(va, pone),
        sol: (cx + rx * t.cos(), cy - ry * t.sin()),
    }
}

fn nombre_uv(uv: i32) -> &'static str {
    tr(match uv {
        ..3 => "Low sun",
        3..6 => "Moderate sun",
        6..8 => "High sun",
        8..11 => "Very high sun",
        _ => "Extreme sun",
    })
}

/// Los limites del indice europeo.
fn nombre_aire(a: i32) -> &'static str {
    tr(match a {
        ..21 => "Good air",
        21..41 => "Fair air",
        41..61 => "Moderate air",
        61..81 => "Poor air",
        81..101 => "Very poor air",
        _ => "Extremely poor air",
    })
}

/// Desde que hora de hoy conviene salir: de dia, con poco sol, sin lluvia y sin frio ni calor fuertes.
fn buen_rato(hoy: &[Hora], ahora: usize, sale: f64, pone: f64) -> Option<usize> {
    (ahora..hoy.len()).find(|i| {
        let (h, d) = (*i as f64, &hoy[*i]);
        let de_dia = h + 1.0 > sale && h + 0.5 < pone;
        de_dia
            && d.uv < 3.0
            && d.lluvia < 0.1
            && d.probable < 50
            && d.codigo < 95
            && (8.0..32.0).contains(&d.grados)
    })
}

/// De que hora a que hora hace falta protector (indice 3 o mas).
fn protector(hoy: &[Hora]) -> Option<(usize, usize)> {
    let fuerte = |h: &Hora| h.uv >= 3.0;
    Some((
        hoy.iter().position(fuerte)?,
        hoy.iter().rposition(fuerte)? + 1,
    ))
}

/// La lluvia y la temperatura de 24 horas, para el grafico de 808 x 120.
struct Horas {
    filas: Vec<HoraTiempo>,
    resumen: String,
    /// La temperatura
    puntos: Vec<(f64, f64)>,
    maxima: (f64, f64, String),
    minima: (f64, f64, String),
}

fn por_hora(v: &[Hora], desde: usize, es_ahora: bool) -> Option<Horas> {
    const ANCHO: f64 = 808.0;
    if v.len() < 2 {
        return None;
    }
    let paso = ANCHO / 24.0;
    let total: f64 = v.iter().map(|h| h.lluvia).sum();
    let llueve = total >= LLUEVE;
    let mayor = v.iter().map(|h| h.lluvia).fold(0.0, f64::max);
    let peor = v.iter().position(|h| h.lluvia == mayor).unwrap_or(0);
    let alto = |mm: f64| match mm {
        ..0.05 => 0.0,
        mm => (mm / mayor.max(3.0) * 32.0).max(3.0),
    };
    let reloj = |i: usize| (desde + i) % 24;
    let filas = (v.iter().enumerate())
        .map(|(i, h)| {
            let vecino = |j: Option<usize>| j.and_then(|j| v.get(j)).map_or(0.0, |h| h.lluvia);
            // El numero, en la peor hora y en los picos
            let pico = h.lluvia >= 1.0
                && h.lluvia >= vecino(i.checked_sub(1))
                && h.lluvia > vecino(Some(i + 1));
            let mm = frase("{} mm", &[&numero(h.lluvia, 1)]);
            let lluvia = if h.lluvia < 0.05 {
                tr("no rain").into()
            } else {
                mm.clone()
            };
            HoraTiempo {
                alto: if llueve { alto(h.lluvia) as f32 } else { 0.0 },
                milimetros: if llueve && (i == peor || pico) {
                    mm
                } else {
                    String::new()
                }
                .into(),
                hora: match i {
                    0 if es_ahora => tr("Now").into(),
                    i if i % 2 == 0 => format!("{:02}", reloj(i)).into(),
                    _ => Default::default(),
                },
                detalle: frase(
                    "{}:00: {}°, {} ({}% chance), gusts of {} km/h",
                    &[
                        &format!("{:02}", reloj(i)),
                        &(h.grados.round() as i32),
                        &lluvia,
                        &h.probable,
                        &(h.rafaga.round() as i32),
                    ],
                )
                .into(),
            }
        })
        .collect();
    let extremo = |mayor: bool| {
        let mut e = 0;
        for (i, h) in v.iter().enumerate() {
            if (mayor && h.grados > v[e].grados) || (!mayor && h.grados < v[e].grados) {
                e = i;
            }
        }
        e
    };
    let (ma, mi) = (extremo(true), extremo(false));
    let (a, b) = (v[ma].grados, v[mi].grados);
    // Con lluvia, la temperatura va arriba y deja lugar para las barras
    let abajo = if llueve { 42.0 } else { 84.0 };
    let y = |g: f64| 24.0 + (a - g) / (a - b).max(1.0) * (abajo - 24.0);
    let x = |i: usize| (i as f64 + 0.5) * paso;
    let mut puntos: Vec<_> = (v.iter().enumerate())
        .map(|(i, h)| (x(i), y(h.grados)))
        .collect();
    puntos.insert(0, (0.0, puntos[0].1));
    puntos.push((ANCHO, puntos[puntos.len() - 1].1));
    let grados = |g: f64| format!("{}°", g.round() as i32);
    let entre = frase("{} to {}", &[&grados(b), &grados(a)]);
    let resumen = if llueve {
        let mm = numero(total, usize::from(total < 10.0));
        let hora = format!("{:02}:00", reloj(peor));
        frase("{} mm in all, heaviest at {}. {}", &[&mm, &hora, &entre])
    } else {
        frase("No rain. {}", &[&entre])
    };
    Some(Horas {
        filas,
        resumen,
        puntos,
        maxima: (x(ma), y(a), grados(a)),
        minima: (x(mi), y(b), grados(b)),
    })
}

// --- Pintar ---

/// Al armar el tablero.
pub fn conectar(p: &PanelTablero) {
    let debil = p.as_weak();
    p.global::<Tiempo>().on_elegir(move |i| {
        if let Some(p) = debil.upgrade() {
            p.global::<Tiempo>().set_elegido(i);
            repintar(&p);
        }
    });
}

/// Al cerrar el tablero: la proxima vez empieza en hoy.
pub fn volver(p: &PanelTablero) {
    let t = p.global::<Tiempo>();
    t.set_leyendo(false);
    if t.get_elegido() >= 0 {
        t.set_elegido(-1);
        repintar(p);
    }
}

/// Cambia las filas sin hacerlas de nuevo, asi lo que se mueve se anima. Si no son las mismas, da el modelo nuevo.
fn en_su_lugar<T: Clone + PartialEq + 'static>(
    hay: ModelRc<T>,
    filas: Vec<T>,
) -> Option<ModelRc<T>> {
    if hay.row_count() != filas.len() || filas.is_empty() {
        return Some(ModelRc::new(VecModel::from(filas)));
    }
    for (i, f) in filas.into_iter().enumerate() {
        if hay.row_data(i).as_ref() != Some(&f) {
            hay.set_row_data(i, f);
        }
    }
    None
}

/// La linea de la temperatura va de la forma que tenia a la nueva. `seguia` = el grafico ya estaba a la vista.
fn mover_linea(p: &PanelTablero, hasta: Vec<(f64, f64)>, seguia: bool) {
    const TARDA: f64 = 0.55;
    let t = p.global::<Tiempo>();
    let desde = LINEA.with_borrow_mut(|l| std::mem::replace(l, hasta.clone()));
    if !p.get_abierto() || !p.get_animar() || (seguia && desde == hasta) {
        if !SE_MUEVE.with(|m| m.running()) {
            t.set_temperatura(curva(&hasta).into());
        }
        return;
    }
    // Recien abierto sale de una linea plana
    let desde = if seguia && desde.len() == hasta.len() {
        desde
    } else {
        hasta.iter().map(|p| (p.0, 84.0)).collect()
    };
    let (debil, empezo) = (p.as_weak(), Instant::now());
    let paso = Duration::from_millis(16);
    SE_MUEVE.with(|m| {
        m.start(TimerMode::Repeated, paso, move || {
            let k = (empezo.elapsed().as_secs_f64() / TARDA).min(1.0);
            // Sale despacio y llega mas despacio, como las demas (la curva de panel-tiempo.slint)
            let e = k * k * (3.0 - 2.0 * k);
            let e = 1.0 - (1.0 - e).powi(2);
            let va: Vec<_> = (desde.iter().zip(&hasta))
                .map(|(a, b)| (b.0, a.1 + (b.1 - a.1) * e))
                .collect();
            if let Some(p) = debil.upgrade() {
                p.global::<Tiempo>().set_temperatura(curva(&va).into());
            }
            if k >= 1.0 {
                SE_MUEVE.with(|m| m.stop());
            }
        })
    });
}

fn repintar(p: &PanelTablero) {
    if let Some(c) = ULTIMO.with_borrow(|c| c.clone()) {
        pintar(p, &c, clima::ahora());
    }
}

/// Llego algo nuevo.
pub fn llego(p: &PanelTablero, c: Option<&Clima>) {
    ULTIMO.set(c.cloned());
    match c {
        Some(c) => pintar(p, c, clima::ahora()),
        None => {
            // Apagado: no queda nada viejo a la vista
            let t = p.global::<Tiempo>();
            t.set_alertas(ModelRc::default());
            t.set_dias(ModelRc::default());
            t.set_rio_nivel(0);
            t.set_abiertas(false);
            t.set_aire(-1);
            t.set_elegido(-1);
            for poner in [
                Tiempo::set_falla,
                Tiempo::set_rayos,
                Tiempo::set_uv,
                Tiempo::set_uv_nombre,
                Tiempo::set_uv_maximo,
                Tiempo::set_protector,
                Tiempo::set_salir,
                Tiempo::set_sol_hecho,
                Tiempo::set_sol_falta,
            ] {
                poner(&t, Default::default());
            }
        }
    }
}

fn pintar(p: &PanelTablero, c: &Clima, ahora: i64) {
    let t = p.global::<Tiempo>();
    let elegido = usize::try_from(t.get_elegido())
        .ok()
        .filter(|i| *i < c.dias.len());
    let hoy = c.horas.get(..24).unwrap_or(&[]);
    let hora = c.ahora.min(23);

    // Las 24 horas que vienen si va a llover, o el dia que se elija
    let vienen = c
        .horas
        .get(c.ahora..(c.ahora + 24).min(c.horas.len()))
        .unwrap_or(&[]);
    let llueve = vienen.iter().map(|h| h.lluvia).sum::<f64>() >= LLUEVE;
    let horas = match elegido {
        Some(i) => c
            .horas
            .get(i * 24..i * 24 + 24)
            .and_then(|v| por_hora(v, 0, false)),
        None if llueve => por_hora(vienen, hora, true),
        None => None,
    };
    let antes = t.get_abiertas();
    t.set_abiertas(horas.is_some());
    if let Some(h) = horas {
        t.set_horas_titulo(match elegido {
            Some(i) => {
                let n = agenda::de_la_semana(&c.dias[i].fecha).clamp(0, 6) as usize;
                frase("{}, hour by hour", &[&mayuscula(tr(DIAS[n]))]).into()
            }
            None => tr("Next 24 hours").into(),
        });
        if let Some(m) = en_su_lugar(t.get_horas(), h.filas) {
            t.set_horas(m);
        }
        t.set_horas_resumen(h.resumen.into());
        mover_linea(p, h.puntos, antes);
        t.set_maxima_x(h.maxima.0 as f32);
        t.set_maxima_y(h.maxima.1 as f32);
        t.set_maxima(h.maxima.2.into());
        t.set_minima_x(h.minima.0 as f32);
        t.set_minima_y(h.minima.1 as f32);
        t.set_minima(h.minima.2.into());
    }

    t.set_viento(frase("{} km/h", &[&c.viento]).into());
    t.set_humedad(format!("{}%", c.humedad).into());
    let vacia = |h: &str| if h.is_empty() { "--:--" } else { h }.into();
    t.set_amanecer(vacia(&c.amanecer));
    t.set_atardecer(vacia(&c.atardecer));
    let dias = (c.dias.iter().enumerate()).map(|(i, d)| {
        let n = agenda::de_la_semana(&d.fecha).clamp(0, 6) as usize;
        let mm: f64 = (c.horas.iter().skip(i * 24).take(24))
            .map(|h| h.lluvia)
            .sum();
        DiaTiempo {
            nombre: if i == 0 {
                tr("Today").into()
            } else {
                mayuscula(&corto(DIAS[n])).into()
            },
            icono: d.icono.into(),
            rango: format!("{}° / {}°", d.minima, d.maxima).into(),
            lluvia: if mm >= LLUEVE {
                frase("{} mm", &[&numero(mm, 1)])
            } else {
                String::new()
            }
            .into(),
        }
    });
    if let Some(m) = en_su_lugar(t.get_dias(), dias.collect()) {
        t.set_dias(m);
    }

    // Las alertas
    let mut alertas: Vec<_> = (c.alertas.iter())
        .map(|a| AlertaTiempo {
            nivel: a.nivel as i32,
            icono: motivo(&a.que).0.into(),
            titulo: titulo(a).into(),
            cuando: cuando(a, ahora).into(),
            texto: a.texto.as_str().into(),
            consejo: a.consejo.as_str().into(),
        })
        .collect();
    let mut pie = Vec::new();
    if !alertas.is_empty() {
        pie.push(tr("From Argentina's National Weather Service (SMN)."));
    }
    if let Some((nivel, titulo, detalle)) = muchos_rayos(c) {
        let donde = alertas.partition_point(|a| a.nivel > nivel);
        let fila = AlertaTiempo {
            nivel,
            icono: RAYO.into(),
            titulo: titulo.into(),
            cuando: detalle.into(),
            texto: tr("Average of the last 10 minutes, within 30 km. It counts the flashes that stay in the clouds too, and the distance can be off by a few kilometers.").into(),
            consejo: tr("Shutting down keeps your work safe. To protect the PC itself, unplug it.").into(),
        };
        alertas.insert(donde, fila);
        pie.push(tr("Lightning seen by NOAA's GOES-19 satellite."));
    }
    // Con el cartel de arriba ya se dice; si son pocos, solo aca
    let pocos = c.rayos.as_ref().filter(|r| r.nivel() == 0 && !r.vencido);
    t.set_rayos(pocos.map_or(String::new(), cuantos_rayos).into());
    if alertas.is_empty() {
        t.set_leyendo(false);
    }
    t.set_alertas(ModelRc::new(VecModel::from(alertas)));
    t.set_alertas_pie(pie.join("\n").into());
    t.set_falla(falla(c).into());

    // El rio, si llego al nivel de alerta
    let uv = hoy.get(hora).map_or(0, |h| h.uv.round() as i32);
    let rio = c.rio.as_ref().filter(|r| r.nivel() > 0);
    t.set_rio_nivel(rio.map_or(0, Rio::nivel));
    if let Some(r) = rio {
        t.set_tercero_icono("\u{e81a}".into());
        t.set_tercero(format!("UV {uv}").into());
        t.set_rio_nombre(frase("{} river", &[&r.nombre]).into());
        t.set_rio_altura(metros(r.altura).into());
        let cambio = centimetros(r.variacion);
        t.set_rio_estado(
            match cambio {
                0 => tr("Steady").into(),
                cm if r.variacion > 0.0 => frase("Up {} cm in {} hours", &[&cm, &r.horas]),
                cm => frase("Down {} cm in {} hours", &[&cm, &r.horas]),
            }
            .into(),
        );
        t.set_rio_limite(limite(r).into());
        t.set_rio_cuando(leido(r, &aca(ahora).0).into());
        t.set_rio_alerta(frase("Alert {}", &[&numero(r.alerta, 2)]).into());
        t.set_rio_evacuacion(frase("Evacuation {}", &[&numero(r.evacuacion, 2)]).into());
        // En grande y en chico: al cambiar, uno se funde en el otro
        let (linea, relleno, alerta, evacuacion) = dibujo_rio(r, false);
        t.set_rio_linea(linea.into());
        t.set_rio_relleno(relleno.into());
        t.set_rio_y_alerta(alerta as f32);
        t.set_rio_y_evacuacion(evacuacion as f32);
        let (linea, relleno, alerta, evacuacion) = dibujo_rio(r, true);
        t.set_rio_linea_chica(linea.into());
        t.set_rio_relleno_chico(relleno.into());
        t.set_rio_y_alerta_chica(alerta as f32);
        t.set_rio_y_evacuacion_chica(evacuacion as f32);
        return;
    }
    t.set_tercero_icono("\u{f076}".into());
    t.set_tercero(
        c.dias
            .first()
            .map_or(String::new(), |d| format!("{}° / {}°", d.minima, d.maxima))
            .into(),
    );

    // El sol y el aire
    let (sale, pone) = (
        reloj(&c.amanecer).unwrap_or(6.0),
        reloj(&c.atardecer).unwrap_or(20.0),
    );
    // La hora del lugar es la del pronostico; el sol, a la mitad
    let va = c.ahora as f64 + 0.5;
    let de_dia = va > sale && va < pone;
    let a = arco(hoy, sale, pone, if de_dia { va } else { sale });
    t.set_sol_se_ve(de_dia);
    t.set_sol_hecho(a.hecho.into());
    t.set_sol_falta(a.falta.into());
    t.set_sol_x(a.sol.0 as f32);
    t.set_sol_y(a.sol.1 as f32);
    t.set_uv(uv.to_string().into());
    t.set_uv_nombre(if de_dia { nombre_uv(uv) } else { tr("Night") }.into());
    let mayor =
        (hoy.iter().enumerate()).fold((0, 0.0), |m, (i, h)| if h.uv > m.1 { (i, h.uv) } else { m });
    t.set_uv_maximo(frase("Peak {} at {}:00", &[&(mayor.1.round() as i32), &mayor.0]).into());
    t.set_protector(match protector(hoy) {
        Some((de, a)) if a > hora => frase("Sunscreen from {} to {}", &[&de, &a]).into(),
        _ => tr("No sunscreen needed now").into(),
    });
    t.set_salir(
        match buen_rato(hoy, hora, sale, pone).filter(|_| c.alertas.is_empty() && c.rayos.is_none())
        {
            Some(h) if h == hora => tr("Good time to go out: now").into(),
            Some(h) => frase("Good time to go out: from {}", &[&h]).into(),
            None => Default::default(),
        },
    );
    t.set_aire(c.aire.unwrap_or(-1));
    t.set_aire_nombre(c.aire.map_or("", nombre_aire).into());
}

/// Lo que cambia en la barra.
#[derive(Default)]
pub struct EnLaBarra {
    /// De la alerta: 0, ninguna
    pub nivel: i32,
    pub icono: &'static str,
    pub ayuda: String,
    /// "4,1", o vacio si no esta crecido
    pub rio: String,
    pub rio_nivel: i32,
    pub rio_ayuda: String,
}

pub fn en_la_barra(c: &Clima) -> EnLaBarra {
    let mut b = EnLaBarra::default();
    if let Some(a) = c.alertas.first() {
        b.nivel = a.nivel as i32;
        b.icono = motivo(&a.que).0;
        b.ayuda = format!("{}\n{}", titulo(a), cuando(a, clima::ahora()));
    }
    if let Some((nivel, titulo, detalle)) = muchos_rayos(c).filter(|r| r.0 >= b.nivel) {
        let resto = std::mem::take(&mut b.ayuda);
        b = EnLaBarra {
            nivel,
            icono: RAYO,
            ayuda: format!("{titulo}\n{detalle}\n{resto}").trim_end().into(),
            ..b
        };
    }
    if let Some(r) = c.rio.as_ref().filter(|r| r.nivel() > 0) {
        b.rio = numero(r.altura, 1);
        b.rio_nivel = nivel_rio(r);
        b.rio_ayuda = format!("{}\n{}. {}", titulo_rio(r), metros(r.altura), limite(r));
    }
    b
}

// --- Los carteles ---

/// Que hay para decir y no se dijo: clave, nivel (1 a 3), icono, titulo y detalle.
fn novedades(
    c: &Clima,
    dicho: &mut HashMap<String, (i32, i64)>,
    ahora: i64,
) -> Vec<(String, i32, &'static str, String, String)> {
    let mut v = Vec::new();
    // Tambien la que empieza despues. Si hay varias de lo mismo, la peor: vienen en ese orden
    for a in &c.alertas {
        let clave = format!("{}{}", a.que, if a.corto { " corto" } else { "" });
        v.push((
            clave,
            a.nivel as i32,
            motivo(&a.que).0,
            titulo(a),
            cuando(a, ahora),
        ));
    }
    if let Some(r) = c.rio.as_ref().filter(|r| r.nivel() > 0) {
        let nivel = nivel_rio(r);
        let mide = frase("It is now {}. {}", &[&metros(r.altura), &limite(r)]);
        v.push(("rio".into(), nivel, AGUA, titulo_rio(r).into(), mide));
    }
    let mut vistas = Vec::new();
    v.retain(|(clave, nivel, ..)| {
        if vistas.contains(clave) {
            return false;
        }
        vistas.push(clave.clone());
        let olvido = if clave == "rio" { 24 * 3600 } else { OLVIDO };
        match dicho.get_mut(clave) {
            Some((n, visto)) if ahora - *visto < olvido && *n >= *nivel => {
                *visto = ahora;
                false
            }
            _ => true,
        }
    });
    v
}

/// Si toca avisar de los rayos: una vez por nivel mientras dura la tormenta.
fn toca_avisar(dicho: &mut HashMap<String, (i32, i64)>, nivel: i32, ahora: i64) -> bool {
    let (n, visto) = dicho.get("rayos").copied().unwrap_or((0, 0));
    let sigue = ahora - visto < OTRA_TORMENTA;
    let nuevo = !sigue || nivel > n;
    dicho.insert(
        "rayos".into(),
        (if sigue { nivel.max(n) } else { nivel }, ahora),
    );
    nuevo
}

fn avisar_rayos(c: &Clima, ahora: i64) {
    match muchos_rayos(c) {
        Some((nivel, titulo, detalle)) => {
            let nuevo = DICHO.with_borrow_mut(|d| toca_avisar(d, nivel, ahora));
            ui_rayos::poner(nivel, titulo, detalle, nuevo);
        }
        None if c.rayos.is_none_or(|r| r.paso()) => ui_rayos::sacar(),
        None => {}
    }
}

/// Avisa lo nuevo. Lo amarillo espera si hay un juego o esta No molestar; lo naranja, lo rojo y la evacuacion no.
pub fn avisar(c: &Clima) {
    let ahora = clima::ahora();
    avisar_rayos(c, ahora);
    let libre = !avisos::no_molestar() && ui_avisos::se_ve_aca();
    DICHO.with_borrow_mut(|dicho| {
        for (clave, nivel, icono, titulo, detalle) in novedades(c, dicho, ahora) {
            if (nivel >= 2 || libre) && ui_avisos::alarma(icono, titulo, detalle, nivel) {
                dicho.insert(clave, (nivel, ahora));
            }
        }
    });
}

#[cfg(test)]
pub use tests::de_prueba;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clima::Dia;

    /// Un clima inventado, con la lluvia de cada hora de hoy.
    pub fn de_prueba(lluvia: &[f64], ahora: usize) -> Clima {
        let hora = |i: usize| {
            let h = (i % 24) as f64;
            Hora {
                lluvia: lluvia.get(i).copied().unwrap_or(0.0),
                probable: if lluvia.get(i).is_some_and(|l| *l > 0.0) {
                    85
                } else {
                    5
                },
                grados: 22.0 + 6.0 * ((h - 9.0) / 24.0 * std::f64::consts::TAU).sin(),
                uv: (9.3 * (1.0 - ((h - 13.0) / 6.5).powi(2))).max(0.0),
                rafaga: 24.0,
                codigo: 1,
            }
        };
        let iconos = [
            "\u{e81a}", "\u{f172}", "\u{f176}", "\u{e81a}", "\u{f15c}", "\u{f61e}", "\u{f172}",
        ];
        Clima {
            icono: "\u{f172}",
            temperatura: "24°".into(),
            ayuda: "Concordia: partly cloudy, 24 °C".into(),
            ciudad: "Concordia".into(),
            estado: "partly cloudy",
            amanecer: "05:47".into(),
            atardecer: "20:05".into(),
            humedad: 66,
            sensacion: 23,
            viento: 18,
            dias: (0..7)
                .map(|i| Dia {
                    fecha: agenda::fecha(agenda::dia_de("2026-12-30").unwrap() + i),
                    icono: iconos[i as usize],
                    minima: 16,
                    maxima: 28,
                    amanecer: "05:47".into(),
                    atardecer: "20:05".into(),
                })
                .collect(),
            horas: (0..168).map(hora).collect(),
            ahora,
            aire: Some(28),
            alertas: Vec::new(),
            sin_mirar: None,
            rio: None,
            rayos: None,
        }
    }

    pub const LLUVIA: [f64; 24] = [
        2.0, 0.1, 1.2, 0.9, 12.4, 3.8, 6.5, 4.7, 2.8, 0.5, 0.5, 0.2, 0.7, 0.6, 0.5, 0.3, 0.3, 0.1,
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];

    /// 30/12/2026 17:00 en la Argentina.
    pub const AHORA: i64 = 1798660800;

    pub fn alerta(nivel: Nivel, que: &str, desde: i64, hasta: i64) -> Alerta {
        Alerta {
            nivel,
            que: que.into(),
            desde: AHORA + desde * 3600,
            hasta: AHORA + hasta * 3600 - 1,
            texto: "El área será afectada por vientos del sector sur con velocidades entre 30 y 50 km/h, y ráfagas entre 60 y 75 km/h, pudiendo ser superados de manera puntual.".into(),
            consejo: "Evitá salir. Retirá o asegurá objetos que puedan ser arrastrados por el viento, como macetas, sillas o toldos. Cerrá y alejate de puertas y ventanas.".into(),
            corto: false,
        }
    }

    pub fn rio(altura: f64) -> Rio {
        Rio {
            nombre: "Concordia".into(),
            altura,
            alerta: 3.5,
            evacuacion: 3.8,
            variacion: 0.08,
            horas: 3,
            cuando: "2026-12-30T15:00".into(),
            historia: [2.3, 2.4, 2.5, 2.7, 2.9, 3.0, 3.2, 3.3, 3.4, 3.45, 3.48, 3.5]
                .iter()
                .map(|h| h + altura - 3.5)
                .collect(),
        }
    }

    #[test]
    fn dice_cuando() {
        assert_eq!(aca(AHORA), ("2026-12-30".into(), "17:00".into()));
        let a = |d, h| cuando(&alerta(Nivel::Amarilla, "Viento", d, h), AHORA);
        assert_eq!(a(-1, 7), "Now, until 23:59 today");
        assert_eq!(a(1, 13), "From 18:00 today until tomorrow at 05:59");
        assert_eq!(a(37, 43), "From Friday at 06:00 until Friday at 11:59");
        assert_eq!(
            titulo(&alerta(Nivel::Naranja, "Tormentas", 0, 1)),
            "Orange alert for storms"
        );
        assert_eq!(motivo("Ceniza volcánica").1, "ceniza volcánica");
    }

    #[test]
    fn avisa_una_vez_y_si_empeora() {
        let mut c = de_prueba(&[], 17);
        let mut dicho = HashMap::new();
        // Como avisar(), sin mostrar nada
        let mut ver = |c: &Clima, t: i64| -> Vec<i32> {
            let v = novedades(c, &mut dicho, t);
            for n in &v {
                dicho.insert(n.0.clone(), (n.1, t));
            }
            v.iter().map(|n| n.1).collect()
        };
        assert!(ver(&c, 0).is_empty());
        c.alertas = vec![alerta(Nivel::Amarilla, "Viento", 0, 7)];
        c.rio = Some(rio(3.6));
        assert_eq!(ver(&c, 100), [1, 1]);
        assert!(ver(&c, 400).is_empty());
        c.alertas.insert(0, alerta(Nivel::Naranja, "Viento", 7, 13));
        c.rio = Some(rio(4.0));
        assert_eq!(ver(&c, 700), [2, 3]);
        // Baja y vuelve a subir en el dia: ya se sabe
        c.rio = Some(rio(3.4));
        c.alertas.clear();
        assert!(ver(&c, 1000).is_empty());
        c.rio = Some(rio(3.9));
        assert!(ver(&c, 9000).is_empty());
        // Otra tormenta, al otro dia
        c.alertas = vec![alerta(Nivel::Amarilla, "Viento", 30, 36)];
        assert_eq!(ver(&c, 700 + 7 * 3600), [1]);
    }

    fn rayos(por_minuto: f64, km: f64) -> Option<Rayos> {
        Some(Rayos {
            por_minuto,
            cerca: Some(km),
            de_golpe: false,
            sin_mirar: None,
            vencido: false,
        })
    }

    #[test]
    fn los_rayos() {
        let mut d = HashMap::new();
        // Una vez por nivel, aunque baje y vuelva; en otra tormenta, de nuevo
        for (nivel, minuto, avisa) in [
            (2, 0, true),
            (2, 1, false),
            (3, 2, true),
            (2, 3, false),
            (3, 4, false),
            (2, 90, true),
            (3, 91, true),
        ] {
            assert_eq!(toca_avisar(&mut d, nivel, AHORA + minuto * 60), avisa);
        }
        let mut c = de_prueba(&[], 11);
        c.alertas = vec![alerta(Nivel::Naranja, "Tormentas", -1, 7)];
        c.rayos = rayos(9.0, 12.4);
        assert!(muchos_rayos(&c).is_none() && lo_peor(&c).unwrap().1 != RAYO);
        c.rayos = rayos(23.0, 0.3);
        assert_eq!(lo_peor(&c).unwrap().1, RAYO);
        let b = en_la_barra(&c);
        assert!(b.nivel == 2 && b.icono == RAYO && b.ayuda.lines().count() == 4);
        c.alertas[0].nivel = Nivel::Roja;
        assert_ne!(en_la_barra(&c).icono, RAYO);
    }

    #[test]
    fn el_dia_hora_por_hora() {
        let c = de_prueba(&LLUVIA, 0);
        let h = por_hora(&c.horas[..24], 0, true).unwrap();
        assert_eq!(h.filas.len(), 24);
        assert_eq!(
            (h.filas[0].hora.as_str(), h.filas[2].hora.as_str()),
            ("Now", "02")
        );
        assert_eq!(h.filas[4].milimetros, "12.4 mm");
        assert_eq!(h.filas[5].milimetros, "");
        assert!(
            h.resumen.starts_with("38 mm in all, heaviest at 04:00."),
            "{}",
            h.resumen
        );
        let seco = por_hora(&c.horas[24..48], 0, false).unwrap();
        assert!(seco.resumen.starts_with("No rain.") && seco.filas.iter().all(|f| f.alto == 0.0));
        assert!(por_hora(&[], 0, true).is_none());
    }

    #[test]
    fn el_sol() {
        let c = de_prueba(&LLUVIA, 0);
        let hoy = &c.horas[24..48];
        assert_eq!(protector(hoy), Some((8, 19)));
        // A las 6 hay poco sol; a la tarde, desde las 19
        assert_eq!(buen_rato(hoy, 0, 5.8, 20.1), Some(5));
        assert_eq!(buen_rato(hoy, 10, 5.8, 20.1), Some(19));
        assert_eq!(buen_rato(hoy, 21, 5.8, 20.1), None);
        // De noche el sol queda en la punta
        let a = arco(hoy, 5.8, 20.1, 23.0);
        assert!(a.falta.is_empty() && (a.sol.0 - 391.0).abs() < 0.1);
    }

    #[test]
    fn cambia_las_filas_sin_hacerlas_de_nuevo() {
        let m = en_su_lugar(ModelRc::default(), vec![1, 2]).unwrap();
        assert!(en_su_lugar(m.clone(), vec![1, 3]).is_none());
        assert_eq!(m.iter().collect::<Vec<_>>(), [1, 3]);
        assert_eq!(en_su_lugar(m, vec![1]).unwrap().row_count(), 1);
    }

    #[test]
    fn el_rio() {
        assert_eq!(limite(&rio(4.0)), "20 cm above the limit");
        assert_eq!(limite(&rio(3.56)), "Evacuation: 24 cm to go");
        for (junta, alto) in [(true, 116.0), (false, 232.0)] {
            for altura in [3.5, 3.56, 4.0, 5.5] {
                let (_, _, alerta, evacuacion) = dibujo_rio(&rio(altura), junta);
                assert!(
                    60.0 < evacuacion && evacuacion < alerta,
                    "{altura} {alerta}"
                );
                // Abajo de la linea entra su nombre
                assert!(alerta <= alto - 17.9, "{altura} {alerta}");
            }
        }
        let c = Clima {
            rio: Some(rio(4.0)),
            alertas: vec![self::alerta(Nivel::Naranja, "Tormentas", 0, 1)],
            ..de_prueba(&[], 3)
        };
        assert_eq!(lo_peor(&c).unwrap().0, 3);
        assert!(lo_peor(&Clima {
            rio: Some(rio(2.0)),
            ..de_prueba(&[], 3)
        })
        .is_none());
    }

    /// Dibuja la pestana en cada situacion, los carteles, en la carpeta FERRARIA_VOLCAR. Con FERRARIA_IDIOMA=es, en
    /// castellano: `cargo test dibuja_el_tiempo -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_el_tiempo() {
        use crate::{PanelAvisos, Tostada};
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        type Foto = Box<dyn Fn() -> slint::SharedPixelBuffer<slint::Rgba8Pixel>>;
        let mut fotos: Vec<(&str, Foto)> = Vec::new();
        let amarilla = || alerta(Nivel::Amarilla, "Viento", 1, 13);
        let naranja = || alerta(Nivel::Naranja, "Tormentas", -1, 7);
        let casos: [(&str, Clima, i32, bool); 12] = [
            (
                "rayos",
                Clima {
                    alertas: vec![amarilla()],
                    rayos: rayos(23.0, 6.0),
                    ..de_prueba(&LLUVIA, 0)
                },
                -1,
                false,
            ),
            (
                "rayos-texto",
                Clima {
                    alertas: vec![amarilla()],
                    rayos: rayos(41.0, 3.0),
                    ..de_prueba(&LLUVIA, 0)
                },
                -1,
                true,
            ),
            (
                "rayos-pocos",
                Clima {
                    rayos: rayos(4.0, 12.0),
                    ..de_prueba(&LLUVIA, 0)
                },
                -1,
                false,
            ),
            (
                "rayos-falla",
                Clima {
                    alertas: vec![naranja()],
                    rayos: rayos(0.0, 12.0).map(|r| Rayos {
                        sin_mirar: Some(Some(AHORA)),
                        ..r
                    }),
                    ..de_prueba(&LLUVIA, 0)
                },
                -1,
                false,
            ),
            ("sol", de_prueba(&[], 11), -1, false),
            ("lluvia", de_prueba(&LLUVIA, 0), -1, false),
            ("dia-seco", de_prueba(&LLUVIA, 11), 3, false),
            (
                "amarilla",
                Clima {
                    alertas: vec![amarilla()],
                    ..de_prueba(&[], 17)
                },
                -1,
                false,
            ),
            (
                "naranja",
                Clima {
                    alertas: vec![naranja(), amarilla()],
                    rio: Some(rio(4.0)),
                    ..de_prueba(&LLUVIA, 0)
                },
                -1,
                false,
            ),
            (
                "texto",
                Clima {
                    alertas: vec![naranja(), amarilla()],
                    ..de_prueba(&LLUVIA, 0)
                },
                -1,
                true,
            ),
            (
                "rio-alerta",
                Clima {
                    rio: Some(rio(3.56)),
                    ..de_prueba(&[], 11)
                },
                -1,
                false,
            ),
            (
                "falla",
                Clima {
                    sin_mirar: Some(Some(AHORA)),
                    aire: None,
                    ..de_prueba(&[], 21)
                },
                -1,
                false,
            ),
        ];
        for (nombre, c, dia, leyendo) in casos {
            let p = PanelTablero::new().unwrap();
            p.set_animar(false);
            p.set_abierto(true);
            p.set_pestana(crate::ui_tablero::TIEMPO);
            p.set_clima_icono(c.icono.into());
            p.set_clima_grados("24°C".into());
            p.set_clima_estado(mayuscula(tr(c.estado)).into());
            p.set_sensacion(frase("Feels like {}°", &[&c.sensacion]).into());
            p.set_ciudad(c.ciudad.as_str().into());
            p.set_fecha("Miércoles 30 de diciembre".into());
            p.global::<Tiempo>().set_elegido(dia);
            pintar(&p, &c, AHORA);
            p.global::<Tiempo>().set_leyendo(leyendo);
            let w = p.window();
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            w.set_size(slint::LogicalSize::new(1100.0, 560.0));
            p.show().unwrap();
            fotos.push((
                nombre,
                Box::new(move || p.window().take_snapshot().unwrap()),
            ));
        }
        let p = PanelAvisos::new().unwrap();
        p.set_animar(false);
        let c = Clima {
            alertas: vec![naranja(), amarilla()],
            rio: Some(rio(4.0)),
            ..de_prueba(&[], 17)
        };
        let filas = novedades(&c, &mut HashMap::new(), AHORA).into_iter();
        p.set_tostadas(ModelRc::new(VecModel::from_iter(filas.map(
            |(_, nivel, icono, t, d)| Tostada {
                icono: icono.into(),
                titulo: t.into(),
                mensaje: d.into(),
                nivel,
                ..Default::default()
            },
        ))));
        p.window()
            .set_position(slint::PhysicalPosition::new(-30000, -30000));
        p.show().unwrap();
        fotos.push((
            "carteles",
            Box::new(move || p.window().take_snapshot().unwrap()),
        ));
        for (nombre, nivel, r) in [
            ("cartel-naranja", 2, rayos(23.0, 6.0)),
            ("cartel-rojo", 3, rayos(41.0, 3.0)),
        ] {
            let p = crate::PanelRayos::new().unwrap();
            let c = Clima {
                rayos: r,
                ..de_prueba(&[], 17)
            };
            let (_, titulo, detalle) = muchos_rayos(&c).unwrap();
            p.set_nivel(nivel);
            p.set_titulo(titulo.into());
            p.set_detalle(detalle.into());
            let w = p.window();
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            w.set_size(slint::LogicalSize::new(432.0, 128.0));
            p.show().unwrap();
            fotos.push((
                nombre,
                Box::new(move || p.window().take_snapshot().unwrap()),
            ));
        }
        Timer::single_shot(Duration::from_millis(2000), move || {
            for (nombre, foto) in &fotos {
                let f = foto();
                let color = image::ColorType::Rgba8;
                let ruta = format!("{carpeta}/tiempo-{nombre}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    /// Cuadros de las transiciones, en FERRARIA_VOLCAR: abrir un dia, pasar a otro y volver a hoy.
    /// `cargo test dibuja_los_cambios -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn dibuja_los_cambios() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let p = PanelTablero::new().unwrap();
        conectar(&p);
        p.set_abierto(true);
        p.set_pestana(crate::ui_tablero::TIEMPO);
        p.set_clima_grados("24°C".into());
        let mut lluvia = vec![0.0; 72];
        lluvia.extend(LLUVIA);
        let c = Clima {
            rio: Some(rio(4.0)),
            ..de_prueba(&lluvia, 11)
        };
        llego(&p, Some(&c));
        let w = p.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(1100.0, 560.0));
        p.show().unwrap();
        let (n, empezo) = (std::cell::Cell::new(0), Instant::now());
        let fotos = RefCell::new(Vec::new());
        let reloj = Timer::default();
        reloj.start(TimerMode::Repeated, Duration::from_millis(5), move || {
            let i = n.replace(n.get() + 1);
            match i {
                12 => p.global::<Tiempo>().invoke_elegir(5),
                26 => p.global::<Tiempo>().invoke_elegir(3),
                40 => p.global::<Tiempo>().invoke_elegir(-1),
                54 => {
                    for (i, f) in fotos.take().iter().enumerate() {
                        let f: &slint::SharedPixelBuffer<slint::Rgba8Pixel> = f;
                        let color = image::ColorType::Rgba8;
                        let ruta = format!("{carpeta}/cambio-{i:02}.png");
                        image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color)
                            .unwrap();
                    }
                    return slint::quit_event_loop().unwrap();
                }
                _ => {}
            }
            if i < 12 {
                return;
            }
            println!("{}: a los {:?}", i - 12, empezo.elapsed());
            fotos.borrow_mut().push(p.window().take_snapshot().unwrap());
        });
        slint::run_event_loop().unwrap();
    }
}
