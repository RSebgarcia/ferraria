//! La bandeja en la interfaz (CAE-21): pinta los iconos en cada barra y maneja su panel.

use crate::bandeja::{self, Accion, Icono};
use crate::monitores::{self, Monitor};
use crate::{estado, Barra, IconoBandeja, PanelBandeja};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

/// Todo lo que hace falta para redibujar la bandeja; se puede mandar entre hilos.
#[derive(Clone)]
struct Contexto {
    barras: Vec<Weak<Barra>>,
    paneles: Vec<Weak<PanelBandeja>>,
    iconos: Arc<Mutex<Vec<Icono>>>,
    /// Ocultos y orden elegido; se guardan en caelestia-estado.toml
    estado: Arc<Mutex<estado::Estado>>,
}

fn a_slint(i: &Icono) -> IconoBandeja {
    IconoBandeja {
        id: i.id.clone().into(),
        clave: i.clave.clone().into(),
        nombre: i.nombre.clone().into(),
        texto: i.texto.clone().into(),
        imagen: i.imagen.clone().map(Image::from_rgba8).unwrap_or_default(),
    }
}

impl Contexto {
    /// Los iconos en el orden elegido: primero los que estan en `orden`, despues el resto como llegaron.
    fn ordenados(&self) -> Vec<Icono> {
        let mut iconos = self.iconos.lock().map(|i| i.clone()).unwrap_or_default();
        let orden = self
            .estado
            .lock()
            .map(|e| e.orden.clone())
            .unwrap_or_default();
        let lugar = |i: &Icono| {
            orden
                .iter()
                .position(|c| c == &i.clave)
                .unwrap_or(usize::MAX)
        };
        iconos.sort_by_key(lugar); // estable: los que no tienen lugar quedan como llegaron
        iconos
    }

    /// (visibles, ocultos), en el orden elegido.
    fn listas(&self) -> (Vec<IconoBandeja>, Vec<IconoBandeja>) {
        let ocultos = self
            .estado
            .lock()
            .map(|e| e.ocultos.clone())
            .unwrap_or_default();
        let iconos = self.ordenados();
        let (ocu, vis): (Vec<_>, Vec<_>) = iconos.iter().partition(|i| ocultos.contains(&i.clave));
        (
            vis.into_iter().map(a_slint).collect(),
            ocu.into_iter().map(a_slint).collect(),
        )
    }

    /// Redibuja la bandeja de todas las barras y la lista de ocultos de los paneles.
    fn pintar(&self) {
        let (vis, ocu) = self.listas();
        for b in self.barras.iter().filter_map(|b| b.upgrade()) {
            b.set_bandeja(ModelRc::new(VecModel::from(vis.clone())));
            b.set_hay_ocultos(!ocu.is_empty());
        }
        for p in self.paneles.iter().filter_map(|p| p.upgrade()) {
            p.set_ocultos(ModelRc::new(VecModel::from(ocu.clone())));
        }
    }

    fn cambiar_ocultos(&self, cambio: impl FnOnce(&mut Vec<String>)) {
        if let Ok(mut e) = self.estado.lock() {
            cambio(&mut e.ocultos);
            estado::guardar(&e);
        }
        self.pintar();
    }

    fn hay_ocultos(&self) -> bool {
        self.estado
            .lock()
            .map(|e| !e.ocultos.is_empty())
            .unwrap_or(false)
    }

    /// Lleva un icono visible al lugar `destino` (contando solo los visibles) y guarda el orden.
    fn mover_a(&self, clave: &str, destino: usize) {
        let mut claves: Vec<String> = self.ordenados().into_iter().map(|i| i.clave).collect();
        let ocultos = self
            .estado
            .lock()
            .map(|e| e.ocultos.clone())
            .unwrap_or_default();
        let Some(desde) = claves.iter().position(|c| c == clave) else {
            return;
        };
        let movido = claves.remove(desde);
        // Lugar en la lista completa: donde hoy esta el visible numero `destino`
        let visibles: Vec<usize> = (0..claves.len())
            .filter(|&i| !ocultos.contains(&claves[i]))
            .collect();
        let lugar = visibles.get(destino).copied().unwrap_or(claves.len());
        claves.insert(lugar, movido);
        if let Ok(mut e) = self.estado.lock() {
            // Se recuerdan tambien los de antes que hoy no estan abiertos, al final
            let viejos: Vec<String> = e
                .orden
                .iter()
                .filter(|c| !claves.contains(c))
                .cloned()
                .collect();
            e.orden = claves.into_iter().chain(viejos).collect();
            estado::guardar(&e);
        }
        self.pintar();
    }

    /// "Salir": termina el programa y saca su icono (si lo terminan, no llega a avisar que se fue).
    fn salir(&self, id: &str) {
        let ventana = self
            .iconos
            .lock()
            .ok()
            .and_then(|l| l.iter().find(|i| i.id == id).and_then(|i| i.ventana));
        if let Some(v) = ventana {
            bandeja::terminar(v);
            if let Ok(mut l) = self.iconos.lock() {
                l.retain(|i| i.ventana != Some(v));
            }
            self.pintar();
        }
    }
}

/// Arranca la bandeja: lee los iconos, los pinta en las barras y arma un panel por monitor.
pub fn armar(
    barras: &[Barra],
    mons: &[Monitor],
    colores: (slint::Color, slint::Color, slint::Color),
    barra: f32,
) -> Result<Vec<PanelBandeja>, slint::PlatformError> {
    let mut paneles = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let p = PanelBandeja::new()?;
        p.set_nombre(format!("caelestia-bandeja-{i}").into());
        p.set_superficie(colores.0);
        p.set_primario(colores.1);
        p.set_texto(colores.2);
        p.window()
            .set_position(slint::PhysicalPosition::new(m.x, m.y));
        p.show()?;
        paneles.push(p);
    }
    let ctx = Contexto {
        barras: barras.iter().map(|b| b.as_weak()).collect(),
        paneles: paneles.iter().map(|p| p.as_weak()).collect(),
        iconos: Arc::new(Mutex::new(Vec::new())),
        estado: Arc::new(Mutex::new(estado::leer())),
    };

    let c = ctx.clone();
    let tx = bandeja::arrancar(ctx.iconos.clone(), move || {
        let c = c.clone();
        let _ = slint::invoke_from_event_loop(move || c.pintar());
    });
    let clic =
        move |tx: &UnboundedSender<Accion>, id: slint::SharedString, como: slint::SharedString| {
            let id = id.to_string();
            let _ = tx.send(match como.as_str() {
                "doble" => Accion::DobleClic(id),
                "der" => Accion::ClicDerecho(id),
                "medio" => Accion::ClicMedio(id),
                _ => Accion::ClicIzquierdo(id),
            });
        };

    for (i, (b, p)) in barras.iter().zip(&paneles).enumerate() {
        let m = mons[i];
        let titulo = format!("caelestia-bandeja-{i}");
        // Que esta debajo del mouse: (icono de la barra, el panel). Al salir de los dos, se cierra.
        let encima: Rc<Cell<(Option<i32>, bool)>> = Rc::new(Cell::new((None, false)));
        let espera = Rc::new(slint::Timer::default());
        let revisar = {
            let (encima, espera, titulo) = (encima.clone(), espera.clone(), titulo.clone());
            Rc::new(move || {
                if encima.get() != (None, false) {
                    espera.stop();
                    return;
                }
                let (encima, titulo, yo) = (encima.clone(), titulo.clone(), espera.clone());
                // Se revisa cada 250 ms hasta cerrarlo: sobre un boton del panel, su fondo deja de
                // "sentir" el mouse, asi que se mira tambien donde esta el puntero de verdad.
                espera.start(
                    slint::TimerMode::Repeated,
                    Duration::from_millis(250),
                    move || {
                        if encima.get() != (None, false) {
                            yo.stop();
                        } else if !monitores::puntero_adentro(&titulo) {
                            monitores::mostrar(&titulo, false);
                            yo.stop();
                        }
                    },
                );
            })
        };

        let tx1 = tx.clone();
        b.on_bandeja_clic(move |id, como| clic(&tx1, id, como));
        let tx2 = tx.clone();
        p.on_clic(move |id, como| clic(&tx2, id, como));

        // Mouse sobre un icono (o el "···"): llenar el panel, ubicarlo a esa altura y mostrarlo
        let (pw, bw, c, enc, rev, tit, tx3) = (
            p.as_weak(),
            b.as_weak(),
            ctx.clone(),
            encima.clone(),
            revisar.clone(),
            titulo.clone(),
            tx.clone(),
        );
        b.on_bandeja_encima(move |indice, sobre, y| {
            let (Some(p), Some(b)) = (pw.upgrade(), bw.upgrade()) else {
                return;
            };
            // Como en la bandeja de Windows: el programa se entera de que el mouse esta encima
            if indice >= 0 {
                if let Some(ic) = b.get_bandeja().row_data(indice as usize) {
                    let _ = tx3.send(Accion::Encima(ic.id.to_string(), sobre));
                }
            }
            let (actual, panel) = enc.get();
            if !sobre {
                if actual == Some(indice) {
                    enc.set((None, panel));
                }
                rev();
                return;
            }
            enc.set((Some(indice), panel));
            if indice < 0 {
                p.set_modo(1);
                c.pintar();
            } else {
                match b.get_bandeja().row_data(indice as usize) {
                    Some(ic) => {
                        if p.get_icono().id != ic.id {
                            p.set_confirmar_salida(false);
                        }
                        p.set_modo(0);
                        p.set_icono(ic);
                    }
                    None => return,
                }
            }
            ubicar(&p, &m, barra, y);
            monitores::mostrar(&tit, true);
            // El alto recien es el bueno cuando Slint termina de armar el contenido nuevo
            let pw = p.as_weak();
            slint::Timer::single_shot(Duration::from_millis(30), move || {
                if let Some(p) = pw.upgrade() {
                    ubicar(&p, &m, barra, y);
                }
            });
            rev();
        });

        let (enc, rev) = (encima.clone(), revisar.clone());
        p.on_encima(move |sobre| {
            let (actual, _) = enc.get();
            enc.set((actual, sobre));
            rev();
        });

        // Arrastrar un icono en la barra lo cambia de lugar
        let c = ctx.clone();
        b.on_bandeja_mover(move |clave, destino| c.mover_a(&clave, destino.max(0) as usize));
        let (c, tit) = (ctx.clone(), titulo.clone());
        p.on_salir(move |id| {
            c.salir(&id);
            monitores::mostrar(&tit, false);
        });

        let (c, tit) = (ctx.clone(), titulo.clone());
        p.on_ocultar(move |clave| {
            c.cambiar_ocultos(|o| {
                if !o.iter().any(|x| x == clave.as_str()) {
                    o.push(clave.to_string());
                }
            });
            monitores::mostrar(&tit, false);
        });
        let (c, tit, pw) = (ctx.clone(), titulo.clone(), p.as_weak());
        p.on_mostrar(move |clave| {
            c.cambiar_ocultos(|o| o.retain(|x| x != clave.as_str()));
            match pw.upgrade() {
                Some(p) if c.hay_ocultos() => {
                    let alto = p.get_alto();
                    p.window().set_size(slint::LogicalSize::new(280.0, alto));
                }
                _ => monitores::mostrar(&tit, false),
            }
        });
    }
    Ok(paneles)
}

/// Pone el panel al lado de la barra, alineado con el icono, sin salirse de la pantalla.
fn ubicar(p: &PanelBandeja, m: &Monitor, barra: f32, y: f32) {
    let alto = p.get_alto();
    p.window().set_size(slint::LogicalSize::new(280.0, alto));
    let k = m.escala;
    let arriba = m.y + ((y - 12.0) * k).round() as i32;
    let tope = m.y + m.alto - ((alto + 10.0) * k).round() as i32;
    p.window().set_position(slint::PhysicalPosition::new(
        m.x + ((barra + 6.0) * k).round() as i32,
        arriba.min(tope),
    ));
}
