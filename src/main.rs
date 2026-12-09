// Sin consola: es un programa residente.
#![windows_subsystem = "windows"]

mod config;
mod monitores;

use std::time::{Duration, Instant};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let inicio = Instant::now();
    let (cfg, aviso) = config::cargar();
    let mons = monitores::lista();

    // Una barra por monitor (CAE-9). Se guardan para que vivan mientras corre el programa.
    let mut barras = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let b = Barra::new()?;
        b.set_nombre(format!("caelestia-barra-{i}").into());
        b.set_superficie(config::color(&cfg.colores.superficie));
        b.set_primario(config::color(&cfg.colores.primario));
        let w = b.window();
        w.set_position(slint::PhysicalPosition::new(m.x, m.y));
        w.set_size(slint::PhysicalSize::new(
            (cfg.medidas.barra * m.escala).round() as u32,
            m.alto as u32,
        ));
        b.show()?;
        barras.push(b);
    }

    // Recien con las ventanas creadas se las puede ubicar en su monitor.
    let ubicadas = mons.clone();
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        let mut ok = 0;
        for i in 0..ubicadas.len() {
            if monitores::ubicar(&format!("caelestia-barra-{i}")) {
                ok += 1;
            }
        }
        let mut linea = format!(
            "arranque: {} ms, {ok}/{} barras ubicadas",
            inicio.elapsed().as_millis(),
            ubicadas.len()
        );
        if let Some(a) = &aviso {
            linea.push_str(&format!("\nconfiguracion: {a}"));
        }
        registrar(&linea);
    });

    slint::run_event_loop()
}

/// Deja una linea en caelestia.log, al lado del ejecutable (no hay consola).
fn registrar(linea: &str) {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        let _ = std::fs::write(dir.join("caelestia.log"), format!("{linea}\n"));
    }
}
