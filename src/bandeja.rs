//! La bandeja del sistema (CAE-21): los iconos de los programas en segundo plano.
//!
//! En Windows 11 la bandeja no se puede leer desde afuera: `systray-util` (de glzr, la misma que
//! usa Zebar) se hace pasar por la bandeja, recibe los iconos que mandan los programas y se los
//! reenvia a la de Windows. Tambien sabe mandarles los clics como si vinieran de la bandeja.

use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::{Arc, Mutex};
use systray_util::{StableId, Systray, SystrayEvent, SystrayIcon, SystrayIconAction};
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct Icono {
    /// Identificador mientras el programa esta abierto (para mandarle clics).
    pub id: String,
    /// Clave que sobrevive a un reinicio (para recordar si esta oculto).
    pub clave: String,
    /// El nombre que muestra: la primera parte del texto de ayuda del icono.
    pub nombre: String,
    /// El texto de ayuda completo, como el que muestra Windows al pasar el mouse.
    pub texto: String,
    /// La ventana del programa que puso el icono (para "Salir").
    pub ventana: Option<isize>,
    pub imagen: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// Lo mismo que la bandeja de Windows le manda a un icono.
pub enum Accion {
    ClicIzquierdo(String),
    DobleClic(String),
    ClicDerecho(String),
    ClicMedio(String),
    /// El mouse entra (true) o sale (false) del icono: algunos programas muestran su ventanita
    Encima(String, bool),
}

/// Arranca la bandeja en su propio hilo. `aviso` se llama cada vez que cambia la lista de iconos
/// (que queda en `iconos`); lo que devuelve sirve para mandarles clics.
pub fn arrancar(
    iconos: Arc<Mutex<Vec<Icono>>>,
    aviso: impl Fn() + Send + 'static,
) -> mpsc::UnboundedSender<Accion> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Accion>();
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().build() else {
            return;
        };
        rt.block_on(async move {
            let Ok(mut bandeja) = Systray::new() else {
                return;
            };
            loop {
                tokio::select! {
                    ev = bandeja.events() => {
                        let Some(ev) = ev else { break };
                        if let Ok(mut lista) = iconos.lock() {
                            match ev {
                                SystrayEvent::IconAdd(i) | SystrayEvent::IconUpdate(i) => {
                                    let nuevo = convertir(&i);
                                    match lista.iter_mut().find(|x| x.id == nuevo.id) {
                                        Some(x) => *x = nuevo,
                                        None => lista.push(nuevo),
                                    }
                                }
                                SystrayEvent::IconRemove(id) => {
                                    let id = id.to_string();
                                    lista.retain(|x| x.id != id);
                                }
                            }
                        }
                        aviso();
                    }
                    Some(a) = rx.recv() => {
                        let (id, accion) = match a {
                            Accion::ClicIzquierdo(id) => (id, SystrayIconAction::LeftClick),
                            Accion::DobleClic(id) => (id, SystrayIconAction::LeftDoubleClick),
                            Accion::ClicDerecho(id) => (id, SystrayIconAction::RightClick),
                            Accion::ClicMedio(id) => (id, SystrayIconAction::MiddleClick),
                            Accion::Encima(id, true) => (id, SystrayIconAction::HoverEnter),
                            Accion::Encima(id, false) => (id, SystrayIconAction::HoverLeave),
                        };
                        if let Ok(id) = id.parse::<StableId>() {
                            let _ = bandeja.send_action(&id, &accion);
                        }
                    }
                }
            }
        });
    });
    tx
}

/// "OneDrive - Personal\nAl dia" -> "OneDrive - Personal" -> nombre "OneDrive".
fn nombre(tooltip: &str) -> String {
    let linea = tooltip.lines().next().unwrap_or_default();
    let corte = [" - ", " – ", " — ", ": "]
        .iter()
        .filter_map(|s| linea.find(s))
        .min()
        .unwrap_or(linea.len());
    // Sin la version del final ("ShareX 22.5", "GlazeWM v3.10.1"): si no, al actualizarse el
    // programa cambiaria la clave y se perderia si estaba oculto.
    let mut palabras: Vec<&str> = linea[..corte].split_whitespace().collect();
    while palabras.len() > 1 && palabras.last().is_some_and(|p| es_version(p)) {
        palabras.pop();
    }
    palabras.join(" ")
}

fn es_version(p: &str) -> bool {
    let p = p.strip_prefix(['v', 'V']).unwrap_or(p);
    p.starts_with(|c: char| c.is_ascii_digit()) && p.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn convertir(i: &SystrayIcon) -> Icono {
    let nombre = nombre(&i.tooltip);
    // La misma clave que la version web: por nombre, o por el dibujo si no tiene texto
    let clave = if nombre.is_empty() {
        format!("h:{}", i.icon_image_hash.clone().unwrap_or_default())
    } else {
        format!("n:{}", nombre.to_lowercase())
    };
    Icono {
        id: i.stable_id.to_string(),
        clave,
        texto: i.tooltip.trim().to_string(),
        ventana: i.window_handle,
        nombre: if nombre.is_empty() {
            "Ícono de bandeja".into()
        } else {
            nombre
        },
        imagen: i.icon_image.as_ref().map(|img| {
            SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height())
        }),
    }
}

/// Termina del todo el programa duenio de esa ventana (el boton "Salir").
pub fn terminar(ventana: isize) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(ventana as _, &mut pid);
        // Nunca a Caelestia misma ni a "nadie"
        if pid == 0 || pid == std::process::id() {
            return;
        }
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 0);
            CloseHandle(h);
        }
    }
}
