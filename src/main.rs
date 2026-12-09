// Sin consola: es un programa residente.
#![windows_subsystem = "windows"]

mod config;
mod monitores;

use monitores::Capa;
use std::time::{Duration, Instant};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let inicio = Instant::now();
    let (cfg, aviso) = config::cargar();
    let mons = monitores::lista();

    // Un marco por monitor (CAE-14), del tamano de la pantalla, detras de las ventanas.
    let mut marcos = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let f = Marco::new()?;
        f.set_nombre(format!("caelestia-marco-{i}").into());
        f.set_superficie(config::color(&cfg.colores.superficie));
        f.set_barra(cfg.medidas.barra);
        f.set_borde(cfg.medidas.borde);
        f.set_radio(cfg.medidas.radio);
        let w = f.window();
        w.set_position(slint::PhysicalPosition::new(m.x, m.y));
        w.set_size(slint::PhysicalSize::new(m.ancho as u32, m.alto as u32));
        f.show()?;
        marcos.push(f);
    }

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
            let marco = monitores::ubicar(&format!("caelestia-marco-{i}"), Capa::Fondo);
            if monitores::ubicar(&format!("caelestia-barra-{i}"), Capa::Arriba) && marco {
                ok += 1;
            }
        }
        let mut linea = format!(
            "arranque: {} ms, {ok}/{} monitores con marco y barra",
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
