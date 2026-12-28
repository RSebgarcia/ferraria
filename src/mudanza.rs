//! Pasar de una Ferraria que corre desde otra carpeta (compilada ahi) a la que acaba de poner el instalador (CAE-131).
//! Se lleva los ajustes, las notitas y los pendientes; la otra carpeta queda como estaba.

use crate::{barra_windows, config, tema};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// Como empiezan los archivos que son de cada uno.
const SUYOS: [&str; 6] = [
    "ferraria-estado.",
    "ferraria-notas.",
    "ferraria-pendientes.",
    "ferraria-correo.",
    "ferraria-calendario.",
    "ferraria-google.",
];

/// Las otras Ferraria abiertas: (pid, programa).
fn otras() -> Vec<(u32, PathBuf)> {
    let yo = std::env::current_exe().unwrap_or_default();
    let yo = yo.to_string_lossy().to_lowercase();
    let mut v = tema::procesos(&["ferraria.exe"]);
    v.retain(|(_, exe)| exe.to_string_lossy().to_lowercase() != yo);
    v
}

pub fn hay() -> bool {
    !otras().is_empty()
}

/// Cierra la otra, trae lo suyo y la saca del inicio de Windows.
pub fn mudar() {
    let otras = otras();
    let Some(vieja) = otras.first().map(|(_, exe)| config::carpeta_de(exe)) else {
        return;
    };
    // Las dos juntas, la principal y la que la cuida: si no, se vuelve a abrir
    for (pid, _) in &otras {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, *pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                WaitForSingleObject(h, 3000);
                CloseHandle(h);
            }
        }
    }
    traer(&vieja, &config::carpeta());
    // Recien ahora: si la otra habia escondido la barra de Windows, esta anotado en lo que se trajo
    barra_windows::devolver();
    if let Some(d) = std::env::var_os("APPDATA") {
        let inicio = r"Microsoft\Windows\Start Menu\Programs\Startup\Ferraria.lnk";
        let _ = std::fs::remove_file(PathBuf::from(d).join(inicio));
    }
}

/// Nunca pisa lo que ya hay.
fn traer(de: &Path, a: &Path) {
    for f in std::fs::read_dir(de).into_iter().flatten().flatten() {
        let nombre = f.file_name();
        let suyo = (SUYOS.iter()).any(|s| nombre.to_string_lossy().starts_with(s));
        let destino = a.join(&nombre);
        if suyo && !destino.exists() {
            let _ = std::fs::copy(f.path(), destino);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trae_lo_suyo_sin_pisar() {
        let d = std::env::temp_dir().join(format!("ferraria-mudanza-{}", std::process::id()));
        let (de, a) = (d.join("de"), d.join("a"));
        std::fs::create_dir_all(&de).unwrap();
        std::fs::create_dir_all(&a).unwrap();
        for n in [
            "ferraria-estado.toml",
            "ferraria-notas.dat",
            "ferraria-calendario.dat",
            "ferraria.toml",
        ] {
            std::fs::write(de.join(n), "vieja").unwrap();
        }
        std::fs::write(a.join("ferraria-notas.dat"), "nueva").unwrap();
        traer(&de, &a);
        let lee = |n: &str| std::fs::read_to_string(a.join(n)).ok();
        assert_eq!(lee("ferraria-estado.toml").as_deref(), Some("vieja"));
        assert_eq!(lee("ferraria-notas.dat").as_deref(), Some("nueva"));
        assert_eq!(lee("ferraria-calendario.dat").as_deref(), Some("vieja"));
        assert_eq!(lee("ferraria.toml"), None, "trae sus valores de fabrica");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
