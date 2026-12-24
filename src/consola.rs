//! La consola del lanzador (CAE-184): lo que se escribe despues de ">" lo hace el cmd de Windows.
//!
//! Es un solo cmd sin ventana, que queda abierto: asi se conservan la carpeta y las variables, y se le puede
//! contestar a un programa que pregunta. Su aviso de "listo" (PROMPT) va entre dos marcas y dice la carpeta. Nada se
//! guarda en el disco: ni lo escrito, que puede tener claves, ni lo que contesta.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte, CP_OEMCP};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};

const SIN_VENTANA: u32 = 0x0800_0000;
const VENTANA_NUEVA: u32 = 0x0000_0010;
const ABRE: u8 = 0x1e;
const CIERRA: u8 = 0x1f;
/// Cuantas ordenes se ven, y de cada una, cuanto de lo ultimo que dijo.
const ORDENES: usize = 20;
const LINEAS: usize = 300;
const BYTES: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Bloque {
    pub orden: String,
    pub salida: String,
    /// Todavia no termino
    pub andando: bool,
}

#[derive(Default)]
struct Hecha {
    orden: String,
    bytes: Vec<u8>,
    /// cmd repite lo que se le escribe: esa primera linea no se muestra
    falta_el_eco: bool,
}

#[derive(Default)]
struct Consola {
    /// Cambia con cada cmd: lo que diga uno viejo no cuenta
    cual: u32,
    hijo: Option<(Child, ChildStdin)>,
    /// Todavia no dijo que esta listo por primera vez
    arrancando: bool,
    andando: bool,
    carpeta: String,
    hechas: Vec<Hecha>,
    /// Un aviso de "listo" a medio llegar
    aviso: Option<Vec<u8>>,
    historial: Vec<String>,
}

static LA_CONSOLA: Mutex<Option<Consola>> = Mutex::new(None);
/// Cambia cada vez que hay algo nuevo para mostrar.
static VUELTA: AtomicU32 = AtomicU32::new(0);

fn con<T>(f: impl FnOnce(&mut Consola) -> T) -> T {
    let mut c = LA_CONSOLA
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(c.get_or_insert_with(Consola::default))
}

pub fn vuelta() -> u32 {
    VUELTA.load(Ordering::Relaxed)
}

fn cambio() {
    VUELTA.fetch_add(1, Ordering::Relaxed);
}

/// Donde esta parada.
pub fn carpeta() -> String {
    con(|c| c.donde())
}

#[cfg(test)]
pub fn andando() -> bool {
    con(|c| c.andando)
}

/// Lo que escribio la persona, de lo mas viejo a lo mas nuevo.
pub fn historial() -> Vec<String> {
    con(|c| c.historial.clone())
}

pub fn ver() -> Vec<Bloque> {
    con(|c| {
        let n = c.hechas.len();
        let andando = c.andando;
        (c.hechas.iter().enumerate())
            .map(|(i, h)| Bloque {
                orden: h.orden.clone(),
                salida: legible(&h.bytes),
                andando: andando && i + 1 == n,
            })
            .collect()
    })
}

/// Le da una orden o, si hay algo andando, se lo contesta.
pub fn escribir(linea: &str) -> std::io::Result<()> {
    // Un renglon solo: algo pegado con varios no puede hacer de mas
    let linea: String = linea.chars().filter(|c| !c.is_control()).collect();
    let r = con(|c| c.escribir(&linea));
    cambio();
    r
}

/// Corta lo que esta andando. Primero los programas que abrio y no tienen ventana; si no alcanza, el cmd.
pub fn parar() {
    let Some((pid, cual)) = con(|c| {
        let pid = c.hijo.as_ref().map(|h| h.0.id());
        pid.filter(|_| c.andando).map(|p| (p, c.cual))
    }) else {
        return;
    };
    std::thread::spawn(move || {
        matar_lo_de(pid);
        std::thread::sleep(Duration::from_millis(600));
        con(|c| {
            if c.andando && c.cual == cual {
                c.soltar();
            }
        });
        cambio();
    });
}

/// Al cerrarse Ferraria: que no quede nada andando sin que se vea.
pub fn cerrar() {
    let pid = con(|c| (c.hijo.as_ref().map(|h| h.0.id())).filter(|_| c.andando));
    if let Some(pid) = pid {
        matar_lo_de(pid);
    }
    con(Consola::soltar);
}

/// Una consola con ventana, en la misma carpeta: para lo que necesita una de verdad.
pub fn en_ventana(orden: &str) -> std::io::Result<()> {
    let mut c = Command::new(cmd());
    if !orden.is_empty() {
        c.raw_arg(format!("/k {orden}"));
    }
    c.current_dir(carpeta()).creation_flags(VENTANA_NUEVA);
    c.spawn().map(drop)
}

fn cmd() -> PathBuf {
    let w = std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
    PathBuf::from(w).join(r"System32\cmd.exe")
}

fn mi_carpeta() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\".into())
}

impl Consola {
    fn donde(&self) -> String {
        // La carpeta puede haberse borrado
        if !self.carpeta.is_empty() && std::path::Path::new(&self.carpeta).is_dir() {
            return self.carpeta.clone();
        }
        mi_carpeta()
    }

    fn escribir(&mut self, linea: &str) -> std::io::Result<()> {
        if !self.andando {
            let limpia = linea.trim();
            if limpia.is_empty() {
                return Ok(());
            }
            self.historial.retain(|h| h != limpia);
            self.historial.push(limpia.into());
            if limpia.eq_ignore_ascii_case("cls") {
                self.hechas.clear();
                return Ok(());
            }
            if self.hijo.is_none() {
                self.abrir()?;
            }
            self.andando = true;
            self.hechas.push(Hecha {
                orden: limpia.into(),
                falta_el_eco: true,
                ..Hecha::default()
            });
            if self.hechas.len() > ORDENES {
                self.hechas.remove(0);
            }
        } else if let Some(h) = self.hechas.last_mut() {
            // A lo que se le contesta a un programa nadie le hace eco
            h.bytes.extend(a_consola(linea));
            h.bytes.extend(b"\r\n");
        }
        let mut t = a_consola(linea);
        t.extend(b"\r\n");
        let r = match &mut self.hijo {
            Some((_, entra)) => entra.write_all(&t).and_then(|_| entra.flush()),
            None => Ok(()),
        };
        if r.is_err() {
            self.soltar();
        }
        r
    }

    fn abrir(&mut self) -> std::io::Result<()> {
        let (mut lee, sale) = std::io::pipe()?;
        let mut hijo = Command::new(cmd())
            .arg("/d")
            .env("PROMPT", "\u{1e}$P\u{1f}")
            .current_dir(self.donde())
            .stdin(Stdio::piped())
            .stdout(sale.try_clone()?)
            .stderr(sale)
            .creation_flags(SIN_VENTANA)
            .spawn()?;
        let entra = hijo.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        self.hijo = Some((hijo, entra));
        self.arrancando = true;
        self.aviso = None;
        self.cual += 1;
        let cual = self.cual;
        std::thread::spawn(move || {
            let mut b = [0; 4096];
            while let Ok(n @ 1..) = lee.read(&mut b) {
                if !con(|c| c.cual == cual && c.llego(&b[..n])) {
                    return;
                }
                cambio();
            }
            // Se cerro: "exit", o alguien lo corto
            con(|c| {
                if c.cual == cual {
                    c.soltar();
                }
            });
            cambio();
        });
        Ok(())
    }

    fn soltar(&mut self) {
        self.andando = false;
        self.cual += 1;
        if let Some((mut h, entra)) = self.hijo.take() {
            drop(entra);
            let _ = h.kill();
            let _ = h.wait();
        }
    }

    fn llego(&mut self, b: &[u8]) -> bool {
        for &x in b {
            if let Some(a) = &mut self.aviso {
                if x != CIERRA {
                    a.push(x);
                    continue;
                }
                self.carpeta = de_consola(a);
                self.aviso = None;
                if !std::mem::take(&mut self.arrancando) {
                    self.andando = false;
                }
            } else if x == ABRE {
                self.aviso = Some(Vec::new());
            } else if !self.arrancando {
                if let Some(h) = self.hechas.last_mut() {
                    match x {
                        _ if h.falta_el_eco => h.falta_el_eco = x != b'\n',
                        // Limpiar la pantalla, adentro de otra orden
                        0x0c => h.bytes.clear(),
                        _ => h.bytes.push(x),
                    }
                    if h.bytes.len() > 2 * BYTES {
                        h.bytes.drain(..BYTES);
                    }
                }
            }
        }
        true
    }
}

/// Lo que dijo un programa, como se veria en una consola.
fn legible(b: &[u8]) -> String {
    let lineas: Vec<&[u8]> = b.split(|&x| x == b'\n').collect();
    let desde = lineas.len().saturating_sub(LINEAS);
    let v: Vec<String> = lineas[desde..].iter().map(|l| una_linea(l)).collect();
    v.join("\n").trim_matches('\n').into()
}

fn una_linea(l: &[u8]) -> String {
    // Lo que vuelve al principio del renglon tapa lo anterior: el avance de una descarga
    let ultima = (l.split(|&x| x == b'\r').rfind(|p| !p.is_empty())).unwrap_or_default();
    // Unos programas hablan en UTF-8 y otros, como la consola
    let t = std::str::from_utf8(ultima).map_or_else(|_| de_consola(ultima), Into::into);
    let mut s = String::new();
    let mut letras = t.chars().peekable();
    let mut ancho = 0;
    while let Some(c) = letras.next() {
        match c {
            // Los colores: ESC [ ... letra
            '\u{1b}' => {
                if letras.next_if_eq(&'[').is_some() {
                    while letras.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
                }
            }
            '\t' => {
                let n = 8 - ancho % 8;
                s.extend(std::iter::repeat_n(' ', n));
                ancho += n;
            }
            c if c.is_control() => {}
            c => {
                s.push(c);
                ancho += 1;
            }
        }
    }
    s.trim_end().into()
}

fn a_consola(t: &str) -> Vec<u8> {
    let w: Vec<u16> = t.encode_utf16().collect();
    if w.is_empty() {
        return Vec::new();
    }
    let mut b = vec![0u8; w.len() * 4];
    let n = unsafe {
        WideCharToMultiByte(
            CP_OEMCP,
            0,
            w.as_ptr(),
            w.len() as i32,
            b.as_mut_ptr(),
            b.len() as i32,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    b.truncate(n.max(0) as usize);
    b
}

fn de_consola(b: &[u8]) -> String {
    if b.is_empty() {
        return String::new();
    }
    let mut w = vec![0u16; b.len() * 2];
    let n = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            b.as_ptr(),
            b.len() as i32,
            w.as_mut_ptr(),
            w.len() as i32,
        )
    };
    String::from_utf16_lossy(&w[..n.max(0) as usize])
}

/// Cierra los programas que salieron de ese, menos los que tienen ventana: esos son de la persona.
fn matar_lo_de(raiz: u32) {
    let todos = procesos();
    let ventanas = con_ventana();
    let mut suyos = vec![raiz];
    let mut i = 0;
    while i < suyos.len() {
        let padre = suyos[i];
        for (pid, de, nombre) in &todos {
            // conhost es la consola misma: sin ella se cae el cmd
            let sirve = nombre != "conhost.exe" && !ventanas.contains(pid);
            // Windows repite los numeros: si nacio antes, no es suyo
            if *de == padre && sirve && !suyos.contains(pid) && nacio(*pid) >= nacio(padre) {
                suyos.push(*pid);
            }
        }
        i += 1;
    }
    for pid in suyos.into_iter().skip(1) {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                CloseHandle(h);
            }
        }
    }
}

fn nacio(pid: u32) -> u64 {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return 0;
        }
        let mut t: [FILETIME; 4] = std::mem::zeroed();
        let [a, b, c, d] = &mut t;
        GetProcessTimes(h, a, b, c, d);
        CloseHandle(h);
        (u64::from(t[0].dwHighDateTime) << 32) | u64::from(t[0].dwLowDateTime)
    }
}

/// (pid, de quien salio, programa)
fn procesos() -> Vec<(u32, u32, String)> {
    let mut v = Vec::new();
    unsafe {
        let foto = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if foto == INVALID_HANDLE_VALUE {
            return v;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut hay = Process32FirstW(foto, &mut e) != 0;
        while hay {
            let largo = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let nombre = String::from_utf16_lossy(&e.szExeFile[..largo]).to_lowercase();
            v.push((e.th32ProcessID, e.th32ParentProcessID, nombre));
            hay = Process32NextW(foto, &mut e) != 0;
        }
        CloseHandle(foto);
    }
    v
}

fn con_ventana() -> Vec<u32> {
    unsafe extern "system" fn una(h: HWND, v: LPARAM) -> i32 {
        if IsWindowVisible(h) != 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            (*(v as *mut Vec<u32>)).push(pid);
        }
        1
    }
    let mut v: Vec<u32> = Vec::new();
    unsafe { EnumWindows(Some(una), &mut v as *mut _ as LPARAM) };
    v
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn se_lee_como_en_una_consola() {
        assert_eq!(
            legible(b"\r\n\x1b[32mlisto\x1b[0m\r\na\tb\r\n\r\n"),
            "listo\na       b"
        );
        assert_eq!(legible(b"10 %\r50 %\r100 %\r\n"), "100 %");
        assert_eq!(legible("mañana €".as_bytes()), "mañana €");
        assert_eq!(legible(&a_consola("Estadística")), "Estadística");
    }

    pub fn esperar(que: impl Fn() -> bool) {
        for _ in 0..200 {
            if que() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("no llego: {:?}", ver());
    }

    /// Para los dibujos: la ultima queda andando.
    pub fn hacer(ordenes: &[&str]) {
        std::thread::scope(|s| {
            s.spawn(|| {
                for o in ordenes {
                    esperar(|| !andando());
                    escribir(o).unwrap();
                }
            });
        });
    }

    /// Todo junto: la consola es una sola
    #[test]
    fn es_un_cmd_de_verdad() {
        let ultima = || ver().pop().unwrap().salida;
        let hace = |t: &str| {
            escribir(t).unwrap();
            esperar(|| !andando());
        };
        hace("echo mañana");
        assert_eq!(ultima(), "mañana");
        // Se acuerda de la carpeta y de las variables
        hace(r"cd /d C:\Windows");
        assert_eq!(carpeta(), r"C:\Windows");
        hace("set X=hola");
        hace("echo %X% %CD%");
        assert_eq!(ultima(), r"hola C:\Windows");
        // Le contesta a lo que pregunta
        escribir("set /p R=nombre? ").unwrap();
        esperar(|| ver().pop().unwrap().salida.contains("nombre?"));
        assert!(andando());
        hace("Ana");
        hace("echo %R%");
        assert_eq!(ultima(), "Ana");
        // Corta algo que no termina, y sigue en la misma carpeta con lo mismo
        escribir("ping -t 127.0.0.1").unwrap();
        esperar(|| ver().pop().unwrap().salida.lines().count() > 2);
        parar();
        esperar(|| !andando());
        hace("echo %X% %CD%");
        assert_eq!(ultima(), r"hola C:\Windows");
        // Varios renglones pegados son uno solo
        hace("echo a\r\necho b");
        assert_eq!(ultima(), "aecho b");
        hace("exit");
        hace("echo %X% %CD%");
        assert_eq!(ultima(), r"%X% C:\Windows");
        assert_eq!(historial().last().unwrap(), "echo %X% %CD%");
        escribir("cls").unwrap();
        assert!(ver().is_empty());
        cerrar();
    }
}
