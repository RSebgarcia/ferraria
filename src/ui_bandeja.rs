//! La bandeja en la interfaz (CAE-21, CAE-65): pinta los iconos en cada barra y muestra su tooltip.
//! Se comporta como la de Stellaria: los clics van directo al programa (el derecho abre su menu
//! con nuestro estilo, CAE-116), al pasar el mouse aparece solo el texto de ayuda, y si hay mas de 4 iconos se pliegan
//! detras de una flecha. El orden se elige arrastrando y se recuerda.

use crate::ajustes::{si, Opcion};
use crate::apps;
use crate::bandeja::{self, Accion, Icono};
use crate::config::{Lado, Medidas};
use crate::idioma::{frase, tr};
use crate::monitores::{self, Monitor};
use crate::{estado, novedades, sistema, ui_menu, ui_tareas, Barra, IconoBandeja, PanelBandeja};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

/// Cuantos iconos se ven con la bandeja plegada (como `trayVisibleCount` de Stellaria).
const A_LA_VISTA: usize = 4;

/// Todo lo que hace falta para redibujar la bandeja; se puede mandar entre hilos.
#[derive(Clone)]
struct Contexto {
    barras: Vec<Weak<Barra>>,
    iconos: Arc<Mutex<Vec<Icono>>>,
    /// Orden elegido; se guarda en ferraria-estado.toml
    estado: Arc<Mutex<estado::Estado>>,
}

/// `lado`: los pixeles de pantalla que ocupa el icono en esa barra (CAE-86).
fn a_slint(i: &Icono, lado: u32) -> IconoBandeja {
    IconoBandeja {
        id: i.id.clone().into(),
        clave: i.clave.clone().into(),
        nombre: i.nombre.clone().into(),
        texto: i.texto.clone().into(),
        imagen: i
            .imagen
            .as_ref()
            .map(|img| Image::from_rgba8(apps::achicar(img, lado)))
            .unwrap_or_default(),
        nueva: novedades::en_bandeja(|| i.ruta()),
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

    /// Los que no se ocultaron (CAE-116).
    fn visibles(&self) -> Vec<Icono> {
        let mut v = self.ordenados();
        if let Ok(e) = self.estado.lock() {
            v.retain(|i| !e.bandeja_ocultos.contains(&i.clave));
        }
        v
    }

    /// Redibuja la bandeja de todas las barras; cada una puede estar desplegada o no.
    fn pintar(&self) {
        let iconos = self.visibles();
        let plegable = iconos.len() > A_LA_VISTA && si(Opcion::Plegar);
        for b in self.barras.iter().filter_map(|b| b.upgrade()) {
            // Se dibujan a 17 px (ui/barra.slint)
            let lado = (17.0 * b.get_escala()).round() as u32;
            let todos: Vec<IconoBandeja> = iconos.iter().map(|i| a_slint(i, lado)).collect();
            let cuantos = if plegable && !b.get_expandida() {
                A_LA_VISTA
            } else {
                todos.len()
            };
            b.set_plegada_nueva(todos[cuantos..].iter().any(|i| i.nueva));
            b.set_bandeja(ModelRc::new(VecModel::from(todos[..cuantos].to_vec())));
            b.set_plegable(plegable);
        }
    }

    /// Lleva un icono al lugar `destino` y guarda el orden.
    fn mover_a(&self, clave: &str, destino: usize) {
        let mut claves: Vec<String> = self.visibles().into_iter().map(|i| i.clave).collect();
        let Some(desde) = claves.iter().position(|c| c == clave) else {
            return;
        };
        let movido = claves.remove(desde);
        claves.insert(destino.min(claves.len()), movido);
        if let Ok(mut e) = self.estado.lock() {
            // Se recuerdan tambien los de antes que hoy no estan abiertos, al final
            let viejos: Vec<String> = e
                .orden
                .iter()
                .filter(|c| !claves.contains(c))
                .cloned()
                .collect();
            e.orden = claves.into_iter().chain(viejos).collect();
            estado::cambiar(|g| g.orden = e.orden.clone());
        }
        self.pintar();
    }

    /// Cuantos iconos quedan plegados detras de la flecha.
    fn plegados(&self) -> usize {
        self.visibles().len().saturating_sub(A_LA_VISTA)
    }
}

/// Cambio si se pliega (CAE-60) o que iconos van marcados (CAE-111). En el hilo de las ventanas.
pub fn repintar() {
    if let Some(c) = LA_BANDEJA.with_borrow(|c| c.clone()) {
        c.pintar();
    }
}

/// Saca un icono de la barra, o lo devuelve (CAE-116). El programa sigue abierto.
pub fn ocultar(clave: &str, si: bool) {
    let Some(c) = LA_BANDEJA.with_borrow(|c| c.clone()) else {
        return;
    };
    if let Ok(mut e) = c.estado.lock() {
        e.bandeja_ocultos.retain(|o| o != clave);
        if si {
            e.bandeja_ocultos.push(clave.into());
        }
        estado::cambiar(|g| g.bandeja_ocultos = e.bandeja_ocultos.clone());
    }
    c.pintar();
}

/// Los ocultos: su clave y como se llaman.
pub fn ocultos() -> Vec<(String, String)> {
    let Some(c) = LA_BANDEJA.with_borrow(|c| c.clone()) else {
        return Vec::new();
    };
    let hay = c.ordenados();
    let claves = (c.estado.lock())
        .map(|e| e.bandeja_ocultos.clone())
        .unwrap_or_default();
    let nombre = |k: &str| match hay.iter().find(|i| i.clave == k) {
        Some(i) => i.nombre.clone(),
        // Cerrado: queda la clave, que es el nombre en minusculas
        None => k.strip_prefix("n:").unwrap_or(tr("Tray icon")).into(),
    };
    claves.into_iter().map(|k| (nombre(&k), k)).collect()
}

thread_local! {
    static LA_BANDEJA: RefCell<Option<Contexto>> = const { RefCell::new(None) };
}

/// Arranca la bandeja: lee los iconos, los pinta en las barras y arma un tooltip por monitor.
pub fn armar(
    barras: &[Barra],
    mons: &[Monitor],
    colores: (slint::Color, slint::Color, slint::Color),
    med: Medidas,
) -> Result<Vec<PanelBandeja>, slint::PlatformError> {
    let mut globos = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let p = PanelBandeja::new()?;
        p.set_nombre(format!("ferraria-bandeja-{i}").into());
        p.set_superficie(colores.0);
        p.set_primario(colores.1);
        p.set_texto(colores.2);
        p.window()
            .set_position(slint::PhysicalPosition::new(m.x, m.y));
        p.show()?;
        globos.push(p);
    }
    let ctx = Contexto {
        barras: barras.iter().map(|b| b.as_weak()).collect(),
        iconos: Arc::new(Mutex::new(Vec::new())),
        estado: Arc::new(Mutex::new(estado::leer())),
    };

    LA_BANDEJA.set(Some(ctx.clone()));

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
                "medio" => Accion::ClicMedio(id),
                _ => Accion::ClicIzquierdo(id),
            });
        };

    for (i, (b, p)) in barras.iter().zip(&globos).enumerate() {
        let m = mons[i];
        let titulo = format!("ferraria-bandeja-{i}");

        let (tx1, c, tit) = (tx.clone(), ctx.clone(), titulo.clone());
        b.on_bandeja_clic(move |id, como| {
            let icono = c.visibles().into_iter().find(|i| i.id == id.as_str());
            match (icono, como.as_str()) {
                (Some(ic), "der") => {
                    monitores::mostrar(&tit, false);
                    let y = ui_tareas::a_lo_largo(&m, med.lado) / m.escala;
                    ui_menu::abrir(i, y, ic, &tx1);
                }
                (Some(ic), "izq") if ic.de_windows().is_some() => {
                    sistema::abrir(ic.de_windows().unwrap_or_default());
                }
                _ => clic(&tx1, id, como),
            }
        });

        // Mouse sobre un icono (o la flecha): el programa se entera, como con la bandeja de
        // Windows, y aparece el tooltip al lado; al salir, se va.
        let (pw, bw, c, tit, tx2) = (
            p.as_weak(),
            b.as_weak(),
            ctx.clone(),
            titulo.clone(),
            tx.clone(),
        );
        b.on_bandeja_encima(move |indice, sobre, y| {
            let (Some(p), Some(b)) = (pw.upgrade(), bw.upgrade()) else {
                return;
            };
            let icono = (indice >= 0)
                .then(|| b.get_bandeja().row_data(indice as usize))
                .flatten();
            if let Some(ic) = &icono {
                let _ = tx2.send(Accion::Encima(ic.id.to_string(), sobre));
            }
            if !sobre {
                monitores::mostrar(&tit, false);
                return;
            }
            let ayuda = match &icono {
                Some(ic) if !ic.texto.is_empty() => ic.texto.to_string(),
                Some(ic) => ic.nombre.to_string(),
                None if b.get_expandida() => tr("Collapse").into(),
                None => frase("{} more", &[&c.plegados()]),
            };
            self::ayuda(&p, i, &m, &med, &ayuda, y + 11.0);
        });

        // La flecha despliega o pliega los iconos de esta barra
        let (bw, c, tit) = (b.as_weak(), ctx.clone(), titulo.clone());
        b.on_bandeja_plegar(move || {
            if let Some(b) = bw.upgrade() {
                b.set_expandida(!b.get_expandida());
                c.pintar();
                monitores::mostrar(&tit, false);
            }
        });

        // Arrastrar un icono en la barra lo cambia de lugar
        let c = ctx.clone();
        b.on_bandeja_mover(move |clave, destino| c.mover_a(&clave, destino.max(0) as usize));
    }
    Ok(globos)
}

/// Muestra el tooltip del monitor `i` con ese texto, centrado con el icono (que esta en `y`, a lo largo de la
/// barra); sin texto, lo esconde.
pub fn ayuda(p: &PanelBandeja, i: usize, m: &Monitor, med: &Medidas, texto: &str, y: f32) {
    let titulo = format!("ferraria-bandeja-{i}");
    if texto.is_empty() {
        monitores::mostrar(&titulo, false);
        return;
    }
    p.set_ayuda(texto.into());
    ubicar(p, m, med, y);
    monitores::mostrar(&titulo, true);
    // El tamano recien es el bueno cuando Slint termina de acomodar el texto nuevo
    let (pw, m, med) = (p.as_weak(), *m, *med);
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        if let Some(p) = pw.upgrade() {
            ubicar(&p, &m, &med, y);
        }
    });
}

/// Pone el tooltip al lado de la barra, centrado con el icono, sin salirse de la pantalla.
fn ubicar(p: &PanelBandeja, m: &Monitor, med: &Medidas, y: f32) {
    let (ancho, alto) = (p.get_ancho(), p.get_alto());
    crate::tamano::medir(p.window(), ancho, alto);
    let k = m.escala;
    let px = |v: f32| (v * k).round() as i32;
    let (separa, aire) = (px(med.barra + 8.0), px(10.0));
    // Centrado con el icono, sin salirse
    let lugar = |mide: f32, desde: i32, largo: i32| {
        let tope = desde + largo - px(mide) - aire;
        (desde + px(y - mide / 2.0)).min(tope).max(desde + aire)
    };
    let (x, y) = match med.lado {
        Lado::Izquierda => (m.x + separa, lugar(alto, m.y, m.alto)),
        Lado::Arriba => (lugar(ancho, m.x, m.ancho), m.y + separa),
        Lado::Derecha => (m.x + m.ancho - separa - px(ancho), lugar(alto, m.y, m.alto)),
        Lado::Abajo => (lugar(ancho, m.x, m.ancho), m.y + m.alto - separa - px(alto)),
    };
    p.window().set_position(slint::PhysicalPosition::new(x, y));
}
