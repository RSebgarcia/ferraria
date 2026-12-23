//! Los archivos de los mails en esta PC (CAE-158): como se llaman, donde se guardan y como se abren.
//!
//! - El nombre lo elige quien manda el mail: no puede decir la carpeta, ni esconder que es un programa.
//! - Todo queda marcado como venido de internet, y Windows avisa o lo abre protegido.
//! - Los programas no se abren desde aca: solo se guardan.
//! - Lo que se abre va a una carpeta temporal, de solo lectura para que nadie trabaje sobre algo que se va a borrar.
//!   Se vacia al arrancar: asi lo dice la politica de privacidad (sitio/privacy.html).

use crate::notas_red::al_azar;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
    OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::AssocIsDangerous;

/// Lo que Gmail deja mandar en un mail, todos los archivos juntos.
pub const TOPE: u64 = 25_000_000;

/// Uno para mandar.
#[derive(Clone, PartialEq, Debug)]
pub struct Archivo {
    pub ruta: PathBuf,
    pub nombre: String,
    pub bytes: u64,
}

impl Archivo {
    /// None = no esta, o es una carpeta.
    pub fn de(ruta: &Path) -> Option<Self> {
        let m = std::fs::metadata(ruta).ok().filter(|m| m.is_file())?;
        Some(Self {
            nombre: ruta.file_name()?.to_string_lossy().into(),
            ruta: ruta.into(),
            bytes: m.len(),
        })
    }
}

fn ancho(t: &str) -> Vec<u16> {
    t.encode_utf16().chain([0]).collect()
}

/// Un nombre que se puede usar en Windows y que se lee como lo que es.
pub fn nombre(t: &str) -> String {
    // Las marcas de escritura al reves muestran "exe.pdf" donde dice "fdp.exe"
    let invisible = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let t: String = (t.rsplit(['/', '\\']).next().unwrap_or_default().chars())
        .filter(|c| !c.is_control() && !invisible(*c))
        .map(|c| if "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    // Windows ignora los puntos y espacios del final: "a.exe. " es un programa
    let t = t.trim().trim_end_matches(['.', ' ']);
    let (base, ext) = match t.rsplit_once('.') {
        Some((b, e)) if e.chars().count() <= 12 => (b, format!(".{e}")),
        _ => (t, String::new()),
    };
    let base: String = base.chars().take(100).collect();
    // Los nombres que Windows reserva: CON, NUL, COM1...
    let primero = base
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let puerto =
        |p: &str| (primero.strip_prefix(p)).is_some_and(|r| r.chars().count() == 1 && r != "0");
    let reservado = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&&*primero)
        || puerto("COM")
        || puerto("LPT");
    match (base.is_empty() && ext.is_empty(), reservado) {
        (true, _) => "attachment".into(),
        (_, true) => format!("_{base}{ext}"),
        _ => format!("{base}{ext}"),
    }
}

fn extension(nombre: &str) -> String {
    (nombre.rsplit_once('.')).map_or_else(String::new, |(_, e)| e.to_lowercase())
}

/// Si abrirlo puede hacer algo mas que mostrarlo.
pub fn es_programa(nombre: &str) -> bool {
    // Los que Windows no cuenta, o segun la version
    const OTROS: [&str; 24] = [
        "appinstaller",
        "application",
        "appref-ms",
        "appx",
        "appxbundle",
        "chm",
        "img",
        "iso",
        "jar",
        "library-ms",
        "lnk",
        "msix",
        "msixbundle",
        "ps1",
        "py",
        "pyw",
        "rdp",
        "reg",
        "scf",
        "search-ms",
        "settingcontent-ms",
        "url",
        "vhd",
        "vhdx",
    ];
    let e = extension(nombre);
    let con_punto = ancho(&format!(".{e}"));
    !e.is_empty() && (OTROS.contains(&&*e) || unsafe { AssocIsDangerous(con_punto.as_ptr()) } != 0)
}

/// Que es, para el que lo recibe.
pub fn tipo(nombre: &str) -> &'static str {
    match extension(nombre).as_str() {
        "pdf" => "application/pdf",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

pub fn icono(nombre: &str) -> &'static str {
    match extension(nombre).as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "svg" => "\u{e3f4}",
        "mp3" | "wav" | "m4a" | "ogg" | "opus" | "flac" => "\u{e405}",
        "mp4" | "mov" | "mkv" | "avi" | "webm" => "\u{e02c}",
        "pdf" | "doc" | "docx" | "txt" | "odt" | "rtf" => "\u{e873}",
        "xls" | "xlsx" | "csv" | "ods" => "\u{e265}",
        _ => "\u{e226}",
    }
}

// --- Guardar y abrir ---

/// Lo escribe y le deja la marca de que vino de internet.
pub fn escribir(ruta: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(ruta, bytes)?;
    let mut marca = ruta.as_os_str().to_owned();
    marca.push(":Zone.Identifier");
    // En un pendrive no hay donde ponerla
    let _ = std::fs::write(marca, "[ZoneTransfer]\r\nZoneId=3\r\n");
    Ok(())
}

fn temporal() -> PathBuf {
    std::env::temp_dir().join(if cfg!(test) {
        "ferraria-adjuntos-prueba"
    } else {
        "ferraria-adjuntos"
    })
}

/// Lo deja en la carpeta temporal, cada uno en la suya: dos que se llaman igual no se pisan.
pub fn para_abrir(nombre: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let suya: String = al_azar::<8>().iter().map(|b| format!("{b:02x}")).collect();
    let carpeta = temporal().join(suya);
    std::fs::create_dir_all(&carpeta)?;
    let ruta = carpeta.join(nombre);
    escribir(&ruta, bytes)?;
    let mut p = std::fs::metadata(&ruta)?.permissions();
    p.set_readonly(true);
    std::fs::set_permissions(&ruta, p)?;
    Ok(ruta)
}

/// Borra lo que se abrio. Lo que otro programa todavia tiene abierto queda para la proxima.
pub fn limpiar() {
    let las = |c: &Path| std::fs::read_dir(c).into_iter().flatten().flatten();
    for c in las(&temporal()) {
        for a in las(&c.path()) {
            if let Ok(m) = a.metadata() {
                let mut p = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                p.set_readonly(false);
                let _ = std::fs::set_permissions(a.path(), p);
            }
            let _ = std::fs::remove_file(a.path());
        }
        let _ = std::fs::remove_dir(c.path());
    }
    let _ = std::fs::remove_dir(temporal());
}

// --- Las ventanas de Windows para elegir. Frenan el hilo: nunca en el de las ventanas ---

/// Donde guardarlo. `encima`: la ventana que queda abajo.
pub fn donde_guardar(encima: isize, nombre: &str) -> Option<PathBuf> {
    let mut ruta = ancho(nombre);
    ruta.resize(4096, 0);
    let (filtro, ext) = (ancho("All files\0*.*\0"), ancho(&extension(nombre)));
    // Con la misma de siempre, Windows abre en la ultima que se eligio
    let descargas = std::env::var("USERPROFILE").unwrap_or_default() + "\\Downloads";
    let descargas = ancho(&descargas);
    let hay = unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = encima as HWND;
        o.lpstrFilter = filtro.as_ptr();
        o.lpstrInitialDir = descargas.as_ptr();
        o.lpstrDefExt = ext.as_ptr();
        o.lpstrFile = ruta.as_mut_ptr();
        o.nMaxFile = ruta.len() as u32;
        o.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;
        GetSaveFileNameW(&mut o) != 0
    };
    hay.then(|| elegidos(&ruta).pop()).flatten()
}

/// Los que se van a mandar.
pub fn cuales(encima: isize) -> Vec<PathBuf> {
    let mut ruta = vec![0u16; 32 * 1024];
    let (filtro, titulo) = (
        ancho("All files\0*.*\0"),
        ancho(crate::idioma::tr("Attach files")),
    );
    let hay = unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = encima as HWND;
        o.lpstrFilter = filtro.as_ptr();
        o.lpstrTitle = titulo.as_ptr();
        o.lpstrFile = ruta.as_mut_ptr();
        o.nMaxFile = ruta.len() as u32;
        o.Flags = OFN_ALLOWMULTISELECT
            | OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR;
        GetOpenFileNameW(&mut o) != 0
    };
    if hay {
        elegidos(&ruta)
    } else {
        Vec::new()
    }
}

/// Windows contesta la ruta o, si son varios, la carpeta y despues los nombres.
fn elegidos(t: &[u16]) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut v = (t.split(|c| *c == 0))
        .take_while(|p| !p.is_empty())
        .map(|p| PathBuf::from(std::ffi::OsString::from_wide(p)));
    let Some(primero) = v.next() else {
        return Vec::new();
    };
    let nombres: Vec<_> = v.map(|n| primero.join(n)).collect();
    if nombres.is_empty() {
        vec![primero]
    } else {
        nombres
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_nombre_no_elige_la_carpeta_ni_engana() {
        for (viene, queda) in [
            ("Brief.pdf", "Brief.pdf"),
            ("..\\..\\Startup\\a.bat", "a.bat"),
            ("/etc/x.txt", "x.txt"),
            ("C:\\a.txt:oculto", "a.txt_oculto"),
            ("factura\u{202e}fdp.exe", "facturafdp.exe"),
            ("a.exe. . ", "a.exe"),
            ("nul.txt", "_nul.txt"),
            ("com1", "_com1"),
            ("Comida.pdf", "Comida.pdf"),
            ("..", "attachment"),
            ("", "attachment"),
            ("¿Qué? ñandú.pdf", "¿Qué_ ñandú.pdf"),
            (".gitignore", ".gitignore"),
        ] {
            assert_eq!(nombre(viene), queda, "{viene:?}");
        }
        let largo = nombre(&format!("{}.pdf", "ñ".repeat(400)));
        assert!(largo.ends_with(".pdf") && largo.chars().count() == 104);
    }

    #[test]
    fn reconoce_los_programas() {
        for n in [
            "a.exe",
            "a.PDF.EXE",
            "a.bat",
            "a.js",
            "a.lnk",
            "a.iso",
            "a.msi",
            "a.ps1",
            "a.vbs",
            "a.scr",
            "a.hta",
        ] {
            assert!(es_programa(n), "{n}");
        }
        for n in ["a.pdf", "a.docx", "a.zip", "a.jpg", "a.txt", "exe", "a"] {
            assert!(!es_programa(n), "{n}");
        }
    }

    #[test]
    fn entiende_lo_elegido() {
        let v = |t: &str| elegidos(&t.encode_utf16().collect::<Vec<_>>());
        assert_eq!(v("C:\\a.txt\0\0"), [PathBuf::from("C:\\a.txt")]);
        let varios = [PathBuf::from("C:\\b\\1.txt"), PathBuf::from("C:\\b\\2.txt")];
        assert_eq!(v("C:\\b\x001.txt\x002.txt\0\0basura"), varios);
        assert!(v("\0\0").is_empty());
    }

    #[test]
    fn abre_una_copia_y_despues_la_borra() {
        let r = para_abrir("a.txt", b"hola").unwrap();
        assert_eq!(std::fs::read(&r).unwrap(), b"hola");
        assert!(std::fs::write(&r, b"otra").is_err(), "es de solo lectura");
        let marca = std::fs::read_to_string(format!("{}:Zone.Identifier", r.display()));
        assert!(marca.unwrap().contains("ZoneId=3"));
        assert_ne!(para_abrir("a.txt", b"hola").unwrap(), r);
        limpiar();
        assert!(!r.exists() && !temporal().exists());
        assert!(Archivo::de(&std::env::temp_dir()).is_none(), "una carpeta");
    }
}
