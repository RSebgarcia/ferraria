//! Lo que le va pasando a Ferraria queda en ferraria.log, al lado del ejecutable: no hay consola (CAE-112).

use std::io::Write;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// Pasado este tamano se empieza de nuevo; lo anterior queda en ferraria.anterior.log.
const TOPE: u64 = 256 * 1024;

/// Suma una linea con la fecha y la hora.
pub fn anotar(linea: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let ruta = exe.with_file_name("ferraria.log");
    if std::fs::metadata(&ruta).is_ok_and(|m| m.len() > TOPE) {
        let _ = std::fs::rename(&ruta, exe.with_file_name("ferraria.anterior.log"));
    }
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    let texto = format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}  {linea}\n",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(ruta)
    {
        let _ = f.write_all(texto.as_bytes());
    }
}

/// Un panico tambien se anota, con el lugar del codigo.
pub fn anotar_panicos() {
    let de_siempre = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        anotar(&format!("panico: {p}"));
        de_siempre(p);
    }));
}
