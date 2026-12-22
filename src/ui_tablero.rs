//! El tablero (CAE-57), el "dashboard" de Stellaria: inicio, multimedia, rendimiento y tiempo. Abre con un clic
//! en el reloj o el clima, con Win+Alt+A o llevando el mouse al centro del borde de arriba. Cerrado no mide nada.

use crate::ajustes::{self, si, Opcion};
use crate::clima::Clima;
use crate::config::{Config, Medidas};
use crate::equipo::{self, Disco, Ficha, Lectura};
use crate::letras::{self, Linea};
use crate::lugares::Panel;
use crate::medios::{self, Ahora, Pedido};
use crate::monitores::{self, Monitor};
use crate::widgets::Forma;
use crate::{red, sistema, ui_notas, widgets, DiaClima, DiaMes, LectorTablero, PanelTablero};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

pub const TITULO: &str = "ferraria-tablero";
pub const INICIO: i32 = 0;
const MULTIMEDIA: i32 = 1;
const RENDIMIENTO: i32 = 2;
pub const TIEMPO: i32 = 3;

/// El tamano de cada pagina en px logicos, y lo que se le suma (como en ui/panel-tablero.slint).
/// La del inicio es la mas grande que puede ser: depende de los widgets (CAE-96).
const PAGINAS: [(f32, f32); 4] = [
    (827.0, 367.0),
    (1000.0, 400.0),
    (940.0, 382.0),
    (840.0, 462.0),
];
const DE_MAS: (f32, f32) = (32.0, 94.0);
/// Lo mismo, con las pestanas bajas (CAE-145).
fn de_mas() -> (f32, f32) {
    let bajas = ajustes::encabezados().tablero != Forma::Alto;
    (DE_MAS.0, DE_MAS.1 - if bajas { 22.0 } else { 0.0 })
}
/// El lado de las tapas.
const TAPAS: [f32; 2] = [144.0, 228.0];
/// Cuantas lecturas de red muestra el grafico, y cuanto mide.
const LECTURAS: usize = 40;
const GRAFICO: (f32, f32) = (303.0, 78.0);

/// El ancho que tiene ahora la pagina de inicio.
static ANCHO_INICIO: AtomicU32 = AtomicU32::new(PAGINAS[0].0.to_bits());

/// Medio ancho de la zona del borde de arriba, sin la curva.
pub fn medio_ancho() -> f32 {
    (f32::from_bits(ANCHO_INICIO.load(Ordering::Relaxed)) + DE_MAS.0) / 2.0
}

/// Lo que corre solo mientras esta abierto: al soltarlo, frena.
struct Abierto {
    vivo: Arc<AtomicBool>,
    a_medios: Option<Sender<Pedido>>,
}

impl Drop for Abierto {
    fn drop(&mut self) {
        self.vivo.store(false, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Musica {
    /// Por donde iba, cuando se leyo, cuanto dura y si suena
    tiempo: Option<(f64, Instant, f64, bool)>,
    titulo: String,
    artista: String,
    /// De que cancion se busco la letra
    letra_de: Option<(String, String)>,
    letra: Vec<Linea>,
    elegido: String,
    /// Los reproductores que ya se dibujaron: programa, titulo, autor, si suena y si es el elegido
    lectores: Vec<(String, String, String, bool, bool)>,
}

struct Tablero {
    panel: PanelTablero,
    mons: Vec<Monitor>,
    med: Medidas,
    /// Lo que mide la pagina de inicio
    inicio: Cell<(f32, f32)>,
    donde: Cell<usize>,
    con_mouse: Cell<bool>,
    adentro: Cell<Instant>,
    /// La ventana que tenia el teclado, y si el tablero ya lo tuvo (como el menu de sesion)
    antes: Cell<isize>,
    tuvo: Cell<bool>,
    cerrado: Cell<Option<Instant>>,
    pestana: Arc<AtomicU32>,
    abierto: RefCell<Option<Abierto>>,
    musica: RefCell<Musica>,
    trafico: RefCell<VecDeque<(f64, f64)>>,
    discos: RefCell<Vec<Disco>>,
    disco: Cell<char>,
    /// Ano y mes que muestra el calendario
    mes: Cell<(i32, i32)>,
    vigia: slint::Timer,
    cierre: slint::Timer,
    vueltas: Cell<u32>,
}

thread_local! {
    static EL_TABLERO: RefCell<Option<Rc<Tablero>>> = const { RefCell::new(None) };
}

fn tablero() -> Option<Rc<Tablero>> {
    EL_TABLERO.with_borrow(|t| t.clone())
}

/// Hace algo con el tablero, desde cualquier hilo.
fn con_el_tablero(f: impl FnOnce(Rc<Tablero>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(t) = tablero() {
            f(t);
        }
    });
}

pub fn abierto() -> bool {
    tablero().is_some_and(|t| t.panel.get_abierto())
}

/// Lo abre en ese monitor (None = donde esta el mouse) y en esa pestana, o lo cierra si ya la mostraba.
pub fn alternar(i: Option<usize>, pestana: Option<i32>) {
    let Some(t) = tablero() else { return };
    let i = i
        .or_else(|| monitores::cual(&t.mons, monitores::mouse()))
        .unwrap_or(0);
    if t.panel.get_abierto() {
        let misma = pestana.is_none_or(|p| p == t.panel.get_pestana());
        if misma || t.donde.get() != i {
            return t.cerrar();
        }
        return t.mostrar(pestana.unwrap_or(INICIO));
    }
    // El clic que lo cerro por perder el teclado no lo vuelve a abrir
    if (t.cerrado.get()).is_some_and(|c| c.elapsed() < Duration::from_millis(400)) {
        return;
    }
    if let Some(p) = pestana {
        t.mostrar(p);
    }
    t.abrir(i, false);
}

/// Lo pidio el mouse desde su borde.
pub fn asomar(i: usize) {
    if let Some(t) = tablero() {
        if !t.panel.get_abierto() {
            t.abrir(i, true);
        }
    }
}

impl Tablero {
    fn abrir(self: &Rc<Self>, i: usize, mouse: bool) {
        let (p, m) = (&self.panel, self.mons[i]);
        let k = m.escala;
        self.donde.set(i);
        self.con_mouse.set(mouse);
        self.tuvo.set(false);
        self.adentro.set(Instant::now());
        self.cierre.stop();

        // La ventana tiene el tamano de la pagina mas grande
        let mayor = |f: fn(&(f32, f32)) -> f32| PAGINAS.iter().map(f).fold(0.0, f32::max);
        let s = ajustes::sitio(Panel::Tablero);
        p.set_lado(s.lado() as i32);
        p.set_esquina(s.esquina());
        let mas = de_mas();
        p.set_pestanas_bajas(mas != DE_MAS);
        let t = (mayor(|p| p.0) + mas.0, mayor(|p| p.1) + mas.1);
        let t = s.con_curvas(t, self.med.cajones);
        crate::tamano::medir(p.window(), t.0, t.1);
        p.window().set_position(s.donde(&m, &self.med, t));

        let t = hoy();
        self.mes.set((t.0, t.1));
        self.pintar_mes();
        self.pintar_hora();
        self.trafico.borrow_mut().clear();
        p.set_curva_baja("".into());
        p.set_curva_sube("".into());
        self.encender(k);

        monitores::mostrar(TITULO, true);
        if !mouse {
            unsafe {
                self.antes.set(GetForegroundWindow() as isize);
                SetForegroundWindow(monitores::ventana(TITULO) as HWND);
            }
            p.invoke_enfocar();
        }
        p.set_abierto(true);
        self.ver_notas();
        let yo = self.clone();
        let ms = Duration::from_millis(50);
        self.vigia
            .start(slint::TimerMode::Repeated, ms, move || yo.vigilar());
    }

    /// Pone los widgets del inicio en su lugar (CAE-96).
    fn acomodar(&self) {
        let (p, (a, m)) = (&self.panel, self.mes.get());
        let seis = calendario(a, m, hoy()).len() > 35;
        let v = ajustes::otros().widgets;
        let (sitios, ancho, alto) = widgets::tablero(&v, p.get_charla(), seis);
        self.inicio.set((ancho, alto));
        ANCHO_INICIO.store(ancho.to_bits(), Ordering::Relaxed);
        p.set_sitios(ModelRc::new(VecModel::from(sitios.to_vec())));
        p.set_ancho_inicio(ancho);
        p.set_alto_inicio(alto);
    }

    /// Arranca lo que mide la PC y mira los reproductores.
    fn encender(self: &Rc<Self>, escala: f32) {
        let vivo = Arc::new(AtomicBool::new(true));
        let (v, pestana) = (vivo.clone(), self.pestana.clone());
        // Los widgets que muestran algo de esto; si no estan, se mide solo en Rendimiento
        let mirar = ajustes::en_tablero("medidas") || ajustes::en_tablero("persona");
        std::thread::spawn(move || {
            let f = equipo::ficha(escala);
            con_el_tablero(move |t| t.ficha(f));
            let mut medidor = equipo::Medidor::default();
            let mut espera = 300;
            while v.load(Ordering::Relaxed) {
                let rendimiento = pestana.load(Ordering::Relaxed) == RENDIMIENTO as u32;
                if !mirar && !rendimiento {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                let l = medidor.leer(rendimiento);
                con_el_tablero(move |t| t.lectura(l));
                // La segunda va enseguida: la primera no alcanza para medir
                for _ in 0..espera / 50 {
                    if !v.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                espera = 1000;
            }
        });
        self.abierto.replace(Some(Abierto {
            vivo,
            a_medios: None,
        }));
        self.mirar_musica();
    }

    /// Empieza a mirar los reproductores, si algo de lo que se ve los muestra.
    fn mirar_musica(&self) {
        let mut abierto = self.abierto.borrow_mut();
        let Some(a) = abierto.as_mut().filter(|a| a.a_medios.is_none()) else {
            return;
        };
        if self.panel.get_pestana() != MULTIMEDIA && !ajustes::en_tablero("musica") {
            return;
        }
        let escala = self.mons[self.donde.get()].escala;
        let lados = TAPAS.map(|l| (l * escala).round() as u32);
        let elegido = self.musica.borrow().elegido.clone();
        a.a_medios = Some(medios::mirar(elegido, lados, 0.5, |a| {
            con_el_tablero(move |t| t.ahora(a))
        }));
    }

    fn cerrar(self: &Rc<Self>) {
        self.vigia.stop();
        self.abierto.replace(None);
        self.panel.set_abierto(false);
        self.poner_charla(false);
        self.cerrado.set(Some(Instant::now()));
        if !self.con_mouse.get() {
            unsafe {
                // Solo si todavia lo tiene el tablero: si no, ya se eligio otra ventana
                if GetForegroundWindow() as isize == monitores::ventana(TITULO) {
                    SetForegroundWindow(self.antes.get() as HWND);
                }
            }
        }
        let ms = Duration::from_millis(380);
        self.cierre.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(TITULO, false)
        });
    }

    /// Cada 50 ms mientras esta abierto.
    fn vigilar(self: &Rc<Self>) {
        let m = self.mons[self.donde.get()];
        if monitores::tapado(&m) {
            return self.cerrar();
        }
        if self.con_mouse.get() {
            let (ancho, alto) = match self.panel.get_pestana() {
                INICIO => self.inicio.get(),
                // Sin la letra es mas baja
                MULTIMEDIA if !self.panel.get_con_letra() => (1000.0, 320.0),
                p => PAGINAS[p as usize],
            };
            let s = ajustes::sitio(Panel::Tablero);
            let mas = de_mas();
            let t = s.con_curvas((ancho + mas.0, alto + mas.1), self.med.cajones);
            let encima = s.encima(&m, &self.med, t, monitores::mouse());
            if encima {
                self.adentro.set(Instant::now());
            } else if self.adentro.get().elapsed() > Duration::from_millis(140) {
                return self.cerrar();
            }
        } else if unsafe { GetForegroundWindow() } as isize == monitores::ventana(TITULO) {
            self.tuvo.set(true);
        } else if self.tuvo.get() {
            return self.cerrar();
        }
        self.vueltas.set(self.vueltas.get().wrapping_add(1));
        if self.vueltas.get().is_multiple_of(4) {
            self.avanzar();
            self.pintar_hora();
        }
    }

    fn mostrar(self: &Rc<Self>, pestana: i32) {
        self.panel.set_pestana(pestana);
        self.pestana.store(pestana as u32, Ordering::Relaxed);
        self.poner_charla(false);
        self.mirar_musica();
        self.ver_notas();
        self.buscar_letra();
    }

    // --- Inicio ---

    /// Con el inicio a la vista, las notitas ya se vieron: queda marcado cuantas eran nuevas.
    fn ver_notas(&self) {
        if !self.panel.get_abierto()
            || self.panel.get_pestana() != INICIO
            || !ajustes::en_tablero("persona")
        {
            return;
        }
        let v = ui_notas::ver();
        (self.panel).set_notas_nuevas(v.as_ref().map_or(0, |v| v.sin_ver as i32));
        self.pintar_notas(v);
        ui_notas::marcar_vistas();
    }

    fn pintar_notas(&self, v: Option<ui_notas::Vista>) {
        let p = &self.panel;
        p.set_con_notas(v.is_some());
        let Some(v) = v else { return };
        let (texto, hace) = v.ultima.unwrap_or_default();
        p.set_nota_otro(v.otro.into());
        p.set_nota_conectada(v.ahora.conectada);
        p.set_nota_reunida(v.ahora.otro_reunido);
        p.set_yo_reunido(v.ahora.yo_reunido);
        p.set_nota_ausente(v.ahora.otro_ausente);
        p.set_yo_ausente(v.ahora.yo_ausente);
        p.set_nota_ultima(texto.into());
        p.set_nota_hace(hace.into());
        p.set_notas(ModelRc::new(VecModel::from(v.notas)));
        let k = p.window().scale_factor();
        p.set_nota_retrato(ui_notas::foto(false, (22.0 * k) as u32));
        p.set_nota_retrato_charla(ui_notas::foto(false, (28.0 * k) as u32));
        self.mi_foto();
    }

    /// La que se eligio para las notitas (CAE-110), o la de Windows.
    fn mi_foto(&self) {
        let p = &self.panel;
        let f = ui_notas::foto(true, (66.0 * p.window().scale_factor()) as u32);
        if f.size().width > 0 {
            p.set_foto(f);
        }
    }

    /// Abre o cierra la charla. Para escribir hace falta el teclado, aunque el tablero se haya abierto con el mouse;
    /// desde ahi ya no se cierra porque el mouse se vaya.
    fn charla(&self, si: bool) {
        if si && self.con_mouse.replace(false) {
            self.tuvo.set(false);
            unsafe {
                self.antes.set(GetForegroundWindow() as isize);
                SetForegroundWindow(monitores::ventana(TITULO) as HWND);
            }
        }
        self.panel.set_notas_nuevas(0);
        self.poner_charla(si);
    }

    fn poner_charla(&self, si: bool) {
        if self.panel.get_charla() != si {
            self.panel.set_charla(si);
            self.acomodar();
        }
    }

    fn pintar_hora(&self) {
        let p = &self.panel;
        let t = ahora_local();
        p.set_horas(format!("{:02}", t.wHour).into());
        p.set_minutos(format!("{:02}", t.wMinute).into());
        let segundos = if si(Opcion::Segundos) {
            format!("{:02}", t.wSecond)
        } else {
            String::new()
        };
        p.set_segundos(segundos.into());
        p.set_fecha(fecha().into());
    }

    fn cambiar_mes(&self, cuanto: i32) {
        let t = hoy();
        self.mes.set(if cuanto == 0 {
            (t.0, t.1)
        } else {
            let (a, m) = self.mes.get();
            let n = a * 12 + m - 1 + cuanto;
            (n.div_euclid(12), n.rem_euclid(12) + 1)
        });
        self.pintar_mes();
    }

    fn pintar_mes(&self) {
        let (p, t) = (&self.panel, hoy());
        let (a, m) = self.mes.get();
        p.set_mes(format!("{} {a}", MESES[m as usize - 1]).into());
        p.set_otro_mes((a, m) != (t.0, t.1));
        p.set_dias(ModelRc::new(VecModel::from(calendario(a, m, t))));
        self.acomodar();
    }

    fn ficha(&self, f: Ficha) {
        let p = &self.panel;
        p.set_sistema(f.sistema.into());
        p.set_cpu_modelo(f.cpu.into());
        p.set_gpu_modelo(f.gpu.into());
        p.set_foto(f.foto.map(Image::from_rgba8).unwrap_or_default());
        self.mi_foto();
    }

    // --- Rendimiento ---

    fn lectura(&self, l: Lectura) {
        let p = &self.panel;
        p.set_cpu(l.cpu);
        p.set_cpu_temp(l.cpu_temp.unwrap_or(0.0));
        p.set_gpu(l.gpu.unwrap_or(-1.0));
        p.set_gpu_temp(l.gpu_temp.unwrap_or(0.0));
        p.set_ram(l.ram.0 as f32 / l.ram.1.max(1) as f32);
        p.set_ram_texto(gigas(l.ram.0, l.ram.1).into());
        p.set_prendida(prendida(l.minutos_prendida).into());
        if let Some(b) = sistema::leer_bateria() {
            p.set_con_bateria(true);
            p.set_bateria(b.texto.parse::<f32>().unwrap_or(0.0) / 100.0);
            p.set_bateria_icono(b.icono.into());
            p.set_bateria_estado(b.ayuda.into());
        }
        self.discos.replace(l.discos);
        self.pintar_discos();

        if let Some((baja, sube)) = l.trafico {
            p.set_baja(red::velocidad(baja).into());
            p.set_sube(red::velocidad(sube).into());
            let mut t = self.trafico.borrow_mut();
            t.push_back((baja, sube));
            while t.len() > LECTURAS {
                t.pop_front();
            }
            let techo = t.iter().fold(1024.0, |m: f64, v| m.max(v.0).max(v.1));
            let curva = |f: fn(&(f64, f64)) -> f64| {
                curva(&t.iter().map(|v| f(v) / techo).collect::<Vec<_>>())
            };
            p.set_curva_baja(curva(|v| v.0).into());
            p.set_curva_sube(curva(|v| v.1).into());
        }
        let total = |v: u64| red::cantidad(v as f64);
        p.set_total(format!("↓ {}  ↑ {}", total(l.total.0), total(l.total.1)).into());
    }

    fn pintar_discos(&self) {
        let (p, d) = (&self.panel, self.discos.borrow());
        let parte = |d: &Disco| d.usado as f32 / d.total.max(1) as f32;
        if let Some(c) = d.iter().find(|d| d.letra == 'C').or(d.first()) {
            p.set_disco_c(parte(c));
        }
        let Some(e) = (d.iter().find(|d| d.letra == self.disco.get())).or(d.first()) else {
            return;
        };
        p.set_disco(parte(e));
        p.set_disco_texto(gigas(e.usado, e.total).into());
        p.set_disco_letra(format!("{}:\\", e.letra).into());
        p.set_varios_discos(d.len() > 1);
    }

    fn otro_disco(&self) {
        {
            let d = self.discos.borrow();
            let i = d.iter().position(|d| d.letra == self.disco.get());
            if let Some(d) = d.get(i.map_or(0, |i| (i + 1) % d.len())) {
                self.disco.set(d.letra);
            }
        }
        self.pintar_discos();
    }

    // --- Multimedia ---

    fn ahora(self: &Rc<Self>, a: Ahora) {
        let p = &self.panel;
        p.set_hay(a.cancion.is_some());
        let c = a.cancion.unwrap_or_default();
        p.set_titulo(c.titulo.as_str().into());
        p.set_artista(c.artista.as_str().into());
        p.set_album(c.album.into());
        p.set_suena(c.suena);
        p.set_puede_mezclar(c.mezclar.is_some());
        p.set_mezcla(c.mezclar.unwrap_or(false));
        p.set_puede_repetir(c.repetir.is_some());
        p.set_repite(c.repetir.unwrap_or(0));
        p.set_largo(if a.largo > 0.0 {
            reloj(a.largo).into()
        } else {
            "--:--".into()
        });
        if let Some([chica, grande]) = a.tapas {
            p.set_tapa_chica(chica.map(Image::from_rgba8).unwrap_or_default());
            p.set_tapa_grande(grande.map(Image::from_rgba8).unwrap_or_default());
        }
        let claves: Vec<_> = (a.lectores.iter())
            .map(|l| {
                let (t, de) = (l.titulo.clone(), l.artista.clone());
                (l.id.clone(), t, de, l.suena, l.id == a.id)
            })
            .collect();
        // Rehacer la lista cortaria un clic
        if self.musica.borrow().lectores != claves {
            let lectores: Vec<LectorTablero> = (a.lectores.into_iter())
                .map(|l| LectorTablero {
                    elegido: l.id == a.id,
                    id: l.id.into(),
                    app: l.app.nombre.into(),
                    icono: crate::apps::para(l.app.icono.clone(), 24.0, p.window()),
                    icono_chico: crate::apps::para(l.app.icono, 18.0, p.window()),
                    titulo: l.titulo.into(),
                    artista: l.artista.into(),
                    suena: l.suena,
                })
                .collect();
            p.set_lectores(ModelRc::new(VecModel::from(lectores)));
        }
        {
            let mut m = self.musica.borrow_mut();
            m.lectores = claves;
            m.tiempo = Some((a.posicion, Instant::now(), a.largo, c.suena));
            m.titulo = c.titulo;
            m.artista = c.artista;
        }
        self.buscar_letra();
        self.avanzar();
    }

    /// Corre la cancion y la letra entre una lectura y la otra.
    fn avanzar(&self) {
        let (p, m) = (&self.panel, self.musica.borrow());
        let Some((desde, cuando, largo, suena)) = m.tiempo else {
            return;
        };
        let mut va = desde;
        if suena {
            va += cuando.elapsed().as_secs_f64();
        }
        if largo > 0.0 {
            va = va.min(largo);
        }
        // De a 1/500, menos de un pixel: si no, se redibuja cinco veces por segundo sin que se note
        let parte = if largo > 0.0 { va / largo } else { 0.0 };
        p.set_avance(((parte * 500.0).round() / 500.0) as f32);
        p.set_posicion(reloj(va).into());
        // Un poco antes, para llegar a leerla
        p.set_letra_va(m.letra.partition_point(|l| l.0 <= va + 0.25) as i32 - 1);
    }

    /// Solo con la pestana a la vista: es lo unico que manda afuera el nombre de lo que suena.
    fn buscar_letra(self: &Rc<Self>) {
        let p = &self.panel;
        let mostrando = self.abierto.borrow().is_some() && p.get_pestana() == MULTIMEDIA;
        if !si(Opcion::Letras) || !mostrando {
            return;
        }
        let mut m = self.musica.borrow_mut();
        let clave = (m.titulo.clone(), m.artista.clone());
        if m.letra_de.as_ref() == Some(&clave) {
            return;
        }
        m.letra_de = Some(clave.clone());
        let largo = m.tiempo.map_or(0.0, |t| t.2);
        drop(m);
        if clave.0.is_empty() {
            return self.letra(Vec::new(), "Nothing playing");
        }
        self.letra(Vec::new(), "Searching for lyrics…");
        std::thread::spawn(move || {
            let l = letras::buscar(&clave.0, &clave.1, largo);
            con_el_tablero(move |t| {
                // Mientras se buscaba pudo cambiar la cancion
                if t.musica.borrow().letra_de.as_ref() != Some(&clave) {
                    return;
                }
                let aviso = if l.is_some() {
                    "No lyrics found for this track"
                } else {
                    "Lyrics unavailable (no connection)"
                };
                t.letra(l.unwrap_or_default(), aviso);
                t.avanzar();
            });
        });
    }

    fn letra(&self, l: Vec<Linea>, aviso: &str) {
        let textos: Vec<slint::SharedString> = l.iter().map(|l| l.1.as_str().into()).collect();
        self.panel.set_letra_va(-1);
        self.panel.set_letra(ModelRc::new(VecModel::from(textos)));
        self.panel.set_letra_aviso(aviso.into());
        self.musica.borrow_mut().letra = l;
    }

    fn pedir(&self, p: Pedido) {
        if let Some(a) = self.abierto.borrow().as_ref() {
            if let Some(a) = &a.a_medios {
                let _ = a.send(p);
            }
        }
    }
}

/// Si se ven las notitas, que estan en el inicio.
pub fn en_inicio() -> bool {
    ajustes::en_tablero("persona")
        && tablero().is_some_and(|t| t.panel.get_abierto() && t.panel.get_pestana() == INICIO)
}

/// Deja lugar a otra cosa.
pub fn irse() {
    if let Some(t) = tablero().filter(|t| t.panel.get_abierto()) {
        t.cerrar();
    }
}

/// Cambio que widgets se ven, o su orden (CAE-96).
pub fn repasar_widgets() {
    if let Some(t) = tablero() {
        // Si estaba abierto, la proxima vez ya mide solo lo que se ve
        if t.panel.get_abierto() {
            t.cerrar();
        }
        t.acomodar();
    }
}

/// Cambiaron las notitas, o la otra PC vino o se fue.
pub fn notas(v: Option<ui_notas::Vista>) {
    if let Some(t) = tablero() {
        t.pintar_notas(v);
        if en_inicio() {
            ui_notas::marcar_vistas();
        }
    }
}

/// Se prendio o se apago la letra de las canciones.
pub fn con_letra(v: bool) {
    if let Some(t) = tablero() {
        t.panel.set_con_letra(v);
    }
}

/// Llego el clima (None = esta apagado).
pub fn clima(c: Option<&Clima>) {
    let Some(t) = tablero() else { return };
    let p = &t.panel;
    let Some(c) = c else {
        p.set_clima_estado("Weather disabled".into());
        p.set_ciudad("Weather disabled".into());
        return;
    };
    let hora = |h: &str| if h.is_empty() { "--:--" } else { h }.into();
    let mut estado = c.estado.to_string();
    if let Some(l) = estado.get_mut(..1) {
        l.make_ascii_uppercase();
    }
    p.set_clima_icono(c.icono.into());
    p.set_clima_grados(format!("{}C", c.temperatura).into());
    p.set_clima_estado(estado.into());
    p.set_ciudad(c.ciudad.as_str().into());
    p.set_amanecer(hora(&c.amanecer));
    p.set_atardecer(hora(&c.atardecer));
    p.set_humedad(format!("{}%", c.humedad).into());
    p.set_sensacion(format!("{}°C", c.sensacion).into());
    p.set_viento(format!("{} km/h", c.viento).into());
    let dias: Vec<DiaClima> = (c.dias.iter().enumerate())
        .filter_map(|(i, d)| {
            let mut f = d.fecha.split('-').map(|n| n.parse::<i32>());
            let (a, m, n) = (f.next()?.ok()?, f.next()?.ok()?, f.next()?.ok()?);
            let dia = DIAS[dia_de_semana(a, m, n) as usize];
            Some(DiaClima {
                nombre: if i == 0 { "Today" } else { &dia[..3] }.into(),
                fecha: format!("{} {n}", MESES.get(m as usize - 1)?.get(..3)?).into(),
                icono: d.icono.into(),
                rango: format!("{}° / {}°", d.minima, d.maxima).into(),
            })
        })
        .collect();
    p.set_pronostico(ModelRc::new(VecModel::from(dias)));
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelTablero>, slint::PlatformError> {
    let panel = PanelTablero::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.set_con_letra(cfg.tablero.letras);
    panel.show()?;
    let debil = panel.as_weak();
    let t = Rc::new(Tablero {
        panel,
        mons: mons.to_vec(),
        med: cfg.medidas,
        inicio: Cell::new((PAGINAS[0].0, PAGINAS[0].1)),
        donde: Cell::new(0),
        con_mouse: Cell::new(false),
        adentro: Cell::new(Instant::now()),
        antes: Cell::new(0),
        tuvo: Cell::new(false),
        cerrado: Cell::new(None),
        pestana: Arc::default(),
        abierto: RefCell::default(),
        musica: RefCell::default(),
        trafico: RefCell::default(),
        discos: RefCell::default(),
        disco: Cell::new('C'),
        mes: Cell::new((2000, 1)),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
        vueltas: Cell::new(0),
    });
    let yo = t.clone();
    t.panel.on_cerrar(move || {
        if yo.panel.get_abierto() {
            yo.cerrar();
        }
    });
    let yo = t.clone();
    t.panel.on_elegir_pestana(move |p| yo.mostrar(p));
    let yo = t.clone();
    t.panel.on_cambiar_mes(move |c| yo.cambiar_mes(c));
    let yo = t.clone();
    t.panel.on_otro_disco(move || yo.otro_disco());
    let yo = t.clone();
    t.panel.on_abrir_charla(move |si| yo.charla(si));
    t.panel.on_alternar_reunido(ui_notas::alternar_reunido);
    t.panel.on_escribir_nota(|t| ui_notas::escribir(&t));
    t.panel.on_llamar(ui_notas::llamar);
    let yo = t.clone();
    t.panel
        .on_control(move |que| yo.pedir(Pedido::de_boton(&que)));
    let yo = t.clone();
    t.panel.on_elegir_lector(move |id| {
        yo.musica.borrow_mut().elegido = id.to_string();
        yo.pedir(Pedido::Elegir(id.to_string()));
    });
    let yo = t.clone();
    t.panel
        .on_pausar_lector(move |id| yo.pedir(Pedido::PausaDe(id.to_string())));
    t.acomodar();
    EL_TABLERO.set(Some(t));
    Ok(debil)
}

// --- Cuentas ---

const DIAS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MESES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn hoy() -> (i32, i32, i32) {
    let t = ahora_local();
    (t.wYear as i32, t.wMonth as i32, t.wDay as i32)
}

pub fn ahora_local() -> SYSTEMTIME {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    }
}

/// La hora, de 0 a 23.
pub fn hora() -> u16 {
    ahora_local().wHour
}

/// "Thursday, December 10"
pub fn fecha() -> String {
    let (a, m, d) = hoy();
    let dia = DIAS[dia_de_semana(a, m, d) as usize];
    format!("{dia}, {} {d}", MESES[m as usize - 1])
}

/// "Thu, Dec 10"
pub fn fecha_corta() -> String {
    let (a, m, d) = hoy();
    let dia = DIAS[dia_de_semana(a, m, d) as usize];
    format!("{}, {} {d}", &dia[..3], &MESES[m as usize - 1][..3])
}

/// 0 = lunes (la cuenta de Sakamoto).
fn dia_de_semana(a: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let a = if m < 3 { a - 1 } else { a };
    (a + a / 4 - a / 100 + a / 400 + T[(m as usize + 11) % 12] + d + 6).rem_euclid(7)
}

fn dias_del_mes(a: i32, m: i32) -> i32 {
    match m {
        2 if (a % 4 == 0 && a % 100 != 0) || a % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Las semanas del mes, de lunes a domingo, con el final del mes anterior y el principio del que sigue.
fn calendario(a: i32, m: i32, hoy: (i32, i32, i32)) -> Vec<DiaMes> {
    let largo = dias_del_mes(a, m);
    let previo = if m == 1 { 31 } else { dias_del_mes(a, m - 1) };
    let corrida = dia_de_semana(a, m, 1);
    let semanas = (corrida + largo + 6) / 7;
    (0..semanas * 7)
        .map(|i| {
            let d = i - corrida + 1;
            let fuera = d < 1 || d > largo;
            DiaMes {
                numero: match d {
                    ..1 => previo + d,
                    _ if d > largo => d - largo,
                    _ => d,
                },
                finde: i % 7 >= 5,
                fuera,
                hoy: !fuera && (a, m, d) == hoy,
            }
        })
        .collect()
}

fn reloj(seg: f64) -> String {
    let s = seg.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn prendida(min: u64) -> String {
    match (min / 1440, min / 60 % 24, min % 60) {
        (0, 0, m) => format!("up for {m} min"),
        (0, h, m) => format!("up for {h} h {m:02}"),
        (d, h, _) => format!("up for {d} d {h} h"),
    }
}

fn gigas(usado: u64, total: u64) -> String {
    let g = |v: u64| v as f64 / (1u64 << 30) as f64;
    format!("{:.1} / {:.1} GiB", g(usado), g(total))
}

/// El grafico de red: valores de 0 a 1, el ultimo a la derecha. Vacio hasta tener dos.
fn curva(v: &[f64]) -> String {
    if v.len() < 2 {
        return String::new();
    }
    let (w, h) = GRAFICO;
    let paso = w / (LECTURAS - 1) as f32;
    let desde = w - paso * (v.len() - 1) as f32;
    let mut s = format!("M{desde:.1} {h}");
    for (i, v) in v.iter().enumerate() {
        let (x, y) = (desde + i as f32 * paso, h - *v as f32 * (h - 4.0) - 2.0);
        s += &format!("L{x:.1} {y:.1}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Las capturas de la pagina (CAE-157), con datos inventados: el tablero y las utilidades en varios esquemas, en
    /// la carpeta FERRARIA_VOLCAR. Con SLINT_SCALE_FACTOR=2 salen al doble. `cargo test dibuja_la_pagina -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_pagina() {
        use crate::{tema, CopiadoFila, PanelUtilidades, PendienteFila, TintaMini};
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let tapa = image::open(format!("{carpeta}/tapa.png")).expect("falta tapa.png");
        let tapa = |lado: u32, radio| {
            Image::from_rgba8(crate::medios::recortar(&tapa, (lado, lado), radio))
        };
        const ESQUEMAS: [&str; 8] = [
            "",
            "caelestia/default",
            "catppuccin/mocha",
            "gruvbox/medium",
            "everforest/medium",
            "nord/medium",
            "tokyonight/medium",
            "rosepine/dawn",
        ];
        let paleta = |esquema: &str| {
            (!esquema.is_empty()).then(|| {
                let modo = if esquema.ends_with("dawn") {
                    "claro"
                } else {
                    "oscuro"
                };
                tema::paleta(&tema::firma(&tema::Ajustes {
                    esquema: esquema.into(),
                    modo: modo.into(),
                    ..Default::default()
                }))
            })
        };
        let tintar = |t: TintaMini, p: &tema::Paleta| {
            t.set_superficie(p.de("surface"));
            t.set_contenedor(p.de("surfaceContainer"));
            t.set_contenedor_alto(p.de("surfaceContainerHigh"));
            t.set_primario(p.de("primary"));
            t.set_sobre_primario(p.de("onPrimary"));
            t.set_secundario(p.de("secondary"));
            t.set_terciario(p.de("tertiary"));
            t.set_realce(p.de("secondaryContainer"));
            t.set_sobre_realce(p.de("onSecondaryContainer"));
            t.set_texto(p.de("onSurface"));
            t.set_texto_suave(p.de("onSurfaceVariant"));
            t.set_contenedor_primario(p.de("primaryContainer"));
            t.set_sobre_contenedor_primario(p.de("onPrimaryContainer"));
            t.set_contenedor_terciario(p.de("tertiaryContainer"));
            t.set_contorno(p.de("outline"));
        };
        type Foto = Box<dyn Fn() -> slint::SharedPixelBuffer<slint::Rgba8Pixel>>;
        let mut fotos: Vec<(String, Foto)> = Vec::new();
        macro_rules! sacar {
            ($nombre:expr, $p:expr, $t:expr) => {{
                let (p, t) = ($p, $t);
                p.set_animar(false);
                p.set_abierto(true);
                let w = p.window();
                w.set_position(slint::PhysicalPosition::new(-30000, -30000));
                w.set_size(slint::LogicalSize::new(t.0, t.1));
                p.show().unwrap();
                let foto = move || p.window().take_snapshot().unwrap();
                fotos.push(($nombre, Box::new(foto)));
            }};
        }
        let casos = (ESQUEMAS.iter().map(|e| (INICIO, *e))).chain([
            (MULTIMEDIA, ""),
            (RENDIMIENTO, ""),
            (TIEMPO, ""),
        ]);
        for (pestana, esquema) in casos {
            let p = PanelTablero::new().unwrap();
            if let Some(c) = paleta(esquema) {
                tintar(p.global::<TintaMini>(), &c);
                let hex = |rol: &str| {
                    let c = c.de(rol);
                    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
                };
                let roles = [
                    "surface",
                    "surfaceContainer",
                    "surfaceContainerHigh",
                    "outlineVariant",
                    "onSurface",
                    "onSurfaceVariant",
                    "primary",
                    "onPrimary",
                    "secondary",
                    "tertiary",
                ];
                println!("{esquema} {}", roles.map(hex).join(" "));
            }
            p.set_pestana(pestana);
            p.set_horas("09".into());
            p.set_minutos("41".into());
            p.set_sistema("Windows 11".into());
            p.set_prendida("up 2 hours, 14 minutes".into());
            p.set_mes("December 2026".into());
            p.set_dias(ModelRc::new(VecModel::from(calendario(
                2026,
                12,
                (2026, 12, 22),
            ))));
            p.set_cpu(0.23);
            p.set_cpu_modelo("8-core processor".into());
            p.set_cpu_temp(48.0);
            p.set_gpu(0.36);
            p.set_gpu_modelo("Graphics card".into());
            p.set_gpu_temp(52.0);
            p.set_ram(0.42);
            p.set_ram_texto(gigas(13_500_000_000, 34_000_000_000).into());
            p.set_disco_c(0.58);
            p.set_disco(0.58);
            p.set_disco_texto(gigas(580_000_000_000, 1_000_000_000_000).into());
            p.set_disco_letra("C:\\".into());
            p.set_baja(red::velocidad(4_300_000.0).into());
            p.set_sube(red::velocidad(610_000.0).into());
            p.set_total("\u{2193} 1.8 GB  \u{2191} 240 MB".into());
            let onda = |f: f64, a: f64| {
                let v = (0..LECTURAS).map(|i| {
                    let x = i as f64;
                    (a * (0.55 + 0.3 * (x * f).sin() + 0.15 * (x * f * 2.7).cos())).clamp(0.02, 1.0)
                });
                curva(&v.collect::<Vec<_>>())
            };
            p.set_curva_baja(onda(0.42, 0.9).into());
            p.set_curva_sube(onda(0.31, 0.35).into());
            p.set_hay(true);
            p.set_suena(true);
            p.set_titulo("Paper Lanterns".into());
            p.set_artista("The Night Ferry".into());
            p.set_album("Harbour Songs".into());
            p.set_avance(0.42);
            p.set_posicion("1:34".into());
            p.set_largo("3:44".into());
            p.set_tapa_chica(tapa(288, 144.0));
            p.set_tapa_grande(tapa(456, 228.0));
            let letra = [
                "The harbour keeps a light for me",
                "I count the windows one by one",
                "Paper lanterns over the water",
                "Carry the evening slowly home",
                "Nobody asks what time it is",
                "We leave the radio turned low",
            ];
            p.set_letra(ModelRc::new(VecModel::from_iter(letra.map(Into::into))));
            p.set_letra_va(2);
            let lector = |app: &str, titulo: &str, elegido| LectorTablero {
                app: app.into(),
                titulo: titulo.into(),
                artista: "The Night Ferry".into(),
                icono: tapa(48, 24.0),
                icono_chico: tapa(36, 18.0),
                suena: elegido,
                elegido,
                ..Default::default()
            };
            p.set_lectores(ModelRc::new(VecModel::from(vec![lector(
                "Music player",
                "Paper Lanterns",
                true,
            )])));
            p.set_clima_icono("\u{f172}".into());
            p.set_clima_grados("24°C".into());
            p.set_clima_estado("Partly cloudy".into());
            p.set_ciudad("Cape Town".into());
            p.set_fecha("Tuesday, December 22".into());
            p.set_amanecer("05:52".into());
            p.set_atardecer("20:14".into());
            p.set_humedad("48%".into());
            p.set_sensacion("25°C".into());
            p.set_viento("12 km/h".into());
            let dias = [
                ("Tue", "22/12", "\u{f172}", "29° / 18°"),
                ("Wed", "23/12", "\u{e81a}", "31° / 19°"),
                ("Thu", "24/12", "\u{e81a}", "32° / 20°"),
                ("Fri", "25/12", "\u{f176}", "26° / 18°"),
                ("Sat", "26/12", "\u{f172}", "25° / 16°"),
                ("Sun", "27/12", "\u{e81a}", "28° / 17°"),
                ("Mon", "28/12", "\u{e81a}", "30° / 18°"),
            ];
            p.set_pronostico(ModelRc::new(VecModel::from_iter(dias.map(
                |(nombre, fecha, icono, rango)| DiaClima {
                    nombre: nombre.into(),
                    fecha: fecha.into(),
                    icono: icono.into(),
                    rango: rango.into(),
                },
            ))));
            let v = [
                "clima",
                "persona",
                "reloj",
                "calendario",
                "medidas",
                "musica",
            ]
            .map(String::from);
            let (sitios, ancho, alto) = widgets::tablero(&v, false, false);
            p.set_sitios(ModelRc::new(VecModel::from(sitios.to_vec())));
            p.set_ancho_inicio(ancho);
            p.set_alto_inicio(alto);
            let nombre = if esquema.is_empty() {
                pestana.to_string()
            } else {
                esquema.replace('/', "-")
            };
            sacar!(format!("pag-tablero-{nombre}"), p, (1100.0, 560.0));
        }
        let p = PanelUtilidades::new().unwrap();
        let todas = ["atajos", "timer", "copiado", "capturas"].map(String::from);
        let e = widgets::Encabezados {
            utilidades: widgets::Forma::Alto,
            titulos: true,
            ..Default::default()
        };
        let (sitios, ancho, alto) = widgets::utiles(&todas, 900.0, &e);
        p.set_lugares(ModelRc::new(VecModel::from(sitios.to_vec())));
        p.set_ancho(ancho);
        p.set_cabecera(0);
        p.set_fecha("Tuesday, December 22".into());
        p.set_detalle("2 things to do, the next one is Water the plants".into());
        p.set_hay_wifi(true);
        p.set_wifi(true);
        p.set_hay_bluetooth(true);
        p.set_hay_mic(true);
        p.set_mic(true);
        p.set_hay_sharex(true);
        p.set_dia(0.6);
        p.set_cabecera_icono("\u{e81a}".into());
        p.set_pomodoro_anda(true);
        p.set_pomodoro_reloj("17:20".into());
        p.set_pomodoro_avance(0.31);
        let pendiente = |id, texto: &str, hora: &str, hecho| PendienteFila {
            id,
            texto: texto.into(),
            hora: hora.into(),
            hecho,
            ..Default::default()
        };
        p.set_pendientes(ModelRc::new(VecModel::from(vec![
            pendiente(1, "Water the plants", "18:30", false),
            pendiente(2, "Send the quote", "", false),
            pendiente(3, "Book the train", "", true),
        ])));
        p.set_pendientes_faltan(2);
        p.set_pendientes_hechos(1);
        let copiado = |icono: &str, texto: &str, hace: &str| CopiadoFila {
            icono: icono.into(),
            texto: texto.into(),
            hace: hace.into(),
            ..Default::default()
        };
        p.set_copiado(ModelRc::new(VecModel::from(vec![
            CopiadoFila {
                es_color: true,
                tono: slint::Color::from_rgb_u8(0x5b, 0x8d, 0xb8),
                ..copiado("", "#5b8db8", "now")
            },
            copiado("\u{e873}", "Meet at the station at nine", "4 min"),
            copiado("\u{e157}", "https://slint.dev", "12 min"),
        ])));
        sacar!("pag-utilidades".into(), p, (ancho + 25.0, alto + 25.0));
        slint::Timer::single_shot(Duration::from_millis(2500), move || {
            for (nombre, foto) in &fotos {
                let f = foto();
                let ruta = format!("{carpeta}/{nombre}.png");
                let color = image::ColorType::Rgba8;
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    /// Dibuja Inicio y Media con uno y con varios reproductores, en la carpeta FERRARIA_VOLCAR (CAE-134):
    /// `cargo test dibuja_los_medios -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_medios() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        // Los iconos salen del Explorador
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let ids = [
            "MSEdge",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            "sin-icono",
        ];
        let mut dibujos = Vec::new();
        for (pestana, cuantos) in [(INICIO, 1), (INICIO, 3), (MULTIMEDIA, 3), (MULTIMEDIA, 1)] {
            let p = PanelTablero::new().unwrap();
            p.set_animar(false);
            p.set_abierto(true);
            p.set_pestana(pestana);
            p.set_hay(true);
            p.set_suena(true);
            p.set_titulo("Never Gonna Give You Up".into());
            p.set_artista("Rick Astley".into());
            p.set_avance(0.4);
            // Inventada, con renglones cortos y largos
            let letra = [
                "Primera linea corta",
                "Esta otra es bastante mas larga y ocupa por lo menos dos renglones",
                "♪",
                "La que se canta ahora tambien es larga, y tiene que quedar en el medio y entera",
                "Sigue una corta",
                "Y al final una muy larga que se estira y se estira hasta pasar de los dos renglones que ocupan las otras",
                "Fin",
            ];
            p.set_letra(ModelRc::new(VecModel::from_iter(letra.map(Into::into))));
            p.set_letra_va(3);
            let v = ["musica", "reloj", "calendario"].map(String::from);
            let (sitios, ancho, alto) = widgets::tablero(&v, false, false);
            p.set_sitios(ModelRc::new(VecModel::from(sitios.to_vec())));
            p.set_ancho_inicio(ancho);
            p.set_alto_inicio(alto);
            let lector = |i: usize| {
                let a = crate::apps::de_identidad(ids[i]);
                LectorTablero {
                    id: ids[i].into(),
                    app: if a.nombre.is_empty() {
                        ids[i].into()
                    } else {
                        a.nombre.into()
                    },
                    icono: crate::apps::para(a.icono.clone(), 24.0, p.window()),
                    icono_chico: crate::apps::para(a.icono, 18.0, p.window()),
                    titulo: "Never Gonna Give You Up (Official Video)".into(),
                    artista: "Rick Astley".into(),
                    suena: i != 1,
                    elegido: i == 0,
                }
            };
            p.set_lectores(ModelRc::new(VecModel::from_iter((0..cuantos).map(lector))));
            p.window()
                .set_position(slint::PhysicalPosition::new(-30000, -30000));
            p.window().set_size(slint::PhysicalSize::new(1100, 520));
            p.show().unwrap();
            dibujos.push(p);
        }
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            for (i, p) in dibujos.iter().enumerate() {
                let f = p.window().take_snapshot().unwrap();
                let (an, al) = (f.width(), f.height());
                let color = image::ColorType::Rgba8;
                image::save_buffer(
                    format!("{carpeta}/medios-{i}.png"),
                    f.as_bytes(),
                    an,
                    al,
                    color,
                )
                .unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    #[test]
    fn el_calendario_de_un_mes() {
        // El 10 de diciembre de 2026 es jueves; el mes empieza un martes
        assert_eq!(dia_de_semana(2026, 12, 10), 3);
        assert_eq!(dia_de_semana(2024, 2, 29), 3);
        let c = calendario(2026, 12, (2026, 12, 10));
        assert_eq!((c[0].numero, c[0].fuera), (30, true));
        assert_eq!((c[1].numero, c[1].fuera), (1, false));
        let hoy: Vec<i32> = c.iter().filter(|d| d.hoy).map(|d| d.numero).collect();
        assert_eq!(hoy, [10]);
        assert_eq!((c[31].numero, c[32].numero, c[32].fuera), (31, 1, true));
        // Cinco semanas, y seis en agosto de 2026
        assert_eq!(c.len(), 35);
        assert_eq!(calendario(2026, 8, (1, 1, 1)).len(), 42);
        assert_eq!(calendario(2028, 3, (1, 1, 1))[1].numero, 29);
    }

    #[test]
    fn textos() {
        assert_eq!(reloj(65.9), "1:05");
        assert_eq!(reloj(3725.0), "1:02:05");
        assert_eq!(prendida(59), "up for 59 min");
        assert_eq!(prendida(125), "up for 2 h 05");
        assert_eq!(prendida(3000), "up for 2 d 2 h");
        assert_eq!(curva(&[0.5]), "");
        assert!(curva(&[0.0, 1.0]).ends_with("L303.0 2.0"));
    }
}
