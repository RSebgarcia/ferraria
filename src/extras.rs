//! Los programas aparte que Ferraria aprovecha si estan, y como se instalan desde aca (CAE-137). Cada uno se baja de
//! la ultima version publicada por sus autores en GitHub, se comprueba su huella y recien ahi se abre su
//! instalador. Nada se instala sin elegirlo. Wallpaper Engine no esta: es pago y vive en Steam.

use crate::{actualizar, ajustes, registro, web};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::Mutex;
use windows_sys::core::w;

pub struct Extra {
    /// Como aparece en "Aplicaciones instaladas" (puede seguirle la version)
    pub nombre: &'static str,
    pub icono: &'static str,
    pub que: &'static str,
    pub megas: u32,
    repo: &'static str,
    /// Como empieza y como termina el archivo del instalador
    archivo: (&'static str, &'static str),
    /// Para que no pregunte nada (los .msi ya lo tienen)
    parametros: &'static str,
}

const MSI: &str = "-x86_64-pc-windows-msvc.msi";

pub const EXTRAS: [Extra; 5] = [
    Extra {
        nombre: "GlazeWM",
        icono: "\u{e9b0}",
        que: "Workspaces and tiling windows",
        megas: 5,
        repo: "glzr-io/glazewm",
        archivo: ("standalone-glazewm-v", "-x64.msi"),
        parametros: "",
    },
    Extra {
        nombre: "ShareX",
        icono: "\u{f7d2}",
        que: "Scrolling captures and GIFs in Utilities",
        megas: 160,
        repo: "ShareX/ShareX",
        archivo: ("ShareX-", "-setup-x64.exe"),
        // Sin tareas: ni arranca con Windows ni se queda con la tecla Impr Pant
        parametros: "/SILENT /SUPPRESSMSGBOXES /NORESTART /TASKS=\"\" /NORUN",
    },
    Extra {
        nombre: "Aeri",
        icono: "\u{e405}",
        que: "Plays the YouTube Music songs you find with /yt",
        megas: 17,
        repo: "grapedjuice/ytm-rs",
        archivo: ("aeri-setup-", ".exe"),
        parametros: "/SILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER",
    },
    Extra {
        nombre: "Spotifast",
        icono: "\u{e030}",
        que: "A light Spotify player. Needs Spotify Premium",
        megas: 16,
        repo: "crmne/spotifast",
        archivo: ("spotifast-v", MSI),
        parametros: "",
    },
    Extra {
        nombre: "ZapFast",
        icono: "\u{e0b7}",
        que: "A light WhatsApp, with its unread messages in the bar",
        megas: 31,
        repo: "crmne/zapfast",
        archivo: ("zapfast-v", MSI),
        parametros: "",
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paso {
    /// Hay otro instalandose
    Espera,
    /// Cuanto, de 0 a 100
    Bajando(u32),
    Instalando,
    /// Lo instalo esta Ferraria, desde que se abrio
    Listo,
    Fallo(&'static str),
}

/// Lo que se esta haciendo con cada uno, en el orden de EXTRAS.
static PASOS: Mutex<[Option<Paso>; EXTRAS.len()]> = Mutex::new([None; EXTRAS.len()]);

pub fn paso(i: usize) -> Option<Paso> {
    PASOS.lock().unwrap_or_else(|e| e.into_inner())[i]
}

fn poner(i: usize, p: Paso) {
    let antes = PASOS.lock().unwrap_or_else(|e| e.into_inner())[i].replace(p);
    if antes != Some(p) {
        let _ = slint::invoke_from_event_loop(crate::ui_ajustes::repasar);
    }
}

/// Cuales estan instalados, en el orden de EXTRAS.
pub fn estan() -> [bool; EXTRAS.len()] {
    let nombres = instalados();
    EXTRAS.map(|e| nombres.iter().any(|n| es(n, e.nombre)))
}

/// "Aeri version 0.5.0" es Aeri.
fn es(instalado: &str, nombre: &str) -> bool {
    (instalado.strip_prefix(nombre)).is_some_and(|r| r.is_empty() || r.starts_with(' '))
}

/// Baja e instala uno, en su hilo. De a uno: Windows no deja dos instaladores a la vez.
pub fn instalar(nombre: &str) {
    static TURNO: Mutex<()> = Mutex::new(());
    let Some(i) = EXTRAS.iter().position(|e| e.nombre == nombre) else {
        return;
    };
    if matches!(
        paso(i),
        Some(Paso::Espera | Paso::Bajando(_) | Paso::Instalando)
    ) {
        return;
    }
    poner(i, Paso::Espera);
    std::thread::spawn(move || {
        let _turno = TURNO.lock().unwrap_or_else(|e| e.into_inner());
        let e = &EXTRAS[i];
        let r = traer(e, |p| poner(i, p));
        match r {
            Ok(()) => {
                registro::anotar(&format!("extras: se instalo {}", e.nombre));
                if e.nombre == "GlazeWM" {
                    // Si se lo eligio es para usarlo: se abre con Ferraria la proxima vez
                    ajustes::poner(ajustes::Opcion::GlazeWm, true);
                }
            }
            Err(m) => registro::anotar(&format!("extras: {}: {m}", e.nombre)),
        }
        poner(i, r.map_or_else(Paso::Fallo, |()| Paso::Listo));
    });
}

fn traer(e: &Extra, avance: impl Fn(Paso)) -> Result<(), &'static str> {
    avance(Paso::Bajando(0));
    let bajado = bajar(e, |p| avance(Paso::Bajando(p)))?;
    avance(Paso::Instalando);
    let ruta = bajado.ruta.to_string_lossy();
    let codigo = if ruta.ends_with(".msi") {
        ejecutar("msiexec.exe", &format!("/i \"{ruta}\" /passive /norestart"))
    } else {
        ejecutar(&ruta, e.parametros)
    };
    match codigo {
        // 3010: termino, y pide reiniciar Windows cuando se pueda
        Ok(0 | 3010) if instalados().iter().any(|n| es(n, e.nombre)) => Ok(()),
        // Se dijo que no al permiso, o se cancelo la instalacion
        Ok(1602) | Err(ERROR_CANCELLED) => Err("Cancelled"),
        // Otro instalador de Windows en marcha
        Ok(1618) => Err("Windows is installing something else. Try again in a moment"),
        otro => {
            registro::anotar(&format!("extras: el instalador dio {otro:?}"));
            Err("Its installer did not finish. Try again later")
        }
    }
}

/// El instalador, ya comprobado. Mientras esto exista nadie lo puede cambiar; despues se borra.
struct Bajado {
    ruta: std::path::PathBuf,
    trabado: Option<std::fs::File>,
}

impl Drop for Bajado {
    fn drop(&mut self) {
        self.trabado = None;
        if let Some(d) = self.ruta.parent() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

fn bajar(e: &Extra, avance: impl Fn(u32)) -> Result<Bajado, &'static str> {
    let ruta = format!("/repos/{}/releases/latest", e.repo);
    let texto =
        web::pedir(w!("api.github.com"), &ruta).ok_or("Could not reach GitHub. Try again later")?;
    let nueva = actualizar::entender(&texto, e.repo, |n| es_su_archivo(e, n))?
        .ok_or("It has no published version")?;
    let bytes = web::bajar_contando(w!("github.com"), &nueva.ruta, nueva.bytes, |van| {
        // De a 5: cada cambio vuelve a pintar la pagina
        avance((van * 20 / nueva.bytes.max(1)).min(20) as u32 * 5);
    })
    .ok_or("The download was interrupted. Try again later")?;
    guardar(&nueva.archivo, &bytes, &nueva.sha256)
}

fn guardar(nombre: &str, bytes: &[u8], sha256: &str) -> Result<Bajado, &'static str> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static VEZ: AtomicU32 = AtomicU32::new(0);
    const NO: &str = "Could not save the download";
    let n = VEZ.fetch_add(1, Ordering::Relaxed);
    let carpeta = std::env::temp_dir().join(format!("ferraria-extra-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&carpeta);
    std::fs::create_dir(&carpeta).map_err(|_| NO)?;
    let mut b = Bajado {
        ruta: carpeta.join(nombre),
        trabado: None,
    };
    std::fs::write(&b.ruta, bytes).map_err(|_| NO)?;
    // Abierto sin dejar escribir a nadie: lo que se comprueba es lo que se ejecuta, algunos con permisos de
    // administrador
    const SOLO_LEER: u32 = 1;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(SOLO_LEER)
        .open(&b.ruta)
        .map_err(|_| NO)?;
    let mut leido = Vec::with_capacity(bytes.len());
    f.read_to_end(&mut leido).map_err(|_| NO)?;
    b.trabado = Some(f);
    if actualizar::sha256(&leido).as_deref() != Some(sha256) {
        return Err("The download did not match the published version, so it was discarded");
    }
    Ok(b)
}

fn es_su_archivo(e: &Extra, nombre: &str) -> bool {
    let medio = (nombre.strip_prefix(e.archivo.0)).and_then(|n| n.strip_suffix(e.archivo.1));
    // Solo la version: "aeri-setup-0.5.0-arm64.exe" no es para esta PC
    medio.is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

const ERROR_CANCELLED: u32 = 1223;

/// Lo abre como el Explorador (asi puede pedir permiso de administrador) y espera a que termine. El codigo con que
/// termino, o el error de Windows si no se pudo abrir.
fn ejecutar(programa: &str, parametros: &str) -> Result<u32, u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
        SHELLEXECUTEINFOW,
    };
    let a = |t: &str| -> Vec<u16> { t.encode_utf16().chain([0]).collect() };
    let (programa, parametros) = (a(programa), a(parametros));
    unsafe {
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        i.lpFile = programa.as_ptr();
        i.lpParameters = parametros.as_ptr();
        // SEE_MASK_FLAG_NO_UI: si falla, sin un cartel de Windows que quede esperando
        i.nShow = 1;
        if ShellExecuteExW(&mut i) == 0 {
            return Err(GetLastError());
        }
        if i.hProcess.is_null() {
            return Err(0);
        }
        WaitForSingleObject(i.hProcess, INFINITE);
        let mut codigo = 0;
        GetExitCodeProcess(i.hProcess, &mut codigo);
        CloseHandle(i.hProcess);
        Ok(codigo)
    }
}

/// Los nombres de "Aplicaciones instaladas".
fn instalados() -> Vec<String> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
    };
    let lugares = [
        (
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            w!("Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        ),
    ];
    let mut v = Vec::new();
    for (raiz, lugar) in lugares {
        unsafe {
            let mut k = std::ptr::null_mut();
            if RegOpenKeyExW(raiz, lugar, 0, KEY_READ, &mut k) != 0 {
                continue;
            }
            for i in 0.. {
                let mut clave = [0u16; 256];
                let mut n = clave.len() as u32;
                let nada = std::ptr::null_mut();
                let nulo = std::ptr::null_mut();
                if RegEnumKeyExW(
                    k,
                    i,
                    clave.as_mut_ptr(),
                    &mut n,
                    nulo,
                    nada,
                    nulo,
                    nulo.cast(),
                ) != 0
                {
                    break;
                }
                let mut t = [0u16; 512];
                let mut n = size_of_val(&t) as u32;
                let r = RegGetValueW(
                    k,
                    clave.as_ptr(),
                    w!("DisplayName"),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    t.as_mut_ptr().cast(),
                    &mut n,
                );
                if r == 0 {
                    let fin = t.iter().position(|&c| c == 0).unwrap_or(t.len());
                    v.push(String::from_utf16_lossy(&t[..fin]));
                }
            }
            RegCloseKey(k);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extra(nombre: &str) -> &'static Extra {
        static E: [Extra; 5] = EXTRAS;
        E.iter().find(|e| e.nombre == nombre).unwrap()
    }

    #[test]
    fn el_archivo_de_cada_uno() {
        for (nombre, si, no) in [
            (
                "GlazeWM",
                "standalone-glazewm-v3.10.1-x64.msi",
                "standalone-glazewm-v3.10.1-arm64.msi",
            ),
            (
                "ShareX",
                "ShareX-22.5.0-setup-x64.exe",
                "ShareX-22.5.0-portable-x64.zip",
            ),
            ("Aeri", "aeri-setup-0.5.0.exe", "aeri-setup-0.5.0-arm64.exe"),
            (
                "Spotifast",
                "spotifast-v0.18.0-x86_64-pc-windows-msvc.msi",
                "spotifast-v0.18.0-aarch64-pc-windows-msvc.msi",
            ),
            (
                "ZapFast",
                "zapfast-v0.22.1-x86_64-pc-windows-msvc.msi",
                "zapfast-v0.22.1-x86_64-pc-windows-msvc.zip",
            ),
        ] {
            let e = extra(nombre);
            assert!(es_su_archivo(e, si), "{si}");
            assert!(!es_su_archivo(e, no), "{no}");
            assert!(!es_su_archivo(e, r"aeri-setup-..\..\x.exe"));
        }
    }

    #[test]
    fn reconoce_lo_instalado() {
        assert!(es("Aeri version 0.5.0", "Aeri") && es("ShareX", "ShareX"));
        assert!(!es("Aerial", "Aeri") && !es("Otro Aeri", "Aeri"));
    }

    #[test]
    fn lo_bajado_se_comprueba_y_se_borra() {
        let huella = actualizar::sha256(b"abc").unwrap();
        assert!(guardar("x.exe", b"abd", &huella).is_err(), "otra huella no");
        let b = guardar("x.exe", b"abc", &huella).unwrap();
        let ruta = b.ruta.clone();
        assert!(
            std::fs::write(&ruta, "otra cosa").is_err(),
            "no se puede cambiar"
        );
        assert_eq!(std::fs::read(&ruta).unwrap(), b"abc");
        drop(b);
        assert!(!ruta.parent().unwrap().exists());
    }

    #[test]
    fn espera_al_instalador() {
        assert_eq!(ejecutar("cmd.exe", "/c exit 7"), Ok(7));
        assert!(ejecutar("no-existe-esto.exe", "").is_err());
    }

    /// Baja los cinco de verdad y comprueba su huella, sin instalar: `cargo test baja_los_extras -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn baja_los_extras() {
        println!("estan: {:?}", estan());
        std::thread::scope(|s| {
            for e in &EXTRAS {
                s.spawn(move || {
                    let b = bajar(e, |_| {}).unwrap_or_else(|m| panic!("{}: {m}", e.nombre));
                    let n = std::fs::metadata(&b.ruta).unwrap().len();
                    println!("{} {n}", b.ruta.display());
                    assert!(
                        (n as f64 / 1048576.0 - e.megas as f64).abs() < 2.0,
                        "{}",
                        e.nombre
                    );
                });
            }
        });
    }

    /// Instala de verdad el que diga EXTRA: `cargo test instala_un_extra -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn instala_un_extra() {
        let e = extra(&std::env::var("EXTRA").expect("falta EXTRA"));
        traer(e, |p| println!("{p:?}")).unwrap();
    }
}
