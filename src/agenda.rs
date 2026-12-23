//! La agenda personal (CAE-90): proyectos, tareas, recordatorios, notas y entreno. Es la "Mesa de trabajo" de la otra
//! PC pasada a Ferraria. Vive en Documentos\Ferraria\ferraria-agenda.json: no va al repo ni sale de la PC, y la
//! encuentran igual la Ferraria instalada, la que se compila en la carpeta del repo y el conector.
//!
//! La leen y la cambian Ferraria y el conector de Claude (ferraria-agenda.exe). Cada cambio vuelve a leer el
//! archivo con el candado puesto, asi no se pisan.
//!
//! Las fechas van como texto, "2026-12-21", y las horas tambien, "18:30": asi se comparan y se ordenan tal cual.
//! Una tarea con fecha es un recordatorio: ese dia aparece en "Hoy", y si pasa sin hacerse sigue ahi.

use crate::idioma::{corto, frase, tr, DIAS, MESES};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const ARCHIVO: &str = "ferraria-agenda.json";

/// Documentos\Ferraria, la de esta persona (sigue a Documentos si Windows la mudo, por ejemplo a OneDrive).
pub fn carpeta_personal() -> Option<PathBuf> {
    // Las pruebas que dibujan usan una inventada
    #[cfg(test)]
    if let Some(c) = std::env::var_os("FERRARIA_AGENDA") {
        return Some(c.into());
    }
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: la cadena que devuelve Windows se copia y se libera una sola vez.
    let documentos = unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s?
    };
    Some(PathBuf::from(documentos).join("Ferraria"))
}

/// Al lado del programa, donde tiene Ferraria la agenda (CAE-165). El conector puede correr adentro de una app que ve
/// otro Documentos (la de Claude tiene su copia del registro): con esto usan los dos la misma.
pub const DONDE: &str = "ferraria-agenda.ruta";

/// La que dejo anotada Ferraria en la carpeta del programa. Solo si la agenda esta ahi.
#[allow(dead_code)] // Ferraria la escribe y el conector la lee
pub fn carpeta_anotada(del_programa: &Path) -> Option<PathBuf> {
    let t = std::fs::read_to_string(del_programa.join(DONDE)).ok()?;
    let c = PathBuf::from(t.trim());
    (c.is_absolute() && ruta(&c).is_file()).then_some(c)
}

#[allow(dead_code)]
pub fn anotar_carpeta(del_programa: &Path, carpeta: &Path) {
    let (r, t) = (del_programa.join(DONDE), carpeta.to_string_lossy());
    if std::fs::read_to_string(&r).is_ok_and(|v| v == *t) {
        return;
    }
    let _ = std::fs::write(r, t.as_bytes());
}

/// Los colores de los proyectos nuevos, en orden: el primero que no use otro.
pub const COLORES: [&str; 10] = [
    "#3F8A4A", "#E4572E", "#6A4FB3", "#E7B53C", "#2C5FB7", "#B5466F", "#7FA23A", "#9A4E2A",
    "#1F8A85", "#8A4FBF",
];
/// Lo mas largo que puede ser un titulo o una nota, en letras.
const LARGO: usize = 300;
const LARGO_NOTA: usize = 4000;
/// Los dias de avance que se guardan por proyecto.
const AVANCES: i64 = 40;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agenda {
    pub proyectos: Vec<Proyecto>,
    pub tareas: Vec<Tarea>,
    pub notas: Vec<Nota>,
    /// Por el lunes de cada semana.
    pub entreno: BTreeMap<String, Semana>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Estado {
    /// En el tablero
    #[default]
    Activo,
    /// En el tablero, esperando a alguien
    Esperando,
    /// Fuera del tablero: sus tareas no aparecen en "Hoy" ni en "Para hacer"
    Pausa,
    Terminado,
}

impl Estado {
    pub fn entender(s: &str) -> Option<Estado> {
        Some(match s.trim().to_lowercase().as_str() {
            "activo" | "en marcha" => Estado::Activo,
            "esperando" => Estado::Esperando,
            "pausa" | "en pausa" => Estado::Pausa,
            "terminado" | "listo" => Estado::Terminado,
            _ => return None,
        })
    }

    pub fn decir(self) -> &'static str {
        match self {
            Estado::Activo => "en marcha",
            Estado::Esperando => "esperando",
            Estado::Pausa => "en pausa",
            Estado::Terminado => "terminado",
        }
    }

    pub fn en_tablero(self) -> bool {
        matches!(self, Estado::Activo | Estado::Esperando)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proyecto {
    pub id: String,
    pub nombre: String,
    pub nota: String,
    pub color: String,
    pub estado: Estado,
    /// El lugar en el tablero: el menor va primero
    pub pos: f64,
    pub creado: String,
    pub tocado: String,
    /// Los dias en que hubo avance (una tarea tildada o "Hoy avance")
    pub dias: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tarea {
    pub id: String,
    pub titulo: String,
    /// El id del proyecto; vacio = sin proyecto
    pub proyecto: String,
    pub fecha: Option<String>,
    pub hora: Option<String>,
    /// Espera a otra persona
    pub esperando: bool,
    pub hecha: bool,
    pub creada: String,
    pub hecha_el: Option<String>,
    /// Cada cuantos dias vuelve; 0 = una vez
    pub repetir: u32,
    /// La prioridad dentro de su proyecto, si se la ordeno a mano: el menor va primero
    pub orden: Option<f64>,
    pub en_curso: bool,
    pub jira: Option<Jira>,
}

/// Una historia de Jira que se refleja en la agenda.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Jira {
    pub clave: String,
    pub url: String,
    /// La categoria del estado en Jira: "new", "indeterminate" o "done"
    pub categoria: String,
    /// Se tildo o destildo aca y a Jira no se le dijo (CAE-174). Se manda solo si asi se eligio
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub por_decir: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Nota {
    pub id: String,
    pub texto: String,
    /// Cuando se anoto, en milisegundos desde 1970
    pub en: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Semana {
    pub lun: bool,
    pub mie: bool,
    pub vie: bool,
}

// ---------- fechas ----------

/// Dias desde el 1/1/1970 (el calendario civil de Howard Hinnant).
pub fn dia_civil(a: i64, m: i64, d: i64) -> i64 {
    let a = if m <= 2 { a - 1 } else { a };
    let era = a.div_euclid(400);
    let ae = a - era * 400;
    let dm = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let de = ae * 365 + ae / 4 - ae / 100 + dm;
    era * 146097 + de - 719468
}

pub fn civil(dia: i64) -> (i64, i64, i64) {
    let z = dia + 719468;
    let era = z.div_euclid(146097);
    let de = z - era * 146097;
    let ae = (de - de / 1460 + de / 36524 - de / 146096) / 365;
    let da = de - (365 * ae + ae / 4 - ae / 100);
    let mp = (5 * da + 2) / 153;
    let d = da - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (ae + era * 400 + i64::from(m <= 2), m, d)
}

/// "2026-12-21" -> dias desde 1970. Solo fechas que existen.
pub fn dia_de(f: &str) -> Option<i64> {
    let mut p = f.trim().splitn(3, '-');
    let (a, m, d) = (p.next()?, p.next()?, p.next()?);
    if a.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (a, m, d) = (a.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let dia = dia_civil(a, m, d);
    (civil(dia) == (a, m, d)).then_some(dia)
}

pub fn fecha(dia: i64) -> String {
    let (a, m, d) = civil(dia);
    format!("{a:04}-{m:02}-{d:02}")
}

pub fn sumar(f: &str, n: i64) -> String {
    dia_de(f).map_or_else(|| f.to_string(), |d| fecha(d + n))
}

/// 0 = lunes ... 6 = domingo.
pub fn de_la_semana(f: &str) -> i64 {
    dia_de(f).map_or(0, |d| (d + 3).rem_euclid(7))
}

pub fn lunes_de(f: &str) -> String {
    sumar(f, -de_la_semana(f))
}

pub fn hora_valida(h: &str) -> bool {
    let b = h.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && h[..2].parse::<u8>().is_ok_and(|x| x < 24)
        && h[3..].parse::<u8>().is_ok_and(|x| x < 60)
}

/// Lo que se le dice a quien lee: "today · 18:30", "tomorrow", "from yesterday", "from Tuesday", "Mon, Dec 28".
pub fn decir_fecha(f: &str, hora: Option<&str>, hoy: &str) -> String {
    let (Some(d), Some(h)) = (dia_de(f), dia_de(hoy)) else {
        return f.to_string();
    };
    let (_, m, dd) = civil(d);
    let semana = DIAS[(d + 3).rem_euclid(7) as usize];
    let fecha_corta = frase(
        "{0}, {1} {2}",
        &[&corto(semana), &corto(MESES[m as usize - 1]), &dd],
    );
    let semana = tr(semana);
    let mut s = match d - h {
        0 => tr("today").to_string(),
        1 => tr("tomorrow").to_string(),
        -1 => tr("from yesterday").to_string(),
        -6..=-2 => frase("from {}", &[&semana]),
        n if n < 0 => frase("from {}", &[&fecha_corta]),
        2..=6 => frase("on {} {}", &[&semana, &dd]),
        _ => fecha_corta,
    };
    if let Some(h) = hora {
        s = format!("{s} · {h}");
    }
    s
}

/// Una fecha escrita a mano: "hoy", "mañana", "pasado mañana", un dia de la semana ("vie", "jueves": el proximo),
/// "28/12" (este año, o el que viene si ya paso), "28/12/2027", "2027-01-04" o "en 3 dias". Tambien en ingles.
/// Vacio = sin fecha.
pub fn entender_fecha(s: &str, hoy: &str) -> Result<Option<String>, String> {
    const DIAS: [[&str; 2]; 7] = [
        ["lun", "mon"],
        ["mar", "tue"],
        ["mie", "wed"],
        ["jue", "thu"],
        ["vie", "fri"],
        ["sab", "sat"],
        ["dom", "sun"],
    ];
    let t: String = s
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect();
    let t = t.trim_start_matches("el ").trim_start_matches("on ").trim();
    let no = || {
        Err(frase(
            "I don't get the date {}. Try tomorrow, fri, 28/12 or 2027-01-04.",
            &[&s.trim()],
        ))
    };
    if t.is_empty() || t == "sin fecha" || t == "no date" {
        return Ok(None);
    }
    let Some(h) = dia_de(hoy) else { return no() };
    let en = |n: i64| Ok(Some(fecha(h + n)));
    match t {
        "hoy" | "today" => return en(0),
        "manana" | "tomorrow" => return en(1),
        "pasado manana" | "pasado" | "day after tomorrow" => return en(2),
        _ => {}
    }
    if let Some(i) = DIAS.iter().position(|d| d.iter().any(|d| t.starts_with(d))) {
        let hoy_es = (h + 3).rem_euclid(7);
        let falta = (i as i64 - hoy_es).rem_euclid(7);
        return en(if falta == 0 { 7 } else { falta });
    }
    if let Some(r) = t.strip_prefix("en ").or_else(|| t.strip_prefix("in ")) {
        let mut p = r.split_whitespace();
        let n: i64 = match p.next().and_then(|n| n.parse().ok()) {
            Some(n) if (0..=3660).contains(&n) => n,
            _ => return no(),
        };
        return match p.next().unwrap_or("dias") {
            u if u.starts_with("dia") || u.starts_with("day") => en(n),
            u if u.starts_with("semana") || u.starts_with("week") => en(7 * n),
            _ => no(),
        };
    }
    if dia_de(t).is_some() {
        return Ok(Some(t.to_string()));
    }
    let partes: Vec<&str> = t.split(['/', '-', '.']).collect();
    let num = |x: &str| x.parse::<i64>().ok();
    let (a, _, _) = civil(h);
    let (d, m, anio) = match partes.as_slice() {
        [d, m] => (num(d), num(m), None),
        [d, m, y] => (
            num(d),
            num(m),
            num(y).map(|y| if y < 100 { 2000 + y } else { y }),
        ),
        _ => return no(),
    };
    let (Some(d), Some(m)) = (d, m) else {
        return no();
    };
    let armar = |y: i64| dia_de(&format!("{y:04}-{m:02}-{d:02}"));
    match anio {
        Some(y) => armar(y).map_or_else(no, |x| Ok(Some(fecha(x)))),
        // Sin año: la proxima vez que llega esa fecha
        None => match armar(a) {
            Some(x) if x >= h => Ok(Some(fecha(x))),
            _ => armar(a + 1).map_or_else(no, |x| Ok(Some(fecha(x)))),
        },
    }
}

/// Una hora escrita a mano: "18:30", "18.30", "18", "18 hs", "9:5", "6pm". Vacio = sin hora.
pub fn entender_hora(s: &str) -> Result<Option<String>, String> {
    let t = s.trim().to_lowercase();
    let (t, sumar) = match (t.strip_suffix("am"), t.strip_suffix("pm")) {
        (Some(t), _) => (t.trim().to_string(), Some(0)),
        (_, Some(t)) => (t.trim().to_string(), Some(12)),
        _ => (t, None),
    };
    let t = t
        .trim_end_matches("hs")
        .trim_end_matches('h')
        .trim_end_matches(" ")
        .trim();
    if t.is_empty() {
        return Ok(None);
    }
    let mut p = t.splitn(2, [':', '.']);
    let h = p.next().and_then(|x| x.trim().parse::<u8>().ok());
    let m = match p.next() {
        Some(x) => x.trim().parse::<u8>().ok(),
        None => Some(0),
    };
    // 12am es la medianoche y 12pm el mediodia
    let h = match (h, sumar) {
        (Some(h), Some(mas)) => (1..=12).contains(&h).then(|| h % 12 + mas),
        (h, _) => h,
    };
    match (h, m) {
        (Some(h), Some(m)) if h < 24 && m < 60 => Ok(Some(format!("{h:02}:{m:02}"))),
        _ => Err(frase(
            "I don't get the time {}. It goes like 18:30.",
            &[&s.trim()],
        )),
    }
}

pub fn decir_repetir(n: u32) -> String {
    match n {
        1 => tr("every day").into(),
        7 => tr("every week").into(),
        14 => tr("every 2 weeks").into(),
        30 => tr("every month").into(),
        n if n % 7 == 0 => frase("every {} weeks", &[&(n / 7)]),
        n => frase("every {} days", &[&n]),
    }
}

// ---------- el archivo ----------

pub fn ruta(carpeta: &Path) -> PathBuf {
    carpeta.join(ARCHIVO)
}

/// Sin archivo, la agenda vacia. Si no se entiende, es un error: nunca se lo pisa.
pub fn leer(ruta: &Path) -> Result<Agenda, String> {
    match std::fs::read(ruta) {
        Ok(b) => serde_json::from_slice(&b)
            .map_err(|e| frase("Can't make sense of {}: {}", &[&ruta.display(), &e])),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Agenda::default()),
        Err(e) => Err(frase("Couldn't read {}: {}", &[&ruta.display(), &e])),
    }
}

/// Mientras existe, nadie mas cambia la agenda. Uno olvidado (por un corte) vence solo.
struct Candado(PathBuf);

impl Candado {
    fn tomar(ruta: &Path) -> Result<Candado, String> {
        let candado = ruta.with_extension("candado");
        for _ in 0..250 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candado)
            {
                Ok(_) => return Ok(Candado(candado)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let viejo = std::fs::metadata(&candado)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|m| m.elapsed().ok())
                        .is_some_and(|t| t > Duration::from_secs(10));
                    if viejo {
                        let _ = std::fs::remove_file(&candado);
                    } else {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                Err(e) => return Err(frase("Couldn't open the agenda: {}", &[&e])),
            }
        }
        Err(tr("The agenda is busy. Try again in a moment.").into())
    }
}

impl Drop for Candado {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Escribe al lado y despues cambia el nombre: si se corta en el medio, queda la de antes. Una vez por dia guarda
/// tambien una copia de como estaba, por si un cambio sale mal.
fn guardar(ruta: &Path, a: &Agenda) -> Result<(), String> {
    let respaldo = ruta.with_extension("respaldo");
    let viejo = std::fs::metadata(&respaldo)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_none_or(|t| t > Duration::from_secs(20 * 3600));
    if viejo && ruta.exists() {
        let _ = std::fs::copy(ruta, &respaldo);
    }
    let nuevo = ruta.with_extension("nuevo");
    let b = serde_json::to_vec_pretty(a).map_err(|e| e.to_string())?;
    std::fs::write(&nuevo, b)
        .and_then(|_| std::fs::rename(&nuevo, ruta))
        .map_err(|e| frase("Couldn't save the agenda: {}", &[&e]))
}

/// Lee la agenda con el candado puesto, la cambia y la guarda. Si `f` falla, no se guarda nada.
pub fn cambiar<T>(
    ruta: &Path,
    f: impl FnOnce(&mut Agenda) -> Result<T, String>,
) -> Result<T, String> {
    let _candado = Candado::tomar(ruta)?;
    let mut a = leer(ruta)?;
    let r = f(&mut a)?;
    guardar(ruta, &a)?;
    Ok(r)
}

// ---------- los cambios ----------

/// Una tarea para anotar. `proyecto` es el id (vacio = sin proyecto).
#[derive(Default)]
pub struct Nueva {
    pub titulo: String,
    pub proyecto: String,
    pub fecha: Option<String>,
    pub hora: Option<String>,
    pub esperando: bool,
    pub repetir: u32,
}

/// Lo que cambia de una tarea; None = queda como esta. En fecha y hora, Some(None) la quita.
#[derive(Default)]
pub struct Cambios {
    pub titulo: Option<String>,
    pub proyecto: Option<String>,
    pub fecha: Option<Option<String>>,
    pub hora: Option<Option<String>>,
    pub esperando: Option<bool>,
    pub repetir: Option<u32>,
    pub en_curso: Option<bool>,
}

#[derive(Default)]
pub struct CambiosProyecto {
    pub nombre: Option<String>,
    pub nota: Option<String>,
    pub color: Option<String>,
    pub estado: Option<Estado>,
}

fn recortar(s: &str, largo: usize) -> String {
    s.trim().chars().take(largo).collect()
}

fn revisar(fecha: &Option<String>, hora: &Option<String>) -> Result<(), String> {
    if let Some(f) = fecha.as_deref().filter(|f| dia_de(f).is_none()) {
        return Err(frase(
            "The date {} does not exist: it goes like YYYY-MM-DD.",
            &[&f],
        ));
    }
    if let Some(h) = hora.as_deref().filter(|h| !hora_valida(h)) {
        return Err(frase(
            "The time {} is not clear: it goes like HH:MM.",
            &[&h],
        ));
    }
    Ok(())
}

/// Sin fecha, lo que se repite arranca dentro de un ciclo, y lo que tiene hora es para hoy.
fn completar(fecha: &mut Option<String>, hora: &Option<String>, repetir: u32, hoy: &str) {
    if fecha.is_none() && repetir > 0 {
        *fecha = Some(sumar(hoy, repetir.into()));
    }
    if fecha.is_none() && hora.is_some() {
        *fecha = Some(hoy.to_string());
    }
}

fn sin_vacio(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

impl Agenda {
    /// Un id corto que no tiene nadie: la letra y el momento, en base 36.
    pub fn nuevo_id(&self, letra: char) -> String {
        let mut n = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros());
        loop {
            let mut s = String::new();
            let mut x = n;
            while x > 0 {
                let c = (x % 36) as u32;
                s.insert(0, char::from_digit(c, 36).unwrap_or('0'));
                x /= 36;
            }
            let id = format!("{letra}{}", &s[s.len().saturating_sub(7)..]);
            let usado = self.tareas.iter().any(|t| t.id == id)
                || self.proyectos.iter().any(|p| p.id == id)
                || self.notas.iter().any(|t| t.id == id);
            if !usado {
                return id;
            }
            n += 1;
        }
    }

    /// Un proyecto por su id o su nombre (entero, o una parte que no tenga otro).
    pub fn proyecto(&self, quien: &str) -> Result<&Proyecto, String> {
        let q = quien.trim().to_lowercase();
        if let Some(p) = self.proyectos.iter().find(|p| p.id.to_lowercase() == q) {
            return Ok(p);
        }
        if let Some(p) = self.proyectos.iter().find(|p| p.nombre.to_lowercase() == q) {
            return Ok(p);
        }
        let v: Vec<_> = self
            .proyectos
            .iter()
            .filter(|p| !q.is_empty() && p.nombre.to_lowercase().contains(&q))
            .collect();
        match v.as_slice() {
            [p] => Ok(p),
            [] => Err(frase(
                "There is no project {}. There are: {}.",
                &[
                    &quien,
                    &self
                        .proyectos
                        .iter()
                        .map(|p| p.nombre.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ],
            )),
            v => Err(frase(
                "{} could be {}. Which one?",
                &[
                    &quien,
                    &v.iter()
                        .map(|p| p.nombre.as_str())
                        .collect::<Vec<_>>()
                        .join(tr(" or ")),
                ],
            )),
        }
    }

    pub fn nombre_de(&self, proyecto: &str) -> Option<&str> {
        self.proyectos
            .iter()
            .find(|p| p.id == proyecto)
            .map(|p| p.nombre.as_str())
    }

    pub fn tarea(&self, id: &str) -> Result<&Tarea, String> {
        self.tareas
            .iter()
            .find(|t| t.id == id.trim())
            .ok_or_else(|| frase("There is no task with id {}.", &[&id]))
    }

    fn tarea_mut(&mut self, id: &str) -> Result<&mut Tarea, String> {
        self.tareas
            .iter_mut()
            .find(|t| t.id == id.trim())
            .ok_or_else(|| frase("There is no task with id {}.", &[&id]))
    }

    fn proyecto_mut(&mut self, id: &str) -> Option<&mut Proyecto> {
        self.proyectos.iter_mut().find(|p| p.id == id)
    }

    pub fn anotar(&mut self, n: Nueva, hoy: &str) -> Result<String, String> {
        let titulo = recortar(&n.titulo, LARGO);
        if titulo.is_empty() {
            return Err(tr("The task has no text.").into());
        }
        let (mut fecha, hora) = (sin_vacio(n.fecha), sin_vacio(n.hora));
        revisar(&fecha, &hora)?;
        completar(&mut fecha, &hora, n.repetir, hoy);
        let id = self.nuevo_id('t');
        self.tareas.push(Tarea {
            id: id.clone(),
            titulo,
            proyecto: n.proyecto.clone(),
            fecha,
            hora,
            esperando: n.esperando,
            creada: hoy.to_string(),
            repetir: n.repetir,
            ..Tarea::default()
        });
        self.tocar(&n.proyecto, hoy);
        Ok(id)
    }

    pub fn editar(&mut self, id: &str, c: Cambios, hoy: &str) -> Result<(), String> {
        let mut t = self.tarea(id)?.clone();
        if let Some(x) = c.titulo {
            t.titulo = recortar(&x, LARGO);
            if t.titulo.is_empty() {
                return Err(tr("The task can't be left without text.").into());
            }
        }
        if let Some(x) = c.proyecto {
            t.proyecto = x;
        }
        if let Some(x) = c.fecha {
            t.fecha = sin_vacio(x);
            if t.fecha.is_none() {
                t.hora = None;
            }
        }
        if let Some(x) = c.hora {
            t.hora = sin_vacio(x);
        }
        if let Some(x) = c.esperando {
            t.esperando = x;
        }
        if let Some(x) = c.repetir {
            t.repetir = x;
        }
        if let Some(x) = c.en_curso {
            t.en_curso = x;
        }
        revisar(&t.fecha, &t.hora)?;
        completar(&mut t.fecha, &t.hora, t.repetir, hoy);
        let proyecto = t.proyecto.clone();
        *self.tarea_mut(id)? = t;
        self.tocar(&proyecto, hoy);
        Ok(())
    }

    /// Marca o desmarca una tarea. Si se repite, al marcarla aparece la proxima; devuelve su fecha.
    pub fn tildar(&mut self, id: &str, hecha: bool, hoy: &str) -> Result<Option<String>, String> {
        let t = self.tarea_mut(id)?;
        if t.hecha == hecha {
            return Ok(None);
        }
        t.hecha = hecha;
        t.hecha_el = hecha.then(|| hoy.to_string());
        if let Some(j) = &mut t.jira {
            j.por_decir = true;
        }
        if !hecha {
            return Ok(None);
        }
        let t = t.clone();
        let mut proxima = None;
        if t.repetir > 0 {
            let f = sumar(hoy, t.repetir.into());
            proxima = Some(f.clone());
            let id = self.nuevo_id('t');
            self.tareas.push(Tarea {
                id,
                titulo: t.titulo.clone(),
                proyecto: t.proyecto.clone(),
                fecha: Some(f),
                hora: t.hora.clone(),
                creada: hoy.to_string(),
                repetir: t.repetir,
                orden: t.orden,
                ..Tarea::default()
            });
        }
        self.avance(&t.proyecto, hoy);
        Ok(proxima)
    }

    pub fn borrar_tarea(&mut self, id: &str) -> Result<Tarea, String> {
        let i = self
            .tareas
            .iter()
            .position(|t| t.id == id.trim())
            .ok_or_else(|| frase("There is no task with id {}.", &[&id]))?;
        Ok(self.tareas.remove(i))
    }

    /// Las tareas en ese orden pasan a ser lo primero de su proyecto (las que no se nombran quedan despues).
    pub fn ordenar_tareas(&mut self, ids: &[String]) -> Result<(), String> {
        for id in ids {
            self.tarea(id)?;
        }
        let min = self
            .tareas
            .iter()
            .filter(|t| !ids.contains(&t.id))
            .map(prioridad)
            .fold(0.0, f64::min);
        for (i, id) in ids.iter().enumerate() {
            self.tarea_mut(id)?.orden = Some(min - 1000.0 * (ids.len() - i) as f64);
        }
        Ok(())
    }

    fn tocar(&mut self, proyecto: &str, hoy: &str) {
        if let Some(p) = self.proyecto_mut(proyecto) {
            p.tocado = hoy.to_string();
        }
    }

    /// Un dia con avance en el proyecto: se guardan los ultimos 40.
    pub fn avance(&mut self, proyecto: &str, hoy: &str) {
        let desde = sumar(hoy, -AVANCES);
        if let Some(p) = self.proyecto_mut(proyecto) {
            p.tocado = hoy.to_string();
            p.dias.push(hoy.to_string());
            p.dias.retain(|d| *d >= desde);
            p.dias.sort();
            p.dias.dedup();
        }
    }

    pub fn crear_proyecto(
        &mut self,
        nombre: &str,
        nota: &str,
        hoy: &str,
    ) -> Result<String, String> {
        let nombre = recortar(nombre, 80);
        if nombre.is_empty() {
            return Err(tr("The project has no name.").into());
        }
        if self
            .proyectos
            .iter()
            .any(|p| p.nombre.eq_ignore_ascii_case(&nombre))
        {
            return Err(frase("There is already a project {}.", &[&nombre]));
        }
        let usados: Vec<_> = self.proyectos.iter().map(|p| p.color.as_str()).collect();
        let color = COLORES
            .iter()
            .find(|c| !usados.contains(c))
            .unwrap_or(&COLORES[self.proyectos.len() % COLORES.len()]);
        let pos = self.proyectos.iter().map(|p| p.pos).fold(0.0, f64::max) + 1000.0;
        let id = self.nuevo_id('p');
        self.proyectos.push(Proyecto {
            id: id.clone(),
            nombre,
            nota: recortar(nota, LARGO),
            color: color.to_string(),
            pos,
            creado: hoy.to_string(),
            tocado: hoy.to_string(),
            ..Proyecto::default()
        });
        Ok(id)
    }

    pub fn editar_proyecto(&mut self, id: &str, c: CambiosProyecto) -> Result<(), String> {
        if let Some(n) = &c.nombre {
            let n = recortar(n, 80);
            let otro = self
                .proyectos
                .iter()
                .any(|p| p.id != id && p.nombre.eq_ignore_ascii_case(&n));
            if n.is_empty() || otro {
                return Err(frase("The name {} won't do: it is empty or taken.", &[&n]));
            }
        }
        if let Some(c) = &c.color {
            let b = c.as_bytes();
            if b.len() != 7 || b[0] != b'#' || !c[1..].chars().all(|x| x.is_ascii_hexdigit()) {
                return Err(frase("The color {} goes like #RRGGBB.", &[&c]));
            }
        }
        let p = self
            .proyecto_mut(id)
            .ok_or_else(|| frase("There is no project with id {}.", &[&id]))?;
        if let Some(n) = c.nombre {
            p.nombre = recortar(&n, 80);
        }
        if let Some(n) = c.nota {
            p.nota = recortar(&n, LARGO);
        }
        if let Some(n) = c.color {
            p.color = n.to_uppercase();
        }
        if let Some(e) = c.estado {
            p.estado = e;
        }
        Ok(())
    }

    /// Los proyectos en ese orden pasan a ser los primeros del tablero.
    pub fn ordenar_proyectos(&mut self, ids: &[String]) -> Result<(), String> {
        for id in ids {
            if !self.proyectos.iter().any(|p| p.id == *id) {
                return Err(frase("There is no project with id {}.", &[&id]));
            }
        }
        let min = self
            .proyectos
            .iter()
            .filter(|p| !ids.contains(&p.id))
            .map(|p| p.pos)
            .fold(0.0, f64::min);
        for (i, id) in ids.iter().enumerate() {
            if let Some(p) = self.proyecto_mut(id) {
                p.pos = min - 1000.0 * (ids.len() - i) as f64;
            }
        }
        Ok(())
    }

    /// Borra el proyecto y sus tareas; devuelve cuantas tareas se fueron.
    pub fn borrar_proyecto(&mut self, id: &str) -> Result<usize, String> {
        let antes = self.proyectos.len();
        self.proyectos.retain(|p| p.id != id);
        if self.proyectos.len() == antes {
            return Err(frase("There is no project with id {}.", &[&id]));
        }
        let n = self.tareas.len();
        self.tareas.retain(|t| t.proyecto != id);
        Ok(n - self.tareas.len())
    }

    pub fn anotar_nota(&mut self, texto: &str, en: i64) -> Result<String, String> {
        let texto = recortar(texto, LARGO_NOTA);
        if texto.is_empty() {
            return Err(tr("The note has no text.").into());
        }
        let id = self.nuevo_id('n');
        self.notas.push(Nota {
            id: id.clone(),
            texto,
            en,
        });
        Ok(id)
    }

    pub fn borrar_nota(&mut self, id: &str) -> Result<Nota, String> {
        let i = self
            .notas
            .iter()
            .position(|n| n.id == id.trim())
            .ok_or_else(|| frase("There is no note with id {}.", &[&id]))?;
        Ok(self.notas.remove(i))
    }

    /// `dia`: "lun", "mie" o "vie", de la semana de hoy.
    pub fn marcar_entreno(&mut self, dia: &str, hecho: bool, hoy: &str) -> Result<(), String> {
        let s = self.entreno.entry(lunes_de(hoy)).or_default();
        match dia {
            "lun" => s.lun = hecho,
            "mie" => s.mie = hecho,
            "vie" => s.vie = hecho,
            _ => return Err(tr("Workouts are on Monday, Wednesday and Friday.").into()),
        }
        Ok(())
    }

    // ---------- lo que se muestra ----------

    pub fn en_tablero(&self) -> Vec<&Proyecto> {
        let mut v: Vec<_> = self
            .proyectos
            .iter()
            .filter(|p| p.estado.en_tablero())
            .collect();
        v.sort_by(|a, b| {
            a.pos
                .total_cmp(&b.pos)
                .then_with(|| a.nombre.cmp(&b.nombre))
        });
        v
    }

    /// Lo de un proyecto en pausa o terminado no aparece en "Hoy" ni en "Para hacer".
    pub fn a_la_vista(&self, t: &Tarea) -> bool {
        self.proyectos
            .iter()
            .find(|p| p.id == t.proyecto)
            .is_none_or(|p| p.estado.en_tablero())
    }

    fn abiertas(&self) -> impl Iterator<Item = &Tarea> {
        self.tareas
            .iter()
            .filter(|t| !t.hecha && self.a_la_vista(t))
    }

    /// Lo de hoy, y lo de dias anteriores que sigue sin hacer: lo de hoy primero y por hora.
    pub fn de_hoy(&self, hoy: &str) -> Vec<&Tarea> {
        let mut v: Vec<_> = self
            .abiertas()
            .filter(|t| t.fecha.as_deref().is_some_and(|f| f <= hoy))
            .collect();
        let es_hoy = |t: &Tarea| t.fecha.as_deref() == Some(hoy);
        v.sort_by(|a, b| {
            es_hoy(b).cmp(&es_hoy(a)).then_with(|| {
                if es_hoy(a) {
                    a.hora
                        .as_deref()
                        .unwrap_or("99")
                        .cmp(b.hora.as_deref().unwrap_or("99"))
                } else {
                    b.fecha.cmp(&a.fecha)
                }
                .then_with(|| por_prioridad(a, b))
            })
        });
        v
    }

    /// Lo que tiene fecha en los proximos dias, sin hoy.
    pub fn proximos(&self, hoy: &str, dias: i64) -> Vec<&Tarea> {
        let hasta = sumar(hoy, dias);
        let mut v: Vec<_> = self
            .abiertas()
            .filter(|t| {
                t.fecha
                    .as_deref()
                    .is_some_and(|f| f > hoy && f <= hasta.as_str())
            })
            .collect();
        v.sort_by(|a, b| por_fecha(a, b));
        v
    }

    /// Lo que no tiene fecha ni espera a nadie, variado: una de cada proyecto (en el orden del tablero), despues
    /// otra vuelta, y asi.
    pub fn para_hacer(&self) -> Vec<&Tarea> {
        let mut orden: Vec<&str> = self.en_tablero().iter().map(|p| p.id.as_str()).collect();
        orden.push("");
        let mut grupos: Vec<Vec<&Tarea>> = vec![Vec::new(); orden.len()];
        for t in self
            .abiertas()
            .filter(|t| t.fecha.is_none() && !t.esperando)
        {
            let i = orden
                .iter()
                .position(|p| *p == t.proyecto)
                .unwrap_or(orden.len() - 1);
            grupos[i].push(t);
        }
        for g in &mut grupos {
            g.sort_by(|a, b| por_prioridad(a, b));
        }
        let largo = grupos.iter().map(Vec::len).max().unwrap_or(0);
        (0..largo)
            .flat_map(|i| grupos.iter().filter_map(move |g| g.get(i).copied()))
            .collect()
    }

    pub fn esperando(&self) -> Vec<&Tarea> {
        let mut v: Vec<_> = self
            .abiertas()
            .filter(|t| t.esperando && t.fecha.is_none())
            .collect();
        v.sort_by(|a, b| por_prioridad(a, b));
        v
    }

    /// Lo tildado en los ultimos dias, lo mas nuevo primero.
    pub fn terminadas(&self, hoy: &str, dias: i64) -> Vec<&Tarea> {
        let desde = sumar(hoy, 1 - dias);
        let mut v: Vec<_> = self
            .tareas
            .iter()
            .filter(|t| t.hecha && t.hecha_el.as_deref().is_some_and(|d| d >= desde.as_str()))
            .collect();
        v.sort_by(|a, b| {
            b.hecha_el
                .cmp(&a.hecha_el)
                .then_with(|| a.titulo.cmp(&b.titulo))
        });
        v
    }

    /// Las de un proyecto, sin hacer: lo vencido primero, despues lo que no tiene fecha (por prioridad) y al final
    /// lo que viene.
    pub fn del_proyecto(&self, proyecto: &str, hoy: &str) -> Vec<&Tarea> {
        let grupo = |t: &Tarea| match t.fecha.as_deref() {
            Some(f) if f <= hoy => 0,
            None => 1,
            Some(_) => 2,
        };
        let mut v: Vec<_> = self
            .tareas
            .iter()
            .filter(|t| t.proyecto == proyecto && !t.hecha)
            .collect();
        v.sort_by(|a, b| {
            grupo(a).cmp(&grupo(b)).then_with(|| {
                if grupo(a) == 1 {
                    por_prioridad(a, b)
                } else {
                    por_fecha(a, b)
                }
            })
        });
        v
    }

    /// Cada dia del rango con lo que tiene: lo anotado (hecho o no) y las proximas vueltas de lo que se repite
    /// (`true`: es una vuelta prevista, todavia no existe).
    pub fn calendario(&self, desde: &str, hasta: &str) -> Vec<(String, &Tarea, bool)> {
        let mut v = Vec::new();
        for t in &self.tareas {
            let dia = if t.hecha { &t.hecha_el } else { &t.fecha };
            if let Some(d) = dia.as_deref().filter(|d| *d >= desde && *d <= hasta) {
                v.push((d.to_string(), t, false));
            }
            if let (false, Some(f), true) = (t.hecha, t.fecha.as_deref(), t.repetir > 0) {
                let mut n = f.to_string();
                for _ in 0..400 {
                    n = sumar(&n, t.repetir.into());
                    if n.as_str() > hasta {
                        break;
                    }
                    if n.as_str() >= desde {
                        v.push((n.clone(), t, true));
                    }
                }
            }
        }
        v.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.2.cmp(&b.2))
                .then(a.1.hecha.cmp(&b.1.hecha))
                .then_with(|| por_fecha(a.1, b.1))
        });
        v
    }

    /// Los dias con avance de las ultimas dos semanas: los anotados y los de las tareas tildadas.
    pub fn dias_de_avance(&self, p: &Proyecto, hoy: &str) -> usize {
        let desde = sumar(hoy, -13);
        let mut dias: Vec<&str> = p
            .dias
            .iter()
            .map(String::as_str)
            .filter(|d| *d >= desde.as_str())
            .collect();
        dias.extend(
            self.tareas
                .iter()
                .filter(|t| t.proyecto == p.id && t.hecha)
                .filter_map(|t| t.hecha_el.as_deref())
                .filter(|d| *d >= desde.as_str()),
        );
        dias.sort();
        dias.dedup();
        dias.len()
    }

    pub fn entreno_de(&self, hoy: &str) -> Semana {
        self.entreno
            .get(&lunes_de(hoy))
            .copied()
            .unwrap_or_default()
    }
}

/// La prioridad dentro del proyecto: la que se le dio a mano; si no, lo que esta en curso y lo mas viejo primero.
fn prioridad(t: &Tarea) -> f64 {
    t.orden.unwrap_or_else(|| {
        let dia = dia_de(&t.creada).unwrap_or(0) as f64;
        if t.en_curso {
            dia
        } else {
            500_000.0 + dia
        }
    })
}

fn numero_jira(t: &Tarea) -> u64 {
    t.jira
        .as_ref()
        .and_then(|j| j.clave.rsplit('-').next()?.parse().ok())
        .unwrap_or(0)
}

fn por_prioridad(a: &Tarea, b: &Tarea) -> std::cmp::Ordering {
    prioridad(a)
        .total_cmp(&prioridad(b))
        .then(numero_jira(a).cmp(&numero_jira(b)))
        .then_with(|| a.titulo.cmp(&b.titulo))
}

fn por_fecha(a: &Tarea, b: &Tarea) -> std::cmp::Ordering {
    let f = |t: &Tarea| t.fecha.clone().unwrap_or_else(|| "9999".into());
    let h = |t: &Tarea| t.hora.clone().unwrap_or_else(|| "99".into());
    f(a).cmp(&f(b))
        .then_with(|| h(a).cmp(&h(b)))
        .then_with(|| a.creada.cmp(&b.creada))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOY: &str = "2026-12-21";

    fn nueva(titulo: &str) -> Nueva {
        Nueva {
            titulo: titulo.into(),
            ..Nueva::default()
        }
    }

    #[test]
    fn fechas() {
        assert_eq!(dia_de("1970-01-01"), Some(0));
        assert_eq!(fecha(dia_de("2024-02-29").unwrap()), "2024-02-29");
        assert_eq!(dia_de("2026-02-29"), None);
        assert_eq!(dia_de("2026-1-5"), None);
        assert_eq!(sumar("2026-12-31", 1), "2027-01-01");
        assert_eq!(de_la_semana(HOY), 0); // lunes
        assert_eq!(lunes_de("2026-12-27"), HOY);
        assert!(hora_valida("09:05") && !hora_valida("24:00") && !hora_valida("9:05"));
        assert_eq!(decir_fecha(HOY, Some("18:30"), HOY), "today · 18:30");
        assert_eq!(decir_fecha("2026-12-22", None, HOY), "tomorrow");
        assert_eq!(decir_fecha("2026-12-16", None, HOY), "from Wednesday");
        assert_eq!(decir_fecha("2027-01-04", None, HOY), "Mon, Jan 4");
    }

    #[test]
    fn fechas_a_mano() {
        let f = |s: &str| entender_fecha(s, HOY).unwrap();
        assert_eq!(f(""), None);
        assert_eq!(f("Mañana").as_deref(), Some("2026-12-22"));
        assert_eq!(f("vie").as_deref(), Some("2026-12-25"));
        assert_eq!(f("el lunes").as_deref(), Some("2026-12-28")); // hoy es lunes: el que viene
        assert_eq!(f("Miércoles").as_deref(), Some("2026-12-23"));
        assert_eq!(f("28/12").as_deref(), Some("2026-12-28"));
        assert_eq!(f("3/1").as_deref(), Some("2027-01-03"));
        assert_eq!(f("4/1/27").as_deref(), Some("2027-01-04"));
        assert_eq!(f("2027-02-01").as_deref(), Some("2027-02-01"));
        assert_eq!(f("en 2 semanas").as_deref(), Some("2027-01-04"));
        assert_eq!(f("tomorrow").as_deref(), Some("2026-12-22"));
        assert_eq!(f("on Friday").as_deref(), Some("2026-12-25"));
        assert_eq!(f("in 3 days").as_deref(), Some("2026-12-24"));
        assert!(entender_fecha("31/2", HOY).is_err());
        assert!(entender_fecha("algún día", HOY).is_err());
        let h = |s: &str| entender_hora(s).unwrap();
        assert_eq!(h("18:30").as_deref(), Some("18:30"));
        assert_eq!(h("9.5").as_deref(), Some("09:05"));
        assert_eq!(h("18 hs").as_deref(), Some("18:00"));
        assert_eq!(h("6:30 pm").as_deref(), Some("18:30"));
        assert_eq!(h("12am").as_deref(), Some("00:00"));
        assert_eq!(h(" "), None);
        assert!(entender_hora("25:00").is_err());
    }

    #[test]
    fn repetir_crea_la_proxima_y_anota_avance() {
        let mut a = Agenda::default();
        let p = a.crear_proyecto("Redes", "", HOY).unwrap();
        let id = a
            .anotar(
                Nueva {
                    proyecto: p.clone(),
                    repetir: 7,
                    hora: Some("10:00".into()),
                    ..nueva("Publicar")
                },
                HOY,
            )
            .unwrap();
        // Sin fecha, arranca dentro de un ciclo
        assert_eq!(a.tarea(&id).unwrap().fecha.as_deref(), Some("2026-12-28"));
        let prox = a.tildar(&id, true, HOY).unwrap();
        assert_eq!(prox.as_deref(), Some("2026-12-28"));
        assert_eq!(a.tareas.len(), 2);
        assert_eq!(a.tareas[1].hora.as_deref(), Some("10:00"));
        assert_eq!(a.proyectos[0].dias, vec![HOY.to_string()]);
        // Tildar de nuevo no hace otra
        assert_eq!(a.tildar(&id, true, HOY).unwrap(), None);
        assert_eq!(a.tareas.len(), 2);
    }

    #[test]
    fn hoy_y_para_hacer() {
        let mut a = Agenda::default();
        let p1 = a.crear_proyecto("Uno", "", HOY).unwrap();
        let p2 = a.crear_proyecto("Dos", "", HOY).unwrap();
        let en = |p: &str, t: &str| Nueva {
            proyecto: p.into(),
            ..nueva(t)
        };
        a.anotar(en(&p1, "a1"), HOY).unwrap();
        a.anotar(en(&p1, "a2"), HOY).unwrap();
        a.anotar(en(&p2, "b1"), HOY).unwrap();
        let atrasada = Nueva {
            fecha: Some("2026-12-18".into()),
            ..nueva("vieja")
        };
        a.anotar(atrasada, HOY).unwrap();
        let tarde = Nueva {
            hora: Some("18:00".into()),
            ..nueva("tarde")
        };
        a.anotar(tarde, HOY).unwrap();
        let temprano = Nueva {
            hora: Some("09:00".into()),
            ..nueva("temprano")
        };
        a.anotar(temprano, HOY).unwrap();
        let titulos = |v: Vec<&Tarea>| v.iter().map(|t| t.titulo.clone()).collect::<Vec<_>>();
        assert_eq!(titulos(a.de_hoy(HOY)), ["temprano", "tarde", "vieja"]);
        assert_eq!(titulos(a.para_hacer()), ["a1", "b1", "a2"]);
        // Un proyecto en pausa sale de la vista
        let c = CambiosProyecto {
            estado: Some(Estado::Pausa),
            ..Default::default()
        };
        a.editar_proyecto(&p1, c).unwrap();
        assert_eq!(titulos(a.para_hacer()), ["b1"]);
    }

    #[test]
    fn ordenar_a_mano() {
        let mut a = Agenda::default();
        let x = a.anotar(nueva("x"), HOY).unwrap();
        let y = a.anotar(nueva("y"), HOY).unwrap();
        a.ordenar_tareas(std::slice::from_ref(&y)).unwrap();
        let v: Vec<_> = a.para_hacer().iter().map(|t| t.id.clone()).collect();
        assert_eq!(v, [y, x]);
    }

    #[test]
    fn editar_revisa_y_completa() {
        let mut a = Agenda::default();
        let id = a.anotar(nueva("x"), HOY).unwrap();
        let mala = Cambios {
            fecha: Some(Some("2026-13-01".into())),
            ..Default::default()
        };
        assert!(a.editar(&id, mala, HOY).is_err());
        let con_hora = Cambios {
            hora: Some(Some("20:00".into())),
            ..Default::default()
        };
        a.editar(&id, con_hora, HOY).unwrap();
        assert_eq!(a.tarea(&id).unwrap().fecha.as_deref(), Some(HOY));
        let sin_fecha = Cambios {
            fecha: Some(None),
            ..Default::default()
        };
        a.editar(&id, sin_fecha, HOY).unwrap();
        assert_eq!(a.tarea(&id).unwrap().hora, None);
    }

    #[test]
    fn proyecto_por_nombre() {
        let mut a = Agenda::default();
        a.crear_proyecto("Redes · tienda", "", HOY).unwrap();
        a.crear_proyecto("App Entrena", "", HOY).unwrap();
        a.crear_proyecto("App Compras", "", HOY).unwrap();
        assert_eq!(a.proyecto("tienda").unwrap().nombre, "Redes · tienda");
        assert!(a.proyecto("app").is_err());
        assert!(a.crear_proyecto("app entrena", "", HOY).is_err());
    }

    #[test]
    fn calendario_con_vueltas() {
        let mut a = Agenda::default();
        let n = Nueva {
            fecha: Some("2026-12-22".into()),
            repetir: 7,
            ..nueva("x")
        };
        a.anotar(n, HOY).unwrap();
        let v = a.calendario(HOY, "2027-01-10");
        let dias: Vec<_> = v
            .iter()
            .map(|(d, _, prevista)| (d.as_str(), *prevista))
            .collect();
        assert_eq!(
            dias,
            [
                ("2026-12-22", false),
                ("2026-12-29", true),
                ("2027-01-05", true)
            ]
        );
    }

    #[test]
    fn archivo_con_candado() {
        let dir =
            std::env::temp_dir().join(format!("ferraria-agenda-prueba-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let r = ruta(&dir);
        let _ = std::fs::remove_file(&r);
        let id = cambiar(&r, |a| a.anotar(nueva("guardada"), HOY)).unwrap();
        assert_eq!(leer(&r).unwrap().tarea(&id).unwrap().titulo, "guardada");
        // Si el cambio falla, no se guarda nada
        assert!(cambiar(&r, |a| a.anotar(nueva("   "), HOY)).is_err());
        assert_eq!(leer(&r).unwrap().tareas.len(), 1);
        // Uno que no se entiende no se pisa
        std::fs::write(&r, "{roto").unwrap();
        assert!(cambiar(&r, |a| a.anotar(nueva("x"), HOY)).is_err());
        assert_eq!(std::fs::read_to_string(&r).unwrap(), "{roto");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn el_conector_encuentra_la_de_ferraria() {
        let c = std::env::temp_dir().join(format!("ferraria-donde-{}", std::process::id()));
        std::fs::create_dir_all(&c).unwrap();
        // Sin anotar, y anotada pero sin agenda ahi: vale la de siempre
        assert_eq!(carpeta_anotada(&c), None);
        anotar_carpeta(&c, &c);
        assert_eq!(carpeta_anotada(&c), None);
        std::fs::write(ruta(&c), "{}").unwrap();
        assert_eq!(carpeta_anotada(&c), Some(c.clone()));
        std::fs::write(c.join(DONDE), "por ahi").unwrap();
        assert_eq!(carpeta_anotada(&c), None);
        std::fs::remove_dir_all(&c).unwrap();
    }
}
