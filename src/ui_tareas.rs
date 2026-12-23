//! Las tareas agrupadas (CAE-71): al pasar el mouse por un programa con varias ventanas, o por un
//! navegador, sale de la barra un cajon con la lista de ventanas o pestanas para elegir.
//! Arriba va la vista previa de cada ventana, con maximizar y cerrar; sale tambien con una sola (CAE-84).

use crate::config::{self, Config, Lado, Medidas};
use crate::idioma::{frase, tr};
use crate::miniatura::Miniatura;
use crate::monitores::{self, Monitor};
use crate::pestanas::{Fila, Pestanas, Ventana};
use crate::ui_arrastre::Flotante;
use crate::{ui_soltar, ventanas, Barra, FilaTarea, PanelTareas, VistaTarea};
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Las ventanas de un programa en un monitor, de la ultima usada a la mas vieja.
#[derive(Clone)]
pub struct Grupo {
    pub nombre: String,
    pub navegador: bool,
    /// Tiene algo sin ver (CAE-111)
    pub nueva: bool,
    pub ventanas: Vec<Ventana>,
}

/// Los grupos de cada monitor, por la clave del programa.
pub type Grupos = Arc<Mutex<Vec<HashMap<String, Grupo>>>>;

/// Medidas del cajon, en px logicos; las mismas que ui/panel-tareas.slint.
const ANCHO: f32 = 320.0;
const CABECERA: f32 = 44.0;
const FILA: f32 = 34.0;
const PIE: f32 = 10.0;
/// Lo que ocupa cada vista previa con su titulo, y cuantas como mucho (CAE-84).
const VISTA: f32 = 212.0;
const VISTAS: usize = 3;
/// El recuadro donde Windows dibuja la vista previa.
const PREVIA: (f32, f32) = (288.0, 162.0);

/// Donde queda un cajon, en px logicos: su tamano y donde empieza a lo largo de la barra, desde arriba o,
/// con la barra acostada, desde la izquierda (CAE-121, CAE-130).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Caja {
    pub ancho: f32,
    pub alto: f32,
    pub desde: f32,
}

/// Donde va el cajon de un monitor.
#[derive(Clone, Copy)]
pub struct Lugar {
    pub m: Monitor,
    /// En que borde esta la barra (CAE-130, CAE-142)
    pub lado: Lado,
    barra: f32,
    borde: f32,
    radio: f32,
    /// La altura de un icono la dice la barra, con su escala (CAE-92): por esto se pasa a la de aca
    de_barra: f32,
}

impl Lugar {
    pub fn nuevo(m: Monitor, cfg: &Config, b: &Barra) -> Lugar {
        Lugar {
            m,
            lado: cfg.medidas.lado,
            barra: cfg.medidas.barra,
            borde: cfg.medidas.borde,
            radio: cfg.medidas.cajones,
            de_barra: b.get_escala() / m.escala,
        }
    }

    fn medir(&self, vistas: usize, filas: usize, y: f32) -> Caja {
        let alto = CABECERA + vistas as f32 * VISTA + filas as f32 * FILA + PIE;
        self.caja(ANCHO, alto, y)
    }

    /// Al lado de la barra y centrado con el icono (que esta en `y`, a lo largo), sin salirse de la pantalla.
    pub fn poner(&self, w: &slint::Window, ancho: f32, alto: f32, y: f32) {
        self.aplicar(w, self.caja(ancho, alto, y));
    }

    /// Donde iria un cajon de ese contenido, con sus dos curvas.
    pub fn caja(&self, ancho: f32, alto: f32, y: f32) -> Caja {
        let y = y * self.de_barra;
        let afuera = self.borde + self.radio;
        let (inicio, fin) = (afuera, self.largo() - afuera);
        let lugar = |mide: f32| (y - mide / 2.0).min(fin - mide).max(inicio) - self.radio;
        if self.lado.acostado() {
            let ancho = ancho.min(fin - inicio);
            let pantalla = self.m.alto as f32 / self.m.escala;
            return Caja {
                ancho: ancho + 2.0 * self.radio,
                alto: alto.min(pantalla - self.separa() - afuera),
                desde: lugar(ancho),
            };
        }
        let alto = alto.min(fin - inicio);
        Caja {
            ancho,
            alto: alto + 2.0 * self.radio,
            desde: lugar(alto),
        }
    }

    /// Lo que mide la pantalla a lo largo de la barra.
    fn largo(&self) -> f32 {
        let m = &self.m;
        (if self.lado.acostado() {
            m.ancho
        } else {
            m.alto
        }) as f32
            / m.escala
    }

    /// Del borde de la pantalla al cajon: la barra y la costura del marco.
    fn separa(&self) -> f32 {
        self.barra + 2.0 * self.de_barra
    }

    /// Toda la franja al lado de la barra donde puede ir un cajon, con el largo en px del panel (que se
    /// dibuja con escala `sf`) (CAE-121). `grueso` es lo que se aleja de la barra.
    pub fn franja(&self, sf: f32, grueso: f32) -> Caja {
        let largo = (self.largo() - 2.0 * self.borde) * self.m.escala / sf;
        let (ancho, alto) = if self.lado.acostado() {
            (largo, grueso)
        } else {
            (grueso, largo)
        };
        Caja {
            ancho,
            alto,
            desde: self.borde,
        }
    }

    pub fn aplicar(&self, w: &slint::Window, c: Caja) {
        let (m, k) = (&self.m, self.m.escala);
        crate::tamano::medir(w, c.ancho, c.alto);
        let (separa, desde) = (
            (self.separa() * k).round() as i32,
            (c.desde * k).round() as i32,
        );
        // A la derecha y abajo queda pegado a la barra y crece para el otro lado
        let sf = w.scale_factor();
        let (ancho, alto) = ((c.ancho * sf).round() as i32, (c.alto * sf).round() as i32);
        w.set_position(match self.lado {
            Lado::Izquierda => slint::PhysicalPosition::new(m.x + separa, m.y + desde),
            Lado::Arriba => slint::PhysicalPosition::new(m.x + desde, m.y + separa),
            Lado::Derecha => {
                slint::PhysicalPosition::new(m.x + m.ancho - separa - ancho, m.y + desde)
            }
            Lado::Abajo => slint::PhysicalPosition::new(m.x + desde, m.y + m.alto - separa - alto),
        });
    }
}

/// El cajon de un monitor.
struct Lista {
    panel: Weak<PanelTareas>,
    titulo: String,
    indice: usize,
    lugar: Lugar,
    grupos: Grupos,
    pestanas: Rc<Pestanas>,
    /// El numero de la ultima lista pedida, unico entre todos los monitores.
    series: Rc<Cell<i32>>,
    /// Si el mouse esta sobre el icono y sobre el cajon.
    encima: Cell<(bool, bool)>,
    /// El programa que se muestra y la altura de su icono.
    clave: RefCell<String>,
    y: Cell<f32>,
    espera: slint::Timer,
    /// Las ventanas que tienen vista previa, y sus vistas
    vistas: RefCell<Vec<isize>>,
    previas: RefCell<Vec<Miniatura>>,
}

/// Que hay en el cajon a esa altura (px desde donde empieza el panel): una vista previa o, contando despues de ellas,
/// un renglon. `corrida` es lo que se desplazo la lista (CAE-151).
fn en_el_cajon(y: f32, vistas: usize, filas: usize, corrida: f32) -> Option<usize> {
    let y = y - CABECERA;
    let de_vistas = vistas as f32 * VISTA;
    if y < 0.0 {
        None
    } else if y < de_vistas {
        Some((y / VISTA) as usize)
    } else {
        let i = ((y - de_vistas - corrida) / FILA) as usize;
        (i < filas).then_some(vistas + i)
    }
}

/// Lo que esta por abrirse con un archivo encima (CAE-151): recien cuando se queda la espera entera en lo mismo.
#[derive(Default)]
struct PorAbrir<T> {
    cual: RefCell<Option<T>>,
    espera: slint::Timer,
}

impl<T: Clone + PartialEq + 'static> PorAbrir<T> {
    /// El arrastre esta sobre `cual`. Devuelve si cambio; si se queda ahi, llama a `abrir`.
    fn sobre(&self, cual: Option<T>, abrir: impl Fn(T) + 'static) -> bool {
        if *self.cual.borrow() == cual {
            return false;
        }
        self.espera.stop();
        if let Some(c) = cual.clone() {
            let f = move || abrir(c.clone());
            self.espera
                .start(slint::TimerMode::SingleShot, ui_soltar::ESPERA, f);
        }
        *self.cual.borrow_mut() = cual;
        true
    }
}

impl Lista {
    /// Un archivo arrastrado paso sobre la barra: su ventana viene adelante o, si tiene varias, sale la lista.
    fn archivo_en_barra(
        self: &Rc<Self>,
        b: &Barra,
        punto: Option<(i32, i32)>,
        por_abrir: &PorAbrir<slint::SharedString>,
        traer: &Arc<dyn Fn(isize) + Send + Sync>,
    ) {
        let m = &self.lugar.m;
        let a_lo_largo = |(x, y)| {
            let px = if self.lugar.lado.acostado() {
                x - m.x
            } else {
                y - m.y
            };
            px as f32 / b.get_escala()
        };
        let i = punto.map_or(-1, |p| b.invoke_tarea_en(a_lo_largo(p)));
        let tarea = usize::try_from(i)
            .ok()
            .and_then(|i| b.get_tareas().row_data(i));
        let cual = tarea.map(|t| t.clave);
        let (l, bw, traer) = (self.clone(), b.as_weak(), traer.clone());
        let abrir = move |clave: slint::SharedString| {
            let Some(b) = bw.upgrade() else { return };
            b.set_por_abrir("".into());
            match l.grupo(&clave).as_ref().map(|g| g.ventanas.as_slice()) {
                Some([v]) => {
                    let (t, h) = (traer.clone(), v.hwnd);
                    std::thread::spawn(move || t(h));
                }
                // El centro del icono, como en ui/barra.slint
                Some(_) => l.sobre_icono(&clave, b.invoke_tarea_centro(i)),
                None => {}
            }
        };
        if por_abrir.sobre(cual.clone(), abrir) {
            b.set_por_abrir(cual.unwrap_or_default());
            if self.abierto() || self.encima.get().0 {
                self.sobre_icono("", 0.0);
            }
        }
    }

    /// Lo mismo sobre la lista: la ventana o la pestana donde se queda.
    fn archivo_en_cajon(self: &Rc<Self>, punto: Option<(i32, i32)>, por_abrir: &PorAbrir<usize>) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        let vistas = self.vistas.borrow().len();
        let cual = punto.filter(|_| p.get_abierto()).and_then(|(_, y)| {
            let y = (y - p.window().position().y) as f32 / p.window().scale_factor();
            let filas = p.get_filas().row_count();
            en_el_cajon(y - p.get_panel_arriba(), vistas, filas, p.get_corrida())
        });
        if punto.is_some() != self.encima.get().1 {
            self.sobre_cajon(punto.is_some());
        }
        let pw = p.as_weak();
        let abrir = move |i: usize| {
            let Some(p) = pw.upgrade() else { return };
            p.set_por_abrir(-1);
            if i < vistas {
                p.invoke_vista_elegir(i as i32);
            } else {
                p.invoke_elegir((i - vistas) as i32);
            }
        };
        if por_abrir.sobre(cual, abrir) {
            p.set_por_abrir(cual.map_or(-1, |i| i as i32));
        }
    }

    fn grupo(&self, clave: &str) -> Option<Grupo> {
        let g = self.grupos.lock().ok()?;
        g.get(self.indice)?.get(clave).cloned()
    }

    fn abierto(&self) -> bool {
        self.panel.upgrade().is_some_and(|p| p.get_abierto())
    }

    /// Pide la lista del programa y, cuando llega, la muestra.
    fn leer(&self) {
        let (Some(p), Some(g)) = (self.panel.upgrade(), self.grupo(&self.clave.borrow())) else {
            return;
        };
        // Cada lista lleva su numero: si al llegar ya se pidio otra, esta se descarta
        let serie = self.series.get() + 1;
        self.series.set(serie);
        p.set_pedida(serie);
        let (pw, lugar, y, titulo) = (
            self.panel.clone(),
            self.lugar,
            self.y.get(),
            self.titulo.clone(),
        );
        let (nombre, navegador, nueva) = (g.nombre, g.navegador, g.nueva);
        // Las vistas previas nacen invisibles; se ven cuando el cajon sale
        let con_vistas: Vec<_> = g.ventanas.iter().take(VISTAS).cloned().collect();
        let mia = monitores::ventana(&self.titulo);
        *self.previas.borrow_mut() = con_vistas
            .iter()
            .filter_map(|v| Miniatura::nueva(mia, v.hwnd))
            .collect();
        *self.vistas.borrow_mut() = con_vistas.iter().map(|v| v.hwnd).collect();
        let vistas: Vec<VistaTarea> = con_vistas
            .iter()
            .map(|v| VistaTarea {
                titulo: v.titulo.clone().into(),
                maximizada: ventanas::maximizada(v.hwnd),
            })
            .collect();
        // Las ventanas ya estan en las vistas: la lista queda para las pestanas o si son demasiadas
        let lista = navegador || g.ventanas.len() > VISTAS;
        let cuantas = g.ventanas.len();
        self.pestanas.leer(serie, g.ventanas, navegador, move |f| {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(p) = pw.upgrade().filter(|p| p.get_pedida() == serie) {
                    let n = if navegador { f.len() } else { cuantas };
                    let f = if lista { f } else { Vec::new() };
                    p.set_programa(nombre.into());
                    let mas = if nueva { tr(" · new activity") } else { "" };
                    p.set_detalle((detalle(n, navegador) + mas).into());
                    let caja = lugar.medir(vistas.len(), f.len(), y);
                    p.set_vistas(ModelRc::new(VecModel::from(vistas)));
                    p.set_filas(ModelRc::new(VecModel::from(a_slint(f))));
                    p.set_serie(serie);
                    crate::pase::ir(&titulo, &p, lugar, caja, y, p.get_abierto());
                    monitores::mostrar(&titulo, true);
                    p.set_abierto(true);
                }
            });
        });
    }

    fn cerrar(self: &Rc<Self>) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        p.set_pedida(0);
        p.set_abierto(false);
        let yo = self.clone();
        // El cajon tarda 350 ms en esconderse; recien ahi se va la ventana
        self.espera.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(360),
            move || {
                crate::pase::olvidar(&yo.titulo);
                monitores::mostrar(&yo.titulo, false);
                yo.previas.borrow_mut().clear();
                yo.encima.set((yo.encima.get().0, false));
                yo.pestanas.soltar(p.get_serie());
            },
        );
    }

    /// El mouse se fue: se cierra si no vuelve enseguida (hay que poder cruzar del icono al cajon).
    fn quizas_cerrar(self: &Rc<Self>) {
        let yo = self.clone();
        self.espera.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(250),
            move || yo.cerrar(),
        );
    }

    /// Las vistas previas acompanan al cajon mientras sale.
    fn mover_previas(&self) {
        let Some(p) = self.panel.upgrade() else {
            return;
        };
        let k = self.lugar.m.escala;
        let (x, y, paso) = (p.get_previa_x(), p.get_previa_y(), p.get_vista());
        for (i, m) in self.previas.borrow().iter().enumerate() {
            let arriba = y + i as f32 * paso;
            let caja = (x * k, arriba * k, PREVIA.0 * k, PREVIA.1 * k);
            m.poner(caja, p.get_previa_opacidad());
        }
    }

    fn vista(&self, i: i32) -> Option<isize> {
        self.vistas.borrow().get(usize::try_from(i).ok()?).copied()
    }

    /// Cuando el programa ya la cerro, se vuelve a leer; si era la ultima, se va el cajon.
    fn releer(self: &Rc<Self>) {
        let l = self.clone();
        slint::Timer::single_shot(Duration::from_millis(450), move || {
            if !l.abierto() {
                return;
            }
            if l.grupo(&l.clave.borrow()).is_some() {
                l.leer();
            } else {
                l.cerrar();
            }
        });
    }

    /// El mouse esta sobre el icono de `clave` ("" = salio de los iconos).
    fn sobre_icono(self: &Rc<Self>, clave: &str, y: f32) {
        let con_lista = self.grupo(clave).is_some();
        let en_cajon = self.encima.get().1;
        self.encima.set((con_lista, en_cajon));
        if !con_lista {
            if !en_cajon {
                self.quizas_cerrar();
            }
            return;
        }
        *self.clave.borrow_mut() = clave.to_string();
        self.y.set(y);
        // Un respiro: cruzar la barra con el mouse no abre todo a su paso
        let yo = self.clone();
        self.espera.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(120),
            move || yo.leer(),
        );
    }

    fn sobre_cajon(self: &Rc<Self>, v: bool) {
        let en_icono = self.encima.get().0;
        self.encima.set((en_icono, v));
        // Si ya se esta cerrando, sigue
        if !self.abierto() {
            return;
        }
        if v {
            self.espera.stop();
        } else if !en_icono {
            self.quizas_cerrar();
        }
    }
}

/// Que espacio hay bajo el mouse: el numero de barra y el de espacio (CAE-74).
fn espacio_bajo_el_mouse(
    barras: &[Weak<Barra>],
    mons: &[Monitor],
    med: &Medidas,
) -> Option<(usize, usize)> {
    let i = pantalla_bajo_el_mouse(mons).filter(|&i| en_la_barra(&mons[i], med))?;
    let b = barras[i].upgrade()?;
    let e = b.invoke_espacio_en(a_lo_largo(&mons[i], med.lado) / b.get_escala());
    usize::try_from(e).ok().map(|e| (i, e))
}

/// Donde esta el mouse a lo largo de la barra de ese monitor, en pixeles.
pub fn a_lo_largo(m: &Monitor, lado: Lado) -> f32 {
    let (x, y) = monitores::mouse();
    (if lado.acostado() { x - m.x } else { y - m.y }) as f32
}

/// Si el mouse, que esta en ese monitor, esta sobre su barra.
fn en_la_barra(m: &Monitor, med: &Medidas) -> bool {
    let (x, y) = monitores::mouse();
    let del_borde = match med.lado {
        Lado::Izquierda => x - m.x,
        Lado::Arriba => y - m.y,
        Lado::Derecha => m.x + m.ancho - 1 - x,
        Lado::Abajo => m.y + m.alto - 1 - y,
    };
    del_borde < (med.barra * m.escala) as i32
}

/// La pantalla donde esta el mouse.
fn pantalla_bajo_el_mouse(mons: &[Monitor]) -> Option<usize> {
    let (x, y) = monitores::mouse();
    mons.iter()
        .position(|m| (m.x..m.x + m.ancho).contains(&x) && (m.y..m.y + m.alto).contains(&y))
}

/// Dibuja los espacios de la barra: el que se ve y los que tienen ventanas (CAE-77). Los vacios, solo
/// mientras se arrastra una tarea. De los escritorios de Windows no se sabe si estan en uso: van todos.
pub fn poner_espacios(b: &Barra) {
    let vacios = b.get_con_vacios() || !b.get_tareas_movibles();
    let lista: Vec<_> = b
        .get_espacios_todos()
        .iter()
        .filter(|p| vacios || p.estado > 0)
        .collect();
    let foco = lista.iter().position(|p| p.estado >= 2);
    b.set_foco_tenue(foco.is_some_and(|i| lista[i].estado == 3));
    b.set_foco(foco.map_or(-1, |i| i as i32));
    b.set_espacios(slint::ModelRc::new(slint::VecModel::from(lista)));
}

/// Muestra u oculta los espacios vacios en todas las barras.
fn con_vacios(barras: &[Weak<Barra>], v: bool) {
    for b in barras.iter().filter_map(|b| b.upgrade()) {
        if b.get_con_vacios() != v {
            b.set_con_vacios(v);
            poner_espacios(&b);
        }
    }
}

fn resaltar(barras: &[Weak<Barra>], destino: Option<(usize, usize)>) {
    for (i, b) in barras.iter().enumerate() {
        if let Some(b) = b.upgrade() {
            b.set_destino(destino.filter(|d| d.0 == i).map_or(-1, |d| d.1 as i32));
        }
    }
}

fn detalle(n: usize, navegador: bool) -> String {
    match (n, navegador) {
        (1, true) => tr("1 tab").into(),
        (1, false) => tr("1 window").into(),
        (_, true) => frase("{} tabs", &[&n]),
        (_, false) => frase("{} windows", &[&n]),
    }
}

fn a_slint(filas: Vec<Fila>) -> Vec<FilaTarea> {
    filas
        .into_iter()
        .map(|f| FilaTarea {
            titulo: f.titulo.into(),
            activa: f.activa,
            corte: f.corte,
        })
        .collect()
}

/// Arma el cajon de cada monitor y conecta los clics de las tareas. `traer` trae una ventana al frente y
/// `mover` lleva ventanas a un espacio, por su nombre; las dos pueden tardar.
pub fn armar(
    barras: &[Barra],
    mons: &[Monitor],
    cfg: &Config,
    grupos: Grupos,
    traer: Arc<dyn Fn(isize) + Send + Sync>,
    mover: Arc<dyn Fn(Vec<isize>, String) + Send + Sync>,
    flotante: Rc<Flotante>,
) -> Result<Vec<PanelTareas>, slint::PlatformError> {
    let pestanas = Rc::new(Pestanas::arrancar(traer.clone()));
    let series = Rc::new(Cell::new(0));
    let todas: Rc<Vec<_>> = Rc::new(barras.iter().map(|b| b.as_weak()).collect());
    let lugares = Rc::new(mons.to_vec());
    let mut paneles = Vec::new();
    for (i, (b, m)) in barras.iter().zip(mons).enumerate() {
        let p = PanelTareas::new()?;
        let titulo = b.get_nombre().replace("barra", "tareas");
        p.set_nombre(titulo.clone().into());
        p.set_superficie(config::color(&cfg.colores.superficie));
        p.set_texto(config::color(&cfg.colores.texto));
        p.set_radio(cfg.medidas.cajones);
        p.set_animar(cfg.movimiento.animaciones);
        let lugar = Lugar::nuevo(*m, cfg, b);
        p.set_lado(lugar.lado as i32);
        lugar.aplicar(p.window(), lugar.medir(0, 1, 0.0));
        p.show()?;

        let lista = Rc::new(Lista {
            panel: p.as_weak(),
            titulo,
            indice: i,
            lugar,
            grupos: grupos.clone(),
            pestanas: pestanas.clone(),
            series: series.clone(),
            encima: Cell::new((false, false)),
            clave: RefCell::default(),
            y: Cell::new(0.0),
            espera: slint::Timer::default(),
            vistas: RefCell::default(),
            previas: RefCell::default(),
        });

        let l = lista.clone();
        b.on_tarea_encima(move |clave, y| l.sobre_icono(&clave, y));
        let l = lista.clone();
        p.on_encima(move |v| l.sobre_cajon(v));

        // Un archivo arrastrado desde otro programa (CAE-151)
        let (l, bw, t) = (lista.clone(), b.as_weak(), traer.clone());
        let por_abrir = PorAbrir::default();
        ui_soltar::recibir(b.get_nombre().into(), move |punto| {
            if let Some(b) = bw.upgrade() {
                l.archivo_en_barra(&b, punto, &por_abrir, &t);
            }
        });
        let (l, por_abrir) = (lista.clone(), PorAbrir::default());
        ui_soltar::recibir(lista.titulo.clone(), move |punto| {
            l.archivo_en_cajon(punto, &por_abrir)
        });

        // Clic en el icono: la ultima ventana usada del programa. Si ya esta al frente, se minimiza
        // (CAE-124); la barra no toma el teclado, asi que la del frente sigue siendo la del programa
        let (l, t) = (lista.clone(), traer.clone());
        b.on_tarea_clic(move |clave| {
            let Some(g) = l.grupo(&clave) else { return };
            let frente = ventanas::activa();
            if g.ventanas.iter().any(|v| v.hwnd == frente) {
                ventanas::minimizar(frente);
            } else if let Some(v) = g.ventanas.first().cloned() {
                let t = t.clone();
                std::thread::spawn(move || t(v.hwnd));
            }
        });
        // Arrastrarla hasta un espacio, de esta barra o de la otra, lleva ahi sus ventanas (CAE-74).
        // En cualquier otra parte de la otra pantalla, al espacio que se ve ahi (CAE-75)
        let (l, todas1, lugares) = (lista.clone(), todas.clone(), lugares.clone());
        let (mover, traer1, flota) = (mover.clone(), traer.clone(), flotante.clone());
        let med = cfg.medidas;
        b.on_tarea_arrastre(move |clave, soltar| {
            if l.abierto() {
                l.cerrar();
            }
            if !soltar {
                con_vacios(&todas1, true);
            }
            let visible = |i: usize| usize::try_from(todas1[i].upgrade()?.get_foco()).ok();
            // El que se ve en esta barra no cuenta: las ventanas ya estan ahi
            let destino = espacio_bajo_el_mouse(&todas1, &lugares, &med)
                .or_else(|| {
                    let i = pantalla_bajo_el_mouse(&lugares)?;
                    Some((i, visible(i)?))
                })
                .filter(|&(i, e)| i != l.indice || visible(i) != Some(e));
            let espacio = destino
                .and_then(|(i, e)| todas1[i].upgrade()?.get_espacios().row_data(e))
                .map(|p| p.nombre.to_string());
            if !soltar {
                resaltar(&todas1, destino);
                // Adentro de su barra ya se ve el icono en la mano; afuera lo sigue la miniatura
                let pantalla = pantalla_bajo_el_mouse(&lugares);
                let en_su_barra =
                    pantalla == Some(l.indice) && en_la_barra(&lugares[l.indice], &med);
                match (pantalla, l.grupo(&clave)) {
                    (Some(i), Some(g)) if !en_su_barra => flota.seguir(&g, &lugares[i], espacio),
                    _ => flota.esconder(),
                }
                return;
            }
            resaltar(&todas1, None);
            flota.esconder();
            if let (Some(n), Some(g)) = (espacio, l.grupo(&clave)) {
                let (mover, traer) = (mover.clone(), traer1.clone());
                let v: Vec<isize> = g.ventanas.iter().map(|v| v.hwnd).collect();
                // Si va a un espacio que se esta viendo, la ultima usada queda al frente
                let frente = destino
                    .filter(|&(i, e)| visible(i) == Some(e))
                    .and(v.first().copied());
                let esquina = |i: usize| (lugares[i].x, lugares[i].y);
                let (de, a) = (
                    esquina(l.indice),
                    esquina(destino.map_or(l.indice, |d| d.0)),
                );
                std::thread::spawn(move || {
                    for &h in &v {
                        ventanas::mudar_minimizada(h, de, a);
                    }
                    mover(v, n);
                    if let Some(h) = frente {
                        traer(h);
                    }
                });
            }
            // Recien aca: `destino` y `visible` cuentan los vacios
            con_vacios(&todas1, false);
        });
        let (todas2, flota) = (todas.clone(), flotante.clone());
        b.on_tarea_arrastre_cortado(move || {
            resaltar(&todas2, None);
            con_vacios(&todas2, false);
            flota.esconder();
        });
        // Clic del medio: la cierra si es la unica; con varias, se elige en la lista
        let l = lista.clone();
        b.on_tarea_cerrar(move |clave| {
            if let Some(g) = l.grupo(&clave) {
                if let [v] = g.ventanas.as_slice() {
                    ventanas::cerrar(v.hwnd);
                }
            }
        });

        let l = lista.clone();
        p.on_elegir(move |fila| {
            if let Some(p) = l.panel.upgrade() {
                l.pestanas.elegir(p.get_serie(), fila.max(0) as usize);
                l.cerrar();
            }
        });
        let l = lista.clone();
        p.on_cerrar_fila(move |fila| {
            let Some(p) = l.panel.upgrade() else { return };
            l.pestanas.cerrar(p.get_serie(), fila.max(0) as usize);
            l.releer();
        });

        // Las vistas previas (CAE-84)
        let l = lista.clone();
        p.on_previa_movio(move || l.mover_previas());
        let (t, pw) = (lista.titulo.clone(), p.as_weak());
        p.on_caja_movio(move || {
            if let Some(p) = pw.upgrade() {
                crate::pase::recortar(&t, &p);
            }
        });
        let (l, t) = (lista.clone(), traer.clone());
        p.on_vista_elegir(move |i| {
            if let Some(h) = l.vista(i) {
                let t = t.clone();
                std::thread::spawn(move || t(h));
                l.cerrar();
            }
        });
        let (l, t) = (lista.clone(), traer.clone());
        p.on_vista_maximizar(move |i| {
            if let Some(h) = l.vista(i) {
                let t = t.clone();
                std::thread::spawn(move || {
                    ventanas::alternar_maximizada(h);
                    t(h);
                });
                l.cerrar();
            }
        });
        let l = lista.clone();
        p.on_vista_cerrar(move |i| {
            if let Some(h) = l.vista(i) {
                ventanas::cerrar(h);
                l.releer();
            }
        });
        paneles.push(p);
    }
    Ok(paneles)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn que_hay_en_el_cajon() {
        // La cabecera no abre nada
        assert_eq!(en_el_cajon(20.0, 2, 3, 0.0), None);
        // Las vistas previas y, despues, los renglones
        assert_eq!(en_el_cajon(CABECERA + 1.0, 2, 3, 0.0), Some(0));
        assert_eq!(en_el_cajon(CABECERA + VISTA + 1.0, 2, 3, 0.0), Some(1));
        let filas = CABECERA + 2.0 * VISTA;
        assert_eq!(en_el_cajon(filas + 1.0, 2, 3, 0.0), Some(2));
        assert_eq!(en_el_cajon(filas + 2.0 * FILA + 1.0, 2, 3, 0.0), Some(4));
        // Mas abajo del ultimo, nada
        assert_eq!(en_el_cajon(filas + 3.0 * FILA + 1.0, 2, 3, 0.0), None);
        // Con la lista desplazada un renglon
        assert_eq!(en_el_cajon(filas + 1.0, 2, 30, -FILA), Some(3));
    }

    /// Una barra de prueba en el monitor 1, con las ventanas cuyo titulo empieza con "Soltar" agrupadas por la palabra que
    /// sigue, para arrastrarles un archivo de verdad (CAE-151). PRUEBA_LADO es el borde (0 a 3), PRUEBA_SIN_GLAZE=1 las trae sin GlazeWM y dura PRUEBA_SEGUNDOS:
    /// `cargo test arrastre_de_verdad -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn arrastre_de_verdad() {
        let numero = |v: &str, si_no: usize| {
            let n = std::env::var(v).ok().and_then(|n| n.parse().ok());
            n.unwrap_or(si_no)
        };
        crate::pruebas::motor_de_dibujo();
        let m = monitores::lista().into_iter().min_by_key(|m| m.x).unwrap();
        let mut cfg = config::interna();
        let lado = Lado::TODOS[numero("PRUEBA_LADO", 0)];
        cfg.medidas.lado = lado;
        let b = Barra::new().unwrap();
        // Otro numero que las de la instalada: las ventanas se buscan por su titulo
        b.set_nombre("ferraria-barra-9".into());
        b.set_escala(m.escala);
        b.set_acostada(lado.acostado());
        b.set_al_reves(matches!(lado, Lado::Arriba | Lado::Derecha));
        let largo = if lado.acostado() { m.ancho } else { m.alto };
        b.set_largo(largo as f32 / m.escala);
        // El "|" ocupa lo que sobra: sin el, la ventana no pasa de lo que miden los iconos
        let orden = ["logo", "tareas", "|"].map(slint::SharedString::from);
        b.set_orden(ModelRc::new(VecModel::from(orden.to_vec())));
        let grueso = (48.0 * m.escala) as i32;
        let (x, y) = match lado {
            Lado::Derecha => (m.x + m.ancho - grueso, m.y),
            Lado::Abajo => (m.x, m.y + m.alto - grueso),
            _ => (m.x, m.y),
        };
        let w = b.window();
        w.set_position(slint::PhysicalPosition::new(x, y));
        let (an, al) = if lado.acostado() {
            (m.ancho, grueso)
        } else {
            (grueso, m.alto)
        };
        w.set_size(slint::PhysicalSize::new(an as u32, al as u32));
        b.show().unwrap();

        let mut mias: HashMap<String, Grupo> = HashMap::new();
        for t in ventanas::tareas() {
            let Some(clave) = t.titulo.strip_prefix("Soltar ") else {
                continue;
            };
            let clave = clave.split(' ').next().unwrap().to_string();
            let g = mias.entry(clave.clone()).or_insert(Grupo {
                nombre: clave,
                navegador: false,
                nueva: false,
                ventanas: Vec::new(),
            });
            g.ventanas.push(Ventana {
                hwnd: t.hwnd,
                titulo: t.titulo,
            });
        }
        let mut claves: Vec<_> = mias.keys().cloned().collect();
        claves.sort();
        println!("programas: {claves:?}");
        let tarea = |c: &String| crate::Tarea {
            clave: c.into(),
            cuantas: mias[c].ventanas.len() as i32,
            ..Default::default()
        };
        b.set_tareas(ModelRc::new(VecModel::from_iter(claves.iter().map(tarea))));

        // Como en main.rs: lo que maneja GlazeWM se le pide a el
        let glaze = crate::glazewm::GlazeWm {
            cli: config::expandir(&cfg.glazewm.cli),
            config: config::expandir(&cfg.glazewm.config),
        };
        let manejadas = (numero("PRUEBA_SIN_GLAZE", 0) == 0)
            .then(|| glaze.escritorios())
            .flatten()
            .map(|e| e.ventanas)
            .unwrap_or_default();
        println!(
            "las maneja GlazeWM: {}",
            mias.values()
                .flat_map(|g| &g.ventanas)
                .filter(|v| manejadas.contains_key(&v.hwnd))
                .count()
        );
        let traer = Arc::new(move |h: isize| {
            if let Some(v) = manejadas.get(&h).filter(|_| !ventanas::minimizada(h)) {
                glaze.ordenar(&["focus", "--container-id", &v.id]);
                std::thread::sleep(Duration::from_millis(60));
                println!("GlazeWM la trajo: {}", ventanas::activa() == h);
                if ventanas::activa() == h {
                    return;
                }
            }
            ventanas::activar(h);
            println!("con el teclado: {}", ventanas::activa() == h);
        });
        // Aca no se usa, y a la vista taparia
        let flotante = Rc::new(Flotante::nuevo().unwrap());
        flotante.panel().unwrap().hide().unwrap();
        let paneles = armar(
            std::slice::from_ref(&b),
            &[m],
            &cfg,
            Arc::new(Mutex::new(vec![mias])),
            traer,
            Arc::new(|_, _| {}),
            flotante,
        )
        .unwrap();
        slint::Timer::single_shot(Duration::from_millis(100), move || {
            for t in ["ferraria-barra-9", "ferraria-tareas-9"] {
                monitores::ubicar(t, monitores::Capa::Arriba);
                monitores::mostrar(t, t.starts_with("ferraria-barra"));
            }
            ui_soltar::registrar();
            println!("lista");
        });
        let dura = Duration::from_secs(numero("PRUEBA_SEGUNDOS", 60) as u64);
        slint::Timer::single_shot(dura, || slint::quit_event_loop().unwrap());
        slint::run_event_loop().unwrap();
        drop(paneles);
    }
}
