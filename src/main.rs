// Sin consola: es un programa residente.
#![windows_subsystem = "windows"]

mod apps;
mod bandeja;
mod config;
mod estado;
mod glazewm;
mod monitores;
mod tema;
mod ui_bandeja;
mod vertical;

use monitores::Capa;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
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
        f.set_nombre(format!("ferraria-marco-{i}").into());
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
        b.set_nombre(format!("ferraria-barra-{i}").into());
        b.set_superficie(config::color(&cfg.colores.superficie));
        b.set_primario(config::color(&cfg.colores.primario));
        b.set_texto(config::color(&cfg.colores.texto));
        b.set_escala(m.escala);
        b.set_borde(cfg.medidas.borde);
        let orden: Vec<slint::SharedString> = cfg.barra.orden.iter().map(|s| s.into()).collect();
        b.set_orden(slint::ModelRc::new(slint::VecModel::from(orden)));
        let w = b.window();
        w.set_position(slint::PhysicalPosition::new(m.x, m.y));
        w.set_size(slint::PhysicalSize::new(
            (cfg.medidas.barra * m.escala).round() as u32,
            m.alto as u32,
        ));
        b.show()?;
        barras.push(b);
    }

    // El panel del logo (CAE-18), uno por monitor: un cajon que sale de la barra (CAE-51), centrado en
    // el logo pero nunca mas arriba que el borde mas una curva (como los de Stellaria). Arranca escondido.
    let glaze = Arc::new(glazewm::GlazeWm {
        cli: config::expandir(&cfg.glazewm.cli),
        config: config::expandir(&cfg.glazewm.config),
    });
    let modo = glaze.modo();
    let mut paneles = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let p = PanelModo::new()?;
        p.set_nombre(format!("ferraria-modo-{i}").into());
        p.set_superficie(config::color(&cfg.colores.superficie));
        p.set_primario(config::color(&cfg.colores.primario));
        p.set_texto(config::color(&cfg.colores.texto));
        p.set_modo(modo.clone().into());
        p.set_radio(cfg.medidas.cajones);
        p.set_animar(cfg.movimiento.animaciones);
        let (b, r) = (cfg.medidas.borde, cfg.medidas.cajones);
        let centro_logo = b + 8.0 + 18.0;
        let arriba = (b + r).max(centro_logo - 176.0 / 2.0) - r;
        p.window().set_position(slint::PhysicalPosition::new(
            m.x + ((cfg.medidas.barra + 2.0) * m.escala).round() as i32,
            m.y + (arriba * m.escala).round() as i32,
        ));
        p.show()?;
        paneles.push(p);
    }
    let todos: Vec<slint::Weak<PanelModo>> = paneles.iter().map(|p| p.as_weak()).collect();
    for (i, (b, p)) in barras.iter().zip(&paneles).enumerate() {
        // Abierto mientras el mouse este sobre el logo o sobre el panel; al salir, espera un poco
        // Al cerrar, el cajon se anima 350 ms y recien ahi se esconde la ventana.
        let encima = Rc::new(Cell::new((false, false)));
        let espera = Rc::new(slint::Timer::default());
        let titulo = format!("ferraria-modo-{i}");
        let panel = p.as_weak();
        let avisar = move |cambio: &dyn Fn(&mut (bool, bool))| {
            let mut e = encima.get();
            cambio(&mut e);
            encima.set(e);
            if e.0 || e.1 {
                espera.stop();
                monitores::mostrar(&titulo, true);
                if let Some(p) = panel.upgrade() {
                    p.set_abierto(true);
                }
            } else {
                let (encima, titulo, panel, espera2) = (
                    encima.clone(),
                    titulo.clone(),
                    panel.clone(),
                    espera.clone(),
                );
                espera.start(
                    slint::TimerMode::SingleShot,
                    Duration::from_millis(250),
                    move || {
                        if encima.get() != (false, false) {
                            return;
                        }
                        if let Some(p) = panel.upgrade() {
                            p.set_abierto(false);
                        }
                        let (encima, titulo) = (encima.clone(), titulo.clone());
                        espera2.start(
                            slint::TimerMode::SingleShot,
                            Duration::from_millis(360),
                            move || {
                                if encima.get() == (false, false) {
                                    monitores::mostrar(&titulo, false);
                                }
                            },
                        );
                    },
                );
            }
        };
        let avisar = Rc::new(avisar);
        let a = avisar.clone();
        b.on_logo_encima(move |v| a(&|e| e.0 = v));
        let a = avisar.clone();
        p.on_encima(move |v| a(&|e| e.1 = v));

        // Elegir un modo lo cambia en GlazeWM en un hilo aparte (convertir ventanas tarda)
        let (glaze, todos) = (glaze.clone(), todos.clone());
        p.on_elegir(move |nuevo| {
            for t in todos.iter().filter_map(|t| t.upgrade()) {
                t.set_ocupado(true);
                t.set_modo(nuevo.clone());
            }
            let (glaze, todos) = (glaze.clone(), todos.clone());
            std::thread::spawn(move || {
                if let Err(e) = glaze.cambiar_modo(&nuevo) {
                    registrar(&format!("modo de ventanas: {e}"));
                }
                let quedo = glaze.modo();
                let _ = slint::invoke_from_event_loop(move || {
                    for t in todos.iter().filter_map(|t| t.upgrade()) {
                        t.set_ocupado(false);
                        t.set_modo(quedo.clone().into());
                    }
                });
            });
        });
    }

    // Espacios de trabajo (CAE-19): GlazeWM avisa cada cambio y la barra se redibuja al instante.
    let esquinas: Vec<(i32, i32)> = mons.iter().map(|m| (m.x, m.y)).collect();
    let escalas: Vec<f32> = mons.iter().map(|m| m.escala).collect();
    // El nombre de la app ocupa lo que queda en el centro de la barra (logico, a 100 %)
    let alto_nombre = mons
        .iter()
        .map(|m| m.alto as f32 / m.escala)
        .fold(f32::MAX, f32::min)
        - 450.0;
    // El color del nombre vertical cambia con la paleta (CAE-49): se lee en cada redibujo
    let color_texto = Arc::new(AtomicU32::new(empacar(config::color(&cfg.colores.texto))));
    let color_nombre = color_texto.clone();
    let nombres = cfg.glazewm.espacios.clone();
    let destinos: Vec<slint::Weak<Barra>> = barras.iter().map(|b| b.as_weak()).collect();
    {
        let glaze = glaze.clone();
        std::thread::spawn(move || {
            let g = glaze.clone();
            glaze.escuchar(move || {
                let Some(e) = g.escritorios() else { return };
                // La app activa de cada monitor (CAE-20); el icono se lee aca, fuera de la interfaz
                let activas: Vec<_> = esquinas
                    .iter()
                    .zip(&escalas)
                    .map(|(esq, &k)| {
                        let app = e
                            .monitores
                            .iter()
                            .find(|p| &p.esquina == esq)
                            .and_then(|p| apps::de_ventana(p.ventana?));
                        let nombre = app.as_ref().map_or("Desktop", |a| &a.nombre);
                        let img = vertical::dibujar(
                            nombre,
                            (12.5 * k).round() as i32,
                            (alto_nombre * k) as i32,
                            color_nombre.load(Ordering::Relaxed).to_be_bytes(),
                        );
                        (app.and_then(|a| a.icono), img)
                    })
                    .collect();
                let (esquinas, nombres, destinos) =
                    (esquinas.clone(), nombres.clone(), destinos.clone());
                let _ = slint::invoke_from_event_loop(move || {
                    for ((b, esq), app) in destinos.iter().zip(&esquinas).zip(activas) {
                        let Some(b) = b.upgrade() else { continue };
                        let visto = e.monitores.iter().find(|p| &p.esquina == esq);
                        let (icono, nombre) = app;
                        b.set_app_icono(icono.map(slint::Image::from_rgba8).unwrap_or_default());
                        b.set_app_nombre_img(
                            nombre.map(slint::Image::from_rgba8).unwrap_or_default(),
                        );
                        let lista: Vec<Pastilla> = nombres
                            .iter()
                            .map(|n| Pastilla {
                                nombre: n.into(),
                                estado: match visto {
                                    Some(p) if &p.espacio == n => {
                                        if p.foco {
                                            2
                                        } else {
                                            3
                                        }
                                    }
                                    _ if e.ocupados.contains(n) => 1,
                                    _ => 0,
                                },
                            })
                            .collect();
                        let foco = lista.iter().position(|p| p.estado >= 2);
                        b.set_foco_tenue(foco.is_some_and(|i| lista[i].estado == 3));
                        b.set_foco(foco.map_or(-1, |i| i as i32));
                        b.set_espacios(slint::ModelRc::new(slint::VecModel::from(lista)));
                    }
                });
            });
        });
    }
    for b in &barras {
        let g = glaze.clone();
        b.on_ir(move |n| {
            let g = g.clone();
            std::thread::spawn(move || g.ordenar(&["focus", "--workspace", &n]));
        });
        let g = glaze.clone();
        b.on_rueda(move |siguiente| {
            let g = g.clone();
            std::thread::spawn(move || {
                g.ordenar(&[
                    "focus",
                    if siguiente {
                        "--next-active-workspace"
                    } else {
                        "--prev-active-workspace"
                    },
                ])
            });
        });
    }

    // Bandeja del sistema (CAE-21), con su panel por monitor
    let bandeja = ui_bandeja::armar(
        &barras,
        &mons,
        (
            config::color(&cfg.colores.superficie),
            config::color(&cfg.colores.primario),
            config::color(&cfg.colores.texto),
        ),
        cfg.medidas.barra,
    )?;

    // Colores Material You (CAE-49): un hilo mira cada 3 s si cambio el fondo o el tema y, si
    // cambio, calcula la paleta nueva y la aplica a todas las ventanas.
    {
        let marcos: Vec<_> = marcos.iter().map(|m| m.as_weak()).collect();
        let barras: Vec<_> = barras.iter().map(|b| b.as_weak()).collect();
        let paneles: Vec<_> = paneles.iter().map(|p| p.as_weak()).collect();
        let globos: Vec<_> = bandeja.iter().map(|g| g.as_weak()).collect();
        let ajustes = cfg.tema.clone();
        std::thread::spawn(move || {
            let mut vista = None;
            loop {
                let f = tema::firma(&ajustes);
                if vista.as_ref() != Some(&f) {
                    let p = tema::paleta(&f);
                    vista = Some(f);
                    let (sup, pri, txt) = (p.de("surface"), p.de("primary"), p.de("onSurface"));
                    let (con, sec, suave, cont) = (
                        p.de("surfaceContainer"),
                        p.de("secondary"),
                        p.de("onSurfaceVariant"),
                        p.de("outlineVariant"),
                    );
                    color_texto.store(empacar(suave), Ordering::Relaxed);
                    let (marcos, barras, paneles, globos) = (
                        marcos.clone(),
                        barras.clone(),
                        paneles.clone(),
                        globos.clone(),
                    );
                    let _ = slint::invoke_from_event_loop(move || {
                        for m in marcos.iter().filter_map(|m| m.upgrade()) {
                            m.set_superficie(sup);
                        }
                        for b in barras.iter().filter_map(|b| b.upgrade()) {
                            b.set_superficie(sup);
                            b.set_primario(pri);
                            b.set_texto(txt);
                            b.set_contenedor(con);
                            b.set_secundario(sec);
                            b.set_texto_suave(suave);
                            b.set_contorno(cont);
                        }
                        for p in paneles.iter().filter_map(|p| p.upgrade()) {
                            p.set_superficie(sup);
                            p.set_primario(pri);
                            p.set_texto(txt);
                        }
                        for g in globos.iter().filter_map(|g| g.upgrade()) {
                            g.set_superficie(sup);
                            g.set_primario(pri);
                            g.set_texto(txt);
                        }
                    });
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
    }

    // Recien con las ventanas creadas se las puede ubicar en su monitor.
    let ubicadas = mons.clone();
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        let mut ok = 0;
        for i in 0..ubicadas.len() {
            let marco = monitores::ubicar(&format!("ferraria-marco-{i}"), Capa::Fondo);
            let panel = format!("ferraria-modo-{i}");
            let mut panel_ok = monitores::ubicar(&panel, Capa::Arriba);
            monitores::mostrar(&panel, false);
            let bandeja = format!("ferraria-bandeja-{i}");
            panel_ok &= monitores::ubicar(&bandeja, Capa::Arriba);
            monitores::mostrar(&bandeja, false);
            if monitores::ubicar(&format!("ferraria-barra-{i}"), Capa::Arriba) && marco && panel_ok
            {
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

/// Color de Slint -> RGBA en un u32 (el texto vertical va al 80 % de opacidad).
fn empacar(c: slint::Color) -> u32 {
    u32::from_be_bytes([c.red(), c.green(), c.blue(), 204])
}

/// Deja una linea en ferraria.log, al lado del ejecutable (no hay consola).
fn registrar(linea: &str) {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        let _ = std::fs::write(dir.join("ferraria.log"), format!("{linea}\n"));
    }
}
