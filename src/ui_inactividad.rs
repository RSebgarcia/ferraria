//! La pantalla de inactividad (CAE-62): sale sola despues de un rato sin tocar la PC, o a mano desde el menu de
//! apagado, el lanzador o los ajustes. Una ventana por monitor; se va al mover el mouse, con un clic o con una
//! tecla. Escondida no mide ni dibuja nada. El editor es la misma ventana, en un solo monitor.

use crate::ajustes::{si, Opcion};
use crate::clima::Clima;
use crate::equipo::{self, Lectura};
use crate::idioma::{frase, tr};
use crate::inactividad::{self, Diseno, LETRA, MUSICA, SISTEMA, TARJETAS};
use crate::letras::{self, Linea};
use crate::medios::{self, Ahora, Pedido};
use crate::monitores::{self, Monitor};
use crate::{estado, juegos, tema, ui_ajustes, ui_notas, ui_pendientes, ui_tablero, ui_utilidades};
use crate::{Diseno as Editor, Escena, LugarInactivo, PanelInactividad, TarjetaReloj};
use image::RgbImage;
use slint::{ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

/// Cuanto hay que mover el mouse para que se vaya, en pixeles: un golpecito a la mesa no alcanza.
const TOLERANCIA: i32 = 24;
/// Si se abrio a mano, lo que se espera a que se suelte el mouse.
const SOLTAR: Duration = Duration::from_millis(1200);
/// Lo que puede tardar la foto del escritorio. Pasado eso, sale en negro.
const PACIENCIA: Duration = Duration::from_millis(2500);
const VUELTA: Duration = Duration::from_millis(620);
/// Inventadas, para que en el editor se vea como queda la letra sin nada sonando.
const DE_MUESTRA: [&str; 4] = [
    "The lights go out along the shore",
    "I hear the radio downstairs",
    "You said the rain would come by four",
    "And here it is, and no one cares",
];

pub fn titulo(i: usize) -> String {
    format!("ferraria-inactividad-{i}")
}

#[derive(Clone, Copy, PartialEq)]
enum Como {
    Sola,
    AMano,
    /// En ese monitor
    Editar(usize),
}

/// El escritorio de un monitor, y ya listo para mostrar.
type Fondo = (Option<Arc<RgbImage>>, Option<SharedPixelBuffer<Rgb8Pixel>>);

/// Lo que corre solo mientras esta a la vista: al soltarlo, frena.
struct Abierta {
    vivo: Arc<AtomicBool>,
    _medios: Option<Sender<Pedido>>,
}

impl Drop for Abierta {
    fn drop(&mut self) {
        self.vivo.store(false, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Datos {
    /// Icono, "24°, cloudy" y la maxima y la minima
    clima: Option<(String, String, String)>,
    /// La peor alerta: nivel, icono y titulo (CAE-188)
    alarma: Option<(i32, &'static str, String)>,
    titulo: String,
    artista: String,
    tapa: Image,
    /// Por donde iba, cuando se leyo, cuanto dura y si suena
    tiempo: Option<(f64, Instant, f64, bool)>,
    letra_de: Option<(String, String)>,
    letra: Vec<Linea>,
    linea: Option<usize>,
    pendiente: Option<(String, String)>,
    otra: Option<(String, String)>,
    sistema: Option<(String, String)>,
}

struct Pantalla {
    panel: PanelInactividad,
    m: Monitor,
    /// Le toca mostrarse
    toca: Cell<bool>,
    /// El escritorio, sin tocar: para cambiarle lo borroso
    foto: RefCell<Option<Arc<RgbImage>>>,
    preparando: Cell<bool>,
    /// Cambio mientras se preparaba
    otra_vez: Cell<bool>,
    /// Los digitos ya dibujados, y para que alto
    digitos: RefCell<(u32, HashMap<char, [Image; 2]>)>,
}

struct Inactividad {
    pantallas: Vec<Pantalla>,
    diseno: RefCell<Diseno>,
    nombre: String,
    /// None = escondida
    como: Cell<Option<Como>>,
    /// Ya se ven las ventanas (la foto del escritorio puede tardar)
    lista: Cell<bool>,
    turno: Cell<u32>,
    desde: Cell<Instant>,
    antes: Cell<isize>,
    tuvo: Cell<bool>,
    /// Donde estaba el mouse al salir, y la ultima vez que se miro
    mouse: Cell<(i32, i32)>,
    recien: Cell<(i32, i32)>,
    toque: Cell<u32>,
    datos: RefCell<Datos>,
    lugares: RefCell<Vec<Vec<i32>>>,
    hora: Cell<(u16, u16)>,
    vueltas: Cell<u32>,
    abierta: RefCell<Option<Abierta>>,
    /// Cada segundo, siempre: si ya toca que salga
    guardia: slint::Timer,
    /// Solo a la vista
    vigia: slint::Timer,
    segundero: slint::Timer,
    animacion: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static ELLA: RefCell<Option<Rc<Inactividad>>> = const { RefCell::new(None) };
}

fn ella() -> Option<Rc<Inactividad>> {
    ELLA.with_borrow(|i| i.clone())
}

fn con_ella(f: impl FnOnce(Rc<Inactividad>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(i) = ella() {
            f(i);
        }
    });
}

/// A mano, sin esperar.
pub fn empezar() {
    if let Some(i) = ella() {
        i.abrir(Como::AMano);
    }
}

pub fn editar() {
    if let Some(i) = ella() {
        let mons: Vec<_> = i.pantallas.iter().map(|p| p.m).collect();
        let donde = monitores::cual(&mons, monitores::mouse()).unwrap_or(0);
        i.abrir(Como::Editar(donde));
    }
}

/// Lo elegido, para los ajustes.
pub fn diseno() -> Diseno {
    ella().map_or_else(Diseno::default, |i| i.diseno.borrow().clone())
}

/// Lo cambian los ajustes: queda guardado.
pub fn cambiar(f: impl FnOnce(&mut Diseno)) {
    if let Some(i) = ella() {
        f(&mut i.diseno.borrow_mut());
        i.guardar();
    }
}

/// Llego el tiempo; None = apagado.
pub fn clima(c: Option<&Clima>) {
    let Some(i) = ella() else { return };
    i.datos.borrow_mut().alarma = c.and_then(crate::ui_tiempo::lo_peor);
    i.datos.borrow_mut().clima = c.map(|c| {
        let dia = c.dias.first();
        let hasta = dia.map(|d| frase("High {}°, low {}°", &[&d.maxima, &d.minima]));
        (
            c.icono.to_string(),
            format!("{}, {}", c.temperatura, c.estado),
            hasta.unwrap_or_default(),
        )
    });
    if i.lista.get() {
        i.pintar_datos();
    }
}

impl Inactividad {
    fn editando(&self) -> bool {
        matches!(self.como.get(), Some(Como::Editar(_)))
    }

    /// Las que se ven ahora.
    fn a_la_vista(&self) -> impl Iterator<Item = &Pantalla> {
        self.pantallas.iter().filter(|p| p.toca.get())
    }

    // --- Cuando sale ---

    fn mirar(self: &Rc<Self>) {
        let quieta = inactividad::quieta();
        if self.como.get().is_some() || !self.diseno.borrow().toca(quieta) {
            return;
        }
        if !self.diseno.borrow().con_musica && medios::suena() {
            return;
        }
        let ocupada = ui_utilidades::sin_mantener(inactividad::con_video)
            || self.pantallas.iter().any(|p| monitores::tapado(&p.m))
            || juegos::adelante();
        if !ocupada {
            self.abrir(Como::Sola);
        }
    }

    fn abrir(self: &Rc<Self>, como: Como) {
        if self.como.get().is_some() {
            return;
        }
        self.como.set(Some(como));
        self.lista.set(false);
        let turno = self.turno.get().wrapping_add(1);
        self.turno.set(turno);
        let mons: Vec<_> = self.pantallas.iter().map(|p| p.m).collect();
        let d = self.diseno.borrow().clone();
        std::thread::spawn(move || {
            let editando = matches!(como, Como::Editar(_));
            // De negro no hace falta la foto; en el editor si, porque se puede cambiar
            let fondos = if d.negro && !editando {
                Vec::new()
            } else {
                fondos(&mons, (!editando).then_some(d.blur))
            };
            con_ella(move |i| i.mostrar(turno, fondos));
        });
        let yo = self.clone();
        slint::Timer::single_shot(PACIENCIA, move || yo.mostrar(turno, Vec::new()));
    }

    fn mostrar(self: &Rc<Self>, turno: u32, fondos: Vec<Fondo>) {
        let Some(como) = self.como.get() else { return };
        if self.lista.get() || self.turno.get() != turno {
            return;
        }
        // Volvio mientras se preparaba
        if como == Como::Sola && inactividad::quieta() < 2000 {
            self.como.set(None);
            return;
        }
        self.lista.set(true);
        self.cierre.stop();
        let animar = si(Opcion::Animaciones) && !ui_utilidades::juego();
        // A mano, un video en pantalla completa en el otro monitor sigue a la vista
        let tapados: Vec<bool> = (self.pantallas.iter())
            .map(|p| monitores::tapado(&p.m))
            .collect();
        let todos = tapados.iter().all(|t| *t);
        let mut fondos = fondos.into_iter();
        for (n, p) in self.pantallas.iter().enumerate() {
            let (foto, listo) = fondos.next().unwrap_or_default();
            let toca = match como {
                Como::Editar(donde) => donde == n,
                _ => todos || !tapados[n],
            };
            if !toca {
                continue;
            }
            let (w, m) = (p.panel.window(), p.m);
            w.set_size(slint::PhysicalSize::new(m.ancho as u32, m.alto as u32));
            w.set_position(slint::PhysicalPosition::new(m.x, m.y));
            p.panel.set_animar(animar);
            p.panel.global::<Escena>().set_editando(self.editando());
            if let (true, Some(f)) = (self.editando(), &foto) {
                let chica = inactividad::preparar(f, 200, 200 * m.alto as u32 / m.ancho as u32, 8);
                (p.panel.global::<Editor>()).set_muestra(Image::from_rgb8(chica));
            }
            p.foto.replace(foto);
            if let Some(b) = listo {
                p.panel.set_fondo(Image::from_rgb8(b));
            }
            p.toca.set(true);
        }
        self.aparecer(como, 0);
    }

    /// Windows avisa el tamano nuevo un poco despues, y para las tarjetas y el fondo hace falta.
    fn aparecer(self: &Rc<Self>, como: Como, intentos: u32) {
        let ya = |p: &Pantalla| {
            let t = p.panel.window().size();
            !p.toca.get() || (t.width, t.height) == (p.m.ancho as u32, p.m.alto as u32)
        };
        if intentos < 30 && !self.pantallas.iter().all(ya) {
            let yo = self.clone();
            let ms = Duration::from_millis(10);
            return slint::Timer::single_shot(ms, move || yo.aparecer(como, intentos + 1));
        }
        self.hora.set(ahora());
        self.lugares.borrow_mut().clear();
        self.medir();
        self.pintar_diseno();
        self.pintar_hora(false);
        self.leer_datos();
        self.pintar_datos();
        for (n, p) in self.pantallas.iter().enumerate().filter(|p| p.1.toca.get()) {
            monitores::mostrar(&titulo(n), true);
            monitores::al_frente(&titulo(n));
            p.panel.set_abierto(true);
        }
        self.tomar_teclado(como);
        self.desde.set(Instant::now());
        self.mouse.set(monitores::mouse());
        self.recien.set(monitores::mouse());
        self.toque.set(inactividad::ultimo_toque().unwrap_or(0));
        let yo = self.clone();
        let ms = Duration::from_millis(100);
        self.vigia
            .start(slint::TimerMode::Repeated, ms, move || yo.vigilar());
        let yo = self.clone();
        let ms = Duration::from_millis(250);
        self.segundero
            .start(slint::TimerMode::Repeated, ms, move || yo.tic());
    }

    /// Para que la tecla que la despierta no llegue al programa de abajo.
    fn tomar_teclado(&self, como: Como) {
        let n = match como {
            Como::Editar(n) => n,
            _ => {
                let mons: Vec<_> = self.pantallas.iter().map(|p| p.m).collect();
                let del_mouse = monitores::cual(&mons, monitores::mouse());
                let ve = |n: &usize| self.pantallas[*n].toca.get();
                let otra = || (0..self.pantallas.len()).find(ve);
                del_mouse.filter(ve).or_else(otra).unwrap_or(0)
            }
        };
        self.tuvo.set(false);
        unsafe {
            self.antes.set(GetForegroundWindow() as isize);
            SetForegroundWindow(monitores::ventana(&titulo(n)) as HWND);
        }
        self.pantallas[n].panel.invoke_enfocar();
    }

    fn vigilar(self: &Rc<Self>) {
        if let Some(Como::Editar(n)) = self.como.get() {
            // Se fue a otro programa: queda como estaba
            if unsafe { GetForegroundWindow() } as isize == monitores::ventana(&titulo(n)) {
                self.tuvo.set(true);
            } else if self.tuvo.get() {
                self.cerrar();
            }
            return;
        }
        let (toque, mouse) = (inactividad::ultimo_toque().unwrap_or(0), monitores::mouse());
        if self.como.get() == Some(Como::AMano) && self.desde.get().elapsed() < SOLTAR {
            self.toque.set(toque);
            self.mouse.set(mouse);
            self.recien.set(mouse);
            return;
        }
        if toque == self.toque.get() {
            return;
        }
        let de = self.mouse.get();
        let lejos = (mouse.0 - de.0).abs().max((mouse.1 - de.1).abs());
        // Sin que se mueva el mouse fue una tecla, un clic o la ruedita. Un temblor puede volver justo al punto de
        // partida: por eso se compara con la vez anterior
        if self.recien.replace(mouse) == mouse || lejos > TOLERANCIA {
            return self.cerrar();
        }
        self.toque.set(toque);
    }

    fn cerrar(self: &Rc<Self>) {
        if self.editando() {
            self.guardar();
        }
        self.vigia.stop();
        self.segundero.stop();
        self.animacion.stop();
        self.abierta.replace(None);
        unsafe {
            // Solo si todavia lo tiene: si no, ya se eligio otra ventana
            let activa = GetForegroundWindow() as isize;
            if (0..self.pantallas.len()).any(|n| monitores::ventana(&titulo(n)) == activa) {
                SetForegroundWindow(self.antes.get() as HWND);
            }
        }
        for p in &self.pantallas {
            p.panel.set_abierto(false);
        }
        let yo = self.clone();
        let ms = Duration::from_millis(300);
        self.cierre
            .start(slint::TimerMode::SingleShot, ms, move || {
                yo.esconder();
            });
    }

    /// Suelta todo lo que ocupa memoria: quedaban unos 14 MB por monitor (CAE-144). La ventana se achica antes de
    /// esconderse, porque escondida no se vuelve a dibujar y no suelta su lienzo.
    fn esconder(self: &Rc<Self>) {
        let yo = self.clone();
        let ms = Duration::from_millis(200);
        self.cierre
            .start(slint::TimerMode::SingleShot, ms, move || {
                for (n, p) in yo.pantallas.iter().enumerate() {
                    monitores::mostrar(&titulo(n), false);
                    // Slint no mira lo transparente, y se quedaba con la foto: se dibuja una vez sin ella
                    p.panel.set_animar(false);
                    p.panel.set_abierto(true);
                    let _ = p.panel.window().take_snapshot();
                    p.panel.set_abierto(false);
                }
            });
        for p in &self.pantallas {
            p.toca.set(false);
            p.foto.replace(None);
            p.digitos.replace(Default::default());
            p.panel.set_fondo(Image::default());
            let e = p.panel.global::<Escena>();
            e.set_editando(false);
            e.set_foco(-1);
            e.set_tarjetas(ModelRc::default());
            e.set_lugares(ModelRc::default());
            p.panel.global::<Editor>().set_muestra(Image::default());
            (p.panel.window()).set_size(slint::PhysicalSize::new(16, 16));
        }
        let mut d = self.datos.borrow_mut();
        *d = Datos {
            clima: d.clima.take(),
            alarma: d.alarma.take(),
            ..Datos::default()
        };
        self.lista.set(false);
        self.como.set(None);
    }

    fn guardar(&self) {
        let d = self.diseno.borrow().clone();
        estado::cambiar(|e| e.inactividad = d);
        ui_ajustes::repasar();
    }

    // --- El diseno ---

    fn retocar(self: &Rc<Self>, f: impl FnOnce(&mut Diseno)) {
        let antes = self.diseno.borrow().clone();
        f(&mut self.diseno.borrow_mut());
        self.pintar_diseno();
        self.acomodar();
        let d = self.diseno.borrow();
        if (d.cara, d.tamano, d.apilado) != (antes.cara, antes.tamano, antes.apilado) {
            self.pintar_hora(false);
        }
        drop(d);
        if self.diseno.borrow().blur != antes.blur {
            self.preparar_fondos();
        }
    }

    fn cambio(self: &Rc<Self>, que: &str, v: f32) {
        let v = v.round() as i32;
        self.retocar(|d| match que {
            "cara" => d.cara = v,
            "apilado" => d.apilado = v == 1,
            "tamano" => d.tamano = v,
            "negro" => d.negro = v == 1,
            "blur" => d.blur = v,
            "dim" => d.dim = v,
            "espera" => {
                let i = v.clamp(0, 3) as usize;
                d.minutos = inactividad::ESPERAS[i];
            }
            "musica" => d.con_musica = v == 1,
            _ => {}
        });
    }

    fn pintar_diseno(&self) {
        let d = self.diseno.borrow();
        for p in self.a_la_vista() {
            let e = p.panel.global::<Editor>();
            e.set_base(d.base.as_str().into());
            e.set_cara(d.cara);
            e.set_apilado(d.apilado);
            e.set_tamano(d.tamano as f32);
            e.set_blur(d.blur as f32);
            e.set_dim(d.dim as f32);
            e.set_negro(d.negro);
            e.set_espera(d.espera() as i32);
            e.set_con_musica(d.con_musica);
            let puestas: Vec<bool> = (0..inactividad::PIEZAS.len()).map(|i| d.tiene(i)).collect();
            e.set_puestas(ModelRc::new(VecModel::from(puestas)));
        }
        drop(d);
        if self.editando()
            && self
                .a_la_vista()
                .any(|p| p.panel.get_fondo().size().width == 0)
        {
            self.preparar_fondos();
        }
    }

    fn preparar_fondos(&self) {
        for n in 0..self.pantallas.len() {
            self.preparar_fondo(n);
        }
    }

    fn preparar_fondo(&self, n: usize) {
        let p = &self.pantallas[n];
        let Some(foto) = p.foto.borrow().clone() else {
            return;
        };
        if p.preparando.replace(true) {
            return p.otra_vez.set(true);
        }
        let (k, blur) = (p.panel.window().scale_factor(), self.diseno.borrow().blur);
        let ancho = (p.panel.get_escena_ancho() * k).round() as u32;
        let alto = (p.panel.get_escena_alto() * k).round() as u32;
        std::thread::spawn(move || {
            let b = inactividad::preparar(&foto, ancho, alto, blur);
            con_ella(move |i| {
                let p = &i.pantallas[n];
                p.preparando.set(false);
                if i.lista.get() {
                    p.panel.set_fondo(Image::from_rgb8(b));
                }
                if p.otra_vez.replace(false) {
                    i.preparar_fondo(n);
                }
            });
        });
    }

    /// Pone cada pieza en su lugar. Las que no tienen nada para mostrar solo salen en el editor.
    fn acomodar(&self) {
        let v = {
            let d = self.datos.borrow();
            let hay = |i: usize| match i {
                2 => d.clima.is_some(),
                MUSICA => !d.titulo.is_empty(),
                LETRA => !d.letra.is_empty(),
                5 => d.pendiente.is_some(),
                6 => d.otra.is_some(),
                SISTEMA => d.sistema.is_some(),
                _ => true,
            };
            (self.diseno.borrow()).lugares(|i| self.editando() || hay(i))
        };
        if *self.lugares.borrow() == v {
            return;
        }
        for p in self.a_la_vista() {
            let l = v.iter().map(|piezas| LugarInactivo {
                piezas: ModelRc::new(VecModel::from(piezas.clone())),
            });
            let l = ModelRc::new(VecModel::from(l.collect::<Vec<_>>()));
            p.panel.global::<Escena>().set_lugares(l);
        }
        self.lugares.replace(v);
    }

    // --- La hora ---

    fn pintar_hora(self: &Rc<Self>, cambio: bool) {
        let (h, m) = ahora();
        let (ah, am) = self.hora.replace((h, m));
        let (son, eran) = (format!("{h:02}{m:02}"), format!("{ah:02}{am:02}"));
        let animar = cambio && si(Opcion::Animaciones) && !ui_utilidades::juego();
        let con_tarjetas = self.diseno.borrow().cara == TARJETAS;
        for p in self.a_la_vista() {
            let e = p.panel.global::<Escena>();
            e.set_horas(son[..2].into());
            e.set_minutos(son[2..].into());
            e.set_fecha(ui_tablero::fecha().into());
            e.set_saludo(format!("{}, {}", inactividad::saludo(h), self.nombre).into());
            if con_tarjetas {
                let v: Vec<_> = (son.chars().zip(eran.chars()))
                    .map(|(es, era)| {
                        let [arriba, abajo] = self.digito(p, es);
                        let [antes_arriba, antes_abajo] = self.digito(p, era);
                        TarjetaReloj {
                            arriba,
                            abajo,
                            antes_arriba,
                            antes_abajo,
                            cambia: animar && es != era,
                        }
                    })
                    .collect();
                e.set_giro(if animar { 0.0 } else { 1.0 });
                e.set_tarjetas(ModelRc::new(VecModel::from(v)));
            }
        }
        if animar && con_tarjetas {
            self.animar(VUELTA, |e, t| {
                // Cae cada vez mas rapido y se apoya de a poco
                let g = if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - 2.0 * (1.0 - t) * (1.0 - t)
                };
                e.set_giro(g);
            });
        }
    }

    /// Las dos mitades de ese numero, para ese monitor.
    fn digito(&self, p: &Pantalla, c: char) -> [Image; 2] {
        let d = self.diseno.borrow();
        let k = if d.apilado { 0.8 } else { 1.0 };
        let s = d.tamano as f32 * k * p.panel.get_u() * p.panel.window().scale_factor();
        let mut hechos = p.digitos.borrow_mut();
        if hechos.0 != s.to_bits() {
            *hechos = (s.to_bits(), HashMap::new());
        }
        let hacer = || {
            let v = inactividad::tarjeta(c, s);
            v.map_or_else(Default::default, |v| v.map(Image::from_rgba8))
        };
        hechos.1.entry(c).or_insert_with(hacer).clone()
    }

    fn animar(self: &Rc<Self>, dura: Duration, f: impl Fn(&Escena, f32) + 'static) {
        let (yo, desde) = (self.clone(), Instant::now());
        let ms = Duration::from_millis(16);
        self.animacion
            .start(slint::TimerMode::Repeated, ms, move || {
                let t = (desde.elapsed().as_secs_f32() / dura.as_secs_f32()).min(1.0);
                for p in yo.a_la_vista() {
                    f(&p.panel.global::<Escena>(), t);
                }
                if t >= 1.0 {
                    yo.animacion.stop();
                }
            });
    }

    /// Cuatro veces por segundo, a la vista.
    fn tic(self: &Rc<Self>) {
        if self.hora.get() != ahora() {
            self.pintar_hora(true);
        }
        self.avanzar();
        let n = self.vueltas.get().wrapping_add(1);
        self.vueltas.set(n);
        if n.is_multiple_of(20) {
            self.leer_datos();
            self.pintar_datos();
        }
    }

    // --- Lo demas ---

    /// Empieza a mirar lo que hace falta.
    fn medir(self: &Rc<Self>) {
        let d = self.diseno.borrow().clone();
        let vivo = Arc::new(AtomicBool::new(true));
        if self.editando() || d.tiene(SISTEMA) {
            let v = vivo.clone();
            std::thread::spawn(move || {
                let mut medidor = equipo::Medidor::default();
                medidor.leer(true);
                let mut espera = 6;
                loop {
                    for _ in 0..espera {
                        std::thread::sleep(Duration::from_millis(50));
                        if !v.load(Ordering::Relaxed) {
                            return;
                        }
                    }
                    espera = 40;
                    let l = medidor.leer(true);
                    con_ella(move |i| i.lectura(l));
                }
            });
        }
        let musica = self.editando() || d.tiene(MUSICA) || d.tiene(LETRA);
        let medios = musica.then(|| {
            let lado = self.a_la_vista().map(|p| p.m.alto).max().unwrap_or(1080);
            let lado = (lado as f32 * 0.095).round() as u32;
            medios::mirar(String::new(), [lado, 8], 0.17, |a| {
                con_ella(move |i| i.ahora(a))
            })
        });
        self.abierta.replace(Some(Abierta {
            vivo,
            _medios: medios,
        }));
    }

    fn lectura(self: &Rc<Self>, l: Lectura) {
        if !self.lista.get() {
            return;
        }
        let ram = l.ram.0 as f64 / l.ram.1.max(1) as f64 * 100.0;
        let titulo = frase(
            "CPU {}%, memory {}%",
            &[&format!("{:.0}", l.cpu * 100.0), &format!("{:.0}", ram)],
        );
        let mut v = Vec::new();
        if let Some(g) = l.gpu {
            v.push(frase("GPU {}%", &[&format!("{:.0}", g * 100.0)]));
        }
        if let Some(t) = l.gpu_temp {
            v.push(format!("{t:.0} °C"));
        }
        self.datos.borrow_mut().sistema = Some((titulo, v.join(", ")));
        self.pintar_datos();
    }

    fn leer_datos(&self) {
        let mut d = self.datos.borrow_mut();
        d.pendiente = ui_pendientes::proximo();
        d.otra = ui_notas::ver().filter(|v| v.ahora.conectada).map(|v| {
            let como = if v.ahora.otro_reunido {
                tr("is in a meeting")
            } else if v.ahora.otro_ausente {
                tr("is away")
            } else {
                tr("is free")
            };
            (
                format!("{} {como}", v.otro),
                tr("On the other PC").to_string(),
            )
        });
    }

    fn ahora(self: &Rc<Self>, a: Ahora) {
        if !self.lista.get() {
            return;
        }
        let c = a.cancion.unwrap_or_default();
        {
            let mut d = self.datos.borrow_mut();
            d.titulo = c.titulo;
            d.artista = c.artista;
            d.tiempo = (!d.titulo.is_empty()).then(|| {
                let suena = c.suena;
                (a.posicion, Instant::now(), a.largo, suena)
            });
            if let Some([tapa, _]) = a.tapas {
                d.tapa = tapa.map(Image::from_rgba8).unwrap_or_default();
            }
        }
        self.buscar_letra();
        self.pintar_datos();
    }

    /// Solo si se eligio la letra: es lo unico que manda afuera el nombre de lo que suena.
    fn buscar_letra(&self) {
        let mut d = self.datos.borrow_mut();
        let clave = (d.titulo.clone(), d.artista.clone());
        if !si(Opcion::Letras)
            || !self.diseno.borrow().tiene(LETRA)
            || d.letra_de.as_ref() == Some(&clave)
        {
            return;
        }
        d.letra_de = Some(clave.clone());
        d.letra.clear();
        d.linea = None;
        if clave.0.is_empty() {
            return;
        }
        let largo = d.tiempo.map_or(0.0, |t| t.2);
        std::thread::spawn(move || {
            let l = letras::buscar(&clave.0, &clave.1, largo).unwrap_or_default();
            con_ella(move |i| {
                // Mientras se buscaba pudo cambiar la cancion
                if i.lista.get() && i.datos.borrow().letra_de.as_ref() == Some(&clave) {
                    i.datos.borrow_mut().letra = l;
                    i.pintar_datos();
                }
            });
        });
    }

    fn pintar_datos(self: &Rc<Self>) {
        {
            let d = self.datos.borrow();
            let par = |v: &Option<(String, String)>, falta: &str| {
                let (a, b) = v.clone().unwrap_or((falta.into(), String::new()));
                (slint::SharedString::from(a), slint::SharedString::from(b))
            };
            for p in self.a_la_vista() {
                let e = p.panel.global::<Escena>();
                if let Some((icono, texto, detalle)) = &d.clima {
                    e.set_clima_icono(icono.as_str().into());
                    e.set_clima(texto.as_str().into());
                    e.set_clima_detalle(detalle.as_str().into());
                } else {
                    e.set_clima(tr("Weather is off").into());
                }
                let (nivel, icono, texto) = d.alarma.clone().unwrap_or_default();
                e.set_alarma_nivel(nivel);
                e.set_alarma_icono(icono.into());
                e.set_alarma(texto.into());
                if d.titulo.is_empty() {
                    e.set_titulo(tr("Nothing playing").into());
                    e.set_artista(tr("Your music shows up here").into());
                } else {
                    e.set_titulo(d.titulo.as_str().into());
                    e.set_artista(d.artista.as_str().into());
                }
                e.set_tapa(d.tapa.clone());
                let (a, b) = par(&d.pendiente, tr("No to-dos left"));
                e.set_pendiente(a);
                e.set_pendiente_cuando(b);
                let (a, b) = par(&d.otra, tr("The other PC is off"));
                e.set_otra(a);
                e.set_otra_detalle(b);
                let (a, b) = par(&d.sistema, tr("CPU and memory"));
                e.set_sistema(a);
                e.set_sistema_detalle(b);
            }
        }
        self.acomodar();
        self.avanzar();
    }

    /// Por donde va la cancion: la barra y la linea de la letra.
    fn avanzar(self: &Rc<Self>) {
        let mut d = self.datos.borrow_mut();
        let (mut parte, mut va) = (-1.0, 0.0);
        if let Some((desde, cuando, largo, suena)) = d.tiempo {
            va = desde;
            if suena {
                va += cuando.elapsed().as_secs_f64();
            }
            if largo > 0.0 {
                parte = (va / largo).min(1.0);
            }
        }
        // De a 1/500, menos de un pixel: si no, se redibuja cuatro veces por segundo sin que se note
        let parte = ((parte * 500.0).round() / 500.0) as f32;
        for p in self.a_la_vista() {
            p.panel.global::<Escena>().set_avance(parte);
        }
        // Cuantas ya empezaron; un poco antes, para llegar a leerla
        let i = d.letra.partition_point(|l| l.0 <= va + 0.25);
        let lineas: Vec<slint::SharedString> = if d.letra.is_empty() {
            DE_MUESTRA.map(Into::into).to_vec()
        } else {
            let de = |n: usize| match n {
                0 => "",
                1 if i == 0 => "♪",
                n => (i + n)
                    .checked_sub(2)
                    .and_then(|n| d.letra.get(n))
                    .map_or("", |l| &l.1),
            };
            let antes = i.checked_sub(2).map_or("", |n| &d.letra[n].1);
            vec![antes.into(), de(1).into(), de(2).into(), de(3).into()]
        };
        let ahora = if d.letra.is_empty() { usize::MAX } else { i };
        let antes = d.linea.replace(ahora);
        if antes == Some(ahora) {
            return;
        }
        drop(d);
        // La primera aparece en su lugar; las que siguen suben
        let sube = antes.is_some() && si(Opcion::Animaciones) && !self.animacion.running();
        for p in self.a_la_vista() {
            let e = p.panel.global::<Escena>();
            e.set_entra(if sube { 0.0 } else { 1.0 });
            e.set_letra(ModelRc::new(VecModel::from(lineas.clone())));
        }
        if sube {
            self.animar(Duration::from_millis(500), |e, t| {
                e.set_entra(1.0 - (1.0 - t).powi(3));
            });
        }
    }
}

fn ahora() -> (u16, u16) {
    let t = ui_tablero::ahora_local();
    (t.wHour, t.wMinute)
}

/// El escritorio de cada monitor. Con `blur`, tambien listo para mostrar.
fn fondos(mons: &[Monitor], blur: Option<i32>) -> Vec<Fondo> {
    let foto = inactividad::escritorio();
    // Si Windows no dio la foto, la imagen del fondo: con Wallpaper Engine es una vista previa chica
    let archivo = || image::open(tema::imagen_del_fondo()?).ok();
    let archivo = foto.is_none().then(archivo).flatten();
    mons.iter()
        .map(|m| {
            let (ancho, alto) = (m.ancho as u32, m.alto as u32);
            let i = match (&foto, &archivo) {
                (Some(((x, y), i)), _) if m.x >= *x && m.y >= *y => {
                    let (x, y) = ((m.x - x) as u32, (m.y - y) as u32);
                    Some(image::imageops::crop_imm(i, x, y, ancho, alto).to_image())
                }
                (_, Some(a)) => {
                    let f = image::imageops::FilterType::Triangle;
                    Some(a.resize_to_fill(ancho, alto, f).into_rgb8())
                }
                _ => None,
            };
            let i = i.filter(|i| i.width() > 0 && i.height() > 0);
            let listo =
                (i.as_ref().zip(blur)).map(|(i, blur)| inactividad::preparar(i, ancho, alto, blur));
            (i.map(Arc::new), listo)
        })
        .collect()
}

pub fn armar(mons: &[Monitor]) -> Result<Vec<slint::Weak<PanelInactividad>>, slint::PlatformError> {
    let mut pantallas = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let panel = PanelInactividad::new()?;
        panel.set_nombre(titulo(i).into());
        // Escondida ocupa casi nada
        (panel.window()).set_size(slint::PhysicalSize::new(16, 16));
        panel.show()?;
        pantallas.push(Pantalla {
            panel,
            m: *m,
            toca: Cell::new(false),
            foto: RefCell::new(None),
            preparando: Cell::new(false),
            otra_vez: Cell::new(false),
            digitos: RefCell::default(),
        });
    }
    let debiles = pantallas.iter().map(|p| p.panel.as_weak()).collect();
    let i = Rc::new(Inactividad {
        pantallas,
        diseno: RefCell::new(estado::leer().inactividad),
        nombre: equipo::nombre(),
        como: Cell::new(None),
        lista: Cell::new(false),
        turno: Cell::new(0),
        desde: Cell::new(Instant::now()),
        antes: Cell::new(0),
        tuvo: Cell::new(false),
        mouse: Cell::new((0, 0)),
        recien: Cell::new((0, 0)),
        toque: Cell::new(0),
        datos: RefCell::default(),
        lugares: RefCell::default(),
        hora: Cell::new((0, 0)),
        vueltas: Cell::new(0),
        abierta: RefCell::new(None),
        guardia: slint::Timer::default(),
        vigia: slint::Timer::default(),
        segundero: slint::Timer::default(),
        animacion: slint::Timer::default(),
        cierre: slint::Timer::default(),
    });
    for p in &i.pantallas {
        let yo = i.clone();
        p.panel.on_listo(move || yo.cerrar());
        let (e, d) = (p.panel.global::<Escena>(), p.panel.global::<Editor>());
        let yo = i.clone();
        e.on_mover(move |pieza, a| yo.retocar(|d| d.mover(pieza as usize, a)));
        let yo = i.clone();
        e.on_ocultar(move |pieza| {
            yo.retocar(|d| {
                if d.tiene(pieza as usize) {
                    d.alternar(pieza as usize);
                }
            });
        });
        let yo = i.clone();
        d.on_partir(move |base| yo.retocar(|d| d.partir(&base)));
        let yo = i.clone();
        d.on_cambiar(move |que, v| yo.cambio(&que, v));
        let yo = i.clone();
        d.on_alternar(move |pieza| yo.retocar(|d| d.alternar(pieza as usize)));
        let yo = i.clone();
        d.on_reponer(move || {
            yo.retocar(|d| {
                let base = d.base.clone();
                d.partir(&base);
            });
        });
    }
    let yo = i.clone();
    let ms = Duration::from_secs(1);
    i.guardia
        .start(slint::TimerMode::Repeated, ms, move || yo.mirar());
    ELLA.set(Some(i));
    Ok(debiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Al esconderse suelta la memoria de los fondos (CAE-144): `cargo test suelta_la_memoria -- --ignored`
    #[test]
    #[ignore]
    fn suelta_la_memoria() {
        crate::pruebas::motor_de_dibujo();
        let m = Monitor {
            x: -30000,
            y: -30000,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        // La memoria propia de este programa, en MB
        let propia = || {
            #[link(name = "kernel32")]
            extern "system" {
                fn K32GetProcessMemoryInfo(p: isize, m: *mut [usize; 10], mide: u32) -> i32;
            }
            let mut m = [0usize; 10];
            m[0] = size_of_val(&m);
            // -1 es este programa; el ultimo numero es la memoria propia
            unsafe { K32GetProcessMemoryInfo(-1, &mut m, size_of_val(&m) as u32) };
            m[9] as f64 / 1048576.0
        };
        let _v = armar(&[m]).unwrap();
        // Cada paso espera a que termine el anterior: sin optimizar, dibujar la pantalla entera tarda
        let (antes, paso) = (Cell::new(0.0), Cell::new(0));
        let reloj = slint::Timer::default();
        let ms = Duration::from_millis(900);
        reloj.start(slint::TimerMode::Repeated, ms, move || {
            let (i, n) = (ella().unwrap(), paso.replace(paso.get() + 1));
            println!("{n}: {:.1} MB", propia());
            match n {
                0 => antes.set(propia()),
                1 | 5 => {
                    i.turno.set(1000 + n);
                    i.como.set(Some(Como::AMano));
                    let b = SharedPixelBuffer::<Rgb8Pixel>::new(1920, 1080);
                    i.mostrar(1000 + n, vec![(None, Some(b))]);
                }
                3 | 7 => i.cerrar(),
                9 => {
                    assert!(propia() - antes.get() < 4.0);
                    slint::quit_event_loop().unwrap();
                }
                _ => {}
            }
        });
        slint::run_event_loop().unwrap();
    }

    /// Dibuja cada punto de partida y el editor, con el escritorio de verdad y sin mostrar nada:
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_la_inactividad -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_inactividad() {
        crate::pruebas::motor_de_dibujo();
        let m = Monitor {
            x: -30000,
            y: -30000,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        let en_su_lugar = monitores::lista()[0];
        let v = armar(&[m]).unwrap();
        // FERRARIA_FONDO: otra imagen en vez de la foto del escritorio, para las capturas publicas (CAE-157)
        let foto = match std::env::var("FERRARIA_FONDO") {
            Ok(ruta) => Some(Arc::new(image::open(ruta).unwrap().into_rgb8())),
            Err(_) => fondos(&[en_su_lugar], None).remove(0).0,
        };
        let bases = ["Quiet", "Centered", "Poster", "Lyrics", "Flip", "Flip"];
        let ms = Duration::from_millis(300);
        let grande = v[0].clone();
        slint::Timer::single_shot(ms, move || {
            let w = grande.upgrade().unwrap();
            w.window().set_size(slint::PhysicalSize::new(1920, 1080));
        });
        slint::Timer::single_shot(ms * 3, move || {
            let i = ella().unwrap();
            let (p, w) = (&i.pantallas[0], v[0].upgrade().unwrap());
            p.toca.set(true);
            for (n, base) in bases.iter().enumerate() {
                for editar in [false, true] {
                    i.como
                        .set(Some(if editar { Como::Editar(0) } else { Como::AMano }));
                    i.lista.set(true);
                    w.set_animar(false);
                    w.set_abierto(true);
                    w.global::<Escena>().set_editando(editar);
                    i.diseno.borrow_mut().partir(base);
                    i.diseno.borrow_mut().apilado |= n == 5;
                    i.hora.set((9, 41));
                    {
                        let mut d = i.datos.borrow_mut();
                        d.clima = Some((
                            "\u{f172}".into(),
                            "24°, partly cloudy".into(),
                            "High 29°, low 18°".into(),
                        ));
                        d.alarma = Some((2, "\u{ebdb}", "Orange alert for storms".into()));
                        d.titulo = "Sample Song".into();
                        d.artista = "Sample Artist".into();
                        d.tiempo = Some((40.0, Instant::now(), 100.0, false));
                        d.letra = (DE_MUESTRA.iter().enumerate())
                            .map(|(n, l)| (n as f64 * 30.0, l.to_string()))
                            .collect();
                        d.linea = None;
                        d.pendiente = Some(("Send the report".into(), "Today 18:30".into()));
                    }
                    if let Some(f) = &foto {
                        let ancho = if editar { 1480 } else { 1920 };
                        let b =
                            inactividad::preparar(f, ancho, ancho * 9 / 16, i.diseno.borrow().blur);
                        w.set_fondo(Image::from_rgb8(b));
                        let b = inactividad::preparar(f, 200, 112, 8);
                        w.global::<Editor>().set_muestra(Image::from_rgb8(b));
                    }
                    i.lugares.borrow_mut().clear();
                    i.pintar_diseno();
                    i.pintar_hora(false);
                    i.pintar_datos();
                    if n == 5 && !editar {
                        // A mitad de la vuelta
                        let e = w.global::<Escena>();
                        use slint::Model;
                        let t: Vec<_> = (e.get_tarjetas().iter())
                            .map(|t| TarjetaReloj { cambia: true, ..t })
                            .collect();
                        e.set_tarjetas(ModelRc::new(VecModel::from(t)));
                        e.set_giro(0.35);
                    }
                    let f = p.panel.window().take_snapshot().unwrap();
                    if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                        let nombre = if editar { "editor" } else { "pantalla" };
                        let color = image::ColorType::Rgba8;
                        let ruta = format!("{c}/{nombre}-{n}-{base}.png");
                        image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color)
                            .unwrap();
                    }
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
