//! El conector de Claude para la agenda (CAE-90): un servidor MCP que habla por la entrada y la salida estandar.
//! Claude lo arranca solo cuando lo necesita; no tiene ventana ni queda andando de mas.
//!
//! Lee y cambia el mismo ferraria-agenda.json que Ferraria, con el mismo candado: el de Documentos\Ferraria, o el
//! de la carpeta que se le de con `--carpeta <ruta>` (para probar).

#[path = "../agenda.rs"]
mod agenda;
// Contesta siempre en castellano, sea cual sea el idioma de Ferraria
#[allow(dead_code)]
#[path = "../idioma.rs"]
mod idioma;

use agenda::{Agenda, Cambios, CambiosProyecto, Estado, Nueva, Tarea};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// La version del protocolo, si el cliente no pide otra.
const PROTOCOLO: &str = "2025-06-18";

fn main() {
    idioma::arrancar("es");
    let ruta = agenda::ruta(&carpeta());
    let entrada = std::io::stdin();
    let mut salida = std::io::stdout().lock();
    for linea in entrada.lock().lines() {
        let Ok(linea) = linea else { break };
        if linea.trim().is_empty() {
            continue;
        }
        let respuesta = match serde_json::from_str::<Value>(&linea) {
            Ok(m) => atender(&ruta, &m),
            Err(e) => Some(error(Value::Null, -32700, &format!("JSON roto: {e}"))),
        };
        if let Some(r) = respuesta {
            if writeln!(salida, "{r}")
                .and_then(|_| salida.flush())
                .is_err()
            {
                break;
            }
        }
    }
}

fn carpeta() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--carpeta" {
            if let Some(c) = args.next() {
                return PathBuf::from(c);
            }
        }
    }
    let exe = std::env::current_exe().ok();
    let anotada = exe.and_then(|e| agenda::carpeta_anotada(e.parent()?));
    anotada
        .or_else(agenda::carpeta_personal)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

/// La fecha de hoy en esta PC.
fn hoy() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime solo escribe la estructura que se le pasa.
    let t = unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

fn ahora_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn error(id: Value, codigo: i64, que: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": codigo, "message": que}})
}

fn atender(ruta: &Path, m: &Value) -> Option<Value> {
    let id = m.get("id").cloned();
    let metodo = m.get("method").and_then(Value::as_str).unwrap_or("");
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    // Los avisos (sin id) no se contestan
    let id = id?;
    let resultado = match metodo {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOLO);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "ferraria-agenda", "version": env!("CARGO_PKG_VERSION")},
                "instructions": format!(
                    "La agenda personal de esta PC, la de Ferraria (antes, la Mesa de trabajo): proyectos, tareas, \
                     recordatorios, notas y entreno. Hoy es {}. Las fechas van como AAAA-MM-DD y las horas como HH:MM. \
                     Una tarea con fecha es un recordatorio: ese día aparece en «Hoy». Sin fecha, queda en «Para hacer». \
                     Para cambiar o tildar una tarea hace falta su id, que muestran ver_agenda y buscar_tareas.",
                    hoy()
                ),
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": herramientas()}),
        "tools/call" => {
            let nombre = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let (texto, mal) = match usar(ruta, nombre, &args) {
                Ok(t) => (t, false),
                Err(e) => (e, true),
            };
            json!({"content": [{"type": "text", "text": texto}], "isError": mal})
        }
        _ => return Some(error(id, -32601, &format!("No conozco «{metodo}»."))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": resultado}))
}

// ---------- las herramientas ----------

fn herramienta(nombre: &str, que: &str, props: Value, pide: &[&str], tipo: &str) -> Value {
    let anotaciones = match tipo {
        "leer" => json!({"readOnlyHint": true}),
        "borrar" => json!({"readOnlyHint": false, "destructiveHint": true}),
        _ => json!({"readOnlyHint": false, "destructiveHint": false}),
    };
    json!({
        "name": nombre,
        "description": que,
        "inputSchema": {"type": "object", "properties": props, "required": pide},
        "annotations": anotaciones,
    })
}

fn herramientas() -> Vec<Value> {
    let texto = |d: &str| json!({"type": "string", "description": d});
    let si_no = |d: &str| json!({"type": "boolean", "description": d});
    let fecha = texto(
        "AAAA-MM-DD, o como la diría una persona: hoy, mañana, vie, 28/12, en 2 semanas. Vacío la quita (y también la hora).",
    );
    let hora = texto("HH:MM. Con hora y sin fecha, es para hoy. Vacío la quita.");
    let repetir = json!({"type": "integer", "minimum": 0, "description":
        "Cada cuántos días vuelve: 1 todos los días, 7 cada semana, 14, 30... 0 = una vez. Al tildarla aparece la próxima."});
    let proyecto = texto("El proyecto: su id o su nombre (alcanza una parte que no tenga otro). Vacío = sin proyecto.");
    let ids = |d: &str| json!({"type": "array", "items": {"type": "string"}, "description": d});
    vec![
        herramienta(
            "ver_agenda",
            "Lo que hay para hacer: Hoy (con lo atrasado), Próximos 7 días, Para hacer (sin fecha, variado entre \
             proyectos), Esperando a alguien y el entreno de la semana. Cada tarea lleva su id.",
            json!({}),
            &[],
            "leer",
        ),
        herramienta(
            "buscar_tareas",
            "Busca tareas por texto y/o proyecto. Por defecto solo las que faltan hacer.",
            json!({"texto": texto("Parte del título."), "proyecto": proyecto,
                   "incluir_hechas": si_no("También las ya hechas.")}),
            &[],
            "leer",
        ),
        herramienta(
            "ver_calendario",
            "Lo de cada día entre dos fechas (hasta 62 días): lo anotado, lo hecho ese día y las próximas vueltas \
             de lo que se repite.",
            json!({"desde": texto("AAAA-MM-DD"), "hasta": texto("AAAA-MM-DD")}),
            &["desde", "hasta"],
            "leer",
        ),
        herramienta(
            "ver_terminadas",
            "Lo tildado en los últimos días, agrupado por día.",
            json!({"dias": {"type": "integer", "minimum": 1, "description": "Cuántos días para atrás (7 si no se dice)."}}),
            &[],
            "leer",
        ),
        herramienta(
            "ver_proyectos",
            "Los proyectos con su id, estado, nota, color, tareas abiertas y días con avance en las últimas dos \
             semanas. Con detalle, también las tareas abiertas de cada uno.",
            json!({"detalle": si_no("Mostrar las tareas abiertas de cada proyecto."),
                   "proyecto": texto("Solo este proyecto (id o nombre).")}),
            &[],
            "leer",
        ),
        herramienta(
            "anotar_tarea",
            "Anota una tarea. Con fecha (y opcionalmente hora) es un recordatorio; sin fecha queda en «Para hacer».",
            json!({"titulo": texto("Qué hay que hacer."), "proyecto": proyecto, "fecha": fecha, "hora": hora,
                   "repetir_dias": repetir, "esperando": si_no("Espera la respuesta de otra persona.")}),
            &["titulo"],
            "cambiar",
        ),
        herramienta(
            "editar_tarea",
            "Cambia una tarea. Solo cambia lo que se pasa.",
            json!({"id": texto("El id de la tarea."), "titulo": texto("El texto nuevo."), "proyecto": proyecto,
                   "fecha": fecha, "hora": hora, "repetir_dias": repetir,
                   "esperando": si_no("Espera la respuesta de otra persona."),
                   "en_curso": si_no("Se está haciendo ahora.")}),
            &["id"],
            "cambiar",
        ),
        herramienta(
            "tildar_tarea",
            "Marca una tarea como hecha (o la desmarca). Si se repite, aparece la próxima vuelta; cuenta como avance \
             del proyecto.",
            json!({"id": texto("El id de la tarea."), "hecha": si_no("false para desmarcarla (true si no se dice).")}),
            &["id"],
            "cambiar",
        ),
        herramienta(
            "ordenar_tareas",
            "Pone estas tareas primero, en este orden, dentro de su proyecto: esa es su prioridad en «Para hacer».",
            json!({"ids": ids("Los ids, de la más importante a la menos.")}),
            &["ids"],
            "cambiar",
        ),
        herramienta(
            "borrar_tarea",
            "Borra una tarea para siempre. Para lo que ya se hizo, mejor tildar_tarea.",
            json!({"id": texto("El id de la tarea.")}),
            &["id"],
            "borrar",
        ),
        herramienta(
            "crear_proyecto",
            "Crea un proyecto en el tablero, con el primer color libre.",
            json!({"nombre": texto("El nombre."), "nota": texto("De qué se trata o qué falta.")}),
            &["nombre"],
            "cambiar",
        ),
        herramienta(
            "editar_proyecto",
            "Cambia un proyecto: nombre, nota, color o estado. En pausa o terminado sale del tablero y sus tareas \
             dejan de aparecer en «Hoy» y «Para hacer».",
            json!({"proyecto": texto("El id o el nombre."), "nombre": texto("El nombre nuevo."),
                   "nota": texto("La nota nueva."), "color": texto("#RRGGBB"),
                   "estado": {"type": "string", "enum": ["activo", "esperando", "pausa", "terminado"]}}),
            &["proyecto"],
            "cambiar",
        ),
        herramienta(
            "ordenar_proyectos",
            "Pone estos proyectos primero en el tablero, en este orden.",
            json!({"proyectos": ids("Los ids o nombres, del primero al último.")}),
            &["proyectos"],
            "cambiar",
        ),
        herramienta(
            "anotar_avance",
            "«Hoy avancé» en un proyecto: cuenta un día de avance aunque no se haya tildado nada.",
            json!({"proyecto": texto("El id o el nombre.")}),
            &["proyecto"],
            "cambiar",
        ),
        herramienta(
            "borrar_proyecto",
            "Borra un proyecto y TODAS sus tareas, para siempre. Para sacarlo del tablero alcanza con ponerlo en \
             pausa o terminado.",
            json!({"proyecto": texto("El id o el nombre.")}),
            &["proyecto"],
            "borrar",
        ),
        herramienta("ver_notas", "Las notas sueltas, lo más nuevo primero.", json!({}), &[], "leer"),
        herramienta(
            "anotar_nota",
            "Anota una nota suelta (algo para recordar que no es una tarea).",
            json!({"texto": texto("La nota.")}),
            &["texto"],
            "cambiar",
        ),
        herramienta(
            "pasar_nota_a_tarea",
            "Convierte una nota en tarea (con su primera línea) y borra la nota.",
            json!({"id": texto("El id de la nota."), "proyecto": proyecto}),
            &["id"],
            "cambiar",
        ),
        herramienta(
            "borrar_nota",
            "Borra una nota para siempre.",
            json!({"id": texto("El id de la nota.")}),
            &["id"],
            "borrar",
        ),
        herramienta(
            "marcar_entreno",
            "Marca (o desmarca) el entreno de esta semana: lunes, miércoles o viernes.",
            json!({"dia": {"type": "string", "enum": ["lun", "mie", "vie"]},
                   "hecho": si_no("false para desmarcarlo (true si no se dice).")}),
            &["dia"],
            "cambiar",
        ),
    ]
}

// ---------- los argumentos ----------

fn txt(a: &Value, k: &str) -> Option<String> {
    a.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn pedir(a: &Value, k: &str) -> Result<String, String> {
    txt(a, k).ok_or_else(|| format!("Falta «{k}»."))
}

fn bool_de(a: &Value, k: &str) -> Option<bool> {
    a.get(k).and_then(Value::as_bool)
}

fn numero(a: &Value, k: &str) -> Result<Option<u32>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= 3660)
            .map(Some)
            .ok_or_else(|| format!("«{k}» va como un número de días.")),
    }
}

/// Una fecha como la escribiria una persona ("mañana", "vie", "28/12"). Si no se entiende queda tal cual, y la
/// agenda dice que esta mal.
fn dia(s: &str, hoy: &str) -> String {
    agenda::entender_fecha(s, hoy)
        .ok()
        .flatten()
        .unwrap_or_else(|| s.to_string())
}

/// Lo mismo con una hora ("18", "18.30").
fn hora(s: &str) -> String {
    agenda::entender_hora(s)
        .ok()
        .flatten()
        .unwrap_or_else(|| s.to_string())
}

/// Para cambiar: ausente = no se toca; vacio o null = se quita.
fn quitar_o_poner(a: &Value, k: &str, f: impl Fn(&str) -> String) -> Option<Option<String>> {
    match a.get(k)? {
        Value::Null => Some(None),
        v => Some(v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(f)),
    }
}

/// El id del proyecto pedido; vacio = sin proyecto.
fn id_de_proyecto(ag: &Agenda, a: &Value) -> Result<Option<String>, String> {
    match a.get("proyecto") {
        None => Ok(None),
        Some(v) => match v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            None => Ok(Some(String::new())),
            Some(q) => ag.proyecto(q).map(|p| Some(p.id.clone())),
        },
    }
}

// ---------- como se cuenta ----------

fn linea(ag: &Agenda, t: &Tarea, hoy: &str, con_proyecto: bool) -> String {
    let mut partes = vec![format!("[{}] {}", t.id, t.titulo)];
    if let Some(n) = ag.nombre_de(&t.proyecto).filter(|_| con_proyecto) {
        partes.push(format!("({n})"));
    }
    let mut datos = Vec::new();
    if let Some(f) = &t.fecha {
        datos.push(agenda::decir_fecha(f, t.hora.as_deref(), hoy));
    }
    if t.repetir > 0 {
        datos.push(agenda::decir_repetir(t.repetir));
    }
    if t.esperando {
        datos.push("esperando a alguien".into());
    }
    if t.en_curso && !t.hecha {
        datos.push("en curso".into());
    }
    if let Some(j) = &t.jira {
        datos.push(j.clave.clone());
    }
    if t.hecha {
        datos.push(format!("hecha {}", t.hecha_el.as_deref().unwrap_or("")));
    }
    if !datos.is_empty() {
        partes.push(format!("· {}", datos.join(" · ")));
    }
    format!("- {}", partes.join(" "))
}

fn seccion(s: &mut String, titulo: &str, v: &[&Tarea], ag: &Agenda, hoy: &str) {
    s.push_str(&format!("\n## {titulo} ({})\n", v.len()));
    if v.is_empty() {
        s.push_str("(nada)\n");
    }
    for t in v {
        s.push_str(&linea(ag, t, hoy, true));
        s.push('\n');
    }
}

fn hoy_largo(hoy: &str) -> String {
    const DIAS: [&str; 7] = [
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
        "domingo",
    ];
    format!("{} {hoy}", DIAS[agenda::de_la_semana(hoy) as usize])
}

// ---------- hacer ----------

fn usar(ruta: &Path, nombre: &str, a: &Value) -> Result<String, String> {
    let hoy = hoy();
    let hoy = hoy.as_str();
    match nombre {
        "ver_agenda" => {
            let ag = agenda::leer(ruta)?;
            let mut s = format!("Hoy es {}.\n", hoy_largo(hoy));
            seccion(&mut s, "Hoy", &ag.de_hoy(hoy), &ag, hoy);
            seccion(&mut s, "Próximos 7 días", &ag.proximos(hoy, 7), &ag, hoy);
            seccion(&mut s, "Para hacer", &ag.para_hacer(), &ag, hoy);
            seccion(&mut s, "Esperando a alguien", &ag.esperando(), &ag, hoy);
            let e = ag.entreno_de(hoy);
            let marca = |b: bool| if b { "✓" } else { "·" };
            s.push_str(&format!(
                "\n## Entreno de la semana\nlunes {} · miércoles {} · viernes {}\n",
                marca(e.lun),
                marca(e.mie),
                marca(e.vie)
            ));
            Ok(s)
        }
        "buscar_tareas" => {
            let ag = agenda::leer(ruta)?;
            let q = txt(a, "texto").map(|q| q.to_lowercase());
            let p = id_de_proyecto(&ag, a)?;
            let hechas = bool_de(a, "incluir_hechas").unwrap_or(false);
            let mut v: Vec<_> = ag
                .tareas
                .iter()
                .filter(|t| hechas || !t.hecha)
                .filter(|t| {
                    q.as_ref()
                        .is_none_or(|q| t.titulo.to_lowercase().contains(q))
                })
                .filter(|t| p.as_ref().is_none_or(|p| t.proyecto == *p))
                .collect();
            v.sort_by(|a, b| a.hecha.cmp(&b.hecha).then(a.fecha.cmp(&b.fecha)));
            if v.is_empty() {
                return Ok("No encontré tareas así.".into());
            }
            let total = v.len();
            let mut s: Vec<_> = v
                .iter()
                .take(100)
                .map(|t| linea(&ag, t, hoy, true))
                .collect();
            if total > 100 {
                s.push(format!("... y {} más: afiná la búsqueda.", total - 100));
            }
            Ok(s.join("\n"))
        }
        "ver_calendario" => {
            let ag = agenda::leer(ruta)?;
            let desde = dia(&pedir(a, "desde")?, hoy);
            let hasta = dia(&pedir(a, "hasta")?, hoy);
            let (Some(d), Some(h)) = (agenda::dia_de(&desde), agenda::dia_de(&hasta)) else {
                return Err("Las fechas van como AAAA-MM-DD.".into());
            };
            if h < d || h - d > 62 {
                return Err("El rango va de 1 a 62 días, «desde» antes que «hasta».".into());
            }
            let mut s = String::new();
            let mut actual = String::new();
            for (dia, t, prevista) in ag.calendario(&desde, &hasta) {
                if dia != actual {
                    s.push_str(&format!("\n## {}\n", hoy_largo(&dia)));
                    actual = dia;
                }
                s.push_str(&linea(&ag, t, hoy, true));
                if prevista {
                    s.push_str(" (próxima vuelta prevista)");
                }
                s.push('\n');
            }
            Ok(if s.is_empty() {
                "Nada en esas fechas.".into()
            } else {
                s
            })
        }
        "ver_terminadas" => {
            let ag = agenda::leer(ruta)?;
            let dias = numero(a, "dias")?.unwrap_or(7).max(1);
            let v = ag.terminadas(hoy, dias.into());
            if v.is_empty() {
                return Ok(format!("Nada tildado en los últimos {dias} días."));
            }
            let s: Vec<_> = v.iter().map(|t| linea(&ag, t, hoy, true)).collect();
            Ok(format!(
                "{} tildadas en los últimos {dias} días:\n{}",
                v.len(),
                s.join("\n")
            ))
        }
        "ver_proyectos" => {
            let ag = agenda::leer(ruta)?;
            let solo = match txt(a, "proyecto") {
                Some(q) => Some(ag.proyecto(&q)?.id.clone()),
                None => None,
            };
            let detalle = bool_de(a, "detalle").unwrap_or(false) || solo.is_some();
            let mut ps: Vec<_> = ag.proyectos.iter().collect();
            ps.sort_by(|a, b| {
                b.estado
                    .en_tablero()
                    .cmp(&a.estado.en_tablero())
                    .then(a.pos.total_cmp(&b.pos))
            });
            let mut s = String::new();
            for p in ps
                .into_iter()
                .filter(|p| solo.as_ref().is_none_or(|q| p.id == *q))
            {
                let abiertas = ag.del_proyecto(&p.id, hoy);
                s.push_str(&format!(
                    "\n## [{}] {} — {} · {} abiertas · {} días con avance en 2 semanas · color {}\n",
                    p.id,
                    p.nombre,
                    p.estado.decir(),
                    abiertas.len(),
                    ag.dias_de_avance(p, hoy),
                    p.color
                ));
                if !p.nota.is_empty() {
                    s.push_str(&format!("{}\n", p.nota));
                }
                if detalle {
                    for t in abiertas {
                        s.push_str(&linea(&ag, t, hoy, false));
                        s.push('\n');
                    }
                }
            }
            let sin = ag
                .tareas
                .iter()
                .filter(|t| !t.hecha && ag.nombre_de(&t.proyecto).is_none())
                .count();
            if solo.is_none() {
                s.push_str(&format!("\nSin proyecto: {sin} abiertas.\n"));
            }
            Ok(s)
        }
        "anotar_tarea" => agenda::cambiar(ruta, |ag| {
            let proyecto = id_de_proyecto(ag, a)?.unwrap_or_default();
            let nueva = Nueva {
                titulo: pedir(a, "titulo")?,
                proyecto,
                fecha: txt(a, "fecha").map(|f| dia(&f, hoy)),
                hora: txt(a, "hora").map(|h| hora(&h)),
                esperando: bool_de(a, "esperando").unwrap_or(false),
                repetir: numero(a, "repetir_dias")?.unwrap_or(0),
            };
            let id = ag.anotar(nueva, hoy)?;
            Ok(format!(
                "Anotada:\n{}",
                linea(ag, ag.tarea(&id)?, hoy, true)
            ))
        }),
        "editar_tarea" => agenda::cambiar(ruta, |ag| {
            let id = pedir(a, "id")?;
            let c = Cambios {
                titulo: txt(a, "titulo"),
                proyecto: id_de_proyecto(ag, a)?,
                fecha: quitar_o_poner(a, "fecha", |s| dia(s, hoy)),
                hora: quitar_o_poner(a, "hora", hora),
                esperando: bool_de(a, "esperando"),
                repetir: numero(a, "repetir_dias")?,
                en_curso: bool_de(a, "en_curso"),
            };
            ag.editar(&id, c, hoy)?;
            Ok(format!(
                "Quedó así:\n{}",
                linea(ag, ag.tarea(&id)?, hoy, true)
            ))
        }),
        "tildar_tarea" => agenda::cambiar(ruta, |ag| {
            let id = pedir(a, "id")?;
            let hecha = bool_de(a, "hecha").unwrap_or(true);
            let prox = ag.tildar(&id, hecha, hoy)?;
            let t = ag.tarea(&id)?;
            Ok(match (hecha, prox) {
                (true, Some(f)) => format!(
                    "Hecha: «{}». Vuelve {}.",
                    t.titulo,
                    agenda::decir_fecha(&f, None, hoy)
                ),
                (true, None) => format!("Hecha: «{}».", t.titulo),
                (false, _) => format!("Desmarcada: «{}».", t.titulo),
            })
        }),
        "ordenar_tareas" => agenda::cambiar(ruta, |ag| {
            let ids: Vec<String> = a
                .get("ids")
                .and_then(Value::as_array)
                .map(|v| {
                    v.iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            if ids.is_empty() {
                return Err("Faltan los ids.".into());
            }
            ag.ordenar_tareas(&ids)?;
            Ok(format!(
                "Listo: {} tareas van primero, en ese orden.",
                ids.len()
            ))
        }),
        "borrar_tarea" => agenda::cambiar(ruta, |ag| {
            let t = ag.borrar_tarea(&pedir(a, "id")?)?;
            Ok(format!("Borrada: «{}».", t.titulo))
        }),
        "crear_proyecto" => agenda::cambiar(ruta, |ag| {
            let nombre = pedir(a, "nombre")?;
            let id = ag.crear_proyecto(&nombre, &txt(a, "nota").unwrap_or_default(), hoy)?;
            Ok(format!("Proyecto creado: [{id}] {nombre}."))
        }),
        "editar_proyecto" => agenda::cambiar(ruta, |ag| {
            let id = ag.proyecto(&pedir(a, "proyecto")?)?.id.clone();
            let estado = match txt(a, "estado") {
                Some(e) => Some(
                    Estado::entender(&e)
                        .ok_or("El estado es activo, esperando, pausa o terminado.")?,
                ),
                None => None,
            };
            let c = CambiosProyecto {
                nombre: txt(a, "nombre"),
                nota: a.get("nota").and_then(Value::as_str).map(String::from),
                color: txt(a, "color"),
                estado,
            };
            ag.editar_proyecto(&id, c)?;
            let p = ag.proyecto(&id)?;
            Ok(format!(
                "Quedó: [{}] {} — {}.",
                p.id,
                p.nombre,
                p.estado.decir()
            ))
        }),
        "ordenar_proyectos" => agenda::cambiar(ruta, |ag| {
            let mut ids = Vec::new();
            for q in a
                .get("proyectos")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                ids.push(ag.proyecto(q)?.id.clone());
            }
            if ids.is_empty() {
                return Err("Faltan los proyectos.".into());
            }
            ag.ordenar_proyectos(&ids)?;
            Ok("Listo: el tablero quedó en ese orden.".into())
        }),
        "anotar_avance" => agenda::cambiar(ruta, |ag| {
            let p = ag.proyecto(&pedir(a, "proyecto")?)?;
            let (id, nombre) = (p.id.clone(), p.nombre.clone());
            ag.avance(&id, hoy);
            Ok(format!("Anotado: hoy avanzaste en {nombre}."))
        }),
        "borrar_proyecto" => agenda::cambiar(ruta, |ag| {
            let p = ag.proyecto(&pedir(a, "proyecto")?)?;
            let (id, nombre) = (p.id.clone(), p.nombre.clone());
            let n = ag.borrar_proyecto(&id)?;
            Ok(format!("Borrado «{nombre}», con {n} tareas."))
        }),
        "ver_notas" => {
            let ag = agenda::leer(ruta)?;
            let mut v: Vec<_> = ag.notas.iter().collect();
            v.sort_by_key(|n| std::cmp::Reverse(n.en));
            if v.is_empty() {
                return Ok("No hay notas.".into());
            }
            Ok(v.iter()
                .map(|n| format!("- [{}] {}", n.id, n.texto.replace('\n', "\n  ")))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "anotar_nota" => agenda::cambiar(ruta, |ag| {
            let id = ag.anotar_nota(&pedir(a, "texto")?, ahora_ms())?;
            Ok(format!("Nota anotada [{id}]."))
        }),
        "pasar_nota_a_tarea" => agenda::cambiar(ruta, |ag| {
            let proyecto = id_de_proyecto(ag, a)?.unwrap_or_default();
            let n = ag.borrar_nota(&pedir(a, "id")?)?;
            let titulo = n.texto.lines().next().unwrap_or("").to_string();
            let id = ag.anotar(
                Nueva {
                    titulo,
                    proyecto,
                    ..Nueva::default()
                },
                hoy,
            )?;
            Ok(format!(
                "Pasó a tarea:\n{}",
                linea(ag, ag.tarea(&id)?, hoy, true)
            ))
        }),
        "borrar_nota" => agenda::cambiar(ruta, |ag| {
            let n = ag.borrar_nota(&pedir(a, "id")?)?;
            Ok(format!(
                "Nota borrada: «{}».",
                n.texto.lines().next().unwrap_or("")
            ))
        }),
        "marcar_entreno" => agenda::cambiar(ruta, |ag| {
            let d = pedir(a, "dia")?;
            let hecho = bool_de(a, "hecho").unwrap_or(true);
            ag.marcar_entreno(&d, hecho, hoy)?;
            Ok(if hecho {
                "Entreno marcado."
            } else {
                "Entreno desmarcado."
            }
            .into())
        }),
        _ => Err(format!("No conozco la herramienta «{nombre}».")),
    }
}
