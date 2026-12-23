//! La agenda personal (CAE-90), en version express: sale de la esquina de arriba a la derecha con Win+Alt+H o con el
//! mouse en ese rincon. Muestra lo de hoy, lo de la semana, lo que hay para hacer y lo que espera a alguien; ahi
//! mismo se anota, se tilda, se cambia y se borra.
//!
//! Es de una persona sola: existe solo en la PC que tiene Documentos\Ferraria\ferraria-agenda.json (el archivo no va
//! al repo). En las demas no se arma el panel ni se toma el atajo ni el rincon.
//!
//! Claude cambia el mismo archivo con ferraria-agenda.exe: con el panel abierto se mira cada tanto si cambio.

use crate::agenda::{self, Agenda, Cambios, Nueva, Tarea};
use crate::config::{Config, Medidas};
use crate::monitores::{self, Monitor};
use crate::ui_avisos::{avisar, Tipo};
use crate::{ajustes, lugares};
use crate::{ChipAgenda, FilaAgenda, PanelAgenda};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Foundation::{HWND, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

pub const TITULO: &str = "ferraria-agenda";
/// El ancho del panel en px logicos; el alto sale del monitor.
pub const ANCHO: f32 = 460.0;
const ALTO_MAXIMO: f32 = 900.0;
/// Lo que se ve de "Para hacer" antes de pedir mas.
const PARA_HACER: usize = 12;
/// "Se repite" en el editor: una vez, diario, semanal, cada 2 semanas, mensual.
pub(crate) const REPETIR: [u32; 5] = [0, 1, 7, 14, 30];
const ENTRENO: [&str; 3] = ["lun", "mie", "vie"];

static PRENDIDA: AtomicBool = AtomicBool::new(false);

/// Si esta PC tiene agenda. Se decide al arrancar.
pub fn prendida() -> bool {
    PRENDIDA.load(Ordering::Relaxed)
}

struct Panel {
    panel: PanelAgenda,
    ruta: PathBuf,
    mons: Vec<Monitor>,
    med: Medidas,
    /// Lo abrio el mouse desde el rincon: si se va sin tocarlo, se cierra. Cuantas miradas lleva afuera
    con_mouse: Cell<bool>,
    afuera: Cell<u32>,
    /// Lo ultimo que se leyo, y cuando cambio el archivo esa vez
    agenda: RefCell<Agenda>,
    visto: Cell<Option<SystemTime>>,
    /// Si se ve todo "Para hacer"
    todo: Cell<bool>,
    antes: Cell<isize>,
    tuvo: Cell<bool>,
    vigia: slint::Timer,
    cierre: slint::Timer,
}

thread_local! {
    static LA_AGENDA: RefCell<Option<Rc<Panel>>> = const { RefCell::new(None) };
}

/// La abre en el monitor del mouse, o la cierra si estaba abierta.
pub fn alternar() {
    let Some(a) = LA_AGENDA.with_borrow(|a| a.clone()) else {
        return;
    };
    if a.panel.get_abierto() {
        return a.cerrar();
    }
    let i = monitores::cual(&a.mons, monitores::mouse());
    a.abrir(a.mons[i.unwrap_or(0)], false);
}

/// El mouse llego al rincon de ese monitor: la abre sin sacarle el teclado a nadie.
pub fn asomar(i: usize) {
    let Some(a) = LA_AGENDA.with_borrow(|a| a.clone()) else {
        return;
    };
    if !a.panel.get_abierto() {
        a.abrir(a.mons.get(i).copied().unwrap_or(a.mons[0]), true);
    }
}

/// Lo escrito en el editor de una tarea (titulo, fecha y hora a mano), ya entendido. `repetir` es la pastilla
/// elegida (-1 = ninguna: queda como estaba).
pub(crate) fn cambios_de(
    (titulo, fecha, hora): (&str, &str, &str),
    proyecto: &str,
    repetir: i32,
    esperando: bool,
    hoy: &str,
) -> Result<Cambios, String> {
    let titulo = titulo.trim();
    if titulo.is_empty() {
        return Err("Falta qué hay que hacer.".into());
    }
    Ok(Cambios {
        titulo: Some(titulo.to_string()),
        proyecto: Some(proyecto.to_string()),
        fecha: Some(agenda::entender_fecha(fecha, hoy)?),
        hora: Some(agenda::entender_hora(hora)?),
        esperando: Some(esperando),
        repetir: REPETIR.get(repetir as usize).copied(),
        en_curso: None,
    })
}

/// La abre en ese monitor, con el teclado (desde los ajustes, para ver de donde sale).
pub fn mostrar_en(i: usize) {
    let Some(a) = LA_AGENDA.with_borrow(|a| a.clone()) else {
        return;
    };
    if a.panel.get_abierto() {
        a.cerrar();
    }
    a.abrir(a.mons.get(i).copied().unwrap_or(a.mons[0]), false);
}

/// La abre en ese monitor, con el teclado, para cambiar esa tarea (desde el Inicio).
pub fn editar_en(i: usize, id: &str) {
    let Some(a) = LA_AGENDA.with_borrow(|a| a.clone()) else {
        return;
    };
    if !a.panel.get_abierto() {
        a.abrir(a.mons.get(i).copied().unwrap_or(a.mons[0]), false);
    }
    a.editar(id);
}

/// La fecha de hoy en esta PC, como "2026-12-21".
pub(crate) fn hoy() -> String {
    // SAFETY: GetLocalTime solo escribe la estructura que se le pasa.
    let t = unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// "#3F8A4A" -> color. Lo que no se entiende queda gris.
pub(crate) fn color(s: &str) -> slint::Color {
    let n = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x9f8c8d);
    let [_, r, g, b] = n.to_be_bytes();
    slint::Color::from_rgb_u8(r, g, b)
}

/// "28/12/2026": con el año, asi guardar sin tocar no la manda al año que viene.
pub(crate) fn para_escribir(f: &str) -> String {
    let mut p = f.split('-');
    match (p.next(), p.next(), p.next()) {
        (Some(a), Some(m), Some(d)) => format!("{d}/{m}/{a}"),
        _ => f.to_string(),
    }
}

pub(crate) fn arriba(hoy: &str, a: &Agenda) -> (String, String, [bool; 3], i32) {
    const DIAS: [&str; 7] = [
        "Lunes",
        "Martes",
        "Miércoles",
        "Jueves",
        "Viernes",
        "Sábado",
        "Domingo",
    ];
    const MESES: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    let num = |i: usize| {
        hoy.get(i..)
            .and_then(|s| s.get(..2))
            .and_then(|s| s.parse::<usize>().ok())
    };
    let (mes, dia) = (num(5).unwrap_or(1), num(8).unwrap_or(1));
    let semana = agenda::de_la_semana(hoy) as usize;
    let s = a.entreno_de(hoy);
    let hecho = [s.lun, s.mie, s.vie];
    let toca = [0, 2, 4].iter().position(|d| *d == semana);
    let cuantos = hecho.iter().filter(|h| **h).count();
    let entreno = match toca {
        Some(i) if !hecho[i] => "hoy toca entrenar".to_string(),
        _ if cuantos == 3 => "entrenaste toda la semana".to_string(),
        _ => format!("{cuantos} de 3 entrenos"),
    };
    (
        format!("{} {dia}", DIAS[semana.min(6)]),
        format!("{} · {entreno}", MESES[(mes - 1).min(11)]),
        hecho,
        toca.map_or(-1, |i| i as i32),
    )
}

pub(crate) fn fila(a: &Agenda, t: &Tarea, seccion: i32, hoy: &str) -> FilaAgenda {
    let p = a.proyectos.iter().find(|p| p.id == t.proyecto);
    let tono = match t.fecha.as_deref() {
        Some(f) if f == hoy => 1,
        Some(f) if f < hoy => 2,
        _ => 0,
    };
    let mut detalle = Vec::new();
    if t.repetir > 0 {
        detalle.push(agenda::decir_repetir(t.repetir));
    }
    if t.esperando && t.fecha.is_some() {
        detalle.push("espera a alguien".into());
    }
    if let Some(j) = &t.jira {
        detalle.push(j.clave.clone());
    }
    FilaAgenda {
        tipo: 1,
        seccion,
        id: t.id.as_str().into(),
        titulo: t.titulo.as_str().into(),
        cuenta: 0,
        proyecto: p.map_or("", |p| p.nombre.as_str()).into(),
        color: p.map_or(slint::Color::default(), |p| color(&p.color)),
        fecha: (t.fecha.as_deref())
            .map_or(String::new(), |f| {
                agenda::decir_fecha(f, t.hora.as_deref(), hoy)
            })
            .into(),
        tono,
        detalle: detalle.join(" · ").into(),
        en_curso: t.en_curso,
    }
}

fn titulo(nombre: &str, cuenta: usize, seccion: i32) -> FilaAgenda {
    FilaAgenda {
        tipo: 0,
        seccion,
        titulo: nombre.into(),
        cuenta: cuenta as i32,
        ..Default::default()
    }
}

/// Las secciones con lo que tienen; las vacias no salen.
fn filas(a: &Agenda, hoy: &str, todo: bool) -> Vec<FilaAgenda> {
    let mut v = Vec::new();
    let secciones = [
        ("HOY", a.de_hoy(hoy)),
        ("PRÓXIMOS 7 DÍAS", a.proximos(hoy, 7)),
        ("PARA HACER", a.para_hacer()),
        ("ESPERANDO A ALGUIEN", a.esperando()),
    ];
    for (i, (nombre, tareas)) in secciones.iter().enumerate() {
        if tareas.is_empty() {
            continue;
        }
        let i = i as i32;
        v.push(titulo(nombre, tareas.len(), i));
        let hasta = if i == 2 && !todo {
            PARA_HACER
        } else {
            usize::MAX
        };
        v.extend(tareas.iter().take(hasta).map(|t| fila(a, t, i, hoy)));
        if tareas.len() > hasta {
            v.push(FilaAgenda {
                tipo: 2,
                seccion: i,
                titulo: format!("Ver las {} que faltan", tareas.len() - hasta).into(),
                ..Default::default()
            });
        }
    }
    v
}

impl Panel {
    /// Vuelve a leer el archivo si cambio (o si `siempre`) y lo pinta.
    fn repasar(&self, siempre: bool) {
        let cambio = std::fs::metadata(&self.ruta)
            .and_then(|m| m.modified())
            .ok();
        if !siempre && cambio == self.visto.get() {
            return;
        }
        self.visto.set(cambio);
        match agenda::leer(&self.ruta) {
            Ok(a) => {
                *self.agenda.borrow_mut() = a;
                self.panel
                    .set_vacio("Nada pendiente. Anotá algo arriba.".into());
            }
            Err(e) => {
                *self.agenda.borrow_mut() = Agenda::default();
                self.panel.set_vacio(e.into());
            }
        }
        self.pintar();
    }

    fn pintar(&self) {
        let (p, a, hoy) = (&self.panel, self.agenda.borrow(), hoy());
        let (dia, debajo, entreno, toca) = arriba(&hoy, &a);
        p.set_dia(dia.into());
        p.set_debajo(debajo.into());
        p.set_entreno(ModelRc::new(VecModel::from(entreno.to_vec())));
        p.set_entreno_hoy(toca);
        let mut chips: Vec<ChipAgenda> = (a.en_tablero().iter())
            .map(|p| ChipAgenda {
                id: p.id.as_str().into(),
                nombre: p.nombre.as_str().into(),
                color: color(&p.color),
            })
            .collect();
        chips.push(ChipAgenda {
            nombre: "Sin proyecto".into(),
            ..Default::default()
        });
        // Si el elegido ya no esta (se borro o se pauso), vuelve a "sin proyecto"
        if !chips.iter().any(|c| c.id == p.get_proyecto_elegido()) {
            p.set_proyecto_elegido("".into());
        }
        p.set_proyectos(ModelRc::new(VecModel::from(chips)));
        p.set_filas(ModelRc::new(VecModel::from(filas(
            &a,
            &hoy,
            self.todo.get(),
        ))));
    }

    /// Cambia la agenda y la vuelve a pintar. Si sale mal, lo dice.
    fn cambiar<T>(&self, f: impl FnOnce(&mut Agenda, &str) -> Result<T, String>) -> Option<T> {
        let hoy = hoy();
        let r = agenda::cambiar(&self.ruta, |a| f(a, &hoy));
        if let Err(e) = &r {
            avisar("\u{e000}", "Agenda", e, Tipo::Pedido);
        }
        self.repasar(true);
        r.ok()
    }

    fn anotar(&self, texto: &str) {
        let p = &self.panel;
        let n = Nueva {
            titulo: texto.trim().to_string(),
            proyecto: p.get_proyecto_elegido().into(),
            fecha: match p.get_fecha_rapida() {
                1 => Some(hoy()),
                2 => Some(agenda::sumar(&hoy(), 1)),
                _ => None,
            },
            ..Default::default()
        };
        if !n.titulo.is_empty() {
            self.cambiar(|a, hoy| a.anotar(n, hoy));
        }
    }

    fn editar(&self, id: &str) {
        let a = self.agenda.borrow();
        let Ok(t) = a.tarea(id) else { return };
        let p = &self.panel;
        p.set_por_borrar("".into());
        p.set_e_titulo(t.titulo.as_str().into());
        p.set_e_fecha(
            t.fecha
                .as_deref()
                .map_or(String::new(), para_escribir)
                .into(),
        );
        p.set_e_hora(t.hora.as_deref().unwrap_or("").into());
        p.set_e_proyecto(t.proyecto.as_str().into());
        let repetir = REPETIR.iter().position(|r| *r == t.repetir);
        p.set_e_repetir(repetir.map_or(-1, |i| i as i32));
        p.set_e_esperando(t.esperando);
        p.set_e_error("".into());
        p.set_editando(id.into());
    }

    fn guardar(&self) {
        let p = &self.panel;
        let hoy = hoy();
        let c = cambios_de(
            (&p.get_e_titulo(), &p.get_e_fecha(), &p.get_e_hora()),
            &p.get_e_proyecto(),
            p.get_e_repetir(),
            p.get_e_esperando(),
            &hoy,
        );
        let c = match c {
            Ok(c) => c,
            Err(e) => return p.set_e_error(e.into()),
        };
        let id = p.get_editando().to_string();
        let hoy = &hoy;
        match agenda::cambiar(&self.ruta, |a| a.editar(&id, c, hoy)) {
            Ok(()) => {
                p.set_editando("".into());
                p.invoke_enfocar();
                self.repasar(true);
            }
            Err(e) => p.set_e_error(e.into()),
        }
    }

    fn abrir(self: &Rc<Self>, m: Monitor, con_mouse: bool) {
        // Sale de donde se eligio en los ajustes (Positions), como los demas paneles
        let (p, med, s) = (
            &self.panel,
            &self.med,
            ajustes::sitio(lugares::Panel::Agenda),
        );
        p.set_lado(s.lado() as i32);
        p.set_esquina(s.esquina());
        let hueco = m.alto as f32 / m.escala - med.arriba() - med.pie();
        let alto = (hueco - 2.0 * med.cajones - 40.0).min(ALTO_MAXIMO);
        let t = s.con_curvas((ANCHO, alto), med.cajones);
        crate::tamano::medir(p.window(), t.0, t.1);
        p.window().set_position(s.donde(&m, med, t));
        self.con_mouse.set(con_mouse);
        self.afuera.set(0);
        self.cierre.stop();
        self.tuvo.set(false);
        self.todo.set(false);
        p.set_editando("".into());
        p.set_por_borrar("".into());
        self.repasar(true);
        monitores::mostrar(TITULO, true);
        self.antes.set(unsafe { GetForegroundWindow() } as isize);
        if !con_mouse {
            self.teclado();
            p.invoke_enfocar();
        }
        p.set_abierto(true);
        let yo = self.clone();
        let ms = Duration::from_millis(80);
        let mut vueltas = 0;
        self.vigia.start(slint::TimerMode::Repeated, ms, move || {
            yo.vigilar();
            // Cada 1,6 s: si Claude la cambio, se ve
            vueltas = (vueltas + 1) % 20;
            if vueltas == 0 && yo.panel.get_editando().is_empty() {
                yo.repasar(false);
            }
        });
    }

    /// Toma el teclado para escribir. Desde ahi ya no se cierra porque el mouse se vaya.
    fn teclado(&self) {
        self.con_mouse.set(false);
        unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
    }

    /// Mientras esta abierta: un clic en otro lado la cierra.
    fn vigilar(self: &Rc<Self>) {
        let activa = unsafe { GetForegroundWindow() } as isize;
        if activa == monitores::ventana(TITULO) {
            self.tuvo.set(true);
            self.con_mouse.set(false);
            return;
        }
        let clic = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
        let (x, y) = monitores::mouse();
        let w = self.panel.window();
        let (o, t) = (w.position(), w.size());
        let afuera =
            !(o.x..o.x + t.width as i32).contains(&x) || !(o.y..o.y + t.height as i32).contains(&y);
        // Abierta con el mouse y sin tocar: se va medio segundo despues de que el mouse sale
        let vueltas = if afuera { self.afuera.get() + 1 } else { 0 };
        self.afuera.set(vueltas);
        let se_fue = self.con_mouse.get() && vueltas > 6;
        if self.tuvo.get() || (clic && afuera) || se_fue {
            self.cerrar();
        }
    }

    fn cerrar(self: &Rc<Self>) {
        self.vigia.stop();
        self.panel.set_abierto(false);
        unsafe {
            if GetForegroundWindow() as isize == monitores::ventana(TITULO) {
                SetForegroundWindow(self.antes.get() as HWND);
            }
        }
        let ms = Duration::from_millis(380);
        self.cierre.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(TITULO, false)
        });
    }
}

/// Arma el panel si esta PC tiene agenda; si no, no hace nada (y el Weak queda vacio).
pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelAgenda>, slint::PlatformError> {
    let Some(ruta) = agenda::carpeta_personal().map(|c| agenda::ruta(&c)) else {
        return Ok(slint::Weak::default());
    };
    if !ruta.is_file() {
        return Ok(slint::Weak::default());
    }
    PRENDIDA.store(true, Ordering::Relaxed);
    let panel = PanelAgenda::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.show()?;
    let debil = panel.as_weak();
    let a = Rc::new(Panel {
        panel,
        ruta,
        mons: mons.to_vec(),
        med: cfg.medidas,
        con_mouse: Cell::new(false),
        afuera: Cell::new(0),
        agenda: RefCell::new(Agenda::default()),
        visto: Cell::new(None),
        todo: Cell::new(false),
        antes: Cell::new(0),
        tuvo: Cell::new(false),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
    });
    let p = &a.panel;
    let yo = a.clone();
    p.on_cerrar(move || yo.cerrar());
    let yo = a.clone();
    p.on_teclado(move || yo.teclado());
    let yo = a.clone();
    p.on_anotar(move |t| yo.anotar(&t));
    let yo = a.clone();
    p.on_tildar(move |id| {
        yo.cambiar(|a, hoy| a.tildar(&id, true, hoy));
    });
    let yo = a.clone();
    p.on_borrar(move |id| {
        yo.cambiar(|a, _| a.borrar_tarea(&id));
    });
    let yo = a.clone();
    p.on_editar(move |id| yo.editar(&id));
    let yo = a.clone();
    p.on_guardar(move || yo.guardar());
    let yo = a.clone();
    p.on_entrenar(move |i| {
        let Some(dia) = ENTRENO.get(i as usize) else {
            return;
        };
        yo.cambiar(|a, hoy| {
            let s = a.entreno_de(hoy);
            let hecho = [s.lun, s.mie, s.vie][i as usize];
            a.marcar_entreno(dia, !hecho, hoy)
        });
    });
    let yo = a.clone();
    p.on_mas(move |_| {
        yo.todo.set(true);
        yo.pintar();
    });
    LA_AGENDA.set(Some(a));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja el panel con la agenda de verdad (sin cambiarla) y con el editor abierto:
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_la_agenda -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_agenda() {
        crate::pruebas::motor_de_dibujo();
        let ruta = agenda::ruta(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
        let a = agenda::leer(&ruta).unwrap_or_default();
        let hoy = hoy();
        let paneles: Vec<_> = (0..2)
            .map(|i| {
                let p = PanelAgenda::new().unwrap();
                let (dia, debajo, entreno, toca) = arriba(&hoy, &a);
                p.set_dia(dia.into());
                p.set_debajo(debajo.into());
                p.set_entreno(ModelRc::new(VecModel::from(entreno.to_vec())));
                p.set_entreno_hoy(toca);
                let mut chips: Vec<ChipAgenda> = (a.en_tablero().iter())
                    .map(|p| ChipAgenda {
                        id: p.id.as_str().into(),
                        nombre: p.nombre.as_str().into(),
                        color: color(&p.color),
                    })
                    .collect();
                chips.push(ChipAgenda {
                    nombre: "Sin proyecto".into(),
                    ..Default::default()
                });
                p.set_proyectos(ModelRc::new(VecModel::from(chips)));
                p.set_filas(ModelRc::new(VecModel::from(filas(&a, &hoy, false))));
                if let (1, Some(t)) = (i, a.de_hoy(&hoy).first()) {
                    p.set_e_titulo(t.titulo.as_str().into());
                    p.set_e_fecha(
                        t.fecha
                            .as_deref()
                            .map_or(String::new(), para_escribir)
                            .into(),
                    );
                    p.set_e_proyecto(t.proyecto.as_str().into());
                    p.set_editando(t.id.as_str().into());
                }
                p.set_animar(false);
                p.set_abierto(true);
                let w = p.window();
                w.set_position(slint::PhysicalPosition::new(-30000, -30000));
                w.set_size(slint::LogicalSize::new(ANCHO + 25.0, 900.0));
                p.show().unwrap();
                p
            })
            .collect();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            for (i, p) in paneles.iter().enumerate() {
                let f = p.window().take_snapshot().unwrap();
                if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                    let color = image::ColorType::Rgba8;
                    let ruta = format!("{c}/agenda-{i}.png");
                    image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    #[test]
    fn colores_y_fechas() {
        assert_eq!(
            color("#3F8A4A"),
            slint::Color::from_rgb_u8(0x3f, 0x8a, 0x4a)
        );
        assert_eq!(para_escribir("2026-12-28"), "28/12/2026");
        let escrita = agenda::entender_fecha(&para_escribir("2026-12-15"), "2026-12-21");
        assert_eq!(escrita.unwrap().as_deref(), Some("2026-12-15"));
    }
}
