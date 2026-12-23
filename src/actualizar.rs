//! El actualizador (CAE-131): mira en GitHub si hay una version nueva, la baja, comprueba que haya llegado entera y la
//! deja en el lugar de esta. No reinicia nada solo: empieza a usarse la proxima vez que se abre, o desde About.
//!
//! - Solo si se instalo con el instalador: la que se compila en la carpeta del repo se actualiza desde ahi.
//! - La de antes queda al lado (ferraria.anterior.exe). Si la nueva no llega a estar abierta un minuto, la proxima
//!   vez que se abre vuelve la de antes, y a esa version no se la baja mas.
//! - Lo elegido en los ajustes vive en otros archivos: no se toca.
//! - El conector de Claude para la agenda (CAE-149) sigue a la version que esta abierta: se baja aparte, en toda PC,
//!   porque la agenda se empieza desde Claude. Asi tambien le llega a quien actualiza desde una version que no lo
//!   conocia.

use crate::ajustes::{si, Opcion};
use crate::idioma::frase;
use crate::ui_avisos::{avisar, Tipo};
use crate::{estado, registro, web};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::core::w;
use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "RSebgarcia/ferraria";
const ARCHIVO: &str = "ferraria.exe";
const CONECTOR: &str = "ferraria-agenda.exe";
/// Con esto abierta se da por buena.
const A_PRUEBA: Duration = Duration::from_secs(60);
const CADA: Duration = Duration::from_secs(6 * 60 * 60);
/// Cuantos conectores viejos puede haber a un lado
const VIEJOS: u32 = 20;
const TOPE: usize = 200 * 1024 * 1024;

/// Lo que se recuerda entre una version y la otra, en ferraria-estado.toml.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Recuerdo {
    /// La version recien puesta y cuantas veces se abrio, hasta que se la da por buena.
    a_prueba: Option<(String, u32)>,
    /// La que no anduvo.
    mala: Option<String>,
    /// De que version es el conector de la agenda
    conector: Option<String>,
}

/// En que anda, para mostrarlo en About.
#[derive(Clone, PartialEq)]
pub enum Paso {
    /// Todavia no se miro
    Nada,
    Mirando,
    Bajando(String),
    AlDia,
    /// Ya esta en su lugar: falta reiniciar
    Lista(String),
    Fallo(&'static str),
}

static PASO: Mutex<Paso> = Mutex::new(Paso::Nada);

pub fn paso() -> Paso {
    PASO.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn poner(p: Paso) {
    *PASO.lock().unwrap_or_else(|e| e.into_inner()) = p;
    let _ = slint::invoke_from_event_loop(crate::ui_ajustes::repasar);
}

/// El programa, si lo puso el instalador: al lado queda el desinstalador.
fn instalado() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.with_file_name("unins000.exe").is_file().then_some(exe)
}

pub fn se_actualiza() -> bool {
    instalado().is_some()
}

/// Va primero que nada. Si la version recien puesta ya se abrio y no llego al minuto, vuelve la de antes: devuelve
/// true y esta no tiene que seguir.
pub fn al_arrancar() -> bool {
    let Some(exe) = instalado() else {
        return false;
    };
    let Some((version, veces)) = estado::leer().actualizacion.a_prueba else {
        return false;
    };
    if version != VERSION {
        // La pisaron con el instalador, o ya volvio la de antes
        estado::cambiar(|e| e.actualizacion.a_prueba = None);
        return false;
    }
    if veces == 0 {
        estado::cambiar(|e| e.actualizacion.a_prueba = Some((version, 1)));
        return false;
    }
    estado::cambiar(|e| {
        e.actualizacion = Recuerdo {
            a_prueba: None,
            mala: Some(version),
            ..Default::default()
        }
    });
    if let Err(e) = volver(&exe) {
        registro::anotar(&format!("no se pudo volver a la version anterior: {e}"));
        return false;
    }
    registro::anotar(&format!(
        "la version {VERSION} no anduvo: vuelve la de antes"
    ));
    let yo = std::process::id().to_string();
    std::process::Command::new(&exe)
        .args(["--despues-de", &yo])
        .spawn()
        .is_ok()
}

/// Si esta version esta a prueba: al que cuida que Ferraria siga abierta le toca abrirla otra vez, y ahi vuelve la
/// de antes.
pub fn a_prueba() -> bool {
    instalado().is_some() && estado::leer().actualizacion.a_prueba.is_some()
}

pub fn arrancar() {
    if instalado().is_none() {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(A_PRUEBA);
        if estado::leer().actualizacion.a_prueba.is_some() {
            estado::cambiar(|e| e.actualizacion.a_prueba = None);
        }
        anotar_en_windows();
        loop {
            if si(Opcion::Actualizar) {
                al_dia_el_conector();
                mirar();
            }
            std::thread::sleep(CADA);
        }
    });
}

/// El boton de About.
pub fn buscar() {
    std::thread::spawn(mirar);
}

fn mirar() {
    static TURNO: Mutex<()> = Mutex::new(());
    let Ok(_turno) = TURNO.try_lock() else {
        return;
    };
    // Con una ya puesta, primero hay que usarla
    let Some(exe) = instalado().filter(|_| !matches!(paso(), Paso::Lista(_))) else {
        return;
    };
    poner(Paso::Mirando);
    poner(match intentar(&exe, VERSION) {
        Ok(None) => Paso::AlDia,
        Ok(Some(v)) => {
            registro::anotar(&format!("la version {v} quedo lista"));
            avisar(
                "\u{e923}",
                &frase("Ferraria {} is ready", &[&v]),
                "It starts the next time Ferraria opens, or restart now from Settings, About",
                Tipo::Comun,
            );
            Paso::Lista(v)
        }
        Err(e) => {
            registro::anotar(&format!("actualizar: {e}"));
            Paso::Fallo(e)
        }
    });
}

/// Trae el conector de la version que esta abierta, si no es el que hay.
fn al_dia_el_conector() {
    let Some(exe) = instalado().map(|e| e.with_file_name(CONECTOR)) else {
        return;
    };
    a_un_lado(&exe);
    if exe.is_file() && estado::leer().actualizacion.conector.as_deref() == Some(VERSION) {
        return;
    }
    match traer_conector(&exe, VERSION) {
        Ok(true) => {
            estado::cambiar(|e| e.actualizacion.conector = Some(VERSION.into()));
            registro::anotar(&format!("el conector de la agenda quedo en la {VERSION}"));
        }
        // Esa version no esta publicada
        Ok(false) => {}
        Err(e) => registro::anotar(&format!("conector de la agenda: {e}")),
    }
}

/// Deja en `exe` el conector de esa version, si no es el que ya esta.
fn traer_conector(exe: &Path, version: &str) -> Result<bool, &'static str> {
    let texto = web::pedir(
        w!("api.github.com"),
        &format!("/repos/{REPO}/releases/tags/v{version}"),
    )
    .ok_or("Could not reach GitHub. Try again later")?;
    let Some(nuevo) = entender(&texto, REPO, |n| n == CONECTOR)? else {
        return Ok(false);
    };
    let esta = std::fs::read(exe).ok().and_then(|b| sha256(&b));
    if esta.as_ref() == Some(&nuevo.sha256) {
        return Ok(true);
    }
    let bytes = web::bajar(w!("github.com"), &nuevo.ruta, TOPE)
        .ok_or("The download was interrupted. Try again later")?;
    if sha256(&bytes).as_deref() != Some(nuevo.sha256.as_str()) || !bytes.starts_with(b"MZ") {
        return Err("The download did not match the published version, so it was discarded");
    }
    poner_conector(exe, &bytes).map_err(|e| {
        registro::anotar(&format!("no se pudo poner el conector: {e}"));
        "Could not replace the program file"
    })?;
    Ok(true)
}

/// Borra los conectores que quedaron a un lado y ya nadie usa, y devuelve el primer nombre libre: Claude puede tener
/// abierto mas de uno (CAE-179).
fn a_un_lado(exe: &Path) -> PathBuf {
    let nombre = |n: u32| match n {
        1 => exe.with_extension("viejo.exe"),
        _ => exe.with_extension(format!("viejo{n}.exe")),
    };
    let quedan: Vec<_> = (1..=VIEJOS)
        .map(nombre)
        .filter(|v| std::fs::remove_file(v).is_err() && v.exists())
        .collect();
    (1..).map(nombre).find(|v| !quedan.contains(v)).unwrap()
}

/// Con Claude usandolo no se puede pisar, pero si correr a un lado: lo nuevo vale desde la proxima vez que lo abra.
fn poner_conector(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let nuevo = exe.with_extension("nuevo.exe");
    std::fs::write(&nuevo, bytes)?;
    let viejo = a_un_lado(exe);
    let habia = exe.is_file();
    if habia {
        std::fs::rename(exe, &viejo)?;
    }
    std::fs::rename(&nuevo, exe).inspect_err(|_| {
        if habia {
            let _ = std::fs::rename(&viejo, exe);
        }
    })
}

/// La version nueva que quedo lista, si habia.
fn intentar(exe: &Path, actual: &str) -> Result<Option<String>, &'static str> {
    let texto = web::pedir(
        w!("api.github.com"),
        &format!("/repos/{REPO}/releases/latest"),
    )
    .ok_or("Could not reach GitHub. Try again later")?;
    let Some(nueva) = entender(&texto, REPO, |n| n == ARCHIVO)? else {
        return Ok(None);
    };
    let mala = estado::leer().actualizacion.mala;
    if !mas_nueva(&nueva.version, actual) || mala.as_ref() == Some(&nueva.version) {
        return Ok(None);
    }
    poner(Paso::Bajando(nueva.version.clone()));
    let bytes = web::bajar(w!("github.com"), &nueva.ruta, TOPE)
        .ok_or("The download was interrupted. Try again later")?;
    if sha256(&bytes).as_deref() != Some(nueva.sha256.as_str()) || !bytes.starts_with(b"MZ") {
        return Err("The download did not match the published version, so it was discarded");
    }
    cambiar(exe, &bytes).map_err(|e| {
        registro::anotar(&format!("no se pudo poner la version nueva: {e}"));
        "Could not replace the program file"
    })?;
    let v = nueva.version.clone();
    estado::cambiar(|e| e.actualizacion.a_prueba = Some((v, 0)));
    Ok(Some(nueva.version))
}

#[derive(Debug, PartialEq)]
pub struct Nueva {
    pub version: String,
    pub archivo: String,
    /// Dentro de github.com
    pub ruta: String,
    pub sha256: String,
    pub bytes: usize,
}

/// Lo que cuenta GitHub de la ultima version. None: todavia no hay ninguna. La huella la calcula GitHub al subirla;
/// si no viene, o el archivo no es de ese repo, no se baja. `elegir` dice, por el nombre, cual de los archivos es.
pub fn entender(
    texto: &str,
    repo: &str,
    elegir: impl Fn(&str) -> bool,
) -> Result<Option<Nueva>, &'static str> {
    const RARO: &str = "GitHub answered something unexpected";
    let v: serde_json::Value = serde_json::from_str(texto).map_err(|_| RARO)?;
    let Some(tag) = v["tag_name"].as_str() else {
        return if v["status"].as_str() == Some("404") {
            Ok(None)
        } else {
            Err(RARO)
        };
    };
    let a = (v["assets"].as_array())
        .and_then(|a| a.iter().find(|a| a["name"].as_str().is_some_and(&elegir)))
        .ok_or("The published version has no program file")?;
    let direccion = a["browser_download_url"].as_str().unwrap_or_default();
    let sha256 = (a["digest"].as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64);
    let (true, Some(sha256)) = (direccion.starts_with(&de_github(repo)), sha256) else {
        return Err("The published version cannot be verified");
    };
    Ok(Some(Nueva {
        version: tag.trim_start_matches('v').into(),
        ruta: direccion["https://github.com".len()..].into(),
        sha256: sha256.to_lowercase(),
        archivo: a["name"].as_str().unwrap_or_default().into(),
        bytes: a["size"].as_u64().unwrap_or_default() as usize,
    }))
}

fn de_github(repo: &str) -> String {
    format!("https://github.com/{repo}/releases/download/")
}

fn mas_nueva(a: &str, b: &str) -> bool {
    let n = |v: &str| -> Option<Vec<u32>> { v.split('.').map(|p| p.parse().ok()).collect() };
    matches!((n(a), n(b)), (Some(a), Some(b)) if a > b)
}

pub fn sha256(bytes: &[u8]) -> Option<String> {
    let mut h = [0u8; 32];
    let r = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            h.as_mut_ptr(),
            32,
        )
    };
    (r == 0).then(|| h.iter().map(|b| format!("{b:02x}")).collect())
}

fn anterior(exe: &Path) -> PathBuf {
    exe.with_file_name("ferraria.anterior.exe")
}

/// Windows no deja pisar un programa abierto, pero si cambiarle el nombre.
fn cambiar(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let nuevo = exe.with_file_name("ferraria.nuevo.exe");
    std::fs::write(&nuevo, bytes)?;
    std::fs::rename(exe, anterior(exe))?;
    std::fs::rename(&nuevo, exe).inspect_err(|_| {
        let _ = std::fs::rename(anterior(exe), exe);
    })
}

fn volver(exe: &Path) -> std::io::Result<()> {
    let antes = anterior(exe);
    if !antes.is_file() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let mala = exe.with_file_name("ferraria.mala.exe");
    std::fs::rename(exe, &mala)?;
    std::fs::rename(&antes, exe).inspect_err(|_| {
        let _ = std::fs::rename(&mala, exe);
    })
}

/// La version que muestra Windows en "Aplicaciones instaladas": la escribio el instalador.
fn anotar_en_windows() {
    let v: Vec<u16> = VERSION.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{6B1F0C52-4F6E-4E0B-9C1D-FE44A41A0131}_is1"),
            w!("DisplayVersion"),
            REG_SZ,
            v.as_ptr().cast(),
            (v.len() * 2) as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn respuesta(direccion: &str, digest: &str) -> String {
        format!(
            r#"{{"tag_name":"v0.3.0","assets":[{{"name":"Ferraria-Setup.exe"}},
            {{"name":"ferraria.exe","browser_download_url":"{direccion}","digest":"{digest}"}}]}}"#
        )
    }

    #[test]
    fn entiende_a_github() {
        let entender = |t: &str| entender(t, REPO, |n| n == ARCHIVO);
        let (d, h) = (
            format!("{}v0.3.0/ferraria.exe", de_github(REPO)),
            format!("sha256:{}", "Ab".repeat(32)),
        );
        let n = entender(&respuesta(&d, &h)).unwrap().unwrap();
        assert_eq!(n.version, "0.3.0");
        assert_eq!(
            n.ruta,
            "/RSebgarcia/ferraria/releases/download/v0.3.0/ferraria.exe"
        );
        assert_eq!(n.sha256, "ab".repeat(32));
        assert!(entender(&respuesta("https://otro.com/ferraria.exe", &h)).is_err());
        assert!(entender(&respuesta(&d, "")).is_err(), "sin huella no");
        assert_eq!(
            entender(r#"{"message":"Not Found","status":"404"}"#),
            Ok(None)
        );
        assert!(entender("<html>").is_err());
    }

    #[test]
    fn compara_versiones() {
        assert!(mas_nueva("0.10.0", "0.9.9"));
        assert!(!mas_nueva("0.2.0", "0.2.0"));
        assert!(!mas_nueva("0.1.9", "0.2.0"));
        assert!(!mas_nueva("cualquiera", "0.2.0"));
    }

    #[test]
    fn huella() {
        let h = sha256(b"abc").unwrap();
        assert!(h.starts_with("ba7816bf") && h.ends_with("f20015ad"));
    }

    /// Contra GitHub de verdad, con la ultima version publicada. FERRARIA_ENSAYO tiene que ser una carpeta con su
    /// ferraria.toml, para no tocar el estado de nadie: `cargo test se_baja_la_ultima -- --ignored`
    #[test]
    #[ignore]
    fn se_baja_la_ultima() {
        let d = PathBuf::from(std::env::var_os("FERRARIA_ENSAYO").expect("falta FERRARIA_ENSAYO"));
        assert!(d.join("ferraria.toml").is_file());
        let exe = d.join("ferraria.exe");
        std::fs::write(&exe, "vieja").unwrap();
        let v = intentar(&exe, "0.1.0").unwrap().expect("hay una nueva");
        println!(
            "bajo la {v}: {} bytes",
            std::fs::metadata(&exe).unwrap().len()
        );
        assert_eq!(std::fs::read(anterior(&exe)).unwrap(), b"vieja");
        assert_eq!(estado::leer().actualizacion.a_prueba, Some((v.clone(), 0)));
        assert_eq!(intentar(&exe, &v), Ok(None), "ya es la ultima");
    }

    #[test]
    fn cambia_el_conector() {
        let d = std::env::temp_dir().join(format!("ferraria-conector-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join(CONECTOR);
        // La primera vez no hay ninguno; despues el de antes queda a un lado, aunque ya hubiera otro
        for v in ["uno", "dos", "tres"] {
            poner_conector(&exe, v.as_bytes()).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), v.as_bytes());
        }
        // Abierto por Claude: un programa andando no se puede pisar, pero si mover
        let cmd = std::env::var("ComSpec").unwrap();
        std::fs::copy(cmd, &exe).unwrap();
        let mut abierto = std::process::Command::new(&exe)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(std::fs::write(&exe, "pisado").is_err());
        poner_conector(&exe, b"cuatro").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"cuatro");
        // Y si sigue abierto el que quedo a un lado, el siguiente va con otro nombre
        poner_conector(&exe, b"cinco").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"cinco");
        assert!(exe.with_extension("viejo.exe").exists());
        assert!(exe.with_extension("viejo2.exe").exists());
        abierto.kill().unwrap();
        abierto.wait().unwrap();
        // Al soltarlos se van todos
        a_un_lado(&exe);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn cambia_y_vuelve() {
        let d = std::env::temp_dir().join(format!("ferraria-actualizar-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("ferraria.exe");
        std::fs::write(&exe, "vieja").unwrap();
        cambiar(&exe, b"nueva").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"nueva");
        assert_eq!(std::fs::read(anterior(&exe)).unwrap(), b"vieja");
        volver(&exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"vieja");
        assert!(volver(&exe).is_err(), "no hay otra de antes");
        assert_eq!(std::fs::read(&exe).unwrap(), b"vieja");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
