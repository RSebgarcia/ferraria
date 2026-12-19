//! Lo que Ferraria le pide a GlazeWM: abrirlo con su configuracion y sus espacios por monitor
//! (CAE-70), y leer y cambiar el modo de las ventanas (CAE-18).
//!
//! El modo de las ventanas nuevas es `initial_state` en la configuracion de GlazeWM; las que ya
//! estan abiertas se convierten una por una con su linea de comandos.

use crate::{juegos, ventanas};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE;

/// Sin ventana de consola que aparezca y desaparezca.
const SIN_CONSOLA: u32 = 0x0800_0000;

/// La configuracion de GlazeWM que trae Ferraria.
const CONFIG: &str = include_str!("../glazewm.yaml");
/// El modo de GlazeWM sin ningun atajo, para que jugando las teclas sean del juego.
const MODO_JUEGO: &str = "ferraria-juego";

pub struct GlazeWm {
    pub cli: String,
    pub config: String,
}

impl GlazeWm {
    /// Si la configuracion todavia no existe, la crea con la que trae Ferraria. Nunca pisa una que ya este;
    /// solo le cambia los margenes si siguen siendo los de antes de reservar los bordes (CAE-36).
    pub fn preparar(&self) -> Result<(), String> {
        let ruta = Path::new(&self.config);
        if ruta.exists() {
            let texto = std::fs::read_to_string(ruta).map_err(|e| e.to_string())?;
            if let Some(nuevo) = sin_margenes_viejos(&texto) {
                std::fs::write(ruta, nuevo).map_err(|e| e.to_string())?;
                if abierto() {
                    self.ordenar(&["wm-reload-config"]);
                }
            }
            return Ok(());
        }
        if let Some(d) = ruta.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(ruta, CONFIG).map_err(|e| e.to_string())
    }

    /// Abre GlazeWM con la configuracion de Ferraria, si esta instalado y no estaba abierto.
    pub fn abrir(&self) -> Result<(), String> {
        if abierto() {
            return Ok(());
        }
        // El programa esta una carpeta mas arriba que su linea de comandos
        let exe = Path::new(&self.cli)
            .parent()
            .and_then(Path::parent)
            .map(|d| d.join("glazewm.exe"))
            .filter(|p| p.is_file())
            .ok_or("no encontre GlazeWM: quedan los escritorios de Windows")?;
        let ancho = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
        let (verbo, exe) = (ancho("open"), ancho(&exe.to_string_lossy()));
        let args = ancho(&format!("start --config=\"{}\"", self.config));
        // Por el shell: GlazeWM pide permisos (uiAccess) que un proceso comun no puede darle
        let r = unsafe {
            ShellExecuteW(
                null_mut(),
                verbo.as_ptr(),
                exe.as_ptr(),
                args.as_ptr(),
                null(),
                SW_SHOWNOACTIVATE,
            )
        };
        if r as isize > 32 {
            Ok(())
        } else {
            Err(format!("no pude abrir GlazeWM (error {})", r as isize))
        }
    }

    /// Con un juego adelante, GlazeWM no se queda con ninguna tecla (CAE-128).
    pub fn jugando(&self, si: bool) {
        let orden = if si {
            "wm-enable-binding-mode"
        } else {
            "wm-disable-binding-mode"
        };
        self.ordenar(&[orden, "--name", MODO_JUEGO]);
    }

    /// Le dice a GlazeWM que no toque las ventanas de los juegos (CAE-128): en pantalla completa exclusiva, si las
    /// acomoda, el juego se minimiza y no se deja abrir. Se fija cada tanto por si hay uno nuevo. Bloquea: va en su
    /// propio hilo.
    pub fn soltar_juegos(&self) {
        let mut antes = Vec::new();
        loop {
            let juegos = juegos::instalados();
            let ahora: Vec<_> = (juegos.iter())
                .map(|j| (j.carpeta.clone(), j.estado.clone()))
                .collect();
            // Recorrer las carpetas cuesta: solo si cambio algo
            if ahora != antes {
                antes = ahora;
                let nuevo = std::fs::read_to_string(&self.config)
                    .ok()
                    .and_then(|t| con_juegos(&t, &juegos::programas(&juegos)));
                if nuevo.is_some_and(|n| std::fs::write(&self.config, n).is_ok()) && abierto() {
                    self.ordenar(&["wm-reload-config"]);
                    // Si ya se estaba jugando, recien ahora existe el modo
                    self.jugando(juegos::adelante());
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(300));
        }
    }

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
        for (indice, m) in json["data"]["monitors"].as_array()?.iter().enumerate() {
            let hijos = m["children"].as_array().into_iter().flatten();
            let abiertos: Vec<String> = hijos
                .filter_map(|w| w["name"].as_str().map(String::from))
                .collect();
            let (x, y) = (m["x"].as_i64()? as i32, m["y"].as_i64()? as i32);
            for w in m["children"].as_array().into_iter().flatten() {
                let nombre = w["name"].as_str().unwrap_or_default().to_string();
                juntar_ventanas(w, &nombre, &mut e.ventanas);
                if tiene(w, &|c| c["type"] == "window") {
                    e.ocupados.push(nombre.clone());
                }
                if w["isDisplayed"] == true {
                    e.monitores.push(Pantalla {
                        esquina: (x, y),
                        foco: tiene(w, &|c| c["hasFocus"] == true),
                        espacio: nombre,
                        indice,
                        abiertos: abiertos.clone(),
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
            // Sin GlazeWM no se lanza nada: alcanza con ver si su puerto contesta
            if !abierto() {
                std::thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }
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
                // Se corto: que la barra se entere de que GlazeWM ya no esta
                aviso();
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

    /// Le avisa a GlazeWM que la ventana esta maximizada (CAE-70). Con bordes reservados no se da
    /// cuenta: la toma por flotante y la recorta al empezar a manejarla o al cambiar de espacio.
    /// A una `nueva` se la mira varias veces, porque el recorte puede tardar. Va en un hilo aparte.
    pub fn respetar_maximizada(&self, hwnd: isize, id: &str, nueva: bool) {
        let esperas: &[u64] = if nueva { &[0, 300, 700] } else { &[0] };
        for &ms in esperas {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            // El recorte solo cuenta en las nuevas: despues puede ser que la hayan restaurado a mano
            if ventanas::maximizada(hwnd) || (nueva && ventanas::recortada(hwnd)) {
                self.ordenar(&["--id", id, "set-fullscreen", "--maximized=true"]);
                return;
            }
        }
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

/// Si GlazeWM esta abierto: atiende siempre en el puerto 6123.
fn abierto() -> bool {
    let dir = std::net::SocketAddr::from(([127, 0, 0, 1], 6123));
    std::net::TcpStream::connect_timeout(&dir, std::time::Duration::from_millis(200)).is_ok()
}

/// Los margenes que traia la configuracion contaban la barra y el marco; ahora los reserva Ferraria y GlazeWM los
/// sumaria dos veces. None = no estan, o se cambiaron a mano.
fn sin_margenes_viejos(texto: &str) -> Option<String> {
    let lados = |v: [&str; 4]| {
        let [a, d, b, i] = v;
        format!(
            "  outer_gap:\n    top: '{a}'\n    right: '{d}'\n    bottom: '{b}'\n    left: '{i}'\n"
        )
    };
    let fin = if texto.contains("\r\n") { "\r\n" } else { "\n" };
    let viejos = lados(["20px", "20px", "20px", "60px"]).replace('\n', fin);
    let nuevos = lados(["10px"; 4]).replace('\n', fin);
    texto
        .contains(&viejos)
        .then(|| texto.replace(&viejos, &nuevos))
}

/// La configuracion con la regla de los juegos al dia, en la lista de lo que GlazeWM ignora. None = ya estaba igual,
/// no hay juegos o no esta esa lista.
fn con_juegos(texto: &str, programas: &[String]) -> Option<String> {
    const MARCA: &str = "# Juegos: lo escribe Ferraria (CAE-128)";
    if programas.is_empty() {
        return None;
    }
    let fin = if texto.contains("\r\n") { "\r\n" } else { "\n" };
    let nombres: Vec<String> = programas.iter().map(|p| literal(p)).collect();
    let regla = format!(
        "      - window_process: {{ regex: '^({})$' }} {MARCA}{fin}",
        nombres.join("|")
    );
    let sin: String = texto
        .split_inclusive('\n')
        .filter(|l| !l.contains(MARCA))
        .collect();
    let lista = format!("  - commands: ['ignore']{fin}    match:{fin}");
    let en = sin.find(&lista)? + lista.len();
    let mut nuevo = format!("{}{regla}{}", &sin[..en], &sin[en..]);
    // Y el modo sin atajos que se prende jugando
    let modos = format!("{fin}binding_modes:{fin}");
    if let Some(en) = nuevo.find(&modos).map(|p| p + modos.len()) {
        let modo = format!("  - name: '{MODO_JUEGO}' {MARCA}{fin}    keybindings: [] {MARCA}{fin}");
        nuevo.insert_str(en, &modo);
    }
    (nuevo != texto).then_some(nuevo)
}

/// El texto tal cual para una expresion regular, adentro de comillas simples de YAML.
fn literal(t: &str) -> String {
    let mut s = String::new();
    for c in t.chars() {
        if c == '\'' {
            s.push('\'');
        } else if r"\.+*?()|[]{}^$".contains(c) {
            s.push('\\');
        }
        s.push(c);
    }
    s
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
    /// Las ventanas que maneja GlazeWM, por la de Windows.
    pub ventanas: HashMap<isize, Manejada>,
}

/// Una ventana que maneja GlazeWM.
#[derive(Clone)]
pub struct Manejada {
    pub id: String,
    /// El nombre de su espacio
    pub espacio: String,
    /// Si para GlazeWM es flotante (y no mosaico, minimizada o maximizada).
    pub flotante: bool,
}

/// Un monitor de GlazeWM y lo que muestra.
pub struct Pantalla {
    /// Su esquina de arriba a la izquierda, para reconocerlo entre los monitores de Windows.
    pub esquina: (i32, i32),
    /// El espacio que se ve.
    pub espacio: String,
    /// Si el foco esta en este monitor.
    pub foco: bool,
    /// Que numero de monitor es para GlazeWM.
    pub indice: usize,
    /// Los espacios que GlazeWM tiene abiertos en este monitor.
    pub abiertos: Vec<String>,
}

impl Pantalla {
    /// Los espacios de su barra: los configurados para el monitor y, ademas, cualquier otro que
    /// GlazeWM tenga abierto ahi (por ejemplo, al desconectar el otro monitor).
    pub fn espacios(&self, configurados: &[Vec<String>]) -> Vec<String> {
        let mut v = configurados.get(self.indice).cloned().unwrap_or_default();
        for n in &self.abiertos {
            if !v.contains(n) {
                v.push(n.clone());
            }
        }
        v
    }
}

fn juntar_ventanas(c: &serde_json::Value, espacio: &str, v: &mut HashMap<isize, Manejada>) {
    if let (Some(h), Some(id)) = (c["handle"].as_i64(), c["id"].as_str()) {
        if c["type"] == "window" {
            let m = Manejada {
                id: id.to_string(),
                espacio: espacio.to_string(),
                flotante: c["state"]["type"] == "floating",
            };
            v.insert(h as isize, m);
        }
    }
    for h in c["children"].as_array().into_iter().flatten() {
        juntar_ventanas(h, espacio, v);
    }
}

/// Si el contenedor o alguno de los de adentro cumple la condicion.
fn tiene(c: &serde_json::Value, cond: &dyn Fn(&serde_json::Value) -> bool) -> bool {
    cond(c)
        || c["children"]
            .as_array()
            .is_some_and(|h| h.iter().any(|x| tiene(x, cond)))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cada_monitor_muestra_lo_suyo() {
        let conf = vec![vec!["6".to_string(), "7".into()], vec!["1".into()]];
        let p = |indice, abiertos: &[&str]| Pantalla {
            esquina: (0, 0),
            espacio: String::new(),
            foco: false,
            indice,
            abiertos: abiertos.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(p(0, &["6"]).espacios(&conf), ["6", "7"]);
        // Un espacio del monitor que se desconecto no desaparece
        assert_eq!(p(0, &["6", "1"]).espacios(&conf), ["6", "7", "1"]);
        assert_eq!(p(2, &["3"]).espacios(&conf), ["3"]);
    }

    #[test]
    fn solo_cambia_los_margenes_de_fabrica() {
        let viejo = "gaps:\r\n  outer_gap:\r\n    top: '20px'\r\n    right: '20px'\r\n    bottom: '20px'\r\n    left: '60px'\r\n";
        let nuevo = super::sin_margenes_viejos(viejo).unwrap();
        assert!(nuevo.contains("    left: '10px'\r\n") && !nuevo.contains("20px"));
        assert!(super::sin_margenes_viejos(&viejo.replace("60px", "70px")).is_none());
        assert!(super::sin_margenes_viejos(super::CONFIG).is_none());
    }

    #[test]
    fn la_regla_de_los_juegos_no_se_repite() {
        let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let uno = con_juegos(CONFIG, &p(&["bg3", "Don't (x64)"])).unwrap();
        assert!(uno.contains(r"regex: '^(bg3|Don''t \(x64\))$' }"));
        assert!(con_juegos(&uno, &p(&["bg3", "Don't (x64)"])).is_none());
        let dos = con_juegos(&uno, &p(&["PEAK"])).unwrap();
        assert!(dos.contains("'^(PEAK)$'") && !dos.contains("bg3"));
        assert_eq!(dos.lines().count(), CONFIG.lines().count() + 3);
        assert!(con_juegos(CONFIG, &[]).is_none());
        assert!(con_juegos("gaps:", &p(&["PEAK"])).is_none());
    }

    #[test]
    #[ignore = "mira los juegos de esta PC"]
    fn los_de_esta_pc() {
        println!("{}", juegos::programas(&juegos::instalados()).join("\n"));
    }

    #[test]
    fn la_config_propia_arranca_en_flotante() {
        assert_eq!(buscar_modo(CONFIG).unwrap().1, "floating");
    }
}
