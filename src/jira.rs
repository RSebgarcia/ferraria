//! Las historias de Jira en la agenda (CAE-90), como en la "Mesa de trabajo": trae las nuevas y marca "en curso" y
//! "hecha" cuando cambian alla. Solo lee: en Jira no cambia nada, y los titulos de la agenda no se tocan (se pueden
//! reescribir a mano).
//!
//! - Que historias, en ferraria-agenda-jira.json, al lado de la agenda. Sin ese archivo, Jira no aparece.
//! - La clave (un token de Atlassian) la escribe la persona en la agenda y queda en ferraria-agenda-jira.dat, cifrada
//!   con la cuenta de Windows. Nunca va a un registro ni a un aviso.

use crate::agenda::{self, Agenda, Tarea};
use crate::idioma::{frase, tr};
use crate::notas_red::{destapar, tapar};
use crate::web::{escapar, Servidor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Donde se crea la clave.
pub const PAGINA: &str = "https://id.atlassian.com/manage-profile/security/api-tokens";
/// Cuantas paginas de 100 historias se piden, como mucho.
const PAGINAS: usize = 10;

/// Que se trae y a donde va.
#[derive(Clone, Debug, Deserialize)]
struct Pedido {
    /// "algo.atlassian.net"
    sitio: String,
    jql: String,
    /// El id del proyecto de la agenda donde van las nuevas
    #[serde(default)]
    proyecto: String,
}

#[derive(Serialize, Deserialize)]
struct Cuenta {
    correo: String,
    clave: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fallo {
    SinRed,
    /// Jira no reconoce el correo o la clave
    Clave,
    /// No entiende la busqueda de ferraria-agenda-jira.json
    Busqueda,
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
    /// Hay algo para traer en esta PC
    pub disponible: bool,
    pub conectada: bool,
    pub ocupada: bool,
    pub mensaje: String,
    pub error: bool,
}

static ESTADO: Mutex<Option<Estado>> = Mutex::new(None);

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

fn pedido() -> Option<Pedido> {
    let b = std::fs::read(archivo("json")?).ok()?;
    // El Bloc de notas puede dejarle una marca adelante
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b);
    let p: Pedido = serde_json::from_slice(b).ok()?;
    (sitio_valido(&p.sitio) && !p.jql.is_empty()).then_some(p)
}

fn cuenta() -> Option<Cuenta> {
    serde_json::from_slice(&destapar(&std::fs::read(archivo("dat")?).ok()?)?).ok()
}

pub fn estado() -> Estado {
    cerrojo()
        .get_or_insert_with(|| Estado {
            disponible: pedido().is_some(),
            conectada: cuenta().is_some(),
            ..Estado::default()
        })
        .clone()
}

fn anotar_estado(f: impl FnOnce(&mut Estado)) {
    estado();
    if let Some(e) = cerrojo().as_mut() {
        f(e);
    }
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

fn traer(p: &Pedido, c: &Cuenta) -> Result<Vec<Historia>, Fallo> {
    let ancho: Vec<u16> = p.sitio.encode_utf16().chain([0]).collect();
    let s = Servidor::nuevo(ancho.as_ptr()).ok_or(Fallo::SinRed)?;
    let quien = base64(format!("{}:{}", c.correo, c.clave).as_bytes());
    let encabezados = format!("Authorization: Basic {quien}\r\nAccept: application/json\r\n");
    let pedir = |ruta: &str| -> Result<Value, Fallo> {
        let r = s
            .pedir(ruta, &encabezados, None, 8 * 1024 * 1024)
            .ok_or(Fallo::SinRed)?;
        match r.0 {
            200 => serde_json::from_slice(&r.1).map_err(|_| Fallo::Otro(200)),
            400 => Err(Fallo::Busqueda),
            401 | 403 => Err(Fallo::Clave),
            n => Err(Fallo::Otro(n)),
        }
    };
    // Con una clave mala, la busqueda contesta bien pero sin nada: primero, quien es
    pedir("/rest/api/3/myself")?;
    let mut todas = Vec::new();
    let mut sigue = None::<String>;
    for _ in 0..PAGINAS {
        let mut ruta = format!(
            "/rest/api/3/search/jql?maxResults=100&fields=summary,status&jql={}",
            escapar(&p.jql)
        );
        if let Some(t) = &sigue {
            ruta += &format!("&nextPageToken={}", escapar(t));
        }
        let (v, otra) = entender(&pedir(&ruta)?);
        todas.extend(v);
        sigue = otra;
        if sigue.is_none() {
            break;
        }
    }
    Ok(todas)
}

/// Lo que cambio en Jira pasa a la agenda. Si alla no cambio, queda lo que se marco aca. Devuelve cuantas se anotaron
/// distinto, y de esas, en cuantas se nota.
fn reflejar(a: &mut Agenda, v: &[Historia], p: &Pedido, hoy: &str) -> (usize, usize) {
    let (mut cambios, mut a_la_vista) = (0, 0);
    for h in v {
        let (hecha, en_curso) = (h.categoria == "done", h.categoria == "indeterminate");
        let esta =
            (a.tareas.iter_mut()).find(|t| t.jira.as_ref().is_some_and(|j| j.clave == h.clave));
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
            let hay = a.proyectos.iter().any(|x| x.id == p.proyecto);
            a.tareas.push(Tarea {
                id: format!("jira-{}", h.clave),
                titulo: h.titulo.clone(),
                proyecto: if hay {
                    p.proyecto.clone()
                } else {
                    String::new()
                },
                creada: hoy.to_string(),
                en_curso,
                jira: Some(agenda::Jira {
                    clave: h.clave.clone(),
                    url: format!("https://{}/browse/{}", p.sitio, h.clave),
                    categoria: h.categoria.clone(),
                }),
                ..Tarea::default()
            });
            cambios += 1;
            a_la_vista += 1;
        }
    }
    (cambios, a_la_vista)
}

/// Trae y anota. Devuelve en cuantas se nota.
fn poner_al_dia(p: &Pedido, c: &Cuenta, ruta: &Path, hoy: &str) -> Result<usize, String> {
    let v = traer(p, c).map_err(Fallo::decir)?;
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

/// En un hilo aparte: trae lo que cambio. `nueva`, el correo y la clave recien escritos: se guardan solo si andan.
/// Al terminar llama a `listo` con lo que hay para decir (si algo cambio) o el error.
pub fn actualizar(
    nueva: Option<(String, String)>,
    hoy: String,
    hora: String,
    listo: impl FnOnce(Result<Option<String>, String>) + Send + 'static,
) {
    let e = estado();
    if !e.disponible || e.ocupada || (nueva.is_none() && !e.conectada) {
        return;
    }
    anotar_estado(|e| {
        e.ocupada = true;
        e.error = false;
        e.mensaje = tr("Talking to Jira…").into();
    });
    std::thread::spawn(move || {
        let r = (|| {
            let p = pedido().ok_or(tr("Which stories to bring is missing."))?;
            let ruta = agenda::carpeta_personal().ok_or(tr("The agenda was not found."))?;
            let recien = nueva.is_some();
            let c = match nueva {
                Some((correo, clave)) => Cuenta { correo, clave },
                None => cuenta().ok_or(tr("Couldn't read the saved token: paste it again."))?,
            };
            let n = poner_al_dia(&p, &c, &agenda::ruta(&ruta), &hoy)?;
            if recien && !guardar(&c) {
                return Err(tr("Jira answered, but the token could not be saved.").to_string());
            }
            Ok(n)
        })();
        anotar_estado(|e| {
            e.ocupada = false;
            e.error = r.is_err();
            e.conectada = cuenta().is_some();
            e.mensaje = match &r {
                Ok(n) => frase("{} (at {}).", &[&cuantas(*n), &hora]),
                Err(m) => m.clone(),
            };
        });
        listo(r.map(|n| (n > 0).then(|| cuantas(n))));
    });
}

fn guardar(c: &Cuenta) -> bool {
    let tapada = serde_json::to_vec(c).ok().and_then(|t| tapar(&t));
    match (tapada, archivo("dat")) {
        (Some(b), Some(r)) => std::fs::write(r, b).is_ok(),
        _ => false,
    }
}

/// Borra la clave de esta PC. Las historias quedan en la agenda como estan.
pub fn olvidar() {
    if let Some(r) = archivo("dat") {
        let _ = std::fs::remove_file(r);
    }
    anotar_estado(|e| {
        e.conectada = cuenta().is_some();
        e.error = e.conectada;
        e.mensaje = if e.conectada {
            tr("The key could not be deleted.").into()
        } else {
            String::new()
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
