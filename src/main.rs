// Sin consola: es un programa residente.
#![windows_subsystem = "windows"]

mod actualizar;
mod adjuntos;
mod aeri;
// La agenda la usa tambien el conector de Claude (src/bin/ferraria-agenda.rs), que usa el resto
#[allow(dead_code)]
mod agenda;
mod ajustes;
mod alertas;
mod apagado;
mod apps;
mod archivos;
mod atajos;
mod avisos;
mod bandeja;
mod barra_windows;
mod bordes;
mod brillo;
mod buzon;
mod calendario;
mod campanita;
mod carteles;
mod clima;
mod completa;
mod config;
mod consola;
mod correo;
mod de_windows;
mod dicho;
mod edge;
mod emojis;
mod equipo;
mod estado;
mod extras;
mod fondos;
mod glazewm;
mod idioma;
mod inactividad;
mod inicio;
mod jira;
mod juegos;
mod lanzador;
mod letras;
mod llevar;
mod lugares;
mod medios;
mod menu_nativo;
mod miniatura;
mod monitores;
mod mudanza;
mod musica;
mod nocturna;
mod notas;
mod notas_red;
mod novedades;
mod pase;
mod pendientes;
mod perfiles;
mod pestanas;
mod pomodoro;
mod portapapeles;
mod radios;
mod rayos;
mod recientes;
mod red;
mod registro;
mod reserva;
mod retrato;
mod rio;
mod sharex;
mod silencio;
mod sistema;
mod sonido;
mod steam;
mod tamano;
mod tecla_win;
mod teclado;
mod tema;
mod ui_agenda;
mod ui_agenda_avisos;
mod ui_agenda_completa;
mod ui_ajustes;
mod ui_arrastre;
mod ui_avisos;
mod ui_ayuda;
mod ui_bandeja;
mod ui_buzon;
mod ui_color;
mod ui_consola;
mod ui_copiado;
mod ui_estado;
mod ui_inactividad;
mod ui_inicio;
mod ui_lanzador;
mod ui_mails;
mod ui_menu;
mod ui_mini;
mod ui_notas;
mod ui_osd;
mod ui_pendientes;
mod ui_puntitos;
mod ui_rayos;
mod ui_reloj;
mod ui_sesion;
mod ui_soltar;
mod ui_tablero;
mod ui_tareas;
mod ui_texto;
mod ui_tiempo;
mod ui_utilidades;
mod ventanas;
mod vertical;
mod videos;
mod web;
mod widgets;

use config::Lado;
use monitores::Capa;
use slint::Model;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    // Cuidar o devolver la barra de Windows (CAE-61)
    if barra_windows::recado() {
        return Ok(());
    }
    let Some(pedido) = barra_windows::presentarse() else {
        // Ya hay una abierta: la segunda sobra (el acceso del menu Inicio, CAE-112)
        return Ok(());
    };
    registro::anotar_panicos();
    // La version recien puesta no anduvo: se abre la de antes (CAE-131)
    if actualizar::al_arrancar() {
        return Ok(());
    }
    let r = correr(pedido);
    registro::anotar(&match &r {
        Ok(()) => "cierre normal".to_string(),
        Err(e) => format!("se cerro por un error: {e}"),
    });
    r
}

fn correr(pedido: isize) -> Result<(), slint::PlatformError> {
    let inicio = Instant::now();
    // Si se reinicio desde los ajustes (CAE-60), la de antes tiene que soltar todo primero
    let pagina = ui_ajustes::esperar_a_la_anterior();
    let (mut cfg, aviso) = config::cargar();
    ajustes::arrancar(&mut cfg);
    ajustes::la_agenda_de_antes(ui_agenda::hay_archivo());
    ui_agenda::anotar_donde();
    idioma::arrancar(ajustes::idioma());
    // La barra y el marco van a un tamano y lo que se despliega, a otro (CAE-92)
    let (interfaz, popups) = tamano::grupos(&monitores::lista(), cfg.medidas, cfg.tamano);
    let (mons, mons_p) = (interfaz.mons, popups.mons);
    let cfg_p = config::Config {
        medidas: popups.medidas,
        ..cfg.clone()
    };
    // Antes de mostrar nada: el lugar de la barra y del marco (CAE-36)
    reserva::arrancar(&mons, cfg.medidas);

    // Las ventanas aparecen sin activarse: abrir Ferraria no le saca el teclado a tu programa (CAE-69)
    slint::BackendSelector::new()
        .with_winit_window_attributes_hook(|a| a.with_active(false))
        .select()?;

    // Un marco por monitor (CAE-14), del tamano de la pantalla. Va arriba de las ventanas sin atrapar clics: una
    // ventana maximizada dibuja 8 px mas alla del lugar reservado y, con el marco detras, lo tapaba (CAE-83).
    let mut marcos = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let f = Marco::new()?;
        if i == 0 {
            // Slint arranca con el idioma de Windows: hay que decirselo siempre, con la primera ya creada
            if slint::select_bundled_translation(idioma::actual()).is_err() {
                registro::anotar("idioma: no se pudo poner en las pantallas");
            }
        }
        f.set_nombre(format!("ferraria-marco-{i}").into());
        f.set_superficie(config::color(&cfg.colores.superficie));
        f.set_izquierda(cfg.medidas.izquierda());
        f.set_arriba(cfg.medidas.arriba());
        f.set_derecha(cfg.medidas.derecha());
        f.set_pie(cfg.medidas.pie());
        f.set_radio(cfg.medidas.radio);
        let w = f.window();
        w.set_position(slint::PhysicalPosition::new(m.x, m.y));
        w.set_size(slint::PhysicalSize::new(m.ancho as u32, m.alto as u32));
        f.show()?;
        marcos.push(f);
    }
    // El reloj de escritorio (CAE-62), tambien detras de las ventanas
    let relojes = ui_reloj::armar(&mons, &cfg.medidas)?;

    // Una barra por monitor (CAE-9). Se guardan para que vivan mientras corre el programa.
    let mut barras = Vec::new();
    let lado = cfg.medidas.lado;
    let acostada = lado.acostado();
    for (i, m) in mons.iter().enumerate() {
        let b = Barra::new()?;
        b.set_nombre(format!("ferraria-barra-{i}").into());
        b.set_superficie(config::color(&cfg.colores.superficie));
        b.set_primario(config::color(&cfg.colores.primario));
        b.set_texto(config::color(&cfg.colores.texto));
        b.set_escala(m.escala);
        b.set_acostada(acostada);
        b.set_al_reves(matches!(lado, Lado::Arriba | Lado::Derecha));
        b.set_largo(if acostada { m.ancho } else { m.alto } as f32 / m.escala);
        b.set_grosor(cfg.medidas.barra);
        b.set_borde(cfg.medidas.borde);
        let orden: Vec<slint::SharedString> = cfg.barra.orden.iter().map(|s| s.into()).collect();
        b.set_orden(slint::ModelRc::new(slint::VecModel::from(orden)));
        let w = b.window();
        let grosor = (cfg.medidas.barra * m.escala).round() as i32;
        w.set_position(match lado {
            Lado::Derecha => slint::PhysicalPosition::new(m.x + m.ancho - grosor, m.y),
            Lado::Abajo => slint::PhysicalPosition::new(m.x, m.y + m.alto - grosor),
            _ => slint::PhysicalPosition::new(m.x, m.y),
        });
        w.set_size(if acostada {
            slint::PhysicalSize::new(m.ancho as u32, grosor as u32)
        } else {
            slint::PhysicalSize::new(grosor as u32, m.alto as u32)
        });
        b.show()?;
        barras.push(b);
    }

    // El panel del logo (CAE-18), uno por monitor: un cajon que sale de la barra (CAE-51), centrado en
    // el logo pero nunca mas arriba que el borde mas una curva (como los de Stellaria). Arranca escondido.
    let glaze = Arc::new(glazewm::GlazeWm {
        cli: config::expandir(&cfg.glazewm.cli),
        config: config::expandir(&cfg.glazewm.config),
    });
    // GlazeWM con la configuracion de Ferraria (CAE-70): espacios independientes por monitor
    let mut aviso = aviso;
    if cfg.glazewm.abrir {
        if let Err(e) = glaze.preparar().and_then(|_| glaze.abrir()) {
            aviso = Some(aviso.map_or(e.clone(), |a| format!("{a}; {e}")));
        }
        let glaze = glaze.clone();
        std::thread::spawn(move || glaze.soltar_juegos());
    }
    let modo = glaze.modo();
    // Si GlazeWM contesta (CAE-52): el logo abre el panel del modo y los espacios son los suyos
    let usando_glaze = Arc::new(AtomicBool::new(false));
    let mut paneles = Vec::new();
    for (i, m) in mons_p.iter().enumerate() {
        let p = PanelModo::new()?;
        p.set_nombre(format!("ferraria-modo-{i}").into());
        p.set_superficie(config::color(&cfg.colores.superficie));
        p.set_primario(config::color(&cfg.colores.primario));
        p.set_texto(config::color(&cfg.colores.texto));
        p.set_modo(modo.clone().into());
        p.set_radio(cfg_p.medidas.cajones);
        p.set_animar(cfg.movimiento.animaciones);
        let (b, r) = (cfg_p.medidas.borde, cfg_p.medidas.cajones);
        let centro_logo = b + (8.0 + 18.0) * interfaz.k / popups.k;
        let (ancho, alto) = (300.0, 176.0); // como en ui/panel-modo.slint
        let largo = if acostada { ancho } else { alto };
        let desde = (b + r).max(centro_logo - largo / 2.0) - r;
        let desde = (desde * m.escala).round() as i32;
        let separa = (cfg_p.medidas.barra * m.escala + 2.0 * mons[i].escala).round() as i32;
        p.set_lado(lado as i32);
        let px = |v: f32| (v * m.escala).round() as i32;
        p.window().set_position(match lado {
            Lado::Izquierda => slint::PhysicalPosition::new(m.x + separa, m.y + desde),
            Lado::Arriba => slint::PhysicalPosition::new(m.x + desde, m.y + separa),
            Lado::Derecha => {
                slint::PhysicalPosition::new(m.x + m.ancho - separa - px(ancho), m.y + desde)
            }
            Lado::Abajo => {
                slint::PhysicalPosition::new(m.x + desde, m.y + m.alto - separa - px(alto))
            }
        });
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
        // Sin GlazeWM no hay modo que elegir: pasar el mouse no abre nada
        let u = usando_glaze.clone();
        b.on_logo_encima(move |v| {
            if !v || u.load(Ordering::Relaxed) {
                a(&|e| e.0 = v)
            }
        });
        // El clic abre el lanzador (CAE-58)
        b.on_logo_clic(move || ui_lanzador::alternar(Some(i), ""));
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
                    registro::anotar(&format!("modo de ventanas: {e}"));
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

    // La barra de cada monitor (CAE-19, CAE-20, CAE-52): espacios, tareas y ventana activa.
    // Los espacios son los de GlazeWM si esta abierto; si no, los escritorios virtuales de Windows.
    // GlazeWM y Windows avisan cada cambio; un hilo junta los avisos de 100 ms y recalcula todo.
    let esquinas: Vec<(i32, i32)> = mons.iter().map(|m| (m.x, m.y)).collect();
    let escalas: Vec<f32> = mons.iter().map(|m| m.escala).collect();
    // Cuanto lugar queda en cada barra para las tareas y el titulo vertical (px logicos, en bits de f32).
    // Lo mide la barra (CAE-53): depende de que partes e iconos se ven
    let libres: Arc<Vec<AtomicU32>> = Arc::new(mons.iter().map(|_| AtomicU32::new(0)).collect());
    // El color del titulo vertical cambia con la paleta (CAE-49): se lee en cada redibujo
    let color_texto = Arc::new(AtomicU32::new(empacar(config::color(&cfg.colores.texto))));
    let color_nombre = color_texto.clone();
    let nombres = cfg.glazewm.espacios.clone();
    // Las ventanas que maneja GlazeWM, para traerlas al frente a traves de el
    let manejadas = Arc::new(Mutex::new(HashMap::<isize, glazewm::Manejada>::new()));
    let grupos = ui_tareas::Grupos::default();
    let activas = ui_mini::Activas::default();
    let destinos: Vec<slint::Weak<Barra>> = barras.iter().map(|b| b.as_weak()).collect();
    // true = el aviso vino de GlazeWM (hay que volver a preguntarle); false = de Windows
    let (cambio, avisos) = std::sync::mpsc::channel::<bool>();
    {
        let glaze = glaze.clone();
        let cambio = cambio.clone();
        std::thread::spawn(move || {
            glaze.escuchar(move || {
                let _ = cambio.send(true);
            })
        });
    }
    for (i, b) in barras.iter().enumerate() {
        libres[i].store(b.get_libre().to_bits(), Ordering::Relaxed);
        let (libres, cambio) = (libres.clone(), cambio.clone());
        b.on_libre_cambio(move |v| {
            libres[i].store(v.to_bits(), Ordering::Relaxed);
            let _ = cambio.send(false);
        });
    }
    ventanas::vigilar(cambio.clone());
    let _ = cambio.send(false);
    {
        let (glaze, usando) = (glaze.clone(), usando_glaze.clone());
        let manejadas = manejadas.clone();
        let (grupos, activas) = (grupos.clone(), activas.clone());
        std::thread::spawn(move || {
            // Para preguntar la identidad de las apps web (CAE-71)
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut de_glaze: Option<glazewm::Escritorios> = None;
            // El orden en que aparecio cada ventana: los botones no saltan de lugar al usarlas
            let mut llegada: Vec<isize> = Vec::new();
            // Que programas tienen algo sin ver (CAE-111)
            let mut novedades = novedades::Novedades::nuevas();
            while let Ok(primero) = avisos.recv() {
                let mut preguntar = primero;
                std::thread::sleep(Duration::from_millis(100));
                while let Ok(g) = avisos.try_recv() {
                    preguntar |= g;
                }
                if preguntar {
                    de_glaze = glaze.escritorios();
                    if let Ok(mut m) = manejadas.lock() {
                        let ahora = de_glaze
                            .as_mut()
                            .map(|e| std::mem::take(&mut e.ventanas))
                            .unwrap_or_default();
                        for (&h, v) in ahora.iter().filter(|(_, v)| v.flotante) {
                            let nueva = !m.contains_key(&h);
                            if nueva || ventanas::maximizada(h) {
                                let (g, id) = (glaze.clone(), v.id.clone());
                                std::thread::spawn(move || g.respetar_maximizada(h, &id, nueva));
                            }
                        }
                        *m = ahora;
                    }
                }
                usando.store(de_glaze.is_some(), Ordering::Relaxed);
                let windows = ventanas::escritorios();
                let todas = ventanas::tareas();
                llegada.retain(|&h| ventanas::existe(h));
                for t in todas.iter().rev() {
                    if !llegada.contains(&t.hwnd) {
                        llegada.push(t.hwnd);
                    }
                }
                let frente = ventanas::activa();
                novedades.releer(frente);
                // Los programas con boton en alguna barra, y las novedades de los que no tienen
                let mut con_ventana: Vec<apps::App> = Vec::new();
                // Lo mas nuevo de lo marcado: (cuando, que se marca)
                let mut marcas: Vec<(i64, String)> = Vec::new();
                let (mut nuevos, mut arribas) = (Vec::new(), Vec::new());
                let por_monitor: Vec<_> = esquinas
                    .iter()
                    .zip(&escalas)
                    .zip(libres.iter())
                    .map(|((esq, &k), libre)| {
                        let libre = f32::from_bits(libre.load(Ordering::Relaxed));
                        let mias: Vec<&ventanas::Tarea> =
                            todas.iter().filter(|t| &t.monitor == esq).collect();
                        // Un boton por programa (CAE-71), con sus ventanas de la ultima usada a la mas
                        // vieja; los programas, en el orden en que se abrieron
                        let mut juntas: Vec<(apps::App, Vec<&ventanas::Tarea>)> = Vec::new();
                        for &t in &mias {
                            let app = apps::de_ventana(t.hwnd).unwrap_or_else(|| apps::App {
                                clave: t.hwnd.to_string(),
                                nombre: String::new(),
                                icono: None,
                                navegador: false,
                            });
                            match juntas.iter_mut().find(|(a, _)| a.clave == app.clave) {
                                Some((_, v)) => v.push(t),
                                None => juntas.push((app, vec![t])),
                            }
                        }
                        juntas.sort_by_key(|(_, v)| {
                            llegada.iter().position(|&h| v.iter().any(|t| t.hwnd == h))
                        });
                        let mut grupos_aca = HashMap::new();
                        let mut tareas = Vec::new();
                        for (a, v) in juntas {
                            let nueva = novedades.de(&a);
                            marcas.extend(nueva.map(|h| (h, a.clave.clone())));
                            con_ventana.push(a.clone());
                            let nombre = if a.nombre.is_empty() {
                                v[0].titulo.clone()
                            } else {
                                a.nombre
                            };
                            let grupo = ui_tareas::Grupo {
                                nombre,
                                navegador: a.navegador,
                                nueva: nueva.is_some(),
                                ventanas: v
                                    .iter()
                                    .map(|t| pestanas::Ventana {
                                        hwnd: t.hwnd,
                                        titulo: t.titulo.clone(),
                                    })
                                    .collect(),
                            };
                            grupos_aca.insert(a.clave.clone(), grupo);
                            tareas.push((
                                a.clave,
                                v.len() as i32,
                                a.icono
                                    .map(|i| apps::achicar(&i, (20.0 * k).round() as u32)),
                                v.iter().any(|t| t.hwnd == frente),
                                v.iter().all(|t| t.minimizada),
                                nueva.is_some(),
                            ));
                        }
                        nuevos.push(grupos_aca);
                        // La ventana activa del monitor: la de mas arriba que no este minimizada
                        let arriba = mias.iter().find(|t| !t.minimizada);
                        arribas.push(arriba.map(|t| (t.hwnd, t.titulo.clone())));
                        // Si no entran todas, se ven las primeras: lo de abajo no se corre (como en Stellaria)
                        tareas.truncate(if ajustes::en_barra("tareas") {
                            ((libre - 6.0) / 34.0).max(0.0) as usize
                        } else {
                            0
                        });
                        // El titulo va en lo que sobra, con su icono arriba; si es muy poco, no va
                        let libre = libre - tareas.len() as f32 * 34.0 - 6.0 - 28.0;
                        // Acostada sobra lugar: un titulo larguisimo quedaria de lado a lado
                        let libre = if acostada { libre.min(420.0) } else { libre };
                        let (icono, titulo) =
                            match arriba.filter(|_| libre >= 60.0 && ajustes::en_barra("app")) {
                                Some(t) => (
                                    apps::de_ventana(t.hwnd)
                                        .and_then(|a| a.icono)
                                        .map(|i| apps::achicar(&i, (20.0 * k).round() as u32)),
                                    vertical::dibujar(
                                        &t.titulo,
                                        (12.5 * k).round() as i32,
                                        (libre * k) as i32,
                                        color_nombre.load(Ordering::Relaxed).to_be_bytes(),
                                        acostada,
                                    ),
                                ),
                                None => (None, None),
                            };
                        // Los espacios: (nombre, estado) como en Pastilla
                        let espacios: Vec<(String, i32)> = match &de_glaze {
                            Some(e) => {
                                let visto = e.monitores.iter().find(|p| &p.esquina == esq);
                                visto
                                    .map(|p| p.espacios(&nombres))
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|n| {
                                        let estado = match visto {
                                            Some(p) if p.espacio == n => {
                                                if p.foco {
                                                    2
                                                } else {
                                                    3
                                                }
                                            }
                                            _ if e.ocupados.contains(&n) => 1,
                                            _ => 0,
                                        };
                                        (n, estado)
                                    })
                                    .collect()
                            }
                            // Escritorios de Windows: el nombre que viaja es su numero (para el clic)
                            None => (0..windows.0.len())
                                .map(|i| (i.to_string(), if i == windows.1 { 2 } else { 0 }))
                                .collect(),
                        };
                        (tareas, icono, titulo, espacios)
                    })
                    .collect();
                if let Ok(mut g) = grupos.lock() {
                    *g = nuevos;
                }
                if let Ok(mut a) = activas.lock() {
                    *a = arribas;
                }
                // Las ventanas de otro espacio no tienen boton: se marca el espacio
                let mut espacios_nuevos: Vec<String> = Vec::new();
                if let Some(m) = manejadas.lock().ok().filter(|_| novedades.hay()) {
                    let mut lejos = Vec::new();
                    for (&h, v) in m.iter() {
                        let Some(a) = apps::de_ventana(h) else {
                            continue;
                        };
                        if con_ventana.iter().any(|c| c.clave == a.clave) {
                            continue;
                        }
                        if let Some(h) = novedades.de(&a) {
                            marcas.push((h, v.espacio.clone()));
                            espacios_nuevos.push(v.espacio.clone());
                        }
                        lejos.push(a);
                    }
                    con_ventana.extend(lejos);
                }
                if novedades.guardar_sin_ventana(&con_ventana) {
                    let _ = slint::invoke_from_event_loop(ui_bandeja::repintar);
                }
                let late = marcas
                    .into_iter()
                    .max()
                    .filter(|(h, _)| novedades.es_nueva(*h))
                    .map(|(_, que)| que);
                let destinos = destinos.clone();
                let con_glaze = de_glaze.is_some();
                let _ = slint::invoke_from_event_loop(move || {
                    for (b, (tareas, icono, titulo, espacios)) in destinos.iter().zip(por_monitor) {
                        let Some(b) = b.upgrade() else { continue };
                        b.set_tareas_movibles(con_glaze);
                        if let Some(que) = &late {
                            b.set_late(que.into());
                            b.set_latidos(b.get_latidos() + 1);
                        }
                        b.set_app_icono(icono.map(slint::Image::from_rgba8).unwrap_or_default());
                        b.set_app_nombre_img(
                            titulo.map(slint::Image::from_rgba8).unwrap_or_default(),
                        );
                        let tareas: Vec<Tarea> = tareas
                            .into_iter()
                            .map(|(clave, cuantas, icono, activa, minimizada, nueva)| Tarea {
                                clave: clave.into(),
                                cuantas,
                                icono: icono.map(slint::Image::from_rgba8).unwrap_or_default(),
                                activa,
                                minimizada,
                                nueva,
                            })
                            .collect();
                        b.set_tareas(slint::ModelRc::new(slint::VecModel::from(tareas)));
                        let lista: Vec<Pastilla> = espacios
                            .into_iter()
                            .map(|(nombre, estado)| Pastilla {
                                nueva: espacios_nuevos.contains(&nombre),
                                nombre: nombre.into(),
                                estado,
                            })
                            .collect();
                        b.set_espacios_todos(slint::ModelRc::new(slint::VecModel::from(lista)));
                        ui_tareas::poner_espacios(&b);
                    }
                });
            }
        });
    }
    for b in &barras {
        let (g, u) = (glaze.clone(), usando_glaze.clone());
        b.on_ir(move |n| {
            let g = g.clone();
            if u.load(Ordering::Relaxed) {
                std::thread::spawn(move || g.ordenar(&["focus", "--workspace", &n]));
            } else if let Ok(i) = n.parse() {
                std::thread::spawn(move || ventanas::ir_a(i));
            }
        });
        let (g, u, yo) = (glaze.clone(), usando_glaze.clone(), b.as_weak());
        b.on_rueda(move |siguiente| {
            if !u.load(Ordering::Relaxed) {
                ventanas::al_lado(siguiente);
                return;
            }
            // Al espacio de al lado de los que se ven en esta barra; en las puntas no hace nada
            let Some(b) = yo.upgrade() else { return };
            let destino = b.get_foco() + if siguiente { 1 } else { -1 };
            if let Some(p) = usize::try_from(destino)
                .ok()
                .and_then(|i| b.get_espacios().row_data(i))
            {
                let g = g.clone();
                std::thread::spawn(move || g.ordenar(&["focus", "--workspace", &p.nombre]));
            }
        });
    }

    // Traer una ventana al frente. Tarda: se llama desde un hilo aparte
    let traer = {
        let (glaze, manejadas) = (glaze.clone(), manejadas.clone());
        Arc::new(move |hwnd: isize| {
            let en_glaze = manejadas.lock().ok().and_then(|m| m.get(&hwnd).cloned());
            // Si la maneja GlazeWM se la pide a el: si no, a veces le devuelve el foco a la anterior
            if let Some(v) = en_glaze.filter(|_| !ventanas::minimizada(hwnd)) {
                glaze.ordenar(&["focus", "--container-id", &v.id]);
                std::thread::sleep(Duration::from_millis(60));
                if ventanas::activa() == hwnd {
                    return;
                }
            }
            ventanas::activar(hwnd);
        })
    };
    // Llevar ventanas a otro espacio (CAE-74), sin cambiar el que se ve
    let mover = {
        let glaze = glaze.clone();
        let cambio = cambio.clone();
        Arc::new(move |hwnds: Vec<isize>, espacio: String| {
            let ids: Vec<String> = manejadas
                .lock()
                .map(|m| {
                    hwnds
                        .iter()
                        .filter_map(|h| Some(m.get(h)?.id.clone()))
                        .collect()
                })
                .unwrap_or_default();
            for id in ids {
                glaze.ordenar(&["--id", &id, "move", "--workspace", &espacio]);
            }
            // GlazeWM solo avisa si se movio la ventana con el foco
            let _ = cambio.send(true);
        })
    };
    let puntitos = ui_puntitos::armar()?;
    // Las tareas agrupadas y el cajon con su lista (CAE-71)
    let flotante = std::rc::Rc::new(ui_arrastre::Flotante::nuevo()?);
    let flota = flotante.panel();
    let listas = ui_tareas::armar(
        &barras,
        &mons_p,
        &cfg_p,
        grupos,
        traer.clone(),
        mover,
        flotante,
    )?;

    // Bandeja del sistema (CAE-21), con su panel por monitor
    let bandeja = ui_bandeja::armar(
        &barras,
        &mons,
        (
            config::color(&cfg.colores.superficie),
            config::color(&cfg.colores.primario),
            config::color(&cfg.colores.texto),
        ),
        cfg.medidas,
    )?;

    // Reloj, clima, estado y apagado (CAE-53), con sus minipaneles (CAE-54)
    let (minis, a_sistema) =
        ui_estado::armar(&barras, &bandeja, &mons, &cfg, (&mons_p, &cfg_p), &activas)?;

    // Menu de sesion, panel de volumen y bordes sensibles (CAE-56)
    let sesion = ui_sesion::armar(&mons_p, &cfg_p, &barras)?;
    // El menu de los iconos de la bandeja (CAE-116)
    let menu = ui_menu::armar(&barras, &mons_p, &cfg_p)?;
    let osd = ui_osd::armar(&mons_p, &cfg_p, a_sistema.clone())?;
    // Las utilidades (CAE-59)
    let utilidades = ui_utilidades::armar(&mons_p, &cfg_p, a_sistema.clone())?;
    let selector = ui_color::armar(&mons)?;
    // La ventana de ajustes (CAE-60)
    let ventana = ui_ajustes::armar(&mons, &cfg, a_sistema.clone(), &barras)?;
    bordes::arrancar(mons_p.clone(), cfg_p.medidas);
    completa::arrancar(mons.clone());
    barra_windows::arrancar(pedido);
    actualizar::arrancar();
    // La pantalla de inactividad (CAE-62)
    let inactivas = ui_inactividad::armar(&mons)?;
    // El tablero (CAE-57)
    let tablero = ui_tablero::armar(&mons_p, &cfg_p)?;
    // El lanzador (CAE-58)
    tema::arrancar(&cfg.tema);
    let lanzador = ui_lanzador::armar(&mons_p, &cfg_p, traer)?;
    // /mail (CAE-150), y el aviso de que llego uno (CAE-155)
    let mails = ui_mails::armar(&mons_p, &cfg_p)?;
    // La consola (CAE-184)
    let terminal = ui_consola::armar(&mons_p, &cfg_p, popups.k)?;
    let correo = ui_buzon::armar(&mons_p, &cfg_p)?;
    // La agenda personal (CAE-90), solo en la PC que la tiene
    let agenda = ui_agenda::armar(&mons_p, &cfg_p)?;
    // Su Inicio en el segundo monitor y la agenda entera
    let (widgets, cabecera) = ui_inicio::armar(&mons, &cfg.medidas)?;
    let completa = ui_agenda_completa::armar(&mons, &cfg)?;
    if ui_agenda::prendida() {
        calendario::armar();
    }
    let carteles_agenda = ui_agenda_avisos::armar(&mons, &cfg.medidas)?;
    ui_rayos::armar(&mons, &cfg.medidas)?;
    // Los archivos de los discos, para el lanzador (CAE-81)
    archivos::arrancar(&ajustes::busqueda());
    let (de_atajos, con_glaze) = (glaze.clone(), cfg.glazewm.abrir);
    atajos::arrancar(move |jugando| {
        if con_glaze {
            de_atajos.jugando(jugando);
        }
    });
    tecla_win::arrancar(mons.clone());

    // Las notitas con la otra PC de la casa (CAE-97)
    ui_notas::arrancar(&barras);

    // Isla y avisos (CAE-55); el historial es otro minipanel
    let con_avisos: Vec<_> = minis.iter().map(|m| m.as_weak()).collect();
    let (isla, tostadas) = ui_avisos::armar(&mons, &cfg, move || {
        ui_mini::repintar_avisos(&con_avisos);
        let _ = a_sistema.send(sistema::Orden::Avisos);
    })?;

    // El modo juego (CAE-59) apaga las animaciones de todos los paneles
    {
        let barras: Vec<_> = barras.iter().map(|b| b.as_weak()).collect();
        let modos: Vec<_> = paneles.iter().map(|p| p.as_weak()).collect();
        let listas: Vec<_> = listas.iter().map(|p| p.as_weak()).collect();
        let minis: Vec<_> = minis.iter().map(|p| p.as_weak()).collect();
        let (isla, tostadas) = (isla.clone(), tostadas.clone());
        let (sesion, osd, menu) = (sesion.clone(), osd.clone(), menu.clone());
        let (tablero, lanzador) = (tablero.clone(), lanzador.clone());
        let (utilidades, ventana) = (utilidades.clone(), ventana.clone());
        let (agenda, mails, correo) = (agenda.clone(), mails.clone(), correo.clone());
        let terminal = terminal.clone();
        ui_utilidades::al_cambiar_juego(move |v| {
            let v = v && ajustes::si(ajustes::Opcion::Animaciones);
            poner(&ventana, |p| p.set_animar(v));
            barras.iter().for_each(|b| poner(b, |b| b.set_animar(v)));
            modos.iter().for_each(|p| poner(p, |p| p.set_animar(v)));
            listas.iter().for_each(|p| poner(p, |p| p.set_animar(v)));
            minis.iter().for_each(|p| poner(p, |p| p.set_animar(v)));
            poner(&isla, |p| p.set_animar(v));
            poner(&tostadas, |p| p.set_animar(v));
            poner(&sesion, |p| p.set_animar(v));
            poner(&menu, |p| p.set_animar(v));
            poner(&osd, |p| p.set_animar(v));
            poner(&tablero, |p| p.set_animar(v));
            poner(&lanzador, |p| p.set_animar(v));
            poner(&utilidades, |p| p.set_animar(v));
            poner(&agenda, |p| p.set_animar(v));
            poner(&mails, |p| p.set_animar(v));
            poner(&terminal, |p| p.set_animar(v));
            poner(&correo, |p| p.set_animar(v));
        });
    }

    // Que hace cada boton, al dejar el mouse encima (CAE-91)
    let ayuda = ui_ayuda::armar(&mons)?;
    (barras.iter()).for_each(|w| ui_ayuda::conectar(&w.as_weak()));
    (listas.iter()).for_each(|w| ui_ayuda::conectar(&w.as_weak()));
    (minis.iter()).for_each(|w| ui_ayuda::conectar(&w.as_weak()));
    ui_ayuda::conectar(&isla);
    ui_ayuda::conectar(&ventana);
    ui_ayuda::conectar(&sesion);
    ui_ayuda::conectar(&osd);
    ui_ayuda::conectar(&tablero);
    ui_ayuda::conectar(&lanzador);
    ui_ayuda::conectar(&utilidades);
    ui_ayuda::conectar(&agenda);
    ui_ayuda::conectar(&mails);
    ui_ayuda::conectar(&terminal);
    ui_ayuda::conectar(&correo);
    ui_ayuda::conectar(&widgets);
    ui_ayuda::conectar(&cabecera);
    ui_ayuda::conectar(&completa);
    ui_ayuda::conectar(&carteles_agenda);

    // El tamano de cada ventana (CAE-92)
    let mut trajes: Vec<Box<dyn Fn()>> = Vec::new();
    let t = &mut trajes;
    let (g, p) = (interfaz.k, popups.k);
    marcos.iter().for_each(|w| traje(t, w.as_weak(), g, true));
    barras.iter().for_each(|w| traje(t, w.as_weak(), g, true));
    relojes.iter().for_each(|w| traje(t, w.clone(), g, false));
    bandeja.iter().for_each(|w| traje(t, w.as_weak(), g, false));
    traje(t, ayuda.clone(), g, false);
    traje(t, isla.clone(), g, false);
    traje(t, tostadas.clone(), g, false);
    traje(t, selector.clone(), g, false);
    traje(t, ventana.clone(), g, false);
    paneles.iter().for_each(|w| traje(t, w.as_weak(), p, false));
    listas.iter().for_each(|w| traje(t, w.as_weak(), p, false));
    minis.iter().for_each(|w| traje(t, w.as_weak(), p, false));
    traje(t, flota.clone(), p, false);
    traje(t, puntitos.clone(), p, false);
    traje(t, sesion.clone(), p, false);
    traje(t, menu.clone(), p, false);
    traje(t, osd.clone(), p, false);
    traje(t, tablero.clone(), p, false);
    traje(t, lanzador.clone(), p, false);
    traje(t, utilidades.clone(), p, false);
    traje(t, agenda.clone(), p, false);
    traje(t, mails.clone(), p, false);
    traje(t, terminal.clone(), p, false);
    traje(t, correo.clone(), p, false);
    traje(t, widgets.clone(), g, false);
    traje(t, cabecera.clone(), g, false);
    traje(t, completa.clone(), g, false);
    traje(t, carteles_agenda.clone(), g, false);

    // Colores Material You (CAE-49): un hilo mira cada 3 s si cambio el fondo o el tema y, si
    // cambio, calcula la paleta nueva y la aplica a todas las ventanas.
    {
        let marcos: Vec<_> = marcos.iter().map(|m| m.as_weak()).collect();
        let barras: Vec<_> = barras.iter().map(|b| b.as_weak()).collect();
        let paneles: Vec<_> = paneles.iter().map(|p| p.as_weak()).collect();
        let globos: Vec<_> = (bandeja.iter().map(|g| g.as_weak()))
            .chain([ayuda.clone()])
            .collect();
        let listas: Vec<_> = listas.iter().map(|l| l.as_weak()).collect();
        let minis: Vec<_> = minis.iter().map(|m| m.as_weak()).collect();
        let relojes = relojes.clone();
        let inactivas = inactivas.clone();
        let cambio = cambio.clone();
        let (agenda, mails, correo) = (agenda.clone(), mails.clone(), correo.clone());
        let terminal = terminal.clone();
        let (widgets, completa) = (widgets.clone(), completa.clone());
        let (cabecera, carteles_agenda) = (cabecera.clone(), carteles_agenda.clone());
        std::thread::spawn(move || {
            let mut vista = None;
            let mut de_aeri = None;
            loop {
                let f = tema::firma(&tema::ajustes());
                if vista.as_ref() != Some(&f) {
                    let p = tema::paleta(&f);
                    let vidrio = tema::ajustes().vidrio;
                    vista = Some(f);
                    // Edge con los mismos colores (CAE-119)
                    edge::escribir(&p, tema::imagen_del_fondo().as_deref());
                    de_aeri = Some(aeri::armar(&p));
                    let (sup, pri, txt) = (p.de("surface"), p.de("primary"), p.de("onSurface"));
                    // El tema vidrio (CAE-87): la superficie deja ver el fondo, con su tono
                    let tapa = (tema::ajustes().opacidad / 100.0).clamp(0.2, 1.0);
                    let sup = if vidrio { sup.with_alpha(tapa) } else { sup };
                    let (con, sec, suave, cont) = (
                        p.de("surfaceContainer"),
                        p.de("secondary"),
                        p.de("onSurfaceVariant"),
                        p.de("outlineVariant"),
                    );
                    let realce = p.de("secondaryContainer");
                    let (alerta, terciario) = (p.de("error"), p.de("tertiary"));
                    color_texto.store(empacar(suave), Ordering::Relaxed);
                    // El titulo es una imagen: hay que dibujarlo de nuevo con el color nuevo (CAE-78)
                    let _ = cambio.send(false);
                    let (minis, flota) = (minis.clone(), flota.clone());
                    let puntitos = puntitos.clone();
                    let relojes = relojes.clone();
                    let inactivas = inactivas.clone();
                    let (isla, tostadas) = (isla.clone(), tostadas.clone());
                    let (sesion, osd, menu) = (sesion.clone(), osd.clone(), menu.clone());
                    let (tablero, lanzador) = (tablero.clone(), lanzador.clone());
                    let (utilidades, selector) = (utilidades.clone(), selector.clone());
                    let ventana = ventana.clone();
                    let (agenda, mails, correo) = (agenda.clone(), mails.clone(), correo.clone());
                    let terminal = terminal.clone();
                    let (widgets, completa) = (widgets.clone(), completa.clone());
                    let (cabecera, carteles_agenda) = (cabecera.clone(), carteles_agenda.clone());
                    let (marcos, barras, paneles, globos, listas) = (
                        marcos.clone(),
                        barras.clone(),
                        paneles.clone(),
                        globos.clone(),
                        listas.clone(),
                    );
                    let _ = slint::invoke_from_event_loop(move || {
                        for m in marcos.iter().filter_map(|m| m.upgrade()) {
                            // Con el marco va la franja de la barra: los dos siguen la perilla
                            m.set_superficie(sup);
                        }
                        for b in barras.iter().filter_map(|b| b.upgrade()) {
                            b.set_superficie(sup);
                            b.set_vidrio(vidrio);
                            b.set_primario(pri);
                            b.set_texto(txt);
                            b.set_contenedor(con);
                            b.set_secundario(sec);
                            b.set_texto_suave(suave);
                            b.set_contorno(cont);
                            b.set_realce(realce);
                            b.set_alerta(alerta);
                            b.set_terciario(terciario);
                        }
                        for q in paneles.iter().filter_map(|q| q.upgrade()) {
                            q.set_superficie(sup);
                            q.set_primario(pri);
                            q.set_texto(txt);
                        }
                        for g in globos.iter().filter_map(|g| g.upgrade()) {
                            g.set_superficie(sup);
                            g.set_primario(pri);
                            g.set_texto(txt);
                        }
                        // Los paneles sueltos usan los colores de los minipaneles
                        let minis: Vec<_> = minis.iter().filter_map(|m| m.upgrade()).collect();
                        let relojes: Vec<_> = relojes.iter().filter_map(|r| r.upgrade()).collect();
                        let inactivas: Vec<_> =
                            inactivas.iter().filter_map(|r| r.upgrade()).collect();
                        let puntitos = puntitos.upgrade();
                        let (flota, isla, tostadas) =
                            (flota.upgrade(), isla.upgrade(), tostadas.upgrade());
                        let (sesion, osd, menu) = (sesion.upgrade(), osd.upgrade(), menu.upgrade());
                        let (tablero, lanzador) = (tablero.upgrade(), lanzador.upgrade());
                        let (utilidades, selector) = (utilidades.upgrade(), selector.upgrade());
                        let ventana = ventana.upgrade();
                        let (agenda, mails, correo) =
                            (agenda.upgrade(), mails.upgrade(), correo.upgrade());
                        let terminal = terminal.upgrade();
                        let (widgets, completa) = (widgets.upgrade(), completa.upgrade());
                        let (cabecera, carteles_agenda) =
                            (cabecera.upgrade(), carteles_agenda.upgrade());
                        let tintas = (minis.iter().map(|m| m.global::<TintaMini>()))
                            .chain(flota.iter().map(|v| v.global::<TintaMini>()))
                            .chain(puntitos.iter().map(|v| v.global::<TintaMini>()))
                            .chain(isla.iter().map(|v| v.global::<TintaMini>()))
                            .chain(tostadas.iter().map(|v| v.global::<TintaMini>()))
                            .chain(sesion.iter().map(|v| v.global::<TintaMini>()))
                            .chain(menu.iter().map(|v| v.global::<TintaMini>()))
                            .chain(osd.iter().map(|v| v.global::<TintaMini>()))
                            .chain(tablero.iter().map(|v| v.global::<TintaMini>()))
                            .chain(lanzador.iter().map(|v| v.global::<TintaMini>()))
                            .chain(utilidades.iter().map(|v| v.global::<TintaMini>()))
                            .chain(selector.iter().map(|v| v.global::<TintaMini>()))
                            .chain(ventana.iter().map(|v| v.global::<TintaMini>()))
                            .chain(agenda.iter().map(|v| v.global::<TintaMini>()))
                            .chain(mails.iter().map(|v| v.global::<TintaMini>()))
                            .chain(correo.iter().map(|v| v.global::<TintaMini>()))
                            .chain(terminal.iter().map(|v| v.global::<TintaMini>()))
                            .chain(widgets.iter().map(|v| v.global::<TintaMini>()))
                            .chain(cabecera.iter().map(|v| v.global::<TintaMini>()))
                            .chain(completa.iter().map(|v| v.global::<TintaMini>()))
                            .chain(carteles_agenda.iter().map(|v| v.global::<TintaMini>()))
                            .chain(relojes.iter().map(|v| v.global::<TintaMini>()))
                            .chain(inactivas.iter().map(|v| v.global::<TintaMini>()));
                        for t in tintas {
                            t.set_superficie(sup);
                            t.set_contenedor(con);
                            t.set_contenedor_alto(p.de("surfaceContainerHigh"));
                            t.set_primario(pri);
                            t.set_sobre_primario(p.de("onPrimary"));
                            t.set_secundario(sec);
                            t.set_terciario(terciario);
                            t.set_realce(realce);
                            t.set_sobre_realce(p.de("onSecondaryContainer"));
                            t.set_alerta(p.de("errorContainer"));
                            t.set_sobre_alerta(p.de("onErrorContainer"));
                            t.set_error(alerta);
                            t.set_sobre_error(p.de("onError"));
                            t.set_texto(txt);
                            t.set_texto_suave(suave);
                            t.set_contenedor_primario(p.de("primaryContainer"));
                            t.set_sobre_contenedor_primario(p.de("onPrimaryContainer"));
                            t.set_contenedor_terciario(p.de("tertiaryContainer"));
                            t.set_contorno(p.de("outline"));
                        }
                        for l in listas.iter().filter_map(|l| l.upgrade()) {
                            l.set_superficie(sup);
                            l.set_texto(txt);
                            l.set_texto_suave(suave);
                            l.set_realce(realce);
                        }
                    });
                }
                // Tambien sin cambios: Aeri puede abrirse por primera vez en cualquier momento (CAE-138)
                de_aeri.iter().for_each(aeri::poner);
                tema::esperar();
            }
        });
    }

    // Recien con las ventanas creadas se les da su tamano y se las puede ubicar en su monitor.
    let ubicadas = mons.clone();
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        trajes.iter().for_each(|f| f());
        let mut ok = 0;
        for i in 0..ubicadas.len() {
            let marco = monitores::ubicar(&format!("ferraria-marco-{i}"), Capa::Aire);
            monitores::ubicar(&ui_reloj::titulo(i), Capa::Fondo);
            monitores::ubicar(&ui_inactividad::titulo(i), Capa::Arriba);
            monitores::mostrar(&ui_inactividad::titulo(i), false);
            let panel = format!("ferraria-modo-{i}");
            let mut panel_ok = monitores::ubicar(&panel, Capa::Arriba);
            monitores::mostrar(&panel, false);
            let bandeja = format!("ferraria-bandeja-{i}");
            panel_ok &= monitores::ubicar(&bandeja, Capa::Arriba);
            monitores::mostrar(&bandeja, false);
            let lista = format!("ferraria-tareas-{i}");
            panel_ok &= monitores::ubicar(&lista, Capa::Arriba);
            monitores::mostrar(&lista, false);
            let mini = ui_mini::titulo(i);
            panel_ok &= monitores::ubicar(&mini, Capa::Arriba);
            monitores::mostrar(&mini, false);
            if monitores::ubicar(&format!("ferraria-barra-{i}"), Capa::Arriba) && marco && panel_ok
            {
                ok += 1;
            }
            monitores::debajo_de(
                &format!("ferraria-marco-{i}"),
                &format!("ferraria-barra-{i}"),
            );
        }
        for t in [
            ui_sesion::TITULO,
            ui_menu::TITULO,
            ui_osd::TITULO,
            ui_tablero::TITULO,
            ui_lanzador::TITULO,
            ui_utilidades::TITULO,
            ui_color::TITULO,
            ui_agenda::TITULO,
            ui_buzon::TITULO,
        ] {
            monitores::ubicar(t, Capa::Arriba);
            monitores::mostrar(t, false);
        }
        monitores::ubicar(ui_ajustes::TITULO, Capa::Comun);
        monitores::ubicar(ui_mails::TITULO, Capa::Escrita);
        monitores::mostrar(ui_mails::TITULO, false);
        monitores::ubicar(ui_consola::TITULO, Capa::Escrita);
        monitores::mostrar(ui_consola::TITULO, false);
        // La agenda (CAE-90): el Inicio queda sobre el escritorio; la entera, escondida hasta que se la pide
        monitores::ubicar(ui_inicio::TITULO, Capa::Escritorio);
        monitores::ubicar(ui_inicio::ARRIBA, Capa::Escritorio);
        monitores::ubicar(ui_agenda_completa::TITULO, Capa::Comun);
        monitores::mostrar(ui_agenda_completa::TITULO, false);
        monitores::ubicar(ui_agenda_avisos::TITULO, Capa::Arriba);
        monitores::mostrar(ui_agenda_avisos::TITULO, false);
        monitores::ubicar(ui_rayos::TITULO, Capa::Arriba);
        monitores::mostrar(ui_rayos::TITULO, false);
        monitores::mostrar(ui_ajustes::TITULO, false);
        ui_ajustes::al_arrancar(pagina);
        monitores::ubicar(ui_avisos::ISLA, Capa::Arriba);
        monitores::mostrar(ui_avisos::ISLA, false);
        monitores::ubicar(ui_avisos::AVISOS, Capa::Aire);
        monitores::mostrar(ui_avisos::AVISOS, false);
        ui_ayuda::ubicar();
        monitores::ubicar(ui_arrastre::TITULO, Capa::Arriba);
        monitores::mostrar(ui_arrastre::TITULO, false);
        monitores::ubicar(ui_puntitos::TITULO, Capa::Arriba);
        monitores::mostrar(ui_puntitos::TITULO, false);
        ui_soltar::registrar();
        let mut linea = format!(
            "arranque: {} ms, {ok}/{} monitores con marco y barra",
            inicio.elapsed().as_millis(),
            ubicadas.len()
        );
        if let Some(a) = &aviso {
            linea.push_str(&format!("\nconfiguracion: {a}"));
        }
        registro::anotar(&linea);
    });

    let r = slint::run_event_loop();
    reserva::soltar();
    consola::cerrar();
    r
}

/// Le cambia algo a una ventana, si todavia esta.
fn poner<T: slint::ComponentHandle + 'static>(p: &slint::Weak<T>, f: impl Fn(T)) {
    if let Some(p) = p.upgrade() {
        f(p);
    }
}

/// Anota una ventana para darle su tamano cuando ya exista.
fn traje<T: slint::ComponentHandle + 'static>(
    v: &mut Vec<Box<dyn Fn()>>,
    w: slint::Weak<T>,
    k: f32,
    fija: bool,
) {
    v.push(Box::new(move || {
        poner(&w, |p| tamano::vestir(p.window(), k, fija))
    }));
}

/// Color de Slint -> RGBA en un u32 (el texto vertical va al 80 % de opacidad).
fn empacar(c: slint::Color) -> u32 {
    u32::from_be_bytes([c.red(), c.green(), c.blue(), 204])
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use slint::{ModelRc, VecModel};

    /// Para dibujar ventanas en una prueba, sin robarle el teclado a nadie.
    pub fn motor_de_dibujo() {
        use slint::winit_030::winit::platform::windows::EventLoopBuilderExtWindows;
        let mut motor = slint::winit_030::winit::event_loop::EventLoop::with_user_event();
        motor.with_any_thread(true);
        slint::BackendSelector::new()
            .with_winit_event_loop_builder(motor)
            .with_winit_window_attributes_hook(|a| a.with_active(false))
            .select()
            .unwrap();
        // Con FERRARIA_IDIOMA=es se dibuja en castellano (CAE-161)
        crate::idioma::arrancar(&std::env::var("FERRARIA_IDIOMA").unwrap_or_default());
        let _primera = crate::Marco::new().unwrap();
        slint::select_bundled_translation(crate::idioma::actual()).unwrap();
    }

    /// Escribe de mas en cada campo de una linea: se tiene que ver el final y, con Inicio, el principio (CAE-108).
    /// Quedan en FERRARIA_VOLCAR: `cargo test dibuja_los_campos -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_campos() {
        use slint::platform::{Key, PointerEventButton, WindowEvent};
        motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let lanzador = PanelLanzador::new().unwrap();
        lanzador.set_animar(false);
        lanzador.set_abierto(true);
        let tablero = PanelTablero::new().unwrap();
        tablero.set_animar(false);
        tablero.set_abierto(true);
        tablero.set_nota_otro("Marina".into());
        let nada = SitioWidget::default();
        let charla = SitioWidget {
            ve: true,
            ancho: 420.0,
            alto: 300.0,
            ..nada.clone()
        };
        let mut sitios = vec![nada; 12];
        sitios[6] = charla;
        tablero.set_sitios(ModelRc::new(VecModel::from(sitios)));
        tablero.set_ancho_inicio(420.0);
        tablero.set_alto_inicio(300.0);
        let ajustes = |x: f32, y: f32| {
            let p = PanelAjustes::new().unwrap();
            p.set_animar(false);
            p.set_abierto(true);
            let filas = vec![FilaAjuste {
                tipo: 3,
                titulo: "Folder".into(),
                texto: r"C:\Fotos".into(),
                ..Default::default()
            }];
            p.set_secciones(ModelRc::new(VecModel::from(vec![SeccionAjuste {
                titulo: "Text".into(),
                filas: ModelRc::new(VecModel::from(filas)),
                ..Default::default()
            }])));
            let w = p.window();
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            let clic = [
                WindowEvent::PointerMoved { position },
                WindowEvent::PointerPressed { position, button },
                WindowEvent::PointerReleased { position, button },
            ];
            w.set_size(slint::LogicalSize::new(960.0, 740.0));
            (p, clic)
        };
        let (busca, clic_busca) = ajustes(120.0, 38.0);
        let (campo, clic_campo) = ajustes(420.0, 160.0);
        lanzador
            .window()
            .set_size(slint::LogicalSize::new(700.0, 560.0));
        tablero
            .window()
            .set_size(slint::LogicalSize::new(560.0, 420.0));
        for w in [
            lanzador.window(),
            tablero.window(),
            busca.window(),
            campo.window(),
        ] {
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            w.show().unwrap();
        }
        let foto = move |w: &slint::Window, nombre: String| {
            let f = w.take_snapshot().unwrap();
            let ruta = format!("{carpeta}/campo-{nombre}.png");
            let color = image::ColorType::Rgba8;
            image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
        };
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            lanzador.invoke_enfocar();
            for e in clic_busca {
                busca.window().dispatch_event(e);
            }
            for e in clic_campo {
                campo.window().dispatch_event(e);
            }
            let v = [
                ("lanzador", lanzador.window()),
                ("notas", tablero.window()),
                ("busca", busca.window()),
                ("ajuste", campo.window()),
            ];
            let tecla = |w: &slint::Window, text: slint::SharedString| {
                w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                w.dispatch_event(WindowEvent::KeyReleased { text });
            };
            for (nombre, w) in v {
                for c in "principio y despues una frase larga que sigue y sigue mucho mas alla de lo que entra en cualquiera de los campos hasta el final".chars() {
                    tecla(w, c.into());
                }
                foto(w, format!("{nombre}-fin"));
                tecla(w, Key::Home.into());
                foto(w, format!("{nombre}-inicio"));
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Dibuja la barra en los cuatro bordes, afuera de la pantalla, y la guarda en la carpeta FERRARIA_VOLCAR
    /// (CAE-130): `cargo test dibuja_la_barra -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_barra() {
        motor_de_dibujo();
        // Los iconos son dibujos propios, si estan en esa carpeta (CAE-157)
        let dibujo = |nombre: String| {
            let carpeta = std::env::var("FERRARIA_VOLCAR").unwrap_or_default();
            let ruta = std::path::Path::new(&carpeta).join(nombre);
            (ruta
                .is_file()
                .then(|| slint::Image::load_from_path(&ruta).ok()))
            .flatten()
            .unwrap_or_default()
        };
        let mut barras = Vec::new();
        for lado in Lado::TODOS {
            let abajo = lado.acostado();
            let b = Barra::new().unwrap();
            let largo = if abajo { 1920 } else { 1080 };
            b.set_acostada(abajo);
            b.set_al_reves(matches!(lado, Lado::Arriba | Lado::Derecha));
            b.set_largo(largo as f32);
            b.set_escala(1.0);
            b.set_horas("09".into());
            b.set_minutos("41".into());
            b.set_clima_icono("\u{e81a}".into());
            b.set_clima_grados("24\u{b0}".into());
            // Con una alerta y el rio crecido, en dos de las cuatro (CAE-188)
            if matches!(lado, Lado::Izquierda | Lado::Abajo) {
                b.set_clima_nivel(2);
                b.set_clima_icono("\u{ebdb}".into());
                b.set_rio_altura("4.1".into());
                b.set_rio_nivel(3);
            }
            let tarea = |i: i32| Tarea {
                clave: i.to_string().into(),
                cuantas: i + 1,
                icono: dibujo(format!("tarea-{i}.png")),
                activa: i == 1,
                nueva: i == 2,
                ..Default::default()
            };
            b.set_tareas(ModelRc::new(VecModel::from_iter((0..4).map(tarea))));
            b.set_orden(ModelRc::new(VecModel::from(
                [
                    "logo", "espacios", "reloj", "tareas", "|", "bandeja", "clima", "estado",
                    "apagado",
                ]
                .map(slint::SharedString::from)
                .to_vec(),
            )));
            let titulo = vertical::dibujar("Ferraria - Editor", 13, 400, [255; 4], abajo).unwrap();
            b.set_app_nombre_img(slint::Image::from_rgba8(titulo));
            let icono = |i: i32| IconoBandeja {
                id: i.to_string().into(),
                imagen: dibujo(format!("bandeja-{i}.png")),
                nueva: i == 1,
                ..Default::default()
            };
            b.set_bandeja(ModelRc::new(VecModel::from_iter((0..4).map(icono))));
            b.set_plegable(true);
            let estado = |icono: &str, texto: &str, contador| IconoEstado {
                visible: true,
                icono: icono.into(),
                texto: texto.into(),
                contador,
                ..Default::default()
            };
            b.set_estado(ModelRc::new(VecModel::from(vec![
                estado("", "ESP", 0),
                IconoEstado::default(),
                estado("\u{e050}", "", 0),
                estado("\u{e1a4}", "87", 0),
                estado("\u{e7f4}", "", 3),
            ])));
            let w = b.window();
            w.set_position(slint::PhysicalPosition::new(-30000, -30000));
            let t = if abajo { (largo, 48) } else { (48, largo) };
            w.set_size(slint::PhysicalSize::new(t.0, t.1));
            b.show().unwrap();
            barras.push(b);
        }
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            for (i, b) in barras.iter().enumerate() {
                let f = b.window().take_snapshot().unwrap();
                println!(
                    "barra {i}: {}x{}, libre {}",
                    f.width(),
                    f.height(),
                    b.get_libre()
                );
                if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                    let (an, al) = (f.width(), f.height());
                    let color = image::ColorType::Rgba8;
                    image::save_buffer(format!("{c}/barra-{i}.png"), f.as_bytes(), an, al, color)
                        .unwrap();
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
