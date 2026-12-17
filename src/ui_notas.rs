//! Las notitas (CAE-97) en la interfaz: une el cuaderno y la conexion con la tarjeta del tablero, la barra, los avisos
//! y los ajustes. Sin otra PC emparejada no corre nada.

use crate::ajustes::{si, Opcion};
use crate::notas::{Ahora, Cambio, Cuaderno};
use crate::notas_red::{self as red, Enlace};
use crate::ui_avisos::{self, avisar, avisar_de, Tipo};
use crate::{
    avisos, campanita, config, equipo, notas, retrato, ui_ajustes, ui_tablero, Barra, NotaTablero,
};
use slint::Image;
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

/// Cuantas muestra la charla.
const A_LA_VISTA: usize = 40;

static CUADERNO: OnceLock<Arc<Cuaderno>> = OnceLock::new();
static ENLACE: Mutex<Option<Enlace>> = Mutex::new(None);

thread_local! {
    static SUENA: Cell<Llamada> = const { Cell::new(Llamada::Ninguna) };
    static BARRAS: RefCell<Vec<slint::Weak<Barra>>> = const { RefCell::new(Vec::new()) };
}

/// Con que PC se habla, para los ajustes.
pub enum Pareja {
    Ninguna,
    /// Se muestra este codigo y se espera a la otra
    Espera(String),
    /// Se escribio el codigo y todavia no aparecio la que lo muestra
    Busca,
    /// Como se llama, y si esta del otro lado
    Con(String, bool),
}

/// Lo que muestra la tarjeta del tablero.
pub struct Vista {
    pub otro: String,
    pub ahora: Ahora,
    /// La ultima que llego, y hace cuanto
    pub ultima: Option<(String, String)>,
    pub sin_ver: usize,
    pub notas: Vec<NotaTablero>,
}

pub fn arrancar(barras: &[Barra]) {
    use slint::ComponentHandle;
    BARRAS.set(barras.iter().map(|b| b.as_weak()).collect());
    let ruta = config::carpeta().join("ferraria-notas.dat");
    let c = Arc::new(Cuaderno::abrir(ruta, |c| {
        let _ = slint::invoke_from_event_loop(move || {
            match c {
                Cambio::Llego(n) => {
                    // Con el tablero a la vista ya se ve ahi; si no, el puntito de la barra queda hasta que se abra
                    if !avisos::no_molestar() && !ui_tablero::en_inicio() {
                        avisar_de(&nombre(), &n.texto, |l| foto(false, l));
                    }
                    if con_sonido() {
                        campanita::mensaje();
                    }
                }
                Cambio::Llaman => llaman(),
                Cambio::Contesto(n) => contestaron(&n.texto),
                Cambio::Otro => {}
            }
            repintar();
        });
    }));
    let _ = CUADERNO.set(c);
    conectar();
    repintar();
}

/// Corta la conexion que haya y arma la que corresponde.
fn conectar() {
    let Some(c) = CUADERNO.get() else { return };
    let nombre = std::env::var("USERNAME").unwrap_or_default();
    let mut e = ENLACE.lock().unwrap_or_else(PoisonError::into_inner);
    // Primero se suelta la de antes: usa el mismo puerto
    e.take();
    *e = Enlace::nuevo(c.clone(), &nombre, red::PUERTO, de_prueba());
    if e.is_some() {
        std::thread::spawn(cargar_mi_foto);
    }
}

/// Probando, todo queda dentro de esta PC.
fn de_prueba() -> bool {
    std::env::var_os("FERRARIA_ENSAYO").is_some()
}

fn despertar() {
    if let Some(e) = &*ENLACE.lock().unwrap_or_else(PoisonError::into_inner) {
        e.despertar();
    }
}

fn repintar() {
    repasar_llamada();
    let v = ver();
    let nueva = v.as_ref().is_some_and(|v| v.sin_ver > 0);
    BARRAS.with_borrow(|b| {
        for b in b.iter().filter_map(|b| b.upgrade()) {
            b.set_nota_nueva(nueva);
        }
    });
    ui_tablero::notas(v);
    ui_ajustes::repasar();
}

/// None = no hay otra PC, o todavia no aparecio nunca.
pub fn ver() -> Option<Vista> {
    let c = CUADERNO.get()?;
    let l = c.ver();
    if l.clave.is_none() || l.otro.is_empty() {
        return None;
    }
    let ahora = avisos::ahora();
    let ultima = l.notas.iter().rev().find(|n| !n.mia);
    Some(Vista {
        ahora: c.ahora(),
        ultima: ultima.map(|n| (n.texto.clone(), avisos::hace(n.hora, ahora))),
        sin_ver: l.notas.iter().filter(|n| !n.vista).count(),
        notas: (l.notas.iter())
            .skip(l.notas.len().saturating_sub(A_LA_VISTA))
            .map(|n| NotaTablero {
                texto: n.texto.as_str().into(),
                hace: avisos::hace(n.hora, ahora).into(),
                mia: n.mia,
                entregada: n.entregada,
            })
            .collect(),
        otro: l.nombre().to_string(),
    })
}

pub fn marcar_vistas() {
    if let Some(c) = CUADERNO.get() {
        c.marcar_vistas();
    }
}

pub fn escribir(texto: &str) {
    let Some(c) = CUADERNO.get() else { return };
    if texto.trim().is_empty() {
        return;
    }
    if !c.escribir(texto) {
        return avisar("\u{e0cb}", "Note not saved", texto, Tipo::Urgente);
    }
    despertar();
}

fn nombre() -> String {
    (CUADERNO.get().map(|c| c.ver().nombre().to_string())).unwrap_or_default()
}

/// Ni con No molestar, ni en una reunion: se escucharia del otro lado.
fn con_sonido() -> bool {
    let reunido = CUADERNO.get().is_some_and(|c| c.ahora().yo_reunido);
    si(Opcion::SonidoNotas) && !avisos::no_molestar() && !reunido
}

// --- Las fotos (CAE-110) ---

/// La propia o la de la otra persona, redonda y de ese lado en pixeles; vacia si no tiene.
pub fn foto(mia: bool, lado: u32) -> Image {
    let Some(c) = CUADERNO.get() else {
        return Image::default();
    };
    let f = if mia { c.mi_foto() } else { c.ver().foto };
    retrato::redonda(mia, &f, lado)
}

pub fn foto_elegida() -> bool {
    CUADERNO.get().is_some_and(|c| !c.ver().mi_foto.is_empty())
}

/// La que se eligio o, si no, la de Windows; y se la manda a la otra PC.
fn cargar_mi_foto() {
    let Some(c) = CUADERNO.get() else { return };
    let mut f = c.ver().mi_foto;
    if f.is_empty() {
        let de_windows = || retrato::de_archivo(equipo::ruta_foto()?.as_ref());
        f = de_windows().unwrap_or_default();
    }
    c.poner_mi_foto(f);
    despertar();
}

/// Vacia = la de Windows.
pub fn poner_foto(f: String) {
    let Some(c) = CUADERNO.get() else { return };
    if c.cambiar(|l| l.mi_foto = f).is_none() {
        let m = "Could not save the picture";
        return avisar("\u{e7fd}", "Your picture", m, Tipo::Urgente);
    }
    std::thread::spawn(cargar_mi_foto);
}

/// Pregunta que archivo. Windows muestra su ventana de abrir, en un hilo aparte.
pub fn elegir_foto() {
    std::thread::spawn(|| {
        let filtro = "Pictures\0*.jpg;*.jpeg;*.png;*.gif\0";
        let Some(ruta) = preguntar_archivo(filtro, "Choose your picture") else {
            return;
        };
        match retrato::de_archivo(ruta.as_ref()) {
            Some(f) => poner_foto(f),
            None => {
                let m = "That file is not a picture Ferraria can read";
                avisar("\u{e7fd}", "Your picture", m, Tipo::Urgente);
            }
        }
    });
}

/// El sonido propio de la llamada: al elegirlo se escucha.
pub fn elegir_sonido() {
    std::thread::spawn(|| {
        let filtro = "Sounds\0*.mp3;*.wav;*.m4a;*.aac;*.wma;*.flac;*.ogg;*.opus\0";
        let Some(ruta) = preguntar_archivo(filtro, "Choose the call sound") else {
            return;
        };
        // Aparte: la ventana de abrir deja este hilo atado a ella
        let puesto = std::thread::spawn(move || campanita::poner(ruta.as_ref())).join();
        match puesto.unwrap_or(Err("Could not save the sound")) {
            Ok(()) => {
                // En plena llamada no se pisa lo que esta sonando
                let _ = slint::invoke_from_event_loop(|| {
                    if SUENA.get() == Llamada::Ninguna {
                        campanita::probar(repasar_ajustes);
                    }
                    ui_ajustes::repasar();
                });
            }
            Err(m) => avisar("\u{e405}", "Call sound", m, Tipo::Urgente),
        }
    });
}

pub fn sonido_de_siempre() {
    campanita::sacar();
    ui_ajustes::repasar();
}

/// El boton de escucharlo: otra vez lo corta.
pub fn escuchar_sonido() {
    if campanita::probando() {
        campanita::callar();
    } else if SUENA.get() == Llamada::Ninguna {
        campanita::probar(repasar_ajustes);
    }
    ui_ajustes::repasar();
}

fn repasar_ajustes() {
    let _ = slint::invoke_from_event_loop(ui_ajustes::repasar);
}

/// El filtro va como lo pide Windows: nombre y extensiones, cada uno cerrado con un cero.
fn preguntar_archivo(filtro: &str, titulo: &str) -> Option<String> {
    let ancho = |t: &str| t.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (filtro, titulo) = (ancho(filtro), ancho(titulo));
    let mut ruta = [0u16; 1024];
    unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.lpstrFilter = filtro.as_ptr();
        o.lpstrTitle = titulo.as_ptr();
        o.lpstrFile = ruta.as_mut_ptr();
        o.nMaxFile = ruta.len() as u32;
        o.Flags = OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut o) == 0 {
            return None;
        }
    }
    let n = ruta.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&ruta[..n]))
}

// --- "Are you there?" (CAE-110): una nota que entra como una llamada ---

const PREGUNTA: &str = "Are you there?";
/// Cuanto suena. La que entra espera un poco mas: la corta la otra PC.
const DURA: Duration = Duration::from_secs(30);
const DURA_ALLA: Duration = Duration::from_secs(35);

#[derive(Clone, Copy, PartialEq)]
enum Llamada {
    Ninguna,
    Entra,
    Sale,
}

/// Pasado ese tiempo, si sigue la misma, se corta.
fn cortar_en(d: Duration, cual: fn(&mut Ahora) -> &mut Option<u64>) {
    let Some(c) = CUADERNO.get() else { return };
    let id = *cual(&mut c.ahora());
    slint::Timer::single_shot(d, move || {
        c.poner_ahora(|a| {
            if *cual(a) == id {
                *cual(a) = None;
            }
        });
        despertar();
    });
}

pub fn llamar() {
    let Some(c) = CUADERNO.get() else { return };
    if SUENA.get() != Llamada::Ninguna {
        return;
    }
    let otro = nombre();
    if !c.llamar(PREGUNTA) {
        let m = "That PC is not there right now";
        return avisar("\u{e0b0}", &otro, m, Tipo::Pedido);
    }
    despertar();
    ui_tablero::irse();
    SUENA.set(Llamada::Sale);
    ui_avisos::llamada(false, &otro, PREGUNTA, |l| foto(false, l));
    cortar_en(DURA, |a| &mut a.llamo);
}

fn llaman() {
    let Some(c) = CUADERNO.get() else { return };
    let se_ve =
        !avisos::no_molestar() && ui_avisos::llamada(true, &nombre(), PREGUNTA, |l| foto(false, l));
    if !se_ve {
        // Queda como una nota sin ver
        return c.poner_ahora(|a| a.me_llaman = None);
    }
    SUENA.set(Llamada::Entra);
    if con_sonido() {
        campanita::llamada();
    }
    cortar_en(DURA_ALLA, |a| &mut a.me_llaman);
}

fn contestaron(texto: &str) {
    SUENA.set(Llamada::Ninguna);
    if !ui_avisos::llamada_dice(texto, true) {
        avisar_de(&nombre(), texto, |l| foto(false, l));
    }
    if con_sonido() {
        campanita::mensaje();
    }
}

/// Los botones de la llamada: en la que entra, si o no; en la que sale, cortar.
pub fn contestar(si: bool) {
    let Some(c) = CUADERNO.get() else { return };
    let cual = SUENA.replace(Llamada::Ninguna);
    campanita::callar();
    ui_avisos::llamada_fin();
    match cual {
        Llamada::Entra => {
            c.contestar(if si { "Yes" } else { "No" });
        }
        Llamada::Sale => c.poner_ahora(|a| a.llamo = None),
        Llamada::Ninguna => {}
    }
    despertar();
}

/// Si la llamada se corto sola o del otro lado, deja de sonar.
fn repasar_llamada() {
    let Some(a) = CUADERNO.get().map(|c| c.ahora()) else {
        return;
    };
    match SUENA.get() {
        Llamada::Entra if a.me_llaman.is_none() => {
            campanita::callar();
            ui_avisos::llamada_fin();
        }
        Llamada::Sale if a.llamo.is_none() => {
            ui_avisos::llamada_dice("No answer", false);
        }
        _ => return,
    }
    SUENA.set(Llamada::Ninguna);
}

// --- En una reunion o libre (CAE-99) ---

/// Lo que se sabe del microfono: lo firme y lo ultimo leido.
#[derive(Default)]
struct Oido {
    firme: bool,
    ultimo: bool,
}

impl Oido {
    /// Recien cambia con dos lecturas iguales: un toque del microfono no es una reunion. Da el cambio, si hubo.
    fn leer(&mut self, en_uso: bool) -> Option<bool> {
        let igual = std::mem::replace(&mut self.ultimo, en_uso) == en_uso;
        (igual && self.firme != en_uso).then(|| {
            self.firme = en_uso;
            en_uso
        })
    }
}

static OIDO: Mutex<Oido> = Mutex::new(Oido {
    firme: false,
    ultimo: false,
});

pub fn emparejado() -> bool {
    CUADERNO.get().is_some_and(|c| c.emparejado())
}

/// Quien usa la otra PC y si esta en una reunion; None = no esta del otro lado.
pub fn otra() -> Option<(String, bool)> {
    CUADERNO.get()?.otra()
}

/// Cada dos segundos, del hilo de `sistema`. Lo puesto a mano vale hasta que el microfono se abra o se cierre.
pub fn microfono(en_uso: bool) {
    let cambio = (OIDO.lock().unwrap_or_else(PoisonError::into_inner)).leer(en_uso);
    if let Some(si) = cambio {
        poner_reunido(|_| si);
    }
}

/// Cada dos segundos, del hilo de `sistema` (CAE-123): sin tocar la PC un buen rato, y sin un video andando, la
/// otra PC ve "away".
pub fn inactividad() {
    let Some(c) = CUADERNO.get() else { return };
    let si = ausente();
    if c.ahora().yo_ausente != si {
        c.poner_ahora(|a| a.yo_ausente = si);
        despertar();
    }
}

/// Cuanto sin mouse ni teclado para estar "away".
const AUSENTE_MS: u32 = 10 * 60 * 1000;

fn ausente() -> bool {
    use windows_sys::Win32::System::Power::{
        CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED,
    };
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut l = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut l) == 0 || GetTickCount().wrapping_sub(l.dwTime) < AUSENTE_MS {
            return false;
        }
        // Un video (el navegador, un reproductor) le pide a Windows que no apague la pantalla: mirando no es irse
        let mut estado: u32 = 0;
        let r = CallNtPowerInformation(
            SystemExecutionState,
            std::ptr::null(),
            0,
            (&mut estado as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        !(r == 0 && estado & ES_DISPLAY_REQUIRED != 0)
    }
}

/// A mano, desde la tarjeta.
pub fn alternar_reunido() {
    poner_reunido(|antes| !antes);
}

fn poner_reunido(f: impl FnOnce(bool) -> bool) {
    let Some(c) = CUADERNO.get() else { return };
    c.poner_ahora(|a| a.yo_reunido = f(a.yo_reunido));
    despertar();
}

// --- Emparejar, desde los ajustes ---

pub fn apodo() -> String {
    CUADERNO.get().map(|c| c.ver().apodo).unwrap_or_default()
}

/// Como le decimos a quien usa la otra PC. Vacio = como se llama alla.
pub fn poner_apodo(t: &str) {
    let Some(c) = CUADERNO.get() else { return };
    let t: String = notas::limpiar(t).chars().take(24).collect();
    c.cambiar(|l| l.apodo = t);
    repintar();
}

pub fn pareja() -> Pareja {
    let Some(c) = CUADERNO.get() else {
        return Pareja::Ninguna;
    };
    let l = c.ver();
    match l.clave {
        None => Pareja::Ninguna,
        Some(_) if !l.otro.is_empty() => Pareja::Con(l.nombre().to_string(), c.ahora().conectada),
        Some(_) if l.escucha => Pareja::Espera(l.codigo),
        Some(_) => Pareja::Busca,
    }
}

/// Muestra un codigo y espera a la otra PC. Antes pide el permiso del firewall, que Windows confirma.
pub fn mostrar_codigo() {
    std::thread::spawn(|| {
        if !de_prueba() && !permitir() {
            avisar(
                "\u{e0cb}",
                "Notes",
                "Without the firewall permission the other PC may not get in",
                Tipo::Pedido,
            );
        }
        emparejar(red::codigo_nuevo(), true);
    });
}

/// El codigo que muestra la otra PC. Da false si no es un codigo.
pub fn usar_codigo(codigo: &str) -> bool {
    emparejar(codigo.into(), false)
}

fn emparejar(codigo: String, escucha: bool) -> bool {
    let (Some(c), Some(clave)) = (CUADERNO.get(), red::clave_de(&codigo)) else {
        return false;
    };
    let ok = c.cambiar(|l| {
        l.clave = Some(clave);
        l.escucha = escucha;
        l.codigo = if escucha { codigo } else { String::new() };
        l.otro.clear();
        l.foto.clear();
    });
    if ok.is_none() {
        avisar(
            "\u{e0cb}",
            "Notes",
            "Could not save the code",
            Tipo::Urgente,
        );
    }
    conectar();
    let _ = slint::invoke_from_event_loop(repintar);
    true
}

/// Se deja de hablar con la otra PC. Las notas quedan guardadas.
pub fn soltar() {
    let Some(c) = CUADERNO.get() else { return };
    c.cambiar(|l| {
        l.clave = None;
        l.codigo.clear();
        l.otro.clear();
        l.foto.clear();
    });
    conectar();
    repintar();
}

/// Deja entrar a la otra PC por el firewall: solo a este programa, solo en su puerto y solo desde la red de la casa.
/// Windows pide la confirmacion de administrador. Antes saca las reglas viejas de este mismo programa, porque si
/// alguna vez se le dijo que no a Windows, quedo una que bloquea y gana.
fn permitir() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.to_string_lossy().replace('\'', "''");
    let puerto = red::PUERTO;
    let orden = format!(
        "-NoProfile -WindowStyle Hidden -Command \"$ErrorActionPreference='Stop'; $p='{exe}'; \
         Get-NetFirewallApplicationFilter -Program $p -ErrorAction SilentlyContinue | Get-NetFirewallRule | \
         Where-Object Direction -eq Inbound | Remove-NetFirewallRule; \
         foreach ($t in 'TCP','UDP') {{ New-NetFirewallRule -DisplayName ('Ferraria notes ' + $t) -Direction Inbound \
         -Action Allow -Program $p -Protocol $t -LocalPort {puerto} -RemoteAddress LocalSubnet | Out-Null }}\""
    );
    let ancho = |t: &str| t.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verbo, archivo, orden) = (ancho("runas"), ancho("powershell.exe"), ancho(&orden));
    unsafe {
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS;
        i.lpVerb = verbo.as_ptr();
        i.lpFile = archivo.as_ptr();
        i.lpParameters = orden.as_ptr();
        if ShellExecuteExW(&mut i) == 0 || i.hProcess.is_null() {
            return false;
        }
        WaitForSingleObject(i.hProcess, INFINITE);
        let mut codigo = 1;
        windows_sys::Win32::System::Threading::GetExitCodeProcess(i.hProcess, &mut codigo);
        CloseHandle(i.hProcess);
        codigo == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_toque_del_microfono_no_es_una_reunion() {
        let mut o = Oido::default();
        let v = [false, true, false, true, true, true, false, false];
        let v: Vec<_> = v.into_iter().map(|m| o.leer(m)).collect();
        assert_eq!(v[..4], [None; 4]);
        assert_eq!(v[4..], [Some(true), None, None, Some(false)]);
    }
}
