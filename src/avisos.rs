//! Las notificaciones de Windows (CAE-55): un hilo mira si llegaron nuevas y guarda las que hay. Lo que
//! dicen queda solo en la memoria; en el disco va nada mas que cuales se descartaron.
//!
//! Pedirle la lista a Windows cuesta (las manda todas), asi que se mira si cambio el archivo donde las
//! guarda y recien ahi se la pide.

use crate::idioma::{frase, tr};
use crate::{apps, estado, silencio};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::core::HSTRING;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{NotificationKinds, UserNotification};

#[derive(Clone)]
pub struct Aviso {
    /// El numero que le da Windows
    id: u32,
    /// Cuando llego (100 ns desde 1601): sirve tambien para reconocerla entre reinicios
    pub hora: i64,
    pub app: apps::App,
    pub titulo: String,
    pub cuerpo: String,
}

struct Guardado {
    todos: Vec<Aviso>,
    descartados: Vec<i64>,
    vistos: i64,
}

static GUARDADO: Mutex<Guardado> = Mutex::new(Guardado {
    todos: Vec::new(),
    descartados: Vec::new(),
    vistos: 0,
});
static NO_MOLESTAR: AtomicBool = AtomicBool::new(false);
/// Mientras se cambia el de Windows no se lo lee: se leeria el valor viejo.
static CAMBIANDO: Mutex<()> = Mutex::new(());

/// Arranca el hilo. `llego` recibe cada notificacion nueva y `cambio` avisa que la lista es otra.
pub fn arrancar(llego: impl Fn(Aviso) + Send + 'static, cambio: impl Fn() + Send + 'static) {
    let e = estado::leer();
    NO_MOLESTAR.store(e.no_molestar, Ordering::Relaxed);
    if let Ok(mut g) = GUARDADO.lock() {
        g.descartados = e.avisos_descartados;
        g.vistos = e.avisos_vistos;
    }
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // Las que ya estaban al arrancar no son nuevas
        let mut primera = true;
        let mut antes = None;
        let mut leida = Instant::now();
        // Cuantas veces falta pedir la lista: dos por cambio, por si el archivo se adelanta
        let mut faltan = 2;
        loop {
            if seguir_a_windows() {
                cambio();
            }
            let marca = marca();
            // Si no se encuentra el archivo, se pide siempre
            if marca != antes || marca.is_none() {
                faltan = 2;
            } else if leida.elapsed() > Duration::from_secs(60) {
                faltan = 1;
            }
            antes = marca;
            if faltan == 0 {
                std::thread::sleep(Duration::from_millis(700));
                continue;
            }
            faltan -= 1;
            leida = Instant::now();
            if let Ok(lista) = leer() {
                let (nuevos, distinta) = guardar(lista);
                if distinta {
                    cambio();
                }
                if !primera && !nuevos.is_empty() {
                    // Que no se escape una que llego justo despues de prender No molestar en Windows
                    seguir_a_windows();
                    nuevos.into_iter().for_each(&llego);
                }
                primera = false;
            }
            std::thread::sleep(Duration::from_millis(700));
        }
    });
}

/// Cuando se toco por ultima vez el archivo donde Windows guarda las notificaciones.
fn marca() -> Option<SystemTime> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    let f = std::path::Path::new(&dir).join(r"Microsoft\Windows\Notifications\wpndatabase.db-wal");
    f.metadata().ok()?.modified().ok()
}

fn leer() -> windows::core::Result<Vec<UserNotification>> {
    let l = UserNotificationListener::Current()?;
    if l.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
        return Ok(Vec::new());
    }
    let lista = l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    Ok(lista.into_iter().collect())
}

/// Suma las nuevas y saca las que ya no estan. Devuelve las nuevas y si algo cambio.
fn guardar(lista: Vec<UserNotification>) -> (Vec<Aviso>, bool) {
    let ids: HashSet<u32> = lista.iter().filter_map(|n| n.Id().ok()).collect();
    let conocidos: HashSet<u32> = match GUARDADO.lock() {
        Ok(g) => g.todos.iter().map(|a| a.id).collect(),
        Err(_) => return (Vec::new(), false),
    };
    // Leerlas tarda (hay que buscar el icono): se hace sin frenar a los demas
    let nuevos: Vec<Aviso> = lista
        .iter()
        .filter(|n| n.Id().is_ok_and(|i| !conocidos.contains(&i)))
        .filter_map(|n| entender(n).ok())
        .collect();
    let Ok(mut g) = GUARDADO.lock() else {
        return (Vec::new(), false);
    };
    let antes = g.todos.len();
    g.todos.retain(|a| ids.contains(&a.id));
    let distinta = g.todos.len() != antes || !nuevos.is_empty();
    g.todos.extend(nuevos.iter().cloned());
    g.todos.sort_by_key(|a| std::cmp::Reverse(a.hora));
    (nuevos, distinta)
}

fn entender(n: &UserNotification) -> windows::core::Result<Aviso> {
    let textos: Vec<String> = n
        .Notification()?
        .Visual()?
        .GetBinding(&HSTRING::from("ToastGeneric"))?
        .GetTextElements()?
        .into_iter()
        .filter_map(|t| Some(t.Text().ok()?.to_string()))
        .filter(|t| !t.trim().is_empty())
        .collect();
    let info = n.AppInfo();
    let id = info
        .as_ref()
        .ok()
        .and_then(|i| i.AppUserModelId().ok())
        .map(|i| i.to_string())
        .unwrap_or_default();
    let mut app = apps::de_identidad(&id);
    if app.nombre.is_empty() {
        app.nombre = info
            .ok()
            .and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok())
            .map(|n| n.to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| nombre_de_identidad(&id));
    }
    Ok(Aviso {
        id: n.Id()?,
        hora: n.CreationTime()?.UniversalTime,
        app,
        titulo: textos.first().cloned().unwrap_or_default(),
        cuerpo: textos.get(1..).unwrap_or_default().join("\n"),
    })
}

/// "Contoso.MiApp_abc!App" -> "MiApp": lo mejor que hay si Windows no sabe el nombre.
fn nombre_de_identidad(id: &str) -> String {
    let base = id.split(['!', '_']).next().unwrap_or_default();
    let n = base.rsplit('.').next().unwrap_or_default();
    if n.is_empty() {
        tr("Notification").into()
    } else {
        n.replace('-', " ")
    }
}

/// Las que no se descartaron, de la mas nueva a la mas vieja.
pub fn lista() -> Vec<Aviso> {
    let Ok(g) = GUARDADO.lock() else {
        return Vec::new();
    };
    let quedan = |a: &&Aviso| !g.descartados.contains(&a.hora);
    g.todos.iter().filter(quedan).cloned().collect()
}

/// Cuantas hay sin ver y cuantas en total.
pub fn cuenta() -> (usize, usize) {
    let Ok(g) = GUARDADO.lock() else {
        return (0, 0);
    };
    let quedan = g.todos.iter().filter(|a| !g.descartados.contains(&a.hora));
    quedan.fold((0, 0), |(s, t), a| {
        (s + (a.hora > g.vistos) as usize, t + 1)
    })
}

pub fn marcar_vistos() {
    let ahora = ahora();
    if let Ok(mut g) = GUARDADO.lock() {
        g.vistos = ahora;
    }
    estado::cambiar(|e| e.avisos_vistos = ahora);
}

/// La saca del historial de Ferraria (en el de Windows sigue). None = todas.
pub fn descartar(hora: Option<i64>) {
    let Ok(mut g) = GUARDADO.lock() else { return };
    let g = &mut *g;
    // Las que Windows ya no tiene no hace falta recordarlas
    g.descartados
        .retain(|h| g.todos.iter().any(|a| a.hora == *h));
    let mas = g.todos.iter().map(|a| a.hora);
    g.descartados
        .extend(mas.filter(|h| hora.is_none_or(|x| x == *h)));
    g.descartados.sort();
    g.descartados.dedup();
    let d = g.descartados.clone();
    estado::cambiar(|e| e.avisos_descartados = d);
}

pub fn no_molestar() -> bool {
    NO_MOLESTAR.load(Ordering::Relaxed)
}

/// Se toma el de Windows, que es el mismo interruptor (CAE-117). true = cambio.
fn seguir_a_windows() -> bool {
    let _turno = CAMBIANDO.lock();
    let Ok(v) = silencio::leer() else {
        return false;
    };
    if NO_MOLESTAR.swap(v, Ordering::Relaxed) == v {
        return false;
    }
    estado::cambiar(|e| e.no_molestar = v);
    true
}

/// El de Ferraria y el de Windows juntos.
pub fn poner_no_molestar(v: bool) {
    let _turno = CAMBIANDO.lock();
    if let Err(e) = silencio::poner(v) {
        eprintln!("No molestar de Windows: {e}");
    }
    NO_MOLESTAR.store(v, Ordering::Relaxed);
    estado::cambiar(|e| e.no_molestar = v);
}

/// La hora de ahora como la de las notificaciones: pasos de 100 ns desde 1601.
pub fn ahora() -> i64 {
    let d = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (d.as_nanos() / 100) as i64 + 116_444_736_000_000_000
}

/// Hace cuanto llego.
pub fn hace(hora: i64, ahora: i64) -> String {
    let min = (ahora - hora) / 600_000_000;
    match min {
        ..1 => tr("just now").into(),
        1..60 => frase("{} min ago", &[&min]),
        60..1440 => frase("{} h ago", &[&(min / 60)]),
        _ => frase("{} d ago", &[&(min / 1440)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hace_cuanto() {
        let min = 600_000_000;
        assert_eq!(hace(0, min / 2), "just now");
        assert_eq!(hace(0, 59 * min), "59 min ago");
        assert_eq!(hace(0, 150 * min), "2 h ago");
        assert_eq!(hace(0, 3000 * min), "2 d ago");
    }

    #[test]
    fn nombre_sacado_de_la_identidad() {
        assert_eq!(nombre_de_identidad("Contoso.MiApp_abc!App"), "MiApp");
        assert_eq!(nombre_de_identidad(""), "Notification");
    }
}
