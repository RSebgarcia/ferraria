//! Esconde la barra de tareas de Windows mientras Ferraria esta abierta (CAE-61).
//!
//! Que nunca se quede sin barra:
//! - un segundo proceso, que solo espera, la devuelve si Ferraria se cierra, la matan o se cae;
//! - si las ventanas de Ferraria se cuelgan, vuelve hasta que contesten;
//! - como estaba queda anotado en ferraria-estado.toml: si se cortan los dos, la proxima vez se sabe;
//! - el menu Inicio tiene un acceso directo que la devuelve y apaga la opcion.
//!
//! Si la esconde otro programa (Stellaria), no se toca: se la toma recien cuando vuelve a estar a la vista.

use crate::ajustes::{self, si, Opcion};
use crate::reserva::al_explorador;
use crate::{estado, monitores};
use std::mem::{size_of, zeroed};
use std::ptr::null;
use std::time::{Duration, Instant};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, TRUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenEventW, OpenProcess, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE, PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetShellWindow, GetWindowThreadProcessId, IsHungAppWindow,
    IsWindow, IsWindowVisible, ShowWindowAsync, SW_HIDE, SW_SHOWNOACTIVATE,
};

const CUIDAR: &str = "--cuidar-barra";
const RESTAURAR: &str = "--restaurar-barra";
/// Cuanto tiene que llevar a la vista para tomarla: otro programa puede estar cerrandose.
const A_LA_VISTA: Duration = Duration::from_secs(2);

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
fn devolver() {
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

/// Espera a que esa Ferraria termine, como sea, y devuelve la barra.
fn cuidar(pid: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, INFINITE);
            CloseHandle(h);
        }
        // Si hay otra abierta (se reinicio desde los ajustes), la barra ya es asunto suyo
        let otra = OpenEventW(EVENT_MODIFY_STATE, 0, PEDIDO);
        if otra.is_null() {
            devolver();
        } else {
            CloseHandle(otra);
        }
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
pub fn presentarse() -> isize {
    unsafe { CreateEventW(null(), 0, 0, PEDIDO) as isize }
}

/// Uno solo alcanza, aunque la opcion se apague y se prenda: espera a que Ferraria termine.
fn que_la_cuiden() {
    static YA: std::sync::Once = std::sync::Once::new();
    YA.call_once(|| abrir(&[CUIDAR, &std::process::id().to_string()]));
}

pub fn arrancar(pedido: isize) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // Anotado de antes: se reinicio Ferraria, o se corto todo junto
        let mut mia = estado::leer().barra_de_windows.is_some();
        if mia {
            que_la_cuiden();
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
                que_la_cuiden();
                let _ = acceso_directo();
                poner_modo(antes | ABS_AUTOHIDE);
                mostrar(&v, false);
                mia = true;
            }
        }
    });
}

/// "Ferraria - Restore the taskbar" en el menu Inicio.
fn acceso_directo() -> Option<()> {
    let exe = std::env::current_exe().ok()?;
    let menu = std::env::var("APPDATA").ok()?;
    let lnk = std::path::Path::new(&menu)
        .join(r"Microsoft\Windows\Start Menu\Programs\Ferraria - Restore the taskbar.lnk");
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.SetPath(&HSTRING::from(exe.as_os_str())).ok()?;
        l.SetArguments(&HSTRING::from(RESTAURAR)).ok()?;
        let archivo: IPersistFile = l.cast().ok()?;
        archivo.Save(&HSTRING::from(lnk.as_os_str()), true).ok()
    }
}
