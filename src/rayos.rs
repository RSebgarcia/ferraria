//! Los rayos cerca del lugar (CAE-189), que ve el satelite GOES-19 de la NOAA. Publica un archivo cada 20 segundos,
//! igual para todos, y esta PC mira cuales cayeron cerca: la ubicacion no se manda. De cada archivo se bajan solo los
//! pedazos que hacen falta (unos 10 KB de 300).
//!
//! Los niveles salen de 35 tormentas de 2026 en el Litoral: 8 pasaron los 10 por minuto y 4 los 30.

use crate::web::Servidor;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows_sys::core::w;

/// Los que cuentan, y desde donde se empieza a mirar seguido.
const CERCA_KM: f64 = 30.0;
const REGION_KM: f64 = 100.0;
const MUCHOS: f64 = 10.0;
const MUCHISIMOS: f64 = 30.0;
/// Menos que esto, diez minutos antes, y es que subio de golpe.
const TRANQUILO: f64 = 2.0;

const MINUTO: i64 = 60;
/// Se promedian diez minutos.
const VENTANA: i64 = 10 * MINUTO;
/// Con menos tomas que estas (de 30) no se sabe cuantos hay.
const TOMAS_MINIMAS: usize = 10;
/// Cuanto dura una tormenta que ya no se ve cerca.
const SIGUE: i64 = 30 * MINUTO;
const QUIETO: i64 = 5 * MINUTO;
/// Sin nada nuevo en este rato se avisa que no se puede mirar, y despues ya no vale lo ultimo.
const VIEJO: i64 = 5 * MINUTO;
const NO_VALE: i64 = 15 * MINUTO;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rayos {
    pub por_minuto: f64,
    /// A cuantos km cayo el mas cercano, si fue a menos de 100
    pub cerca: Option<f64>,
    pub de_golpe: bool,
    /// Hay tormenta y no se pudieron mirar: desde cuando (None, nunca se pudo)
    pub sin_mirar: Option<Option<i64>>,
    /// Lo ultimo es de hace mucho
    pub vencido: bool,
}

impl Rayos {
    /// Se calmo de verdad: una bajada de un minuto no cuenta.
    pub fn paso(&self) -> bool {
        self.vencido || self.por_minuto < MUCHOS / 2.0
    }

    /// 0 no se avisa, 2 muchos, 3 muchisimos. Con los colores de las alertas del SMN.
    pub fn nivel(&self) -> i32 {
        match self.por_minuto {
            _ if self.vencido => 0,
            n if n >= MUCHISIMOS => 3,
            n if n >= MUCHOS => 2,
            _ => 0,
        }
    }
}

/// Lo que se vio en 20 segundos.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Toma {
    cerca: u32,
    km: f64,
}

#[derive(Default)]
pub struct Satelite {
    /// Por la hora en que empezo cada una. None = no se entendio
    tomas: BTreeMap<i64, Option<Toma>>,
    /// Donde estaban los nombres en el ultimo archivo: casi siempre estan en el mismo lugar
    pista: AtomicUsize,
    miro: i64,
}

/// Lo que ve bien el satelite.
pub fn hay_en(lat: f64, lon: f64) -> bool {
    (-52.0..=52.0).contains(&lat) && (-125.0..=-25.0).contains(&lon)
}

impl Satelite {
    /// Hay que mirar seguido: se anuncia tormenta o hubo rayos en la region.
    pub fn atento(&self, anunciada: bool) -> bool {
        anunciada || self.buenas(i64::MIN).any(|t| t.km <= REGION_KM)
    }

    fn buenas(&self, desde: i64) -> impl Iterator<Item = &Toma> {
        self.tomas.range(desde..).filter_map(|t| t.1.as_ref())
    }

    fn ultima(&self) -> Option<i64> {
        self.tomas
            .iter()
            .rev()
            .find(|t| t.1.is_some())
            .map(|t| *t.0)
    }

    /// Baja lo que falte. Da si salio bien.
    pub fn mirar(&mut self, lat: f64, lon: f64, anunciada: bool, ahora: i64) -> bool {
        if !self.atento(anunciada) {
            if ahora - self.miro < QUIETO - 5 {
                return true;
            }
            // Tranquilo: alcanza con espiar la ultima
            if !self.traer((lat, lon), ahora - 3 * MINUTO, ahora, true) {
                return false;
            }
            self.miro = ahora;
            if !self.atento(false) {
                return true;
            }
        }
        self.miro = ahora;
        self.traer((lat, lon), ahora - 2 * VENTANA, ahora, false)
    }

    fn traer(&mut self, (lat, lon): (f64, f64), desde: i64, ahora: i64, una: bool) -> bool {
        let Some(s) = Servidor::nuevo(w!("noaa-goes19.s3.amazonaws.com")) else {
            return false;
        };
        let ruta = format!(
            "/?list-type=2&max-keys=100&prefix={CARPETA}&start-after={}",
            clave(desde)
        );
        let mut lista = match s.pedir(&ruta, "", None, 1024 * 1024) {
            Some((200, b)) => archivos(&String::from_utf8_lossy(&b)),
            _ => return false,
        };
        // Con la hora de antes se puede repasar una tormenta que ya fue
        lista.retain(|a| a.empezo <= ahora);
        let Some(fin) = lista.last().map(|a| a.empezo) else {
            return false;
        };
        let mut faltan: Vec<_> = (lista.iter().enumerate())
            // Lo de hace mas de diez minutos es solo para comparar: alcanza con una de cada tres
            .filter(|(i, a)| a.empezo > fin - VENTANA || i % 3 == 0)
            .map(|(_, a)| a)
            .filter(|a| !self.tomas.contains_key(&a.empezo))
            .collect();
        if una {
            faltan = faltan.pop().into_iter().collect();
        }
        let (turno, pista) = (AtomicUsize::new(0), &self.pista);
        let nuevas = Mutex::new(Vec::new());
        std::thread::scope(|h| {
            for _ in 0..faltan.len().min(6) {
                h.spawn(|| {
                    while let Some(a) = faltan.get(turno.fetch_add(1, Ordering::Relaxed)) {
                        let t = bajar(&s, a, pista);
                        // Si no se pudo bajar se prueba de nuevo; si no se entendio, no
                        if let (Ok(t), Ok(mut v)) = (t, nuevas.lock()) {
                            v.push((a.empezo, t.map(|t| contar(&t, lat, lon))));
                        }
                    }
                });
            }
        });
        self.tomas.extend(nuevas.into_inner().unwrap_or_default());
        // Respecto de la ultima, no de ahora: si deja de contestar en plena tormenta, no se olvida que la habia
        if let Some(u) = self.ultima() {
            self.tomas.retain(|t, _| *t > u - SIGUE);
        }
        self.ultima().is_some_and(|u| u >= desde)
    }

    /// Cuantos por minuto en los diez que terminan ahi.
    fn ritmo(&self, fin: i64, minimo: usize) -> Option<f64> {
        let v: Vec<_> = (self.tomas.range(fin - VENTANA + 1..=fin))
            .filter_map(|t| t.1.as_ref())
            .collect();
        let suma: u32 = v.iter().map(|t| t.cerca).sum();
        (v.len() >= minimo).then(|| suma as f64 / v.len() as f64 * 3.0)
    }

    /// None = no hay nada para decir.
    pub fn saber(&self, anunciada: bool, ahora: i64) -> Option<Rayos> {
        if !self.atento(anunciada) {
            return None;
        }
        let ultima = self.ultima();
        let fin = ultima.unwrap_or(0);
        let ritmo = self.ritmo(fin, TOMAS_MINIMAS);
        let antes = self.ritmo(fin - VENTANA, 3);
        let km = (self.buenas(fin - VENTANA + 1).map(|t| t.km)).fold(f64::INFINITY, f64::min);
        let falta = ahora - fin > VIEJO || ritmo.is_none();
        Some(Rayos {
            por_minuto: ritmo.unwrap_or(0.0),
            cerca: Some(km).filter(|k| *k <= REGION_KM),
            de_golpe: antes.is_some_and(|a| a < TRANQUILO) && ritmo.is_some_and(|r| r >= MUCHOS),
            sin_mirar: falta.then_some(ultima),
            vencido: ahora - fin > NO_VALE,
        })
    }
}

fn contar(v: &[(f64, f64)], lat: f64, lon: f64) -> Toma {
    let mut t = Toma {
        cerca: 0,
        km: f64::INFINITY,
    };
    for d in v.iter().map(|p| km(*p, (lat, lon))) {
        t.cerca += u32::from(d <= CERCA_KM);
        t.km = t.km.min(d);
    }
    t
}

fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la, lb) = (a.0.to_radians(), b.0.to_radians());
    let (x, y) = ((la - lb) / 2.0, (a.1 - b.1).to_radians() / 2.0);
    let h = x.sin().powi(2) + la.cos() * lb.cos() * y.sin().powi(2);
    12_742.0 * h.sqrt().min(1.0).asin()
}

// --- La lista ---

const CARPETA: &str = "GLM-L2-LCFA/";

#[derive(Debug, PartialEq)]
struct Archivo {
    ruta: String,
    empezo: i64,
    mide: usize,
}

fn dia_uno(ano: i64) -> Option<i64> {
    let d = |a: i64| crate::agenda::dia_de(&format!("{a:04}-01-01"));
    Some(d(ano)? - d(1970)?)
}

/// Como empieza el nombre del archivo de esa hora: "GLM-L2-LCFA/2026/365/02/OR_GLM-L2-LCFA_G19_s20263650200000".
fn clave(t: i64) -> String {
    let (dia, s) = (t.div_euclid(86400), t.rem_euclid(86400));
    let mut ano = 1970 + dia / 366;
    while dia_uno(ano + 1).is_some_and(|d| d <= dia) {
        ano += 1;
    }
    let n = dia - dia_uno(ano).unwrap_or(0) + 1;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{CARPETA}{ano}/{n:03}/{h:02}/OR_GLM-L2-LCFA_G19_s{ano}{n:03}{h:02}{m:02}{s:02}0")
}

fn archivos(xml: &str) -> Vec<Archivo> {
    let entre = |t: &str, a: &str, b: &str| {
        let t = t.split_once(a)?.1;
        Some(t.split_once(b)?.0.to_string())
    };
    (xml.split("<Contents>").skip(1))
        .filter_map(|c| {
            let ruta = entre(c, "<Key>", "</Key>")?;
            let s = entre(&ruta, "_s", "_")?;
            let n = |d: std::ops::Range<usize>| s.get(d)?.parse::<i64>().ok();
            let dia = dia_uno(n(0..4)?)? + n(4..7)? - 1;
            Some(Archivo {
                empezo: dia * 86400 + n(7..9)? * 3600 + n(9..11)? * 60 + n(11..13)?,
                mide: entre(c, "<Size>", "</Size>")?.parse().ok()?,
                ruta: ruta.starts_with(CARPETA).then(|| format!("/{ruta}"))?,
            })
        })
        .collect()
}

// --- El archivo: netCDF4, que por dentro es HDF5. Solo lo que hace falta para sacar dos columnas ---

/// Err = no se pudo bajar; Ok(None) = no se entendio.
fn bajar(s: &Servidor, a: &Archivo, pista: &AtomicUsize) -> Result<Option<Vec<(f64, f64)>>, ()> {
    let mut fallo = false;
    let mut l = Lector {
        mide: a.mide,
        tramos: Vec::new(),
        pedir: Box::new(|de, largo| {
            let rango = format!("Range: bytes={de}-{}\r\n", de + largo - 1);
            let r = s.pedir(&a.ruta, &rango, None, largo);
            let b = r.filter(|r| r.0 == 206).map(|r| r.1);
            fallo |= b.is_none();
            b
        }),
    };
    let v = destellos(&mut l, pista);
    drop(l);
    if v.is_none() && fallo {
        return Err(());
    }
    Ok(v)
}

type Pedir<'a> = Box<dyn FnMut(usize, usize) -> Option<Vec<u8>> + 'a>;

struct Lector<'a> {
    mide: usize,
    tramos: Vec<(usize, Vec<u8>)>,
    pedir: Pedir<'a>,
}

fn numero(b: &[u8], de: usize, largo: usize) -> Option<usize> {
    let b = b.get(de..de.checked_add(largo)?)?;
    (b.iter().rev()).try_fold(0usize, |n, x| n.checked_mul(256)?.checked_add(*x as usize))
}

impl Lector<'_> {
    /// Desde ahi, `largo` bytes o hasta donde termine el archivo.
    fn ver(&mut self, de: usize, largo: usize) -> Option<Vec<u8>> {
        let hasta = de.checked_add(largo)?.min(self.mide);
        if de >= hasta || largo > 1 << 20 {
            return None;
        }
        let esta = |t: &&(usize, Vec<u8>)| t.0 <= de && hasta <= t.0 + t.1.len();
        if let Some((a, b)) = self.tramos.iter().find(esta) {
            return Some(b[de - a..hasta - a].to_vec());
        }
        // Si hay que ir tantas veces es que el archivo es otra cosa
        if self.tramos.len() >= 24 {
            return None;
        }
        let b = (self.pedir)(de, hasta - de).filter(|b| b.len() == hasta - de)?;
        self.tramos.push((de, b.clone()));
        Some(b)
    }
}

/// Donde empieza un dato, segun el enlace que lleva su nombre: version 1, con su orden, el largo del nombre, el nombre
/// y la direccion.
fn enlace(b: &[u8], nombre: &[u8]) -> Option<(usize, usize)> {
    let n = nombre.len();
    (11..b.len().checked_sub(n + 8)? + 1)
        .filter(|&i| &b[i..i + n] == nombre && b[i - 1] as usize == n && b[i - 11..i - 9] == [1, 4])
        .find_map(|i| Some((i, numero(b, i + n, 8)?)))
}

const LATITUD: &[u8] = b"flash_lat";
const LONGITUD: &[u8] = b"flash_lon";

/// Latitud y longitud de cada destello. None = no se entendio, que no es lo mismo que ninguno.
fn destellos(l: &mut Lector, pista: &AtomicUsize) -> Option<Vec<(f64, f64)>> {
    let los_dos = |b: &[u8]| Some((enlace(b, LATITUD)?, enlace(b, LONGITUD)?.1));
    let p = pista.load(Ordering::Relaxed);
    let en_la_pista = match p {
        0 => None,
        _ => l.ver(p, 1024).and_then(|b| los_dos(&b)),
    };
    let (lat, lon) = match en_la_pista {
        Some((a, b)) => (a.1, b),
        None => {
            let b = l.ver(0, 128 * 1024)?;
            let (a, b) = los_dos(&b).or_else(|| los_dos(&l.ver(0, 1 << 20)?))?;
            pista.store(a.0.saturating_sub(256), Ordering::Relaxed);
            (a.1, b)
        }
    };
    // Estan uno al lado del otro: con un solo pedido vienen los dos
    l.ver(lat.min(lon), lat.abs_diff(lon).min(4096) + 1024)?;
    let (lat, lon) = (columna(l, lat)?, columna(l, lon)?);
    if lat.len() != lon.len() {
        return None;
    }
    let v: Vec<(f64, f64)> = (lat.iter().zip(&lon))
        .map(|(a, b)| (*a as f64, *b as f64))
        .filter(|p| p.0.abs() <= 90.0 && p.1.abs() <= 180.0)
        .collect();
    // El satelite no ve mas alla: si algo cae afuera, se leyo cualquier cosa
    let bien = |p: &(f64, f64)| p.0.abs() < 66.0 && (-160.0..10.0).contains(&p.1);
    (v.iter().all(bien) && (v.len() * 2 >= lat.len())).then_some(v)
}

enum Donde {
    Junto(usize, usize),
    /// Raiz del arbol de pedazos y cuantos numeros trae cada uno
    Pedazos(usize, usize),
}

/// Una columna de numeros de 4 bytes.
fn columna(l: &mut Lector, encabezado: usize) -> Option<Vec<f32>> {
    let (mut cuantos, mut donde, mut decimales) = (None, None, false);
    let mut filtros = Vec::new();
    for (tipo, m) in mensajes(l, encabezado)? {
        match tipo {
            // Las dimensiones: version 2, una sola
            1 if m.starts_with(&[2, 1]) => cuantos = numero(&m, 4, 8),
            3 => decimales = m.first() == Some(&0x11) && numero(&m, 4, 4) == Some(4),
            8 if m.starts_with(&[3, 1]) => {
                donde = Some(Donde::Junto(numero(&m, 2, 8)?, numero(&m, 10, 8)?))
            }
            8 if m.starts_with(&[3, 2, 2]) => {
                donde = Some(Donde::Pedazos(
                    numero(&m, 3, 8).unwrap_or(usize::MAX),
                    numero(&m, 11, 4)?,
                ))
            }
            11 if m.first() == Some(&2) => {
                let mut o = 2;
                for _ in 0..*m.get(1)? {
                    filtros.push(numero(&m, o, 2)?);
                    o += 6 + 4 * numero(&m, o + 4, 2)?;
                }
            }
            _ => {}
        }
    }
    let cuantos = cuantos.filter(|n| *n <= 200_000 && decimales)?;
    let mut v = vec![f32::NAN; cuantos];
    if cuantos == 0 {
        return Some(v);
    }
    match donde? {
        Donde::Junto(de, largo) => {
            let b = l.ver(de, largo)?;
            poner(&mut v, 0, &b);
        }
        Donde::Pedazos(raiz, trae) => {
            let mut p = Vec::new();
            hojas(l, raiz, 0, &mut p)?;
            // Si son muchos y estan juntos, de una vez
            let (de, a) = (
                p.iter().map(|p| p.en).min()?,
                p.iter().map(|p| p.en.saturating_add(p.mide)).max()?,
            );
            let suma: usize = p.iter().map(|p| p.mide).sum();
            if a - de <= 2 * suma + 16 * 1024 {
                l.ver(de, a - de)?;
            }
            for p in p {
                let b = l.ver(p.en, p.mide)?;
                let b = abrir(b, &filtros, p.sin, trae.checked_mul(4)?)?;
                poner(&mut v, p.desde, &b);
            }
        }
    }
    Some(v)
}

fn poner(v: &mut [f32], desde: usize, b: &[u8]) {
    let lugar = v.iter_mut().skip(desde);
    for (x, b) in lugar.zip(b.as_chunks().0) {
        *x = f32::from_le_bytes(*b);
    }
}

/// Los mensajes del encabezado de un dato: su tipo y lo que dicen.
fn mensajes(l: &mut Lector, en: usize) -> Option<Vec<(u8, Vec<u8>)>> {
    let b = l.ver(en, 64)?;
    if !b.starts_with(b"OHDR\x02") {
        return None;
    }
    let como = b[5];
    let o = 6 + if como & 32 != 0 { 16 } else { 0 } + if como & 16 != 0 { 4 } else { 0 };
    let n = 1 << (como & 3);
    let mut partes = vec![(en + o + n, numero(&b, o, n)?)];
    let (mut v, mut i) = (Vec::new(), 0);
    while let Some(&(de, largo)) = partes.get(i) {
        let b = l.ver(de, largo)?;
        let mut o = 0;
        while let (Some(tipo), Some(n)) = (b.get(o), numero(&b, o + 1, 2)) {
            o += 4 + if como & 4 != 0 { 2 } else { 0 };
            let Some(m) = b.get(o..o + n) else { break };
            if *tipo == 16 && partes.len() < 8 {
                // Sigue en otro lado: ahi hay una firma adelante y una suma atras
                partes.push((numero(m, 0, 8)? + 4, numero(m, 8, 8)?.checked_sub(8)?));
            }
            v.push((*tipo, m.to_vec()));
            o += n;
        }
        i += 1;
    }
    Some(v)
}

struct Pedazo {
    en: usize,
    mide: usize,
    /// Los filtros que no se le aplicaron, uno por bit
    sin: usize,
    desde: usize,
}

fn hojas(l: &mut Lector, en: usize, hondo: usize, v: &mut Vec<Pedazo>) -> Option<()> {
    let b = l.ver(en, 24)?;
    if !b.starts_with(b"TREE\x01") || hondo > 4 {
        return None;
    }
    let n = numero(&b, 6, 2)?;
    // Cada uno: cuanto mide, sus filtros, donde va (dos numeros de 8) y donde esta
    let c = l.ver(en + 24, 32 * n)?;
    for c in c.as_chunks::<32>().0 {
        let hijo = numero(c, 24, 8)?;
        if b[5] > 0 {
            hojas(l, hijo, hondo + 1, v)?;
        } else {
            v.push(Pedazo {
                en: hijo,
                mide: numero(c, 0, 4)?,
                sin: numero(c, 4, 4)?,
                desde: numero(c, 8, 8)?,
            });
        }
    }
    Some(())
}

/// Deshace los filtros, del ultimo al primero.
fn abrir(mut b: Vec<u8>, filtros: &[usize], sin: usize, mide: usize) -> Option<Vec<u8>> {
    for (i, f) in filtros.iter().enumerate().rev() {
        if sin >> i & 1 == 1 {
            continue;
        }
        b = match f {
            1 => miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&b, mide).ok()?,
            // Los bytes de cada numero vienen separados: primero todos los primeros
            2 => {
                let n = b.len() / 4;
                (0..n * 4).map(|i| b[i % 4 * n + i / 4]).collect()
            }
            _ => return None,
        };
    }
    (b.len() == mide).then_some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30/12/2026 23:42:00, hora universal.
    const AHORA: i64 = 1798674120;

    #[test]
    fn la_hora_en_el_nombre() {
        let c = clave(AHORA);
        assert_eq!(
            c,
            "GLM-L2-LCFA/2026/364/23/OR_GLM-L2-LCFA_G19_s20263642342000"
        );
        let xml = format!(
            "<x><Contents><Key>{c}_e1_c2.nc</Key><Size>298363</Size></Contents><Contents><Key>otra</Key></Contents></x>"
        );
        let v = archivos(&xml);
        assert_eq!((v.len(), v[0].empezo, v[0].mide), (1, AHORA, 298363));
        assert_eq!(v[0].ruta, format!("/{c}_e1_c2.nc"));
        // El 31 de diciembre de un bisiesto y el primero del que sigue
        let d = |f: &str| {
            (crate::agenda::dia_de(f).unwrap() - crate::agenda::dia_de("1970-01-01").unwrap())
                * 86400
        };
        assert!(clave(d("2028-12-31")).starts_with("GLM-L2-LCFA/2028/366/00/"));
        assert!(clave(d("2029-01-01")).starts_with("GLM-L2-LCFA/2029/001/00/"));
    }

    fn con(tomas: impl Iterator<Item = (i64, u32, f64)>) -> Satelite {
        let tomas = tomas.map(|(t, cerca, km)| (AHORA - t, Some(Toma { cerca, km })));
        Satelite {
            tomas: tomas.collect(),
            ..Satelite::default()
        }
    }

    #[test]
    fn los_niveles() {
        // Cuantos en cada toma, de los ultimos diez minutos y de los diez de antes
        let r = |ahora: u32, antes: u32| {
            let hace = |i: i64| if i < 30 { ahora } else { antes };
            con((0..60).map(|i| (i * 20, hace(i), 8.0)))
                .saber(false, AHORA + 40)
                .unwrap()
        };
        assert_eq!((r(3, 3).por_minuto, r(3, 3).nivel()), (9.0, 0));
        assert_eq!((r(4, 3).nivel(), r(4, 3).de_golpe), (2, false));
        assert_eq!((r(4, 0).nivel(), r(4, 0).de_golpe), (2, true));
        assert_eq!((r(10, 5).nivel(), r(10, 5).cerca), (3, Some(8.0)));
        // Subio, pero sigue siendo poco
        assert!(!r(3, 0).de_golpe);
    }

    #[test]
    fn si_no_contesta_lo_dice() {
        let s = con((0..30).map(|i| (i * 20, 5, 12.0)));
        assert_eq!(s.saber(false, AHORA + 60).unwrap().sin_mirar, None);
        let r = s.saber(false, AHORA + 8 * MINUTO).unwrap();
        assert_eq!((r.sin_mirar, r.nivel()), (Some(Some(AHORA)), 2));
        // Mucho despues ya no dice cuantos, pero tampoco que no hay
        let r = s.saber(false, AHORA + 20 * MINUTO).unwrap();
        assert_eq!((r.sin_mirar, r.nivel()), (Some(Some(AHORA)), 0));
        // Con pocas tomas no se sabe
        let r = con([(0, 9, 5.0)].into_iter()).saber(false, AHORA).unwrap();
        assert!(r.sin_mirar.is_some() && r.nivel() == 0);
        // Anunciada y nunca contesto; tranquilo no hay nada que decir
        let nada = Satelite::default();
        assert_eq!(nada.saber(true, AHORA).unwrap().sin_mirar, Some(None));
        assert_eq!(nada.saber(false, AHORA), None);
        let lejos = con((0..30).map(|i| (i * 20, 0, 240.0)));
        assert_eq!(lejos.saber(false, AHORA), None);
    }

    #[test]
    fn las_distancias() {
        assert!((km((-34.6, -58.4), (-32.95, -60.65)) - 278.0).abs() < 3.0);
        let t = contar(&[(-34.5, -58.4), (-34.0, -58.4)], -34.6, -58.4);
        assert!(t.cerca == 1 && (t.km - 11.1).abs() < 0.1);
    }

    /// Un archivo como los del satelite, con lo minimo. Con `filtros`, comprimido como los de ahora; si no, un numero
    /// en cada pedazo, como los de principios de 2026.
    fn inventado(lat: &[f32], lon: &[f32], filtros: bool) -> Vec<u8> {
        let mut b = vec![0u8; 8192];
        let ocho = |n: usize| (n as u64).to_le_bytes();
        for (i, (nombre, v)) in [(LATITUD, lat), (LONGITUD, lon)].into_iter().enumerate() {
            let junta = if filtros { 2048 } else { 1 };
            let mut hojas = Vec::new();
            for (n, c) in v.chunks(junta).enumerate() {
                let mut d: Vec<u8> = c.iter().flat_map(|x| x.to_le_bytes()).collect();
                if filtros {
                    d.resize(junta * 4, 0);
                    let k = junta;
                    d = (0..k * 4).map(|i| d[i % k * 4 + i / k]).collect();
                    d = miniz_oxide::deflate::compress_to_vec_zlib(&d, 5);
                }
                hojas.push((d.len(), n * junta, b.len()));
                b.extend(d);
            }
            let raiz = b.len();
            b.extend(b"TREE\x01\x00");
            b.extend((hojas.len() as u16).to_le_bytes());
            b.extend([255; 16]);
            for (mide, desde, en) in hojas {
                b.extend((mide as u32).to_le_bytes());
                b.extend([0; 4]);
                b.extend([ocho(desde), ocho(0), ocho(en)].concat());
            }
            let mut m = Vec::new();
            let mut va = |tipo: u8, d: &[u8]| {
                m.extend([tipo, d.len() as u8, 0, 0]);
                m.extend(d);
            };
            va(1, &[&[2, 1, 1, 1][..], &ocho(v.len()), &[255; 8]].concat());
            va(3, &[0x11, 0x20, 0x1f, 0, 4, 0, 0, 0, 0, 0, 32, 0]);
            if filtros {
                let dos = [2, 0, 1, 0, 1, 0, 4, 0, 0, 0, 1, 0, 1, 0, 1, 0, 5, 0, 0, 0];
                va(11, &[&[2, 2][..], &dos].concat());
            }
            let trae = (junta as u32).to_le_bytes();
            va(
                8,
                &[&[3, 2, 2][..], &ocho(raiz), &trae, &[4, 0, 0, 0]].concat(),
            );
            let en = 1000 + i * 300;
            let o = [&b"OHDR\x02\x00"[..], &[m.len() as u8], &m].concat();
            b[en..en + o.len()].copy_from_slice(&o);
            // El nombre suelto, que no es el enlace, y el enlace
            b[200 + i * 20..209 + i * 20].copy_from_slice(nombre);
            let e = [&[1, 4, 9, 0, 0, 0, 0, 0, 0, 0, 9][..], nombre, &ocho(en)].concat();
            b[3000 + i * 28..3028 + i * 28].copy_from_slice(&e);
        }
        b
    }

    fn leer(b: &[u8], pista: &AtomicUsize) -> (Option<Vec<(f64, f64)>>, usize) {
        let mut l = Lector {
            mide: b.len(),
            tramos: Vec::new(),
            pedir: Box::new(|de, n| Some(b[de..de + n].to_vec())),
        };
        let v = destellos(&mut l, pista);
        let bajo = (l.tramos.iter()).map(|t| t.1.len()).sum();
        (v, bajo)
    }

    #[test]
    fn lee_los_dos_formatos() {
        let (lat, lon) = ([-33.5f32, 10.25, 41.0], [-58.5f32, -80.0, -99.75]);
        let espero = vec![(-33.5, -58.5), (10.25, -80.0), (41.0, -99.75)];
        for filtros in [true, false] {
            let b = inventado(&lat, &lon, filtros);
            let pista = AtomicUsize::new(0);
            assert_eq!(leer(&b, &pista).0.as_ref(), Some(&espero));
            // Con la pista, o con una que ya no sirve
            assert_eq!(leer(&b, &pista).0.as_ref(), Some(&espero));
            pista.store(5000, Ordering::Relaxed);
            assert_eq!(leer(&b, &pista).0.as_ref(), Some(&espero));
            // Cortado o de otra cosa: no se entiende, nunca "ninguno"
            assert_eq!(leer(&b[..b.len() - 60], &pista).0, None);
            assert_eq!(leer(&vec![7; 9000], &pista).0, None);
        }
        let pista = AtomicUsize::new(0);
        assert_eq!(leer(&inventado(&[], &[], true), &pista).0, Some(Vec::new()));
        // Donde el satelite no llega
        assert_eq!(leer(&inventado(&[10.0], &[90.0], true), &pista).0, None);
    }

    /// Los archivos .nc de una carpeta: `FERRARIA_GLM=carpeta cargo test los_de_verdad -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn los_de_verdad() {
        let carpeta = std::env::var("FERRARIA_GLM").expect("falta FERRARIA_GLM");
        for a in std::fs::read_dir(carpeta).unwrap().flatten() {
            if a.path().extension().is_some_and(|e| e == "nc") {
                let (b, pista) = (std::fs::read(a.path()).unwrap(), AtomicUsize::new(0));
                let (v, _) = leer(&b, &pista);
                let (_, bajo) = leer(&b, &pista);
                let v = v.expect("no se entendio");
                println!("{:?}: {}, {:?}, {bajo} bytes", a.path(), v.len(), &v[..3]);
            }
        }
    }

    /// Repasa una tormenta, minuto a minuto. La hora, en segundos desde 1970:
    /// `FERRARIA_RAYOS="lat,lon,desde,minutos" cargo test repasa_una_tormenta -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn repasa_una_tormenta() {
        let t = std::env::var("FERRARIA_RAYOS").expect("falta FERRARIA_RAYOS");
        let n: Vec<f64> = t.split(',').map(|n| n.parse().unwrap()).collect();
        let mut s = Satelite::default();
        for i in 0..n[3] as i64 {
            let (ahora, empezo) = (n[2] as i64 + i * 60, std::time::Instant::now());
            let bien = s.mirar(n[0], n[1], false, ahora);
            let r = s.saber(false, ahora);
            println!(
                "{:02}:{:02} {bien} {:?} nivel {} {r:?}",
                ahora / 3600 % 24,
                ahora / 60 % 60,
                empezo.elapsed(),
                r.map_or(0, |r| r.nivel())
            );
        }
    }
}
