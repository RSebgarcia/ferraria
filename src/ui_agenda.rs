//! La agenda personal (CAE-90), en version express: sale de la esquina de arriba a la derecha con Win+Alt+H o con el
//! mouse en ese rincon. Muestra lo de hoy, lo de la semana, lo que hay para hacer y lo que espera a alguien; ahi
//! mismo se anota, se tilda, se cambia y se borra.
//!
//! Los datos estan en Documentos\Ferraria\ferraria-agenda.json, que no va al repo. Se crea con /agenda en el lanzador o
//! desde los ajustes (CAE-162); sin crearla, o apagada, no se arma el panel ni se toma el atajo ni el rincon.
//!
//! Claude cambia el mismo archivo con ferraria-agenda.exe: con el panel abierto se mira cada tanto si cambio.

use crate::agenda::{self, Agenda, Cambios, Nueva, Tarea};
use crate::config::{Config, Medidas};
use crate::idioma::{frase, mayuscula, tr, DIAS, MESES};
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

fn ruta() -> Option<PathBuf> {
    agenda::carpeta_personal().map(|c| agenda::ruta(&c))
}

/// En las pruebas que dibujan, como si estuviera prendida (con la de la carpeta FERRARIA_AGENDA, si esta).
#[cfg(test)]
pub fn de_prueba() {
    PRENDIDA.store(hay_archivo(), Ordering::Relaxed);
}

/// Si en esta PC ya se creo una, prendida o no.
pub fn hay_archivo() -> bool {
    ruta().is_some_and(|r| r.is_file())
}

/// Le deja dicho al conector donde esta (CAE-165).
pub fn anotar_donde() {
    if let (true, Some(c), Ok(exe)) = (
        hay_archivo(),
        agenda::carpeta_personal(),
        std::env::current_exe(),
    ) {
        if let Some(del_programa) = exe.parent() {
            agenda::anotar_carpeta(del_programa, &c);
        }
    }
}

/// La crea, o prende la que habia, y reinicia Ferraria, que vuelve con la agenda abierta.
pub fn crear() {
    let hecho = (|| {
        let ruta = ruta().ok_or(tr("The agenda was not found.").to_string())?;
        if ruta.is_file() {
            // La que esta tiene que entenderse
            agenda::leer(&ruta)?;
            return Ok(false);
        }
        if let Some(c) = ruta.parent() {
            std::fs::create_dir_all(c).map_err(|e| e.to_string())?;
        }
        agenda::cambiar(&ruta, |_| Ok(()))?;
        Ok::<bool, String>(true)
    })();
    match hecho {
        Ok(nueva) => {
            ajustes::cambiar_agenda(|a| {
                if nueva {
                    *a = ajustes::DeAgenda::nueva(true);
                }
                a.prendida = true;
            });
            crate::ui_ajustes::reiniciar(&["--agenda", "1"]);
        }
        Err(e) => avisar("\u{e000}", "Agenda", &e, Tipo::Pedido),
    }
}

/// Lo escrito despues de /agenda en el lanzador; None = no es para esto.
pub fn buscado(t: &str) -> Option<&str> {
    let t = t.trim_start();
    let resto = t.get(..7).filter(|p| p.eq_ignore_ascii_case("/agenda"))?;
    let _ = resto;
    let resto = &t[7..];
    (resto.is_empty() || resto.starts_with(char::is_whitespace)).then(|| resto.trim())
}

/// La agenda como esta en el archivo.
pub fn leer() -> Agenda {
    ruta()
        .and_then(|r| agenda::leer(&r).ok())
        .unwrap_or_default()
}

/// "llamar al banco mañana 15:00" -> la tarea, con su fecha y su hora. Entiende castellano e ingles, y la fecha va al
/// final o al principio. `ahora`, "14:05": una hora que ya paso, sin fecha, es para mañana.
pub fn entender(texto: &str, hoy: &str, ahora: &str) -> Nueva {
    const SEMANA: [&str; 14] = [
        "lunes",
        "martes",
        "miercoles",
        "jueves",
        "viernes",
        "sabado",
        "domingo",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    let limpia = |p: &str| {
        crate::lanzador::normal(p)
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string()
    };
    let numero = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let mut p: Vec<&str> = texto.split_whitespace().collect();
    // Las palabritas que quedan colgadas al sacar lo que venia despues
    let sin_colgadas = |p: &mut Vec<&str>, hasta: usize, cuales: &[&str]| {
        let mut i = hasta;
        while i > 0 && cuales.contains(&limpia(p[i - 1]).as_str()) {
            i -= 1;
            p.remove(i);
        }
    };

    // La hora: "15:00", "9hs", "6 pm", "a las 9"
    let mut hora = None;
    for i in (0..p.len()).rev() {
        let esta = limpia(p[i]);
        let sigue = p.get(i + 1).map(|s| limpia(s)).unwrap_or_default();
        let antes = i.checked_sub(1).map(|j| limpia(p[j])).unwrap_or_default();
        let sola = esta.contains(':')
            || ["hs", "am", "pm"]
                .iter()
                .any(|s| esta.strip_suffix(s).is_some_and(|n| !n.is_empty()));
        let con_otra = numero(&esta) && ["hs", "am", "pm"].contains(&sigue.as_str());
        let tras = numero(&esta) && ["las", "at"].contains(&antes.as_str());
        if !esta.starts_with(|c: char| c.is_ascii_digit()) || !(sola || con_otra || tras) {
            continue;
        }
        let dicha = if con_otra {
            format!("{esta}{sigue}")
        } else {
            esta
        };
        if let Ok(Some(h)) = agenda::entender_hora(&dicha) {
            hora = Some(h);
            p.drain(i..=i + usize::from(con_otra));
            sin_colgadas(&mut p, i, &["las", "la", "a", "at"]);
            break;
        }
    }

    // El dia, al final o al principio. Los nombres de los dias, enteros: "mar" tambien es el mar
    let es_fecha = |v: &[&str]| -> bool {
        let v: Vec<String> = v.iter().map(|x| limpia(x)).collect();
        let junto = v.join(" ");
        match v.len() {
            1 => {
                let partes: Vec<&str> = junto.split('/').collect();
                ["hoy", "today", "manana", "tomorrow"].contains(&junto.as_str())
                    || SEMANA.contains(&junto.as_str())
                    || agenda::dia_de(&junto).is_some()
                    || ((2..=3).contains(&partes.len()) && partes.iter().all(|x| numero(x)))
            }
            2 => junto == "pasado manana",
            3 => {
                junto == "day after tomorrow"
                    || (["en", "in"].contains(&v[0].as_str())
                        && numero(&v[1])
                        && ["dia", "semana", "day", "week"]
                            .iter()
                            .any(|u| v[2].starts_with(u)))
            }
            _ => false,
        }
    };
    let (mut fecha, mut repetir) = (None, 0);
    'todo: for largo in [3, 2, 1] {
        if p.len() < largo {
            continue;
        }
        for desde in [p.len() - largo, 0] {
            if !es_fecha(&p[desde..desde + largo]) {
                continue;
            }
            let antes = desde.checked_sub(1).map(|j| limpia(p[j]));
            let antes = antes.unwrap_or_default();
            let dicha = p[desde..desde + largo]
                .iter()
                .map(|x| limpia(x))
                .collect::<Vec<_>>()
                .join(" ");
            // "a la mañana", "esta mañana": no es el dia que viene
            if dicha == "manana" && ["la", "esta", "una"].contains(&antes.as_str()) {
                continue;
            }
            if let Ok(Some(f)) = agenda::entender_fecha(&dicha, hoy) {
                fecha = Some(f);
                if SEMANA.contains(&dicha.as_str()) && ["cada", "every"].contains(&antes.as_str()) {
                    repetir = 7;
                }
                p.drain(desde..desde + largo);
                let cuales = [
                    "el", "para", "on", "for", "by", "este", "this", "cada", "every",
                ];
                sin_colgadas(&mut p, desde, &cuales);
                break 'todo;
            }
        }
    }
    let titulo = p.join(" ");
    let titulo = titulo.trim_matches([',', ' ']);
    if titulo.is_empty() {
        // Sin nada que hacer, lo que parecia una fecha es el texto
        return Nueva {
            titulo: texto.trim().into(),
            ..Nueva::default()
        };
    }
    if fecha.is_none() && hora.as_deref().is_some_and(|h| h <= ahora) {
        fecha = Some(agenda::sumar(hoy, 1));
    }
    if fecha.is_none() && hora.is_some() {
        fecha = Some(hoy.into());
    }
    Nueva {
        titulo: crate::idioma::mayuscula(titulo),
        fecha,
        hora,
        repetir,
        ..Nueva::default()
    }
}

/// Como se entendio: "tomorrow · 15:00", "without a date".
pub fn decir(n: &Nueva, hoy: &str) -> String {
    let mut s = match &n.fecha {
        Some(f) => agenda::decir_fecha(f, n.hora.as_deref(), hoy),
        None => tr("without a date").into(),
    };
    if n.repetir > 0 {
        s = format!("{s} · {}", agenda::decir_repetir(n.repetir));
    }
    s
}

/// Anota lo del lanzador y avisa como quedo.
pub fn anotar(texto: &str) {
    let Some(ruta) = ruta() else { return };
    let hoy = hoy();
    let n = entender(texto, &hoy, &ahora());
    let dicho = format!("{}, {}", n.titulo, decir(&n, &hoy));
    match agenda::cambiar(&ruta, |a| a.anotar(n, &hoy)) {
        Ok(_) => avisar("\u{e878}", "Added to your agenda", &dicho, Tipo::Comun),
        Err(e) => avisar("\u{e000}", "Agenda", &e, Tipo::Pedido),
    }
}

/// La hora de ahora, "14:05".
pub fn ahora() -> String {
    let (h, m) = crate::ui_reloj::horas_y_minutos();
    format!("{h}:{m}")
}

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
    /// El monitor donde esta
    donde: Cell<Monitor>,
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
        return Err(tr("Say what needs doing.").into());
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

/// La abre en ese monitor, con el teclado, para cambiar esa tarea (desde el Inicio y el lanzador).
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
pub fn hoy() -> String {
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
    let con_entreno = ajustes::agenda().entreno;
    let entreno = match toca {
        Some(i) if !hecho[i] => tr("workout day").to_string(),
        _ if cuantos == 3 => tr("you worked out all week").to_string(),
        _ => frase("{} of 3 workouts", &[&cuantos]),
    };
    (
        format!("{} {dia}", mayuscula(tr(DIAS[semana.min(6)]))),
        if con_entreno {
            format!("{} · {entreno}", tr(MESES[(mes - 1).min(11)]))
        } else {
            crate::idioma::mayuscula(tr(MESES[(mes - 1).min(11)]))
        },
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
        detalle.push(tr("waiting on someone").into());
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
        titulo: tr(nombre).into(),
        cuenta: cuenta as i32,
        ..Default::default()
    }
}

/// Las secciones con lo que tienen; las vacias no salen.
fn filas(a: &Agenda, hoy: &str, todo: bool) -> Vec<FilaAgenda> {
    let mut v = Vec::new();
    let secciones = [
        ("TODAY", a.de_hoy(hoy)),
        ("NEXT 7 DAYS", a.proximos(hoy, 7)),
        ("TO DO", a.para_hacer()),
        ("WAITING ON SOMEONE", a.esperando()),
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
                titulo: frase("See the other {}", &[&(tareas.len() - hasta)]).into(),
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
                    .set_vacio(tr("Nothing pending. Add something above.").into());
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
        p.set_con_entreno(ajustes::agenda().entreno);
        let mut chips: Vec<ChipAgenda> = (a.en_tablero().iter())
            .map(|p| ChipAgenda {
                id: p.id.as_str().into(),
                nombre: p.nombre.as_str().into(),
                color: color(&p.color),
            })
            .collect();
        chips.push(ChipAgenda {
            nombre: tr("No project").into(),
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
        self.donde.set(m);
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
        // Abierta con el mouse y sin tocar: se va medio segundo despues de que el mouse sale, si no se eligio que quede.
        // La punta y el marco, que es donde queda el mouse al abrirla, cuentan como adentro (CAE-173)
        let m = self.donde.get();
        let mide = (t.width as f32 / m.escala, t.height as f32 / m.escala);
        let s = ajustes::sitio(lugares::Panel::Agenda);
        let vueltas = if s.encima(&m, &self.med, mide, (x, y)) {
            0
        } else {
            self.afuera.get() + 1
        };
        self.afuera.set(vueltas);
        let se_fue = self.con_mouse.get() && vueltas > 6 && !ajustes::agenda().fijo;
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
    let Some(ruta) = ruta() else {
        return Ok(slint::Weak::default());
    };
    if !ruta.is_file() || !ajustes::agenda().prendida {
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
        donde: Cell::new(mons[0]),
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
        let a = leer();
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
                    nombre: tr("No project").into(),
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
    fn entiende_lo_del_lanzador() {
        // Un lunes a las 14:00
        let e = |t: &str| {
            let n = entender(t, "2026-12-21", "14:00");
            (
                n.titulo,
                n.fecha.unwrap_or_default(),
                n.hora.unwrap_or_default(),
                n.repetir,
            )
        };
        let va = |t: &str, f: &str, h: &str| (t.to_string(), f.to_string(), h.to_string(), 0);
        for (t, r) in [
            (
                "llamar al banco mañana 15:00",
                va("Llamar al banco", "2026-12-22", "15:00"),
            ),
            (
                "call the bank tomorrow 3 pm",
                va("Call the bank", "2026-12-22", "15:00"),
            ),
            (
                "mañana llamar al banco",
                va("Llamar al banco", "2026-12-22", ""),
            ),
            (
                "dentista el viernes a las 9",
                va("Dentista", "2026-12-25", "09:00"),
            ),
            ("pagar la luz 28/12", va("Pagar la luz", "2026-12-28", "")),
            ("renovar en 2 semanas", va("Renovar", "2027-01-04", "")),
            ("reunión 18:30", va("Reunión", "2026-12-21", "18:30")),
            ("reunión 9:00", va("Reunión", "2026-12-22", "09:00")),
            ("comprar 6 huevos", va("Comprar 6 huevos", "", "")),
            ("día de mar", va("Día de mar", "", "")),
            ("regar a la mañana", va("Regar a la mañana", "", "")),
            ("mañana", va("mañana", "", "")),
        ] {
            assert_eq!(e(t), r, "{t}");
        }
        let cada = (
            "Regar".to_string(),
            "2026-12-24".to_string(),
            String::new(),
            7,
        );
        assert_eq!(e("regar cada jueves"), cada);
        assert_eq!(buscado("/agenda"), Some(""));
        assert_eq!(buscado(" /Agenda  pagar "), Some("pagar"));
        assert_eq!(buscado("/agendar"), None);
        assert_eq!(buscado("/agénda"), None);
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
