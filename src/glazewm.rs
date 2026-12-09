//! Lo que Caelestia le pide a GlazeWM (CAE-18): leer y cambiar el modo de las ventanas.
//!
//! El modo de las ventanas nuevas es `initial_state` en la configuracion de GlazeWM; las que ya
//! estan abiertas se convierten una por una con su linea de comandos.

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

/// Sin ventana de consola que aparezca y desaparezca.
const SIN_CONSOLA: u32 = 0x0800_0000;

pub struct GlazeWm {
    pub cli: String,
    pub config: String,
}

impl GlazeWm {
    /// "tiling" o "floating", segun la configuracion. Si no se puede leer, "tiling" (lo de fabrica).
    pub fn modo(&self) -> String {
        std::fs::read_to_string(&self.config)
            .ok()
            .and_then(|t| buscar_modo(&t).map(|(_, m)| m.to_string()))
            .unwrap_or_else(|| "tiling".into())
    }

    /// Cambia el modo de las ventanas nuevas y convierte las abiertas. Tarda: va en un hilo aparte.
    pub fn cambiar_modo(&self, modo: &str) -> Result<(), String> {
        let texto = std::fs::read_to_string(&self.config).map_err(|e| e.to_string())?;
        let (rango, actual) = buscar_modo(&texto).ok_or("no esta initial_state en la config")?;
        if actual != modo {
            let mut nuevo = texto.clone();
            nuevo.replace_range(rango, modo);
            std::fs::write(&self.config, nuevo).map_err(|e| e.to_string())?;
            self.correr(&["command", "wm-reload-config"])?;
        }
        // Las ventanas abiertas: minimizadas y en pantalla completa quedan como estan
        let (de, orden) = if modo == "floating" {
            ("tiling", "set-floating")
        } else {
            ("floating", "set-tiling")
        };
        let salida = self.correr(&["query", "windows"])?;
        let json: serde_json::Value = serde_json::from_str(&salida).map_err(|e| e.to_string())?;
        for v in json["data"]["windows"].as_array().into_iter().flatten() {
            if v["state"]["type"] == de {
                if let Some(id) = v["id"].as_str() {
                    let _ = self.correr(&["command", "--id", id, orden]);
                }
            }
        }
        Ok(())
    }

    /// Como esta cada monitor: que espacio muestra, si tiene el foco, y que espacios tienen ventanas.
    pub fn escritorios(&self) -> Option<Escritorios> {
        let salida = self.correr(&["query", "monitors"]).ok()?;
        let json: serde_json::Value = serde_json::from_str(&salida).ok()?;
        let mut e = Escritorios::default();
        for m in json["data"]["monitors"].as_array()? {
            let (x, y) = (m["x"].as_i64()? as i32, m["y"].as_i64()? as i32);
            for w in m["children"].as_array().into_iter().flatten() {
                let nombre = w["name"].as_str().unwrap_or_default().to_string();
                if tiene(w, &|c| c["type"] == "window") {
                    e.ocupados.push(nombre.clone());
                }
                if w["isDisplayed"] == true {
                    e.monitores.push(Pantalla {
                        esquina: (x, y),
                        foco: tiene(w, &|c| c["hasFocus"] == true),
                        ventana: activa(w)
                            .and_then(|v| v["handle"].as_i64())
                            .map(|h| h as isize),
                        espacio: nombre,
                    });
                }
            }
        }
        Some(e)
    }

    /// Escucha a GlazeWM y llama a `aviso` cada vez que cambia algo de los espacios o el foco.
    /// Si GlazeWM se cierra o se reinicia, vuelve a engancharse solo. Bloquea: va en su propio hilo.
    pub fn escuchar(&self, aviso: impl Fn()) {
        let eventos = [
            "focus_changed",
            "workspace_activated",
            "workspace_deactivated",
            "workspace_updated",
            "window_managed",
            "window_unmanaged",
            "focused_container_moved",
            "monitor_added",
            "monitor_removed",
        ];
        loop {
            let hijo = Command::new(&self.cli)
                .args(["sub", "-e"])
                .args(eventos)
                .stdout(Stdio::piped())
                .creation_flags(SIN_CONSOLA)
                .spawn();
            if let Ok(mut h) = hijo {
                aviso();
                if let Some(out) = h.stdout.take() {
                    for _ in BufReader::new(out).lines().map_while(Result::ok) {
                        aviso();
                    }
                }
                let _ = h.wait();
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }

    /// Un comando de GlazeWM (por ejemplo `focus --workspace 2`). Si falla, no pasa nada: la barra
    /// sigue mostrando lo que GlazeWM informa.
    pub fn ordenar(&self, args: &[&str]) {
        let mut todo = vec!["command"];
        todo.extend_from_slice(args);
        let _ = self.correr(&todo);
    }

    fn correr(&self, args: &[&str]) -> Result<String, String> {
        let s = Command::new(&self.cli)
            .args(args)
            .creation_flags(SIN_CONSOLA)
            .output()
            .map_err(|e| format!("no pude correr GlazeWM: {e}"))?;
        Ok(String::from_utf8_lossy(&s.stdout).into_owned())
    }
}

/// Donde esta el valor de `initial_state: 'tiling'` (sin las comillas) y cual es.
fn buscar_modo(texto: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let clave = "initial_state:";
    let ini = texto.find(clave)? + clave.len();
    let resto = &texto[ini..];
    let abre = resto.find(['\'', '"'])?;
    let fin = resto[abre + 1..].find(['\'', '"'])?;
    let valor = &resto[abre + 1..abre + 1 + fin];
    if valor != "tiling" && valor != "floating" {
        return None;
    }
    let desde = ini + abre + 1;
    Some((desde..desde + valor.len(), valor))
}

/// Lo que la barra necesita saber de los espacios de trabajo.
#[derive(Default)]
pub struct Escritorios {
    /// Lo que muestra cada monitor de GlazeWM.
    pub monitores: Vec<Pantalla>,
    /// Nombres de los espacios que tienen alguna ventana.
    pub ocupados: Vec<String>,
}

/// Un monitor de GlazeWM y lo que muestra.
pub struct Pantalla {
    /// Su esquina de arriba a la izquierda, para reconocerlo entre los monitores de Windows.
    pub esquina: (i32, i32),
    /// El espacio que se ve.
    pub espacio: String,
    /// Si el foco esta en este monitor.
    pub foco: bool,
    /// La ventana activa de ese espacio (la que tiene o tuvo el foco ultima), si hay alguna.
    pub ventana: Option<isize>,
}

/// La ventana activa de un contenedor: se sigue el orden de foco hacia adentro hasta una ventana.
fn activa(c: &serde_json::Value) -> Option<&serde_json::Value> {
    if c["type"] == "window" {
        return Some(c);
    }
    let id = c["childFocusOrder"].as_array()?.first()?;
    let hijo = c["children"].as_array()?.iter().find(|h| &h["id"] == id)?;
    activa(hijo)
}

/// Si el contenedor o alguno de los de adentro cumple la condicion.
fn tiene(c: &serde_json::Value, cond: &dyn Fn(&serde_json::Value) -> bool) -> bool {
    cond(c)
        || c["children"]
            .as_array()
            .is_some_and(|h| h.iter().any(|x| tiene(x, cond)))
}
