//! Las historias de Jira en la agenda (CAE-90), como en la "Mesa de trabajo": trae las nuevas y marca "en curso" y
//! "hecha" cuando cambian alla. Los titulos de la agenda no se tocan (se pueden reescribir a mano). En Jira no cambia
//! nada, salvo que en ese sitio se elija terminar alla lo que se tilda aca (CAE-174).
//!
//! - Que sitios y que proyectos, en ferraria-agenda-jira.json, al lado de la agenda. Se eligen en la agenda (CAE-164);
//!   el archivo escrito a mano de antes, con un solo sitio y su busqueda, sigue valiendo.
//! - Las claves (un token de Atlassian por sitio) las escribe la persona en la agenda y quedan en
//!   ferraria-agenda-jira.dat, cifradas con la cuenta de Windows. Nunca van a un registro ni a un aviso.

use crate::agenda::{self, Agenda, Tarea};
use crate::idioma::{frase, tr};
use crate::notas_red::{destapar, tapar};
use crate::web::{escapar, Servidor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Donde se crea la clave.
pub const PAGINA: &str = "https://id.atlassian.com/manage-profile/security/api-tokens";
/// Cuantas paginas de 100 historias se piden, como mucho.
const PAGINAS: usize = 10;

/// Cuantos dias para atras se mira lo que cambio.
const DIAS: u32 = 30;

/// Un sitio de Jira: que se trae y a donde va.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Pedido {
    /// "algo.atlassian.net"
    sitio: String,
    /// La busqueda escrita a mano; si esta, manda sobre los proyectos
    #[serde(skip_serializing_if = "String::is_empty")]
    jql: String,
    /// El id del proyecto de la agenda donde van las nuevas, con la busqueda a mano
    #[serde(skip_serializing_if = "String::is_empty")]
    proyecto: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    proyectos: Vec<DeJira>,
    /// Solo las asignadas a la persona
    solo_mias: bool,
    /// Lo que se tilda en la agenda se termina en Jira
    terminar: bool,
}

/// Un proyecto de Jira, y el de la agenda donde van sus historias.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct DeJira {
    clave: String,
    nombre: String,
    proyecto: String,
}

impl Pedido {
    fn sirve(&self) -> bool {
        sitio_valido(&self.sitio) && !(self.jql.is_empty() && self.proyectos.is_empty())
    }

    fn a_mano(&self) -> bool {
        !self.jql.is_empty()
    }

    /// Lo terminado tambien se pide: asi se marca hecho aca.
    fn busqueda(&self) -> String {
        if self.a_mano() {
            return self.jql.clone();
        }
        let claves: Vec<String> = (self.proyectos.iter())
            .map(|p| format!("\"{}\"", p.clave))
            .collect();
        let mias = if self.solo_mias {
            " AND assignee = currentUser()"
        } else {
            ""
        };
        let claves = claves.join(", ");
        format!("project in ({claves}) AND updated >= -{DIAS}d{mias} ORDER BY updated DESC")
    }

    fn direccion(&self, clave: &str) -> String {
        format!("https://{}/browse/{clave}", self.sitio)
    }

    /// Dos sitios pueden tener la misma clave. Las que se pasaron de la Mesa no traen la direccion.
    fn es_suya(&self, j: &agenda::Jira) -> bool {
        j.url.is_empty() || j.url.starts_with(&format!("https://{}/", self.sitio))
    }

    /// El proyecto de la agenda donde va esa historia.
    fn donde(&self, clave: &str) -> &str {
        let de = clave.rsplit_once('-').map_or("", |c| c.0);
        let suyo = self.proyectos.iter().find(|p| p.clave == de);
        suyo.map_or(&self.proyecto, |p| &p.proyecto)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Cuenta {
    /// Vacio en la de antes, que era una sola
    sitio: String,
    correo: String,
    clave: String,
}

/// Los dos archivos guardaban uno solo; ahora, los que haya.
#[derive(Deserialize)]
#[serde(untagged)]
enum Guardado<T> {
    Varios(Vec<T>),
    Uno(T),
}

impl<T> Guardado<T> {
    fn todos(self) -> Vec<T> {
        match self {
            Guardado::Varios(v) => v,
            Guardado::Uno(x) => vec![x],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fallo {
    SinRed,
    /// Jira no reconoce el correo o la clave
    Clave,
    /// No entiende la busqueda de ferraria-agenda-jira.json
    Busqueda,
    /// En esa direccion no hay un Jira
    Sitio,
    Otro(u32),
}

impl Fallo {
    fn decir(self) -> String {
        match self {
            Fallo::SinRed => tr("Couldn't reach Jira. Is there internet?").into(),
            Fallo::Clave => {
                tr("Jira doesn't know that email with that token. It may be miscopied or expired.")
                    .into()
            }
            Fallo::Busqueda => tr("Jira didn't get which stories to bring.").into(),
            Fallo::Sitio => tr("There is no Jira at that address.").into(),
            Fallo::Otro(c) => frase("Jira answered with an error ({}).", &[&c]),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Historia {
    clave: String,
    titulo: String,
    /// "new", "indeterminate" o "done"
    categoria: String,
}

/// Lo que muestra la agenda.
#[derive(Clone, Default)]
pub struct Estado {
    pub ocupada: bool,
    pub mensaje: String,
    pub error: bool,
}

/// Un sitio, como se muestra.
#[derive(Clone, Debug, PartialEq)]
pub struct Conexion {
    pub sitio: String,
    /// "Ferraria, Tilko"
    pub detalle: String,
    /// Tiene su clave en esta PC
    pub conectada: bool,
    /// Con la busqueda escrita a mano: no se eligen proyectos
    pub a_mano: bool,
    /// Lo que se tilda en la agenda se termina alla
    pub terminar: bool,
}

/// Un proyecto de Jira para elegir.
#[derive(Clone, Debug, PartialEq)]
pub struct Elegible {
    pub clave: String,
    pub nombre: String,
    pub elegido: bool,
}

/// Lo que se puede elegir en un sitio.
#[derive(Clone, Debug, PartialEq)]
pub struct Opciones {
    pub sitio: String,
    pub proyectos: Vec<Elegible>,
    pub solo_mias: bool,
    pub terminar: bool,
}

/// La busqueda de Jira tarda en enterarse de lo que se le acaba de decir: ese rato no se le cree.
const SE_ENTERA: Duration = Duration::from_secs(120);
/// Lo recien dicho: la direccion de la historia, y cuando.
static RECIEN: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());

static ESTADO: Mutex<Option<Estado>> = Mutex::new(None);
/// La que se acaba de escribir y anda: se guarda recien al elegir los proyectos.
static POR_GUARDAR: Mutex<Option<Cuenta>> = Mutex::new(None);

fn cerrojo() -> MutexGuard<'static, Option<Estado>> {
    ESTADO.lock().unwrap_or_else(PoisonError::into_inner)
}

fn archivo(final_: &str) -> Option<PathBuf> {
    Some(agenda::carpeta_personal()?.join(format!("ferraria-agenda-jira.{final_}")))
}

/// Solo un sitio de Atlassian: a ese servidor se le manda la clave.
fn sitio_valido(s: &str) -> bool {
    s.strip_suffix(".atlassian.net")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// "https://Algo.atlassian.net/jira/..." y "algo" son "algo.atlassian.net". None si no es de Atlassian.
pub fn sitio_de(escrito: &str) -> Option<String> {
    let t = escrito.trim().to_lowercase();
    let t = t.strip_prefix("https://").unwrap_or(&t);
    let t = t.split('/').next().unwrap_or_default();
    let t = if t.contains('.') {
        t.to_string()
    } else {
        format!("{t}.atlassian.net")
    };
    sitio_valido(&t).then_some(t)
}

fn leer_pedidos(b: &[u8]) -> Option<Vec<Pedido>> {
    // El Bloc de notas puede dejarle una marca adelante
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    Some(serde_json::from_slice::<Guardado<Pedido>>(b).ok()?.todos())
}

fn pedidos() -> Vec<Pedido> {
    let b = archivo("json").and_then(|r| std::fs::read(r).ok());
    let mut v = b.and_then(|b| leer_pedidos(&b)).unwrap_or_default();
    v.retain(Pedido::sirve);
    v
}

/// Cambia lo guardado. Un archivo que no se entiende no se pisa.
fn cambiar_pedidos(f: impl FnOnce(&mut Vec<Pedido>)) -> Result<(), String> {
    let mal = || tr("The Jira settings could not be saved.").to_string();
    let ruta = archivo("json").ok_or_else(mal)?;
    let mut v = match std::fs::read(&ruta) {
        Ok(b) => leer_pedidos(&b).ok_or_else(mal)?,
        Err(_) => Vec::new(),
    };
    f(&mut v);
    if v.is_empty() {
        return match std::fs::remove_file(&ruta) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(mal()),
            _ => Ok(()),
        };
    }
    let nuevo = ruta.with_extension("json.nuevo");
    let b = serde_json::to_vec_pretty(&v).map_err(|_| mal())?;
    std::fs::write(&nuevo, b)
        .and_then(|_| std::fs::rename(&nuevo, &ruta))
        .map_err(|_| mal())
}

fn cuentas() -> Vec<Cuenta> {
    let leer = || {
        let b = destapar(&std::fs::read(archivo("dat")?).ok()?)?;
        Some(serde_json::from_slice::<Guardado<Cuenta>>(&b).ok()?.todos())
    };
    leer().unwrap_or_default()
}

/// La de ese sitio. La de antes no decia de cual era: es del que estaba escrito a mano.
fn cuenta_de<'a>(v: &'a [Cuenta], p: &Pedido) -> Option<&'a Cuenta> {
    (v.iter().find(|c| c.sitio == p.sitio))
        .or_else(|| v.iter().find(|c| c.sitio.is_empty() && p.a_mano()))
}

fn guardar_cuentas(v: &[Cuenta]) -> bool {
    let Some(ruta) = archivo("dat") else {
        return false;
    };
    if v.is_empty() {
        return match std::fs::remove_file(ruta) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
    }
    let tapada = serde_json::to_vec(v).ok().and_then(|t| tapar(&t));
    tapada.is_some_and(|b| std::fs::write(ruta, b).is_ok())
}

/// Suma o cambia la de un sitio.
fn guardar_cuenta(c: &Cuenta) -> bool {
    let mut v = cuentas();
    let a_mano = pedidos().iter().any(|p| p.a_mano() && p.sitio == c.sitio);
    v.retain(|x| x.sitio != c.sitio && !(a_mano && x.sitio.is_empty()));
    v.push(c.clone());
    guardar_cuentas(&v)
}

/// Los sitios que hay, tengan o no su clave en esta PC.
pub fn conexiones() -> Vec<Conexion> {
    let v = cuentas();
    (pedidos().iter())
        .map(|p| {
            let nombres: Vec<&str> = p.proyectos.iter().map(|x| x.nombre.as_str()).collect();
            Conexion {
                sitio: p.sitio.clone(),
                detalle: match (p.a_mano(), p.solo_mias) {
                    (true, _) => tr("With your own search").into(),
                    (_, true) => frase("{}, only yours", &[&nombres.join(", ")]),
                    _ => nombres.join(", "),
                },
                conectada: cuenta_de(&v, p).is_some(),
                a_mano: p.a_mano(),
                terminar: p.terminar,
            }
        })
        .collect()
}

pub fn estado() -> Estado {
    cerrojo().get_or_insert_with(Estado::default).clone()
}

fn anotar_estado(f: impl FnOnce(&mut Estado)) {
    f(cerrojo().get_or_insert_with(Estado::default));
}

fn base64(b: &[u8]) -> String {
    const LETRAS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut t = String::new();
    for p in b.chunks(3) {
        let n = (p[0] as u32) << 16
            | (*p.get(1).unwrap_or(&0) as u32) << 8
            | *p.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            t.push(if i <= p.len() {
                LETRAS[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    t
}

/// Las historias de una pagina, y con que pedir la que sigue.
fn entender(v: &Value) -> (Vec<Historia>, Option<String>) {
    let historias = (v["issues"].as_array().into_iter().flatten())
        .filter_map(|h| {
            let clave = h["key"].as_str().filter(|c| !c.is_empty())?;
            let titulo = h["fields"]["summary"].as_str().unwrap_or(clave);
            Some(Historia {
                clave: clave.into(),
                titulo: titulo.chars().take(300).collect(),
                categoria: h["fields"]["status"]["statusCategory"]["key"]
                    .as_str()?
                    .into(),
            })
        })
        .collect();
    (historias, v["nextPageToken"].as_str().map(Into::into))
}

/// Un sitio, con la cuenta que le pregunta.
struct Sitio {
    servidor: Servidor,
    encabezados: String,
}

impl Sitio {
    fn nuevo(sitio: &str, c: &Cuenta) -> Result<Sitio, Fallo> {
        let ancho: Vec<u16> = sitio.encode_utf16().chain([0]).collect();
        let quien = base64(format!("{}:{}", c.correo, c.clave).as_bytes());
        let s = Sitio {
            servidor: Servidor::nuevo(ancho.as_ptr()).ok_or(Fallo::SinRed)?,
            encabezados: format!("Authorization: Basic {quien}\r\nAccept: application/json\r\n"),
        };
        // Con una clave mala, lo demas contesta bien pero sin nada: primero, quien es
        s.pedir("/rest/api/3/myself")?;
        Ok(s)
    }

    /// Pasa una historia a terminada, o la reabre (`en_curso`: si estaba en marcha). La categoria en que quedo.
    fn mover(&self, clave: &str, hecha: bool, en_curso: bool) -> Result<String, Negada> {
        let ruta = format!("/rest/api/3/issue/{}/transitions", escapar(clave));
        let v = self.hablar(&ruta, None)?;
        let v: Value = serde_json::from_slice(&v).map_err(|_| Negada::Luego)?;
        let (paso, queda) = que_paso(&v, hecha, en_curso).ok_or(Negada::SinPaso)?;
        let cuerpo = serde_json::json!({ "transition": { "id": paso } }).to_string();
        self.hablar(&ruta, Some(&cuerpo))?;
        Ok(queda)
    }

    /// Para una historia: un no de Jira es para esa, no para la cuenta.
    fn hablar(&self, ruta: &str, cuerpo: Option<&str>) -> Result<Vec<u8>, Negada> {
        let tipo = match cuerpo {
            Some(_) => "Content-Type: application/json\r\n",
            None => "",
        };
        let encabezados = format!("{}{tipo}", self.encabezados);
        let r = (self.servidor).pedir(ruta, &encabezados, cuerpo, 1024 * 1024);
        match r {
            Some((200 | 204, b)) => Ok(b),
            // Sin red, muchos pedidos juntos o Jira caido: se prueba en la proxima
            None | Some((429 | 500.., _)) => Err(Negada::Luego),
            Some(_) => Err(Negada::No),
        }
    }

    fn pedir(&self, ruta: &str) -> Result<Value, Fallo> {
        let tope = 8 * 1024 * 1024;
        let r = (self.servidor)
            .pedir(ruta, &self.encabezados, None, tope)
            .ok_or(Fallo::SinRed)?;
        match r.0 {
            200 => serde_json::from_slice(&r.1).map_err(|_| Fallo::Otro(200)),
            400 => Err(Fallo::Busqueda),
            401 | 403 => Err(Fallo::Clave),
            404 => Err(Fallo::Sitio),
            n => Err(Fallo::Otro(n)),
        }
    }

    /// Los proyectos que ve la persona, el que se movio ultimo primero: (clave, nombre).
    fn proyectos(&self) -> Result<Vec<(String, String)>, Fallo> {
        let mut todos = Vec::new();
        for i in 0..4 {
            let desde = i * 50;
            let ruta = format!(
                "/rest/api/3/project/search?maxResults=50&startAt={desde}&orderBy=-lastIssueUpdatedTime"
            );
            let v = self.pedir(&ruta)?;
            todos.extend(entender_proyectos(&v));
            if v["isLast"].as_bool() != Some(false) {
                break;
            }
        }
        Ok(todos)
    }

    fn historias(&self, jql: &str) -> Result<Vec<Historia>, Fallo> {
        let mut todas = Vec::new();
        let mut sigue = None::<String>;
        for _ in 0..PAGINAS {
            let mut ruta = format!(
                "/rest/api/3/search/jql?maxResults=100&fields=summary,status&jql={}",
                escapar(jql)
            );
            if let Some(t) = &sigue {
                ruta += &format!("&nextPageToken={}", escapar(t));
            }
            let (v, otra) = entender(&self.pedir(&ruta)?);
            todas.extend(v);
            sigue = otra;
            if sigue.is_none() {
                break;
            }
        }
        Ok(todas)
    }
}

/// Por que no se pudo mover una historia.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Negada {
    Luego,
    No,
    /// Desde donde esta no se llega de una vez
    SinPaso,
}

/// El paso para terminar o reabrir una historia, y la categoria en que queda. Si hay varios finales, uno que no sea
/// descartarla.
fn que_paso(v: &Value, hecha: bool, en_curso: bool) -> Option<(String, String)> {
    let pasos: Vec<(&str, String, &str)> = (v["transitions"].as_array()?.iter())
        .filter_map(|t| {
            let a = &t["to"];
            let nombre = a["name"].as_str().unwrap_or_default().to_lowercase();
            let categoria = a["statusCategory"]["key"].as_str()?;
            Some((t["id"].as_str()?, nombre, categoria))
        })
        .collect();
    let descartar = |n: &str| {
        let feos = [
            "cancel", "descart", "rechaz", "reject", "won", "duplic", "abandon", "declin", "no se",
        ];
        feos.iter().any(|f| n.contains(f))
    };
    let orden = match (hecha, en_curso) {
        (true, _) => ["done", "done"],
        (_, true) => ["indeterminate", "new"],
        _ => ["new", "indeterminate"],
    };
    let paso = orden.iter().find_map(|c| {
        pasos
            .iter()
            .find(|p| p.2 == *c && !(hecha && descartar(&p.1)))
    })?;
    Some((paso.0.into(), paso.2.into()))
}

/// La clave de un proyecto va en la busqueda: solo letras, numeros y guion bajo, como las hace Jira.
fn entender_proyectos(v: &Value) -> Vec<(String, String)> {
    (v["values"].as_array().into_iter().flatten())
        .filter_map(|p| {
            let clave = p["key"].as_str()?;
            let bien = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
            if clave.is_empty() || !clave.bytes().all(bien) {
                return None;
            }
            let nombre = p["name"].as_str().unwrap_or(clave).trim();
            Some((clave.into(), nombre.chars().take(80).collect()))
        })
        .collect()
}

/// Lo que cambio en Jira pasa a la agenda. Si alla no cambio, queda lo que se marco aca. Devuelve cuantas se anotaron
/// distinto, y de esas, en cuantas se nota.
fn reflejar(a: &mut Agenda, v: &[Historia], p: &Pedido, hoy: &str) -> (usize, usize) {
    let (mut cambios, mut a_la_vista) = (0, 0);
    for h in v {
        let (hecha, en_curso) = (h.categoria == "done", h.categoria == "indeterminate");
        let es = |j: &agenda::Jira| j.clave == h.clave && p.es_suya(j);
        let esta = (a.tareas.iter_mut()).find(|t| t.jira.as_ref().is_some_and(es));
        if let Some(t) = esta {
            let j = t.jira.get_or_insert_default();
            if j.categoria == h.categoria {
                continue;
            }
            // La primera vez solo suma: no deshace lo que ya se marco
            let primera = j.categoria.is_empty();
            j.categoria = h.categoria.clone();
            cambios += 1;
            let antes = (t.hecha, t.en_curso);
            if t.hecha != hecha && (hecha || !primera) {
                t.hecha = hecha;
                t.hecha_el = hecha.then(|| hoy.to_string());
            }
            if !(primera && t.hecha) {
                t.en_curso = en_curso;
            }
            a_la_vista += usize::from(antes != (t.hecha, t.en_curso));
        } else if !hecha {
            let proyecto = p.donde(&h.clave);
            let hay = a.proyectos.iter().any(|x| x.id == proyecto);
            let mut id = format!("jira-{}", h.clave);
            if a.tareas.iter().any(|t| t.id == id) {
                id = format!("jira-{}-{}", p.sitio, h.clave);
            }
            a.tareas.push(Tarea {
                id,
                titulo: h.titulo.clone(),
                proyecto: if hay {
                    proyecto.to_string()
                } else {
                    String::new()
                },
                creada: hoy.to_string(),
                en_curso,
                jira: Some(agenda::Jira {
                    clave: h.clave.clone(),
                    url: p.direccion(&h.clave),
                    categoria: h.categoria.clone(),
                    por_decir: false,
                }),
                ..Tarea::default()
            });
            cambios += 1;
            a_la_vista += 1;
        }
    }
    (cambios, a_la_vista)
}

/// Lo que se tildo o destildo aca y a ese sitio todavia no se le dijo.
struct PorDecir {
    id: String,
    clave: String,
    hecha: bool,
    en_curso: bool,
    /// En Jira ya esta asi: no hay nada que mandar
    igual: bool,
}

fn por_decir(a: &Agenda, p: &Pedido) -> Vec<PorDecir> {
    if !p.terminar {
        return Vec::new();
    }
    (a.tareas.iter())
        .filter_map(|t| {
            let j = (t.jira.as_ref()).filter(|j| j.por_decir && p.es_suya(j))?;
            Some(PorDecir {
                id: t.id.clone(),
                clave: j.clave.clone(),
                hecha: t.hecha,
                en_curso: t.en_curso,
                igual: t.hecha == (j.categoria == "done"),
            })
        })
        .collect()
}

/// Si en la agenda hay algo para decirle a Jira.
pub fn hay_por_decir(ruta: &Path) -> bool {
    let v = pedidos();
    v.iter().any(|p| p.terminar)
        && agenda::leer(ruta).is_ok_and(|a| v.iter().any(|p| !por_decir(&a, p).is_empty()))
}

/// Le dice a Jira lo que se tildo aca. Devuelve lo que no acepto: eso queda tildado en la agenda y no se insiste.
fn decirle(s: &Sitio, p: &Pedido, ruta: &Path) -> Result<Vec<String>, String> {
    let (mut mandadas, mut negadas) = (Vec::new(), Vec::new());
    for t in por_decir(&agenda::leer(ruta)?, p) {
        let queda = match t.igual {
            true => Ok(None),
            false => s.mover(&t.clave, t.hecha, t.en_curso).map(Some),
        };
        match queda {
            Err(Negada::Luego) => continue,
            Err(n) => {
                negadas.push(match n {
                    Negada::SinPaso => frase("{}: it has no direct step for that", &[&t.clave]),
                    _ => frase("{}: Jira didn't accept it", &[&t.clave]),
                });
                mandadas.push((t, None));
            }
            Ok(q) => {
                if q.is_some() {
                    let mut r = RECIEN.lock().unwrap_or_else(PoisonError::into_inner);
                    r.push((p.direccion(&t.clave), Instant::now()));
                }
                mandadas.push((t, q));
            }
        }
    }
    if !mandadas.is_empty() {
        agenda::cambiar(ruta, |a| {
            for (t, queda) in &mandadas {
                dicha(a, t, queda.as_deref());
            }
            Ok(())
        })?;
    }
    Ok(negadas)
}

/// Anota que ya se dijo, y como quedo alla. Si mientras tanto se volvio a tocar, falta decir eso.
fn dicha(a: &mut Agenda, dicho: &PorDecir, queda: Option<&str>) {
    let Some(t) = a.tareas.iter_mut().find(|t| t.id == dicho.id) else {
        return;
    };
    let hecha = t.hecha;
    if let Some(j) = &mut t.jira {
        j.por_decir = hecha != dicho.hecha;
        if let Some(q) = queda {
            j.categoria = q.into();
        }
    }
}

/// Dice, trae y anota. Devuelve en cuantas se nota; lo que Jira no acepto va a `negadas`.
fn poner_al_dia(
    p: &Pedido,
    c: &Cuenta,
    ruta: &Path,
    hoy: &str,
    negadas: &mut Vec<String>,
) -> Result<usize, String> {
    let s = Sitio::nuevo(&p.sitio, c).map_err(Fallo::decir)?;
    negadas.extend(decirle(&s, p, ruta)?);
    let mut v = s.historias(&p.busqueda()).map_err(Fallo::decir)?;
    {
        let mut r = RECIEN.lock().unwrap_or_else(PoisonError::into_inner);
        r.retain(|x| x.1.elapsed() < SE_ENTERA);
        v.retain(|h| {
            let d = p.direccion(&h.clave);
            !r.iter().any(|x| x.0 == d)
        });
    }
    // Primero en una copia: si no cambio nada, el archivo no se toca
    if reflejar(&mut agenda::leer(ruta)?, &v, p, hoy).0 == 0 {
        return Ok(0);
    }
    agenda::cambiar(ruta, |a| Ok(reflejar(a, &v, p, hoy).1))
}

fn cuantas(n: usize) -> String {
    match n {
        0 => tr("All up to date").into(),
        1 => tr("1 story was updated").into(),
        n => frase("{} stories were updated", &[&n]),
    }
}

/// Prueba la clave recien escrita y trae los proyectos para elegir. Con la busqueda a mano no hay que elegir: la guarda
/// y listo (None). Tarda: va en un hilo aparte.
fn probar(c: Cuenta) -> Result<Option<Opciones>, String> {
    let s = Sitio::nuevo(&c.sitio, &c).map_err(Fallo::decir)?;
    let antes = pedidos().into_iter().find(|p| p.sitio == c.sitio);
    if antes.as_ref().is_some_and(Pedido::a_mano) {
        return match guardar_cuenta(&c) {
            true => Ok(None),
            false => Err(tr("Jira answered, but the token could not be saved.").into()),
        };
    }
    let antes = antes.unwrap_or_default();
    let v = s.proyectos().map_err(Fallo::decir)?;
    if v.is_empty() {
        return Err(tr("That account doesn't see any project there.").into());
    }
    let mut proyectos: Vec<Elegible> = (v.into_iter())
        .map(|(clave, nombre)| Elegible {
            elegido: antes.proyectos.iter().any(|x| x.clave == clave),
            clave,
            nombre,
        })
        .collect();
    // Los elegidos, primero
    proyectos.sort_by_key(|p| !p.elegido);
    let o = Opciones {
        sitio: c.sitio.clone(),
        proyectos,
        solo_mias: antes.solo_mias,
        terminar: antes.terminar,
    };
    *POR_GUARDAR.lock().unwrap_or_else(PoisonError::into_inner) = Some(c);
    Ok(Some(o))
}

/// Conecta un sitio con lo que se escribio, o vuelve a elegir en uno que ya esta (`nueva` = None).
pub fn elegir(
    sitio: String,
    nueva: Option<(String, String)>,
    listo: impl FnOnce(Result<Option<Opciones>, String>) + Send + 'static,
) {
    if estado().ocupada {
        return;
    }
    empezar();
    std::thread::spawn(move || {
        let c = match nueva {
            Some((correo, clave)) => Some(Cuenta {
                sitio,
                correo,
                clave,
            }),
            None => (cuentas().into_iter()).find(|c| c.sitio == sitio),
        };
        let r = c
            .ok_or_else(|| tr("Couldn't read the saved token: paste it again.").to_string())
            .and_then(probar);
        anotar_estado(|e| {
            e.ocupada = false;
            e.error = r.is_err();
            e.mensaje = r.as_ref().err().cloned().unwrap_or_default();
        });
        listo(r);
    });
}

/// Guarda lo elegido en el sitio que se acaba de probar. Cada proyecto de Jira va a uno de la agenda con su nombre, que
/// se crea si no esta.
pub fn guardar(
    elegidos: &[(String, String)],
    solo_mias: bool,
    terminar: bool,
    hoy: &str,
) -> Result<(), String> {
    let c = (POR_GUARDAR.lock().unwrap_or_else(PoisonError::into_inner)).clone();
    let (Some(c), Some(carpeta)) = (c, agenda::carpeta_personal()) else {
        return Err(tr("Couldn't read the saved token: paste it again.").into());
    };
    let antes = pedidos().into_iter().find(|p| p.sitio == c.sitio);
    let antes = antes.unwrap_or_default();
    let nuevo = Pedido {
        sitio: c.sitio.clone(),
        solo_mias,
        terminar,
        ..Pedido::default()
    };
    let proyectos = agenda::cambiar(&agenda::ruta(&carpeta), |a| {
        // Lo tildado antes de elegirlo no se manda
        if !antes.terminar {
            olvidar_lo_tildado(a, &nuevo);
        }
        en_la_agenda(a, elegidos, &antes.proyectos, hoy)
    })?;
    if !guardar_cuenta(&c) {
        return Err(tr("Jira answered, but the token could not be saved.").into());
    }
    cambiar_pedidos(|v| {
        let nuevo = Pedido { proyectos, ..nuevo };
        match v.iter_mut().find(|p| p.sitio == c.sitio) {
            Some(p) => *p = nuevo,
            None => v.push(nuevo),
        }
    })?;
    soltar();
    Ok(())
}

fn olvidar_lo_tildado(a: &mut Agenda, p: &Pedido) {
    for j in a.tareas.iter_mut().filter_map(|t| t.jira.as_mut()) {
        if p.es_suya(j) {
            j.por_decir = false;
        }
    }
}

/// Se cerro sin elegir: la clave escrita no queda en la memoria.
pub fn soltar() {
    *POR_GUARDAR.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// En que proyecto de la agenda va cada uno. Los que ya estaban quedan donde estaban, aunque se les haya cambiado el
/// nombre.
fn en_la_agenda(
    a: &mut Agenda,
    elegidos: &[(String, String)],
    antes: &[DeJira],
    hoy: &str,
) -> Result<Vec<DeJira>, String> {
    let mut v = Vec::new();
    for (clave, nombre) in elegidos {
        let viejo = (antes.iter())
            .find(|x| x.clave == *clave)
            .filter(|x| a.proyectos.iter().any(|p| p.id == x.proyecto))
            .map(|x| x.proyecto.clone());
        let igual = (a.proyectos.iter())
            .find(|p| p.nombre.to_lowercase() == nombre.to_lowercase())
            .map(|p| p.id.clone());
        let proyecto = match viejo.or(igual) {
            Some(id) => id,
            None => a.crear_proyecto(nombre, "", hoy)?,
        };
        v.push(DeJira {
            clave: clave.clone(),
            nombre: nombre.clone(),
            proyecto,
        });
    }
    Ok(v)
}

fn empezar() {
    anotar_estado(|e| {
        e.ocupada = true;
        e.error = false;
        e.mensaje = tr("Talking to Jira…").into();
    });
}

/// En un hilo aparte: dice lo que se tildo y trae lo que cambio en todos los sitios. Al terminar llama a `listo` con lo
/// que hay para decir (si algo cambio) o el error, y lo que Jira no acepto. Un sitio que falla no frena a los demas.
pub fn actualizar(
    hoy: String,
    hora: String,
    listo: impl FnOnce(Result<Option<String>, String>, Vec<String>) + Send + 'static,
) {
    if estado().ocupada || !conexiones().iter().any(|c| c.conectada) {
        return;
    }
    empezar();
    std::thread::spawn(move || {
        let mut negadas = Vec::new();
        let r = (|| {
            let ruta = agenda::carpeta_personal().ok_or(tr("The agenda was not found."))?;
            let (cuentas, pedidos) = (cuentas(), pedidos());
            let (mut n, mut fallas) = (0, Vec::new());
            for p in &pedidos {
                let Some(c) = cuenta_de(&cuentas, p) else {
                    continue;
                };
                match poner_al_dia(p, c, &agenda::ruta(&ruta), &hoy, &mut negadas) {
                    Ok(x) => n += x,
                    // Con uno solo no hace falta decir cual
                    Err(e) if pedidos.len() == 1 => fallas.push(e),
                    Err(e) => fallas.push(format!("{}: {e}", p.sitio)),
                }
            }
            match fallas.is_empty() {
                true => Ok(n),
                false => Err(fallas.join("\n")),
            }
        })();
        anotar_estado(|e| {
            e.ocupada = false;
            e.error = r.is_err();
            e.mensaje = match &r {
                Ok(n) => frase("{} (at {}).", &[&cuantas(*n), &hora]),
                Err(m) => m.clone(),
            };
        });
        listo(r.map(|n| (n > 0).then(|| cuantas(n))), negadas);
    });
}

/// Desconecta un sitio: borra su clave de esta PC. Las historias quedan en la agenda como estan, y la busqueda escrita a
/// mano, tambien.
pub fn olvidar(sitio: &str) {
    let pedido = pedidos().into_iter().find(|p| p.sitio == sitio);
    let a_mano = pedido.is_some_and(|p| p.a_mano());
    let mut v = cuentas();
    v.retain(|c| c.sitio != sitio && !(a_mano && c.sitio.is_empty()));
    let bien = guardar_cuentas(&v);
    let otro = if a_mano || !bien {
        Ok(())
    } else {
        cambiar_pedidos(|v| v.retain(|p| p.sitio != sitio))
    };
    anotar_estado(|e| {
        e.error = !bien || otro.is_err();
        e.mensaje = match (bien, otro) {
            (false, _) => tr("The key could not be deleted.").into(),
            (_, Err(m)) => m,
            _ => String::new(),
        };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOY: &str = "2026-12-22";

    fn pedido_de_prueba() -> Pedido {
        Pedido {
            sitio: "ejemplo.atlassian.net".into(),
            jql: "project = ABC".into(),
            proyecto: "tienda".into(),
            ..Pedido::default()
        }
    }

    fn una(clave: &str, categoria: &str) -> Historia {
        Historia {
            clave: clave.into(),
            titulo: format!("Historia {clave}"),
            categoria: categoria.into(),
        }
    }

    #[test]
    fn solo_sitios_de_atlassian() {
        assert!(sitio_valido("ejemplo.atlassian.net"));
        for malo in [
            "atlassian.net",
            ".atlassian.net",
            "ejemplo.com",
            "ejemplo.atlassian.net.otro.com",
            "otro.com/x.atlassian.net",
        ] {
            assert!(!sitio_valido(malo), "{malo}");
        }
    }

    #[test]
    fn entiende_la_direccion() {
        for t in [
            "ejemplo",
            " Ejemplo.atlassian.net ",
            "https://ejemplo.atlassian.net/jira/software/projects/ABC",
        ] {
            assert_eq!(sitio_de(t).as_deref(), Some("ejemplo.atlassian.net"), "{t}");
        }
        for t in ["", "ejemplo.com", "http://ejemplo.atlassian.net", "a b"] {
            assert_eq!(sitio_de(t), None, "{t}");
        }
    }

    #[test]
    fn lee_lo_de_antes_y_lo_de_ahora() {
        // El archivo escrito a mano de la otra PC, con la marca del Bloc de notas
        let viejo =
            "\u{feff}{\"sitio\":\"ejemplo.atlassian.net\",\"jql\":\"project = ABC\",\"proyecto\":\"tienda\"}";
        let v = leer_pedidos(viejo.as_bytes()).unwrap();
        assert_eq!(v, [pedido_de_prueba()]);
        assert_eq!(v[0].busqueda(), "project = ABC");
        // Su clave no decia de que sitio era
        let c: Guardado<Cuenta> =
            serde_json::from_str(r#"{"correo":"a@b.example","clave":"x"}"#).unwrap();
        let mut c = c.todos();
        assert_eq!(cuenta_de(&c, &v[0]).unwrap().clave, "x");
        let nuevo = Pedido {
            sitio: "otro.atlassian.net".into(),
            proyectos: vec![DeJira {
                clave: "XY".into(),
                nombre: "Equis".into(),
                proyecto: "p1".into(),
            }],
            solo_mias: true,
            ..Pedido::default()
        };
        // Y no vale para otro
        assert!(cuenta_de(&c, &nuevo).is_none());
        c.push(Cuenta {
            sitio: nuevo.sitio.clone(),
            clave: "y".into(),
            ..Cuenta::default()
        });
        assert_eq!(cuenta_de(&c, &nuevo).unwrap().clave, "y");
        assert_eq!(cuenta_de(&c, &v[0]).unwrap().clave, "x");
        let dos = vec![v[0].clone(), nuevo.clone()];
        let t = serde_json::to_vec(&dos).unwrap();
        assert_eq!(leer_pedidos(&t).unwrap(), dos);
        assert_eq!(
            nuevo.busqueda(),
            "project in (\"XY\") AND updated >= -30d AND assignee = currentUser() ORDER BY updated DESC"
        );
        assert!(leer_pedidos(b"{").is_none() && !Pedido::default().sirve());
    }

    #[test]
    fn cada_proyecto_va_al_suyo() {
        let mut a = Agenda::default();
        let mio = a.crear_proyecto("Tienda", "", HOY).unwrap();
        let elegidos = [("TI", "TIENDA"), ("OB", "Obra")].map(|(c, n)| (c.into(), n.into()));
        let v = en_la_agenda(&mut a, &elegidos, &[], HOY).unwrap();
        assert_eq!(
            (v[0].proyecto.as_str(), a.proyectos.len()),
            (mio.as_str(), 2)
        );
        // Con otro nombre en la agenda, sigue siendo el mismo
        a.proyectos[1].nombre = "La casa".into();
        let otra = en_la_agenda(&mut a, &elegidos, &v, HOY).unwrap();
        assert_eq!((&otra, a.proyectos.len()), (&v, 2));
        let p = |sitio: &str| Pedido {
            sitio: sitio.into(),
            proyectos: v.clone(),
            ..Pedido::default()
        };
        // La misma clave en dos sitios son dos historias
        reflejar(&mut a, &[una("OB-1", "new")], &p("uno.atlassian.net"), HOY);
        reflejar(&mut a, &[una("OB-1", "new")], &p("dos.atlassian.net"), HOY);
        assert_eq!(a.tareas.len(), 2);
        assert!(a.tareas[0].id != a.tareas[1].id && a.tareas[0].proyecto == v[1].proyecto);
        reflejar(&mut a, &[una("OB-1", "done")], &p("dos.atlassian.net"), HOY);
        assert!(!a.tareas[0].hecha && a.tareas[1].hecha);
    }

    #[test]
    fn elige_el_paso() {
        let paso = |id: &str, a: &str, categoria: &str| {
            serde_json::json!({ "id": id, "name": "x",
                "to": { "name": a, "statusCategory": { "key": categoria } } })
        };
        let v = serde_json::json!({ "transitions": [
            paso("1", "To Do", "new"),
            paso("2", "In Progress", "indeterminate"),
            paso("3", "Cancelada", "done"),
            paso("4", "Listo", "done"),
        ] });
        let es = |id: &str, c: &str| Some((id.to_string(), c.to_string()));
        assert_eq!(que_paso(&v, true, false), es("4", "done"));
        assert_eq!(que_paso(&v, false, false), es("1", "new"));
        assert_eq!(que_paso(&v, false, true), es("2", "indeterminate"));
        // Descartarla no es terminarla; y para reabrir vale el que haya
        let v = serde_json::json!({ "transitions": [
            paso("2", "In Progress", "indeterminate"), paso("3", "Won't do", "done") ] });
        assert_eq!(que_paso(&v, true, false), None);
        assert_eq!(que_paso(&v, false, false), es("2", "indeterminate"));
        assert_eq!(que_paso(&serde_json::json!({}), true, false), None);
    }

    #[test]
    fn dice_solo_lo_que_se_tildo_despues() {
        let (mut a, mut p) = (Agenda::default(), pedido_de_prueba());
        reflejar(&mut a, &[una("ABC-1", "new"), una("ABC-2", "new")], &p, HOY);
        a.tildar("jira-ABC-1", true, HOY).unwrap();
        // Apagado no se manda nada, y al prenderlo no van las de antes
        assert!(por_decir(&a, &p).is_empty());
        p.terminar = true;
        olvidar_lo_tildado(&mut a, &p);
        assert!(por_decir(&a, &p).is_empty());
        a.tildar("jira-ABC-2", true, HOY).unwrap();
        let v = por_decir(&a, &p);
        assert_eq!(
            (v.len(), v[0].clave.as_str(), v[0].igual),
            (1, "ABC-2", false)
        );
        // De otro sitio no es
        let otro = Pedido {
            sitio: "otro.atlassian.net".into(),
            ..p.clone()
        };
        assert!(por_decir(&a, &otro).is_empty());
        // Se arrepintio antes de que saliera: Jira ya esta asi
        a.tildar("jira-ABC-2", false, HOY).unwrap();
        assert!(por_decir(&a, &p)[0].igual);
        a.tildar("jira-ABC-2", true, HOY).unwrap();
        dicha(&mut a, &v[0], Some("done"));
        assert!(por_decir(&a, &p).is_empty());
        // Lo que Jira dice despues no cambia nada
        assert_eq!(reflejar(&mut a, &[una("ABC-2", "done")], &p, HOY), (0, 0));
        // Se destildo mientras se mandaba: falta decir eso
        a.tildar("jira-ABC-2", false, HOY).unwrap();
        dicha(&mut a, &v[0], Some("done"));
        let v = por_decir(&a, &p);
        assert!(v.len() == 1 && !v[0].hecha && !v[0].igual);
    }

    #[test]
    fn entiende_los_proyectos() {
        let v = serde_json::json!({ "values": [
            { "key": "ABC", "name": " Tienda " },
            { "key": "A\") OR (\"B", "name": "No" },
            { "name": "Sin clave" }
        ] });
        assert_eq!(entender_proyectos(&v), [("ABC".into(), "Tienda".into())]);
    }

    #[test]
    fn arma_el_permiso() {
        assert_eq!(base64(b"a@b.c:xyz"), "YUBiLmM6eHl6");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
    }

    #[test]
    fn entiende_lo_que_contesta() {
        let v = serde_json::json!({
            "issues": [
                { "key": "ABC-1", "fields": { "summary": "Uno",
                    "status": { "statusCategory": { "key": "new" } } } },
                { "key": "ABC-2", "fields": {} }
            ],
            "nextPageToken": "mas"
        });
        let (h, sigue) = entender(&v);
        assert_eq!(h.len(), 1);
        assert_eq!(
            (h[0].titulo.as_str(), sigue.as_deref()),
            ("Uno", Some("mas"))
        );
    }

    #[test]
    fn refleja_lo_que_cambia() {
        let (mut a, p) = (Agenda::default(), pedido_de_prueba());
        // Las terminadas no se suman; las demas si, una sola vez
        let v = [
            una("ABC-1", "new"),
            una("ABC-2", "indeterminate"),
            una("ABC-3", "done"),
        ];
        assert_eq!(reflejar(&mut a, &v, &p, HOY), (2, 2));
        assert_eq!(reflejar(&mut a, &v, &p, HOY), (0, 0));
        assert_eq!(a.tareas.len(), 2);
        assert!(!a.tareas[0].en_curso && a.tareas[1].en_curso);
        assert_eq!(a.tareas[0].proyecto, "");
        // Lo que se marco aca y el titulo reescrito quedan, mientras en Jira no cambie
        a.tareas[0].titulo = "A mi manera".into();
        a.tildar("jira-ABC-1", true, HOY).unwrap();
        assert_eq!(reflejar(&mut a, &v, &p, HOY), (0, 0));
        assert!(a.tareas[0].hecha);
        // Alla se termino la 2 y la 1 volvio a estar en curso
        let v = [una("ABC-1", "indeterminate"), una("ABC-2", "done")];
        assert_eq!(reflejar(&mut a, &v, &p, HOY), (2, 2));
        assert!(!a.tareas[0].hecha && a.tareas[0].en_curso && a.tareas[0].hecha_el.is_none());
        assert!(a.tareas[1].hecha && !a.tareas[1].en_curso);
        assert_eq!(a.tareas[1].hecha_el.as_deref(), Some(HOY));
        assert_eq!(a.tareas[0].titulo, "A mi manera");
    }

    #[test]
    fn la_primera_vez_no_deshace() {
        let (mut a, p) = (Agenda::default(), pedido_de_prueba());
        reflejar(&mut a, &[una("ABC-1", "new")], &p, HOY);
        a.tildar("jira-ABC-1", true, HOY).unwrap();
        a.tareas[0].jira.as_mut().unwrap().categoria.clear();
        assert_eq!(
            reflejar(&mut a, &[una("ABC-1", "indeterminate")], &p, HOY),
            (1, 0)
        );
        assert!(a.tareas[0].hecha);
    }
}
