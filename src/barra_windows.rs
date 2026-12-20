//! Esconde la barra de tareas de Windows mientras Ferraria esta abierta (CAE-61), y cuida que Ferraria siga abierta.
//!
//! Que nunca se quede sin barra:
//! - un segundo proceso, que solo espera, la devuelve si Ferraria se cierra, la matan o se cae;
//! - si las ventanas de Ferraria se cuelgan, vuelve hasta que contesten;
//! - como estaba queda anotado en ferraria-estado.toml: si se cortan los dos, la proxima vez se sabe;
//! - el menu Inicio tiene un acceso directo que la devuelve y apaga la opcion.
//!
//! Ese segundo proceso esta siempre, y si Ferraria se cierra sin que se lo pidan la vuelve a abrir (CAE-112).
//!
//! Si la esconde otro programa (Stellaria), no se toca: se la toma recien cuando vuelve a estar a la vista.

use crate::ajustes::{self, si, Opcion};
use crate::reserva::al_explorador;
use crate::{actualizar, estado, monitores, mudanza, registro};
use std::mem::{size_of, zeroed};
use std::ptr::null;
use std::time::{Duration, Instant};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HWND, LPARAM, TRUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetExitCodeProcess, OpenEventW, OpenProcess, SetEvent, WaitForSingleObject,
    EVENT_MODIFY_STATE, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetShellWindow, GetSystemMetrics, GetWindowThreadProcessId,
    IsHungAppWindow, IsWindow, IsWindowVisible, ShowWindowAsync, SM_SHUTTINGDOWN, SW_HIDE,
    SW_SHOWNOACTIVATE,
};

const CUIDAR: &str = "--cuidar-barra";
/// Lo usa el instalador: la cierra como corresponde y espera a que suelte el programa (CAE-131).
const CERRAR: &str = "--cerrar";
const RESTAURAR: &str = "--restaurar-barra";
/// Cuanto tiene que llevar a la vista para tomarla: otro programa puede estar cerrandose.
const A_LA_VISTA: Duration = Duration::from_secs(2);
/// Si duro menos que esto no se vuelve a abrir: falla al arrancar, o la cerraron dos veces seguidas a proposito.
const DURO_POCO: Duration = Duration::from_secs(60);
/// Antes de volver a abrirla: quien la cerro para actualizarla tiene tiempo de cerrar tambien a este.
const RESPIRO: Duration = Duration::from_secs(2);

/// Las barras de Windows, una por monitor. Las de los programas que espian la bandeja (Ferraria, Zebar) tienen
/// el mismo nombre, pero no son del Explorador.
fn barras() -> Vec<HWND> {
    unsafe extern "system" fn juntar(h: HWND, datos: LPARAM) -> BOOL {
        let (explorador, v) = &mut *(datos as *mut (u32, Vec<HWND>));
        let mut c = [0u16; 32];
        let n = GetClassNameW(h, c.as_mut_ptr(), c.len() as i32).max(0) as usize;
        let clase = String::from_utf16_lossy(&c[..n]);
        if clase == "Shell_TrayWnd" || clase == "Shell_SecondaryTrayWnd" {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == *explorador {
                v.push(h);
            }
        }
        TRUE
    }
    unsafe {
        let mut datos = (0u32, Vec::new());
        // Sin Explorador no hay barra
        if GetWindowThreadProcessId(GetShellWindow(), &mut datos.0) != 0 {
            EnumWindows(Some(juntar), &mut datos as *mut _ as LPARAM);
        }
        datos.1
    }
}

/// Si se oculta sola, la opcion de Windows. Escondida tiene que estar asi: si no, deja su lugar vacio.
fn modo() -> u32 {
    unsafe {
        let mut d: APPBARDATA = zeroed();
        d.cbSize = size_of::<APPBARDATA>() as u32;
        al_explorador(ABM_GETSTATE, &mut d) as u32
    }
}

fn poner_modo(v: u32) {
    unsafe {
        let mut d: APPBARDATA = zeroed();
        d.cbSize = size_of::<APPBARDATA>() as u32;
        d.lParam = v as LPARAM;
        al_explorador(ABM_SETSTATE, &mut d);
    }
}

fn mostrar(v: &[HWND], si: bool) {
    for &h in v {
        unsafe {
            if (IsWindowVisible(h) != 0) != si {
                ShowWindowAsync(h, if si { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }
}

/// La deja como estaba antes de Ferraria, si fue Ferraria la que la escondio.
pub fn devolver() {
    if let Some(antes) = estado::leer().barra_de_windows {
        mostrar(&barras(), true);
        poner_modo(antes);
        estado::cambiar(|e| e.barra_de_windows = None);
    }
}

// --- Lo que hace el programa cuando no es Ferraria ---

/// Si lo abrieron para cuidar o devolver la barra, hace eso y devuelve true: no hay que abrir nada mas.
pub fn recado() -> bool {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some(CUIDAR) => {
            let Some(pid) = a.get(1).and_then(|p| p.parse().ok()) else {
                return true;
            };
            if a.len() > 2 {
                cuidar(pid);
            } else {
                // Abre al que se queda y termina: asi no figura como hijo de Ferraria, y "finalizar el arbol de
                // procesos" no se lo lleva
                abrir(&[CUIDAR, &a[1], "solo"]);
            }
            true
        }
        Some(CERRAR) => {
            cerrar();
            true
        }
        // Las dos del instalador: si hay una Ferraria de otra carpeta, y traer lo suyo (CAE-131)
        Some("--hay-otra") => std::process::exit(mudanza::hay().into()),
        Some("--mudar") => {
            mudanza::mudar();
            true
        }
        Some(RESTAURAR) => {
            restaurar();
            true
        }
        _ => false,
    }
}

fn abrir(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(args).spawn();
    }
}

/// Espera a que esa Ferraria termine. Si nadie lo pidio, la vuelve a abrir; si no, devuelve la barra.
fn cuidar(pid: u32) {
    // Mientras este tambien lo tenga, el instalador sabe que el programa sigue en uso
    let _en_uso = unsafe { CreateEventW(null(), 0, 0, cierre().as_ptr()) };
    let desde = Instant::now();
    let mut codigo = 0;
    unsafe {
        let h = OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        );
        if !h.is_null() {
            WaitForSingleObject(h, INFINITE);
            GetExitCodeProcess(h, &mut codigo);
            CloseHandle(h);
        }
    }
    // Si hay otra abierta (se reinicio desde los ajustes), todo esto ya es asunto suyo
    if hay_otra() {
        return;
    }
    let duro = desde.elapsed();
    let apagando = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 };
    // Recien actualizada se abre siempre: si vuelve a fallar, sola vuelve la version de antes (CAE-131)
    let a_prueba = codigo != 0 && !apagando && actualizar::a_prueba();
    if a_prueba || hay_que_reabrir(codigo, duro, apagando) {
        std::thread::sleep(RESPIRO);
        if !hay_otra() {
            registro::anotar(&format!(
                "se cerro sin que se lo pidieran (codigo {codigo:#x}, {} min abierta): se vuelve a abrir",
                duro.as_secs() / 60
            ));
            abrir(&[]);
        }
        return;
    }
    if codigo != 0 && !apagando {
        registro::anotar(&format!(
            "se cerro sin que se lo pidieran (codigo {codigo:#x}) al rato de abrirse: no se reabre"
        ));
    }
    devolver();
}

/// El aviso con que se le pide a esta Ferraria, y no a otra de otra carpeta, que se cierre.
fn cierre() -> Vec<u16> {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.to_string_lossy().to_lowercase();
    let n = (exe.bytes()).fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    let nombre = format!("Local\\FerrariaCerrar-{n:x}");
    nombre.encode_utf16().chain([0]).collect()
}

fn cerrar() {
    let nombre = cierre();
    for _ in 0..100 {
        unsafe {
            let h = OpenEventW(EVENT_MODIFY_STATE, 0, nombre.as_ptr());
            if h.is_null() {
                return;
            }
            SetEvent(h);
            CloseHandle(h);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // No se cerro: el instalador lo avisa
    std::process::exit(1);
}

/// Con codigo 0 la cerro Ferraria misma.
fn hay_que_reabrir(codigo: u32, duro: Duration, apagando: bool) -> bool {
    codigo != 0 && !apagando && duro >= DURO_POCO
}

fn hay_otra() -> bool {
    unsafe {
        let otra = OpenEventW(EVENT_MODIFY_STATE, 0, PEDIDO);
        if !otra.is_null() {
            CloseHandle(otra);
        }
        !otra.is_null()
    }
}

/// El acceso directo del menu Inicio: la barra vuelve y no se esconde mas hasta que se lo pida en los ajustes.
fn restaurar() {
    unsafe {
        let abierta = OpenEventW(EVENT_MODIFY_STATE, 0, PEDIDO);
        if abierta.is_null() {
            ajustes::poner(Opcion::BarraWindows, false);
        } else {
            SetEvent(abierta);
            CloseHandle(abierta);
            std::thread::sleep(Duration::from_secs(1));
        }
        devolver();
        // Aunque no conste que fue Ferraria: para eso lo abrieron
        mostrar(&barras(), true);
    }
}

// --- Ferraria ---

/// Existe mientras haya una Ferraria abierta; avisarle es pedirle que devuelva la barra.
const PEDIDO: *const u16 = w!("Local\\FerrariaBarraDeWindows");

/// Va antes que todo lo demas: al reiniciar, la nueva tiene que figurar antes de que termine la vieja.
/// None si ya hay una abierta y esta no viene a reemplazarla ni es un ensayo.
pub fn presentarse() -> Option<isize> {
    let (h, ya) = unsafe {
        let h = CreateEventW(null(), 0, 0, PEDIDO);
        (h, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    let convive = ensayo() || std::env::args().any(|a| a == "--despues-de");
    (!ya || convive).then_some(h as isize)
}

fn ensayo() -> bool {
    std::env::var_os("FERRARIA_ENSAYO").is_some()
}

pub fn arrancar(pedido: isize) {
    std::thread::spawn(|| unsafe {
        let h = CreateEventW(null(), 0, 0, cierre().as_ptr());
        if !h.is_null() && WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 {
            let _ = slint::invoke_from_event_loop(|| drop(slint::quit_event_loop()));
        }
    });
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // Anotado de antes: se reinicio Ferraria, o se corto todo junto
        let mut mia = estado::leer().barra_de_windows.is_some();
        abrir(&[CUIDAR, &std::process::id().to_string()]);
        if !ensayo() {
            let _ = acceso_directo("Ferraria", "");
        }
        let mut v: Vec<HWND> = Vec::new();
        let mut vista: Option<Instant> = None;
        loop {
            if WaitForSingleObject(pedido as _, 250) == WAIT_OBJECT_0 {
                ajustes::poner(Opcion::BarraWindows, false);
            }
            if !si(Opcion::BarraWindows) {
                if mia {
                    devolver();
                }
                (mia, vista) = (false, None);
                continue;
            }
            // El Explorador se reinicio, o recien arranca
            if v.is_empty() || v.iter().any(|&h| IsWindow(h) == 0) {
                v = barras();
            }
            if mia {
                let barra = monitores::ventana("ferraria-barra-0") as HWND;
                let colgada = !barra.is_null() && IsHungAppWindow(barra) != 0;
                mostrar(&v, colgada);
            } else if !v.iter().any(|&h| IsWindowVisible(h) != 0) {
                vista = None;
            } else if vista.get_or_insert_with(Instant::now).elapsed() > A_LA_VISTA {
                // Por si se conecto otro monitor
                v = barras();
                let antes = modo();
                estado::cambiar(|e| e.barra_de_windows = Some(antes));
                let _ = acceso_directo("Ferraria - Restore the taskbar", RESTAURAR);
                poner_modo(antes | ABS_AUTOHIDE);
                mostrar(&v, false);
                mia = true;
            }
        }
    });
}

/// Un acceso a Ferraria en el menu Inicio.
fn acceso_directo(nombre: &str, args: &str) -> Option<()> {
    let exe = std::env::current_exe().ok()?;
    let menu = std::env::var("APPDATA").ok()?;
    let lnk = std::path::Path::new(&menu)
        .join(r"Microsoft\Windows\Start Menu\Programs")
        .join(format!("{nombre}.lnk"));
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.SetPath(&HSTRING::from(exe.as_os_str())).ok()?;
        l.SetArguments(&HSTRING::from(args)).ok()?;
        let archivo: IPersistFile = l.cast().ok()?;
        archivo.Save(&HSTRING::from(lnk.as_os_str()), true).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuando_se_reabre() {
        let rato = DURO_POCO * 10;
        assert!(hay_que_reabrir(1, rato, false));
        assert!(!hay_que_reabrir(0, rato, false), "se cerro a proposito");
        assert!(!hay_que_reabrir(1, rato, true), "se apaga la PC");
        assert!(!hay_que_reabrir(1, DURO_POCO / 2, false), "falla siempre");
    }
}
