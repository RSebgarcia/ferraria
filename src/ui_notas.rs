//! Las notitas (CAE-97) en la interfaz: une el cuaderno y la conexion con la tarjeta del tablero, la barra, los avisos
//! y los ajustes. Sin otra PC emparejada no corre nada.

use crate::notas::{Ahora, Cambio, Cuaderno};
use crate::notas_red::{self as red, Enlace};
use crate::ui_avisos::{avisar, Tipo};
use crate::{avisos, config, notas, ui_ajustes, ui_tablero, Barra, NotaTablero};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

/// Cuantas muestra la charla.
const A_LA_VISTA: usize = 40;

static CUADERNO: OnceLock<Arc<Cuaderno>> = OnceLock::new();
static ENLACE: Mutex<Option<Enlace>> = Mutex::new(None);

thread_local! {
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
            if let Cambio::Llego(n) = c {
                // Con el tablero a la vista ya se ve ahi; si no, el puntito de la barra queda hasta que se abra
                if !avisos::no_molestar() && !ui_tablero::en_inicio() {
                    let otro = CUADERNO
                        .get()
                        .map(|c| c.ver().nombre().to_string())
                        .unwrap_or_default();
                    avisar("\u{e0cb}", &otro, &n.texto, Tipo::Pedido);
                }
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
}

/// Probando, todo queda dentro de esta PC.
fn de_prueba() -> bool {
    std::env::var_os("FERRARIA_ENSAYO").is_some()
}

fn repintar() {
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
    if let Some(e) = &*ENLACE.lock().unwrap_or_else(PoisonError::into_inner) {
        e.despertar();
    }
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

/// A mano, desde la tarjeta.
pub fn alternar_reunido() {
    poner_reunido(|antes| !antes);
}

fn poner_reunido(f: impl FnOnce(bool) -> bool) {
    let Some(c) = CUADERNO.get() else { return };
    c.poner_ahora(|a| a.yo_reunido = f(a.yo_reunido));
    if let Some(e) = &*ENLACE.lock().unwrap_or_else(PoisonError::into_inner) {
        e.despertar();
    }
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
