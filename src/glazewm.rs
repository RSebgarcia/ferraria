//! Lo que Caelestia le pide a GlazeWM (CAE-18): leer y cambiar el modo de las ventanas.
//!
//! El modo de las ventanas nuevas es `initial_state` en la configuracion de GlazeWM; las que ya
//! estan abiertas se convierten una por una con su linea de comandos.

use std::os::windows::process::CommandExt;
use std::process::Command;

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
