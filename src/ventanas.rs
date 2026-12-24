//! Escritorios virtuales y ventanas abiertas de Windows (CAE-52), lo que muestra la barra de Stellaria
//! cuando no esta GlazeWM.
//!
//! - Los escritorios virtuales se leen del registro (Windows guarda ahi la lista y el actual) y para
//!   cambiar se usa el mismo atajo de Windows (Ctrl+Win+flechas): no hace falta la API interna, que
//!   cambia con cada version de Windows.
//! - Las tareas son las ventanas que Windows mostraria en su barra de tareas, en el escritorio actual.
//! - Windows avisa cada cambio (ventanas que se abren, cierran, activan o cambian de titulo, y el
//!   registro de los escritorios) y `vigilar` lo pasa como un aviso.

use crate::idioma::{frase, tr};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows_sys::w;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_LEFT, VK_LWIN, VK_MENU, VK_RBUTTON,
    VK_RIGHT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetAncestor, GetClassNameW,
    GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongW, GetWindowPlacement, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    PostMessageW, RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW,
    SetForegroundWindow, SetWindowPlacement, SetWindowPos, ShowWindowAsync, GA_ROOT, GWL_EXSTYLE,
    GW_OWNER, HSHELL_HIGHBIT, HSHELL_REDRAW, HWND_NOTOPMOST, HWND_TOPMOST, MSG, SC_MINIMIZE,
    SC_RESTORE, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE, SW_RESTORE, SW_SHOWMINNOACTIVE, WINDOWPLACEMENT,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WM_SYSCOMMAND, WNDCLASSW,
    WPF_ASYNCWINDOWPLACEMENT, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const CLAVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Un valor binario del registro de los escritorios virtuales.
fn binario(sub: &str, valor: &str) -> Option<Vec<u8>> {
    let (clave, valor) = (anchos(sub), anchos(valor));
    unsafe {
        let mut largo = 0u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            clave.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            null_mut(),
            &mut largo,
        );
        if r != 0 || largo == 0 {
            return None;
        }
        let mut buf = vec![0u8; largo as usize];
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            clave.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut largo,
        );
        (r == 0).then(|| {
            buf.truncate(largo as usize);
            buf
        })
    }
}

/// El nombre que el usuario le puso a un escritorio, si le puso uno.
fn nombre_puesto(id: &[u8]) -> Option<String> {
    let d1 = u32::from_le_bytes(id[0..4].try_into().ok()?);
    let d2 = u16::from_le_bytes(id[4..6].try_into().ok()?);
    let d3 = u16::from_le_bytes(id[6..8].try_into().ok()?);
    let guid = format!(
        "{{{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{}}}",
        id[8],
        id[9],
        id[10..16]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>()
    );
    let (clave, valor) = (anchos(&format!(r"{CLAVE}\Desktops\{guid}")), anchos("Name"));
    let mut buf = [0u16; 256];
    let mut largo = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            clave.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut largo,
        )
    };
    let n = String::from_utf16_lossy(&buf[..(largo as usize / 2).saturating_sub(1)]);
    (r == 0 && !n.trim().is_empty()).then_some(n)
}

/// Los escritorios virtuales (sus nombres, "Desktop N" si no tienen) y cual es el actual.
pub fn escritorios() -> (Vec<String>, usize) {
    let ids = binario(CLAVE, "VirtualDesktopIDs").unwrap_or_default();
    let actual = binario(CLAVE, "CurrentVirtualDesktop");
    let lista = ids.as_chunks::<16>().0;
    if lista.is_empty() {
        // Nunca se uso mas de un escritorio: Windows todavia no escribio nada
        return (vec![tr("Desktop 1").into()], 0);
    }
    let i = actual
        .and_then(|a| lista.iter().position(|id| id.as_slice() == a.as_slice()))
        .unwrap_or(0);
    let nombres = lista
        .iter()
        .enumerate()
        .map(|(n, id)| nombre_puesto(id).unwrap_or_else(|| frase("Desktop {}", &[&(n + 1)])))
        .collect();
    (nombres, i)
}

fn tecla(vk: VIRTUAL_KEY, soltar: bool) -> INPUT {
    let mut flags = if soltar { KEYEVENTF_KEYUP } else { 0 };
    if vk == VK_LEFT || vk == VK_RIGHT || vk == VK_LWIN {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Las aprieta en orden y las suelta al reves.
pub fn apretar(teclas: &[VIRTUAL_KEY]) {
    let mut v: Vec<INPUT> = teclas.iter().map(|&k| tecla(k, false)).collect();
    v.extend(teclas.iter().rev().map(|&k| tecla(k, true)));
    mandar(&v);
}

fn mandar(v: &[INPUT]) {
    unsafe {
        SendInput(v.len() as u32, v.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// Ctrl+V en la ventana que tiene el teclado.
pub fn pegar() {
    apretar(&[VK_CONTROL, b'V' as VIRTUAL_KEY]);
}

/// La Vista de tareas, con Win+Tab: el acceso "shell:::{3080F90E...}" ya no anda en Windows 11.
/// Si ya esta abierta (Stellaria tiene la misma esquina) no hace nada: la cerraria.
pub fn vista_de_tareas() {
    if !crate::monitores::en_vista_de_tareas() {
        apretar(&[VK_LWIN, VK_TAB]);
    }
}

/// Pasa al escritorio `destino` con Ctrl+Win+flecha, una vez por cada escritorio de distancia.
pub fn ir_a(destino: usize) {
    let (_, actual) = escritorios();
    let flecha = if destino > actual { VK_RIGHT } else { VK_LEFT };
    for _ in 0..destino.abs_diff(actual) {
        apretar(&[VK_CONTROL, VK_LWIN, flecha]);
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}

/// Al escritorio de al lado: true = siguiente.
pub fn al_lado(siguiente: bool) {
    apretar(&[
        VK_CONTROL,
        VK_LWIN,
        if siguiente { VK_RIGHT } else { VK_LEFT },
    ]);
}

/// Una ventana abierta, de las que irian en la barra de tareas.
pub struct Tarea {
    pub hwnd: isize,
    /// La esquina de arriba a la izquierda de su monitor, para saber en que barra va.
    pub monitor: (i32, i32),
    pub titulo: String,
    pub minimizada: bool,
}

fn titulo(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn clase(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Si Windows la mostraria en la barra de tareas del escritorio que se ve.
fn va_en_la_barra(hwnd: HWND) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return false;
        }
        // La misma regla que las tareas de Stellaria: las ventanas de herramientas, las que no se
        // activan y las que tienen dueno no van, salvo que se marquen como ventana de app
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_APPWINDOW == 0
            && (ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
                || !GetWindow(hwnd, GW_OWNER).is_null())
        {
            return false;
        }
        // Las de otros escritorios virtuales (y las que GlazeWM esconde) estan "tapadas"
        let mut tapada = 0u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut tapada as *mut u32).cast(),
            4,
        );
        if tapada != 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        // Las nuestras no van, salvo la consola suelta (CAE-184)
        if pid == GetCurrentProcessId() && hwnd as isize != crate::ui_consola::suelta() {
            return false;
        }
    }
    // Las barras y widgets de Zebar (Stellaria incluida) se marcan como ventanas de app: Stellaria
    // las saca por el nombre del programa, y aca igual
    let zebar = crate::apps::ruta_del_exe(hwnd).is_some_and(|r| {
        std::path::Path::new(&r)
            .file_stem()
            .is_some_and(|n| n.eq_ignore_ascii_case("zebar"))
    });
    !zebar
        && !titulo(hwnd).is_empty()
        && !matches!(
            clase(hwnd).as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
        )
}

unsafe extern "system" fn juntar(hwnd: HWND, datos: LPARAM) -> BOOL {
    let lista = &mut *(datos as *mut Vec<Tarea>);
    if va_en_la_barra(hwnd) {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
        let r: RECT = mi.rcMonitor;
        lista.push(Tarea {
            hwnd: hwnd as isize,
            monitor: (r.left, r.top),
            titulo: titulo(hwnd),
            minimizada: IsIconic(hwnd) != 0,
        });
    }
    TRUE
}

/// Las ventanas abiertas, de la de mas arriba a la de mas abajo: la primera de cada monitor es la
/// que esta en uso ahi.
pub fn tareas() -> Vec<Tarea> {
    let mut v: Vec<Tarea> = Vec::new();
    unsafe {
        EnumWindows(Some(juntar), &mut v as *mut Vec<Tarea> as LPARAM);
    }
    v
}

/// Si la ventana sigue abierta, aunque no se vea (por ejemplo, en otro escritorio).
pub fn existe(hwnd: isize) -> bool {
    unsafe { IsWindow(hwnd as HWND) != 0 }
}

/// Si estaba maximizada y GlazeWM la recorto al empezar a manejarla (CAE-70): pasa cuando hay bordes
/// reservados, porque para GlazeWM solo esta maximizada la que cubre el monitor entero. Se la reconoce
/// por la esquina: una maximizada empieza afuera del area util, corrida el grosor de su borde.
pub fn recortada(hwnd: isize) -> bool {
    let h = hwnd as HWND;
    unsafe {
        if IsZoomed(h) != 0 || IsIconic(h) != 0 {
            return false;
        }
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let mut r: RECT = zeroed();
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) == 0
            || GetWindowRect(h, &mut r) == 0
        {
            return false;
        }
        let ppp = GetDpiForWindow(h);
        let borde = GetSystemMetricsForDpi(SM_CXSIZEFRAME, ppp)
            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, ppp);
        borde > 0 && r.left == mi.rcWork.left - borde && r.top == mi.rcWork.top - borde
    }
}

pub fn maximizada(hwnd: isize) -> bool {
    unsafe { IsZoomed(hwnd as HWND) != 0 }
}

pub fn minimizada(hwnd: isize) -> bool {
    unsafe { IsIconic(hwnd as HWND) != 0 }
}

/// Si es la ventana de un programa, a la vista en este escritorio (ni de Ferraria ni de Windows).
pub fn es_de_app(hwnd: isize) -> bool {
    let h = hwnd as HWND;
    !minimizada(hwnd)
        && !["XamlExplorerHostIslandWindow", "MultitaskingViewFrame"].contains(&clase(h).as_str())
        && va_en_la_barra(h)
}

/// El centro de la ventana, en pixeles del escritorio.
pub fn centro(hwnd: isize) -> Option<(i32, i32)> {
    unsafe {
        let mut r: RECT = zeroed();
        (GetWindowRect(hwnd as HWND, &mut r) != 0)
            .then(|| ((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }
}

/// La ventana que tiene el teclado.
pub fn activa() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

static ARRASTRE: AtomicBool = AtomicBool::new(false);

/// Otro programa paso por la barra con algo en la mano (CAE-151).
pub fn empezo_un_arrastre() {
    ARRASTRE.store(true, Ordering::Relaxed);
}

/// Si todavia lo lleva: dura mientras no suelte el boton del mouse.
fn arrastrando() -> bool {
    let apretado = |b: VIRTUAL_KEY| unsafe { GetAsyncKeyState(b as i32) < 0 };
    if !apretado(VK_LBUTTON) && !apretado(VK_RBUTTON) {
        ARRASTRE.store(false, Ordering::Relaxed);
    }
    ARRASTRE.load(Ordering::Relaxed)
}

/// La pone delante de las demas sin darle el teclado: eso Windows se lo permite a cualquiera.
unsafe fn subir(h: HWND) {
    if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
        return;
    }
    // "Async": una ventana colgada no nos cuelga
    let f = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS;
    SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, f);
    SetWindowPos(h, HWND_NOTOPMOST, 0, 0, 0, 0, f);
}

/// Trae la ventana al frente (la restaura si estaba minimizada). Espera: va en un hilo aparte.
pub fn activar(hwnd: isize) {
    let h = hwnd as HWND;
    unsafe {
        if IsIconic(h) != 0 {
            // Como la barra de Windows: el programa se restaura solo. Con ShowWindow desde afuera, mas
            // el Alt de abajo, Power BI volvia en blanco y sin botones (CAE-124)
            PostMessageW(h, WM_SYSCOMMAND, SC_RESTORE as usize, 0);
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(15));
                if IsIconic(h) == 0 {
                    break;
                }
            }
        }
        // Despues de un clic en la barra Windows suele dejarlo pasar sin mas: el Alt solo si hace falta,
        // porque al programa le llega y algunos (Power BI) reaccionan a el
        SetForegroundWindow(h);
        if GetForegroundWindow() == h {
            return;
        }
        // Con un archivo en la mano, el Alt de abajo le cambiaria al arrastre lo que hace (CAE-151)
        if arrastrando() {
            return subir(h);
        }
        // Windows solo deja pasar el frente a otra ventana a quien acaba de tocar el teclado:
        // con Alt apretado mientras se pide alcanza, y evita AttachThreadInput (AGENTS.md).
        // El Alt puede llegar tarde: se comprueba y se reintenta.
        for _ in 0..4 {
            mandar(&[tecla(VK_MENU, false)]);
            std::thread::sleep(std::time::Duration::from_millis(15));
            SetForegroundWindow(h);
            mandar(&[tecla(VK_MENU, true)]);
            std::thread::sleep(std::time::Duration::from_millis(30));
            if GetForegroundWindow() == h {
                break;
            }
        }
    }
}

/// Le pide a la ventana que se cierre, como la X (el programa puede preguntar antes).
pub fn cerrar(hwnd: isize) {
    unsafe {
        PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
    }
}

pub fn minimizar(hwnd: isize) {
    // Como su propio boton "_": el programa se entera y deja de dibujar como corresponde. Con
    // ShowWindow desde afuera, Power BI volvia en blanco (CAE-124). Post: una ventana colgada no nos cuelga
    unsafe {
        PostMessageW(hwnd as HWND, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
    }
}

/// La maximiza o, si ya lo esta, la vuelve a su tamano.
pub fn alternar_maximizada(hwnd: isize) {
    let como = if maximizada(hwnd) {
        SW_RESTORE
    } else {
        SW_MAXIMIZE
    };
    unsafe {
        ShowWindowAsync(hwnd as HWND, como);
    }
}

/// La manda a la mitad izquierda o derecha de su monitor (CAE-54).
pub fn acoplar(hwnd: isize, izquierda: bool) {
    std::thread::spawn(move || unsafe {
        let h = hwnd as HWND;
        if IsZoomed(h) != 0 {
            ShowWindowAsync(h, SW_RESTORE);
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                if IsZoomed(h) == 0 {
                    break;
                }
            }
        }
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let (mut r, mut v): (RECT, RECT) = (zeroed(), zeroed());
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) == 0
            || GetWindowRect(h, &mut r) == 0
        {
            return;
        }
        // Las ventanas tienen un borde invisible: se lo compensa para que lo visible llegue justo
        let visible = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut v as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        );
        if visible != 0 {
            v = r;
        }
        let t = mi.rcWork;
        let medio = (t.left + t.right) / 2;
        let (de, a) = if izquierda {
            (t.left, medio)
        } else {
            (medio, t.right)
        };
        let (x, y) = (de - (v.left - r.left), t.top - (v.top - r.top));
        SetWindowPos(
            h,
            null_mut(),
            x,
            y,
            a + (r.right - v.right) - x,
            t.bottom + (r.bottom - v.bottom) - y,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    });
}

/// Si esta minimizada, cambia la pantalla donde va a reaparecer (CAE-75): Windows se acuerda de la
/// vieja aunque GlazeWM ya la haya pasado a un espacio de la otra. `de` y `a` son sus esquinas.
pub fn mudar_minimizada(hwnd: isize, de: (i32, i32), a: (i32, i32)) {
    if de == a || !minimizada(hwnd) {
        return;
    }
    unsafe {
        let mut p: WINDOWPLACEMENT = zeroed();
        p.length = size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd as HWND, &mut p) == 0 {
            return;
        }
        let r = &mut p.rcNormalPosition;
        r.left += a.0 - de.0;
        r.right += a.0 - de.0;
        r.top += a.1 - de.1;
        r.bottom += a.1 - de.1;
        p.showCmd = SW_SHOWMINNOACTIVE as u32;
        // "Async": una ventana colgada no nos cuelga
        p.flags |= WPF_ASYNCWINDOWPLACEMENT;
        SetWindowPlacement(hwnd as HWND, &p);
    }
}

static AVISO: OnceLock<Sender<bool>> = OnceLock::new();

/// Pide que se redibuje la barra aunque no haya cambiado ninguna ventana.
pub fn avisar() {
    if let Some(a) = AVISO.get() {
        let _ = a.send(false);
    }
}

/// El numero del mensaje con que Windows le cuenta las cosas a una barra de tareas.
static SHELLHOOK: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn de_barra(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // HSHELL_FLASH: una ventana pide atencion (CAE-111)
    if msg == SHELLHOOK.load(Ordering::Relaxed) && w as u32 == HSHELL_REDRAW | HSHELL_HIGHBIT {
        crate::novedades::pide_atencion(l);
        return 0;
    }
    DefWindowProcW(h, msg, w, l)
}

/// Una ventana que nunca se ve, para que Windows avise como a su barra de tareas. La atiende el hilo que
/// la crea.
unsafe fn escuchar_como_barra() {
    let nombre = w!("ferraria-oyente");
    let modulo = GetModuleHandleW(null());
    let mut c: WNDCLASSW = zeroed();
    c.lpfnWndProc = Some(de_barra);
    c.hInstance = modulo;
    c.lpszClassName = nombre;
    RegisterClassW(&c);
    SHELLHOOK.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
    let nada = null_mut();
    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        nombre,
        nombre,
        WS_POPUP,
        0,
        0,
        0,
        0,
        nada,
        nada,
        modulo,
        null(),
    );
    if h.is_null() || RegisterShellHookWindow(h) == 0 {
        eprintln!("No se va a saber que ventanas piden atencion");
    }
}

unsafe extern "system" fn evento(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    objeto: i32,
    hijo: i32,
    _: u32,
    _: u32,
) {
    // Solo las ventanas de verdad (no sus botones ni sus partes)
    if objeto == 0 && hijo == 0 && !hwnd.is_null() && GetAncestor(hwnd, GA_ROOT) == hwnd {
        avisar();
    }
}

/// Avisa por `aviso` cada vez que cambian las ventanas o los escritorios virtuales. Corre en sus
/// propios hilos para siempre.
pub fn vigilar(aviso: Sender<bool>) {
    let registro = aviso.clone();
    let _ = AVISO.set(aviso);
    std::thread::spawn(|| unsafe {
        // Activar, minimizar y restaurar, terminar de mover, aparecer y desaparecer, cambiar el
        // titulo, y pasar a otro escritorio (tapar y destapar)
        for (desde, hasta) in [
            (0x0003, 0x0003),
            (0x000B, 0x000B),
            (0x0016, 0x0017),
            (0x8000, 0x8003),
            (0x800C, 0x800C),
            (0x8017, 0x8018),
        ] {
            SetWinEventHook(
                desde,
                hasta,
                null_mut(),
                Some(evento),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
        }
        escuchar_como_barra();
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    });
    std::thread::spawn(move || unsafe {
        let clave = anchos(CLAVE);
        let mut h: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, clave.as_ptr(), 0, KEY_NOTIFY, &mut h) != 0 {
            return;
        }
        // Espera (sin gastar nada) hasta que cambie algo de los escritorios
        while RegNotifyChangeKeyValue(h, 1, REG_NOTIFY_CHANGE_LAST_SET, null_mut(), 0) == 0 {
            if registro.send(false).is_err() {
                break;
            }
        }
        RegCloseKey(h);
    });
}
