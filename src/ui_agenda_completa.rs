//! La agenda entera (CAE-90): se abre con "Abrir agenda" en el Inicio del segundo monitor y ocupa el hueco de ese
//! monitor, como una app. Es la "Mesa de trabajo" con la estetica de Ferraria: Tablero (lo que viene, como vengo y
//! los proyectos), Calendario, Recordatorios y Terminadas.
//!
//! Solo existe donde existe la agenda (ver ui_agenda). Mientras esta abierta mira cada 2 s si el archivo cambio.

use crate::agenda::{self, Agenda, CambiosProyecto, Estado, Nueva, Tarea, COLORES};
use crate::config::{Config, Medidas};
use crate::idioma::{corto, frase, mayuscula, tr, DIAS, MESES};
use crate::monitores::{self, Monitor};
use crate::ui_agenda::{self, arriba, cambios_de, color, con_todo, fila, hoy};
use crate::ui_agenda::{para_escribir, REPETIR};
use crate::ui_avisos::{avisar, Tipo};
use crate::ui_inicio::{mes_y_anio, otro_mes, primero_del_mes};
use crate::ui_pendientes::{self, Que};
use crate::{calendario, jira, sistema, ui_reloj};
use crate::{ChipAgenda, CosaDia, DiaAgenda, FilaAgenda, PanelAgendaCompleta, ProyectoAgenda};
use crate::{ProyectoJira, SitioJira};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

pub const TITULO: &str = "ferraria-agenda-completa";
/// Las tareas que se ven en la tarjeta de un proyecto antes de pedir mas.
const POR_PROYECTO: usize = 8;
/// Cada cuanto se mira Jira, y cuanto se espera al abrir Ferraria.
const JIRA: Duration = Duration::from_secs(5 * 60);
/// Cuanto se espera despues de tildar algo para decirselo a Jira, por si fue sin querer.
const JIRA_ARREPENTIDA: Duration = Duration::from_secs(8);
const JIRA_AL_ABRIR: Duration = Duration::from_secs(8);
struct Completa {
    panel: PanelAgendaCompleta,
    ruta: PathBuf,
    mons: Vec<Monitor>,
    med: Medidas,
    agenda: RefCell<Agenda>,
    visto: Cell<Option<SystemTime>>,
    mes: RefCell<String>,
    /// Los proyectos que muestran todas sus tareas
    abiertos: RefCell<BTreeSet<String>>,
    vigia: slint::Timer,
    cierre: slint::Timer,
    /// Trae lo que cambio en Jira, este abierta o no la agenda
    de_jira: slint::Timer,
    /// Mira si se tildo algo para decirle, y hasta donde miro
    a_jira: slint::Timer,
    dicho: Cell<Option<SystemTime>>,
}

/// Como viene Jira, en su ventanita.
fn pintar_jira(p: &PanelAgendaCompleta) {
    let e = jira::estado();
    let v = jira::conexiones();
    p.set_jira_conectada(v.iter().any(|c| c.conectada));
    p.set_jira_escribe(v.iter().any(|c| c.terminar));
    let v: Vec<_> = (v.into_iter())
        .map(|c| SitioJira {
            sitio: c.sitio.into(),
            detalle: c.detalle.into(),
            conectada: c.conectada,
            a_mano: c.a_mano,
        })
        .collect();
    p.set_jira_sitios(ModelRc::new(VecModel::from(v)));
    p.set_jira_ocupada(e.ocupada);
    p.set_jira_error(e.error);
    p.set_jira_mensaje(e.mensaje.into());
}

/// `sola`: la de cada 5 minutos. Esa avisa solo si algo cambio; un error queda dicho en la ventanita.
fn traer_jira(sola: bool) {
    let (h, m) = ui_reloj::horas_y_minutos();
    jira::actualizar(hoy(), format!("{h}:{m}"), move |r, negadas| {
        if !negadas.is_empty() {
            let titulo = tr("It stayed the same in Jira");
            avisar("\u{e629}", titulo, &negadas.join("\n"), Tipo::Alerta);
        }
        if let (true, Ok(Some(que))) = (sola, &r) {
            avisar("\u{e627}", "Jira", que, Tipo::Comun);
        }
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(c) = LA_COMPLETA.with_borrow(|c| c.clone()) {
                pintar_jira(&c.panel);
            }
        });
    });
    if let Some(c) = LA_COMPLETA.with_borrow(|c| c.clone()) {
        pintar_jira(&c.panel);
    }
}

/// Se tildo algo, en Ferraria o con Claude: unos segundos despues se le dice a Jira, si asi se eligio (CAE-174).
fn decirle_a_jira(c: &Completa) {
    let Ok(cuando) = std::fs::metadata(&c.ruta).and_then(|m| m.modified()) else {
        return;
    };
    let hace = cuando.elapsed().unwrap_or(JIRA_ARREPENTIDA);
    if c.dicho.get() == Some(cuando) || hace < JIRA_ARREPENTIDA || jira::estado().ocupada {
        return;
    }
    c.dicho.set(Some(cuando));
    if jira::hay_por_decir(&c.ruta) {
        traer_jira(true);
    }
}

/// Prueba la clave (la recien escrita, o la guardada si `nueva` es None) y muestra los proyectos para elegir.
fn elegir_jira(p: &PanelAgendaCompleta, sitio: String, nueva: Option<(String, String)>) {
    jira::elegir(sitio, nueva, |r| {
        let _ = slint::invoke_from_event_loop(move || {
            let Some(c) = LA_COMPLETA.with_borrow(|c| c.clone()) else {
                return;
            };
            let p = &c.panel;
            pintar_jira(p);
            // La cerraron mientras contestaba
            if !p.get_jira_abierta() {
                return jira::soltar();
            }
            match r {
                Ok(Some(o)) => {
                    p.set_jira_clave("".into());
                    poner_opciones(p, o);
                }
                // Con la busqueda a mano no hay nada que elegir
                Ok(None) => {
                    p.set_jira_clave("".into());
                    p.set_jira_vista(0);
                    traer_jira(false);
                }
                Err(_) => {}
            }
        });
    });
    pintar_jira(p);
}

fn poner_opciones(p: &PanelAgendaCompleta, o: jira::Opciones) {
    let v: Vec<_> = (o.proyectos.into_iter())
        .map(|x| ProyectoJira {
            clave: x.clave.into(),
            nombre: x.nombre.into(),
            elegido: x.elegido,
        })
        .collect();
    p.set_jira_proyectos(ModelRc::new(VecModel::from(v)));
    p.set_jira_solo_mias(o.solo_mias);
    p.set_jira_terminar(o.terminar);
    p.set_jira_vista(2);
}

fn guardar_jira(p: &PanelAgendaCompleta) {
    let v: Vec<_> = (p.get_jira_proyectos().iter())
        .filter(|x| x.elegido)
        .map(|x| (x.clave.to_string(), x.nombre.to_string()))
        .collect();
    let r = match v.is_empty() {
        true => Err(tr("Pick at least one project.").to_string()),
        false => jira::guardar(&v, p.get_jira_solo_mias(), p.get_jira_terminar(), &hoy()),
    };
    if let Err(m) = r {
        p.set_jira_error(true);
        return p.set_jira_mensaje(m.into());
    }
    p.set_jira_vista(0);
    pintar_jira(p);
    traer_jira(false);
}

thread_local! {
    static LA_COMPLETA: RefCell<Option<Rc<Completa>>> = const { RefCell::new(None) };
}

/// La abre en ese monitor (o la trae al frente si ya estaba).
pub fn abrir(i: usize) {
    let Some(c) = LA_COMPLETA.with_borrow(|c| c.clone()) else {
        return;
    };
    c.abrir(c.mons.get(i).copied().unwrap_or(c.mons[0]));
}

/// Cambio lo de Google (CAE-140).
pub fn repintar() {
    if let Some(c) = LA_COMPLETA.with_borrow(|c| c.clone()) {
        c.pintar();
    }
}

/// La abre en el monitor del mouse.
pub fn abrir_aca() {
    let mons = LA_COMPLETA.with_borrow(|c| c.as_ref().map(|c| c.mons.clone()));
    if let Some(m) = mons {
        abrir(monitores::cual(&m, monitores::mouse()).unwrap_or(0));
    }
}

fn encabezado(texto: &str, cuenta: usize) -> FilaAgenda {
    FilaAgenda {
        tipo: 0,
        titulo: tr(texto).to_uppercase().into(),
        cuenta: cuenta as i32,
        ..Default::default()
    }
}

/// "Monday, Dec 14", "lunes 14/12".
fn dia_largo(f: &str) -> String {
    let semana = DIAS[agenda::de_la_semana(f).clamp(0, 6) as usize];
    let d: u32 = f.get(8..).and_then(|s| s.parse().ok()).unwrap_or(0);
    let m: u32 = f.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mes = corto(MESES[(m.clamp(1, 12) - 1) as usize]);
    frase("{0}, {3} {1}", &[&tr(semana), &d, &m, &mes])
}

fn estado_de(e: Estado) -> i32 {
    match e {
        Estado::Activo => 0,
        Estado::Esperando => 1,
        Estado::Pausa => 2,
        Estado::Terminado => 3,
    }
}

const ESTADOS: [Estado; 4] = [
    Estado::Activo,
    Estado::Esperando,
    Estado::Pausa,
    Estado::Terminado,
];

/// Lo que se ve en el tablero: hoy (con lo vencido) y los proximos 14 dias, por dia.
fn lo_que_viene(a: &Agenda, hoy: &str) -> Vec<FilaAgenda> {
    let mut v = Vec::new();
    let de_hoy = a.de_hoy(hoy);
    if !de_hoy.is_empty() {
        v.push(encabezado("Today", de_hoy.len()));
        v.extend(de_hoy.iter().map(|t| fila(a, t, 0, hoy)));
    }
    let mut dia = String::new();
    for t in a.proximos(hoy, 14) {
        let f = t.fecha.clone().unwrap_or_default();
        if f != dia {
            let cuantas = a
                .proximos(hoy, 14)
                .iter()
                .filter(|o| o.fecha.as_deref() == Some(f.as_str()))
                .count();
            let nombre = if f == agenda::sumar(hoy, 1) {
                "Tomorrow".to_string()
            } else {
                dia_largo(&f)
            };
            v.push(encabezado(&nombre, cuantas));
            dia = f;
        }
        v.push(fila(a, t, 1, hoy));
    }
    v
}

fn tarjeta(a: &Agenda, p: &agenda::Proyecto, hoy: &str, todas: bool) -> ProyectoAgenda {
    let tareas = a.del_proyecto(&p.id, hoy);
    let hasta = if todas { usize::MAX } else { POR_PROYECTO };
    ProyectoAgenda {
        id: p.id.as_str().into(),
        nombre: p.nombre.as_str().into(),
        nota: p.nota.as_str().into(),
        color: color(&p.color),
        estado: estado_de(p.estado),
        dias: a.dias_de_avance(p, hoy) as i32,
        tareas: ModelRc::new(VecModel::from(
            (tareas.iter().take(hasta))
                .map(|t| fila(a, t, 0, hoy))
                .collect::<Vec<_>>(),
        )),
        mas: tareas.len().saturating_sub(hasta) as i32,
    }
}

/// Las 42 casillas del mes, con hasta 3 cosas cada una.
fn mes_grande(a: &Agenda, mes: &str, hoy: &str) -> Vec<DiaAgenda> {
    let Some(uno) = agenda::dia_de(mes) else {
        return Vec::new();
    };
    let desde = uno - agenda::de_la_semana(mes);
    let (d, h) = (agenda::fecha(desde), agenda::fecha(desde + 41));
    let todo = a.calendario(&d, &h);
    (desde..desde + 42)
        .map(|n| {
            let f = agenda::fecha(n);
            let del_dia: Vec<_> = todo.iter().filter(|c| c.0 == f).collect();
            let cosas: Vec<CosaDia> = (del_dia.iter().take(3))
                .map(|(_, t, vuelve)| CosaDia {
                    titulo: t.titulo.as_str().into(),
                    color: (a.proyectos.iter())
                        .find(|p| p.id == t.proyecto)
                        .map_or(color("#9f8c8d"), |p| color(&p.color)),
                    hecha: t.hecha,
                    vuelve: *vuelve,
                })
                .collect();
            DiaAgenda {
                numero: f.get(8..).and_then(|s| s.parse().ok()).unwrap_or(0),
                del_mes: f.get(..7) == mes.get(..7),
                hoy: f == hoy,
                mas: del_dia.len().saturating_sub(3) as i32,
                cosas: ModelRc::new(VecModel::from(cosas)),
                fecha: f.into(),
            }
        })
        .collect()
}

fn recordatorios(a: &Agenda, hoy: &str) -> Vec<FilaAgenda> {
    let mut v: Vec<&Tarea> = (a.tareas.iter())
        .filter(|t| t.repetir > 0 && !t.hecha)
        .collect();
    v.sort_by(|x, y| x.fecha.cmp(&y.fecha).then_with(|| x.titulo.cmp(&y.titulo)));
    v.iter().map(|t| fila(a, t, 2, hoy)).collect()
}

fn terminadas(a: &Agenda, hoy: &str) -> (Vec<FilaAgenda>, usize) {
    let lista = a.terminadas(hoy, 30);
    let mut v = Vec::new();
    let mut dia = String::new();
    for t in &lista {
        let f = t.hecha_el.clone().unwrap_or_default();
        if f != dia {
            let cuantas = (lista.iter())
                .filter(|o| o.hecha_el.as_deref() == Some(f.as_str()))
                .count();
            let nombre = match f.as_str() {
                x if x == hoy => "Today".to_string(),
                x if x == agenda::sumar(hoy, -1) => "Yesterday".to_string(),
                x => dia_largo(x),
            };
            v.push(encabezado(&nombre, cuantas));
            dia = f;
        }
        let mut fl = fila(a, t, 3, hoy);
        fl.fecha = "".into();
        v.push(fl);
    }
    (v, lista.len())
}

impl Completa {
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
                    .set_vacio(tr("Nothing for today or the coming days.").into());
            }
            Err(e) => self.panel.set_vacio(e.into()),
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
        p.set_con_entreno(crate::ajustes::agenda().entreno);
        let tablero = a.en_tablero();
        let mut chips: Vec<ChipAgenda> = (tablero.iter())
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
        if !chips.iter().any(|c| c.id == p.get_nueva_proyecto()) {
            p.set_nueva_proyecto("".into());
        }
        p.set_chips(ModelRc::new(VecModel::from(chips)));
        p.set_viene(ModelRc::new(VecModel::from(lo_que_viene(
            &con_todo(&a, &hoy),
            &hoy,
        ))));
        let abiertos = self.abiertos.borrow();
        let proyectos: Vec<_> = (tablero.iter())
            .map(|x| tarjeta(&a, x, &hoy, abiertos.contains(&x.id)))
            .collect();
        p.set_proyectos(ModelRc::new(VecModel::from(proyectos)));
        let mut aparte: Vec<_> = (a.proyectos.iter())
            .filter(|x| !x.estado.en_tablero())
            .collect();
        aparte.sort_by_key(|x| (estado_de(x.estado), x.nombre.to_lowercase()));
        let aparte: Vec<_> = aparte.iter().map(|x| tarjeta(&a, x, &hoy, false)).collect();
        p.set_aparte(ModelRc::new(VecModel::from(aparte)));
        // El calendario
        let con = con_todo(&a, "");
        let mes = self.mes.borrow().clone();
        p.set_mes(mes_y_anio(&mes).into());
        p.set_dias(ModelRc::new(VecModel::from(mes_grande(&con, &mes, &hoy))));
        let elegido = p.get_dia_elegido().to_string();
        p.set_dia_titulo(
            if elegido == hoy {
                tr("Today").to_string()
            } else {
                mayuscula(&dia_largo(&elegido))
            }
            .into(),
        );
        let del_dia: Vec<_> = (con.calendario(&elegido, &elegido).iter())
            .map(|(_, t, vuelve)| {
                let mut f = fila(&con, t, 1, &hoy);
                if *vuelve {
                    f.fecha = tr("comes back that day").into();
                    f.tono = 0;
                }
                f
            })
            .collect();
        p.set_dia_filas(ModelRc::new(VecModel::from(del_dia)));
        p.set_recordatorios(ModelRc::new(VecModel::from(recordatorios(&a, &hoy))));
        let (hechas, cuantas) = terminadas(&a, &hoy);
        p.set_terminadas(ModelRc::new(VecModel::from(hechas)));
        p.set_cuantas_terminadas(cuantas as i32);
    }

    /// Cambia la agenda y la vuelve a pintar. Si sale mal, lo dice y devuelve el error.
    fn cambiar<T>(
        &self,
        f: impl FnOnce(&mut Agenda, &str) -> Result<T, String>,
    ) -> Result<T, String> {
        let hoy = hoy();
        let r = agenda::cambiar(&self.ruta, |a| f(a, &hoy));
        self.repasar(true);
        r
    }

    fn avisar_si(&self, r: Result<impl Sized, String>) {
        if let Err(e) = r {
            avisar("\u{e000}", "Agenda", &e, Tipo::Pedido);
        }
    }

    fn anotar(&self, texto: &str) {
        let p = &self.panel;
        let hoy = hoy();
        let fecha = match agenda::entender_fecha(&p.get_nueva_fecha(), &hoy) {
            Ok(f) => f,
            Err(e) => return p.set_nueva_error(e.into()),
        };
        let n = Nueva {
            titulo: texto.trim().to_string(),
            proyecto: p.get_nueva_proyecto().into(),
            fecha,
            esperando: p.get_nueva_esperando(),
            repetir: REPETIR
                .get(p.get_nueva_repetir() as usize)
                .copied()
                .unwrap_or(0),
            ..Default::default()
        };
        match self.cambiar(|a, hoy| a.anotar(n, hoy)) {
            Ok(_) => {
                p.set_nueva_error("".into());
                p.invoke_limpiar_nueva();
                p.set_nueva_fecha("".into());
                p.set_nueva_repetir(0);
                p.set_nueva_esperando(false);
            }
            Err(e) => p.set_nueva_error(e.into()),
        }
    }

    fn editar(&self, id: &str) {
        if calendario::abrir(id) || ui_pendientes::hacer(id, Que::Abrir) {
            return;
        }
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
        let c = cambios_de(
            (&p.get_e_titulo(), &p.get_e_fecha(), &p.get_e_hora()),
            &p.get_e_proyecto(),
            p.get_e_repetir(),
            p.get_e_esperando(),
            &hoy(),
        );
        let id = p.get_editando().to_string();
        let r = c.and_then(|c| self.cambiar(|a, hoy| a.editar(&id, c, hoy)));
        match r {
            Ok(()) => p.set_editando("".into()),
            Err(e) => p.set_e_error(e.into()),
        }
    }

    fn editar_proyecto(&self, id: &str) {
        let (p, a) = (&self.panel, self.agenda.borrow());
        p.set_p_error("".into());
        p.set_p_confirmando(false);
        if id == "nuevo" {
            let usados: Vec<_> = a.proyectos.iter().map(|x| x.color.as_str()).collect();
            let libre = COLORES.iter().position(|c| !usados.contains(c));
            p.set_p_nombre("".into());
            p.set_p_nota("".into());
            p.set_p_estado(0);
            p.set_p_color(libre.unwrap_or(0) as i32);
        } else {
            let Some(x) = a.proyectos.iter().find(|x| x.id == id) else {
                return;
            };
            p.set_p_nombre(x.nombre.as_str().into());
            p.set_p_nota(x.nota.as_str().into());
            p.set_p_estado(estado_de(x.estado));
            let c = COLORES
                .iter()
                .position(|c| c.eq_ignore_ascii_case(&x.color));
            p.set_p_color(c.map_or(-1, |c| c as i32));
        }
        p.set_proyecto_editando(id.into());
    }

    fn guardar_proyecto(&self) {
        let p = &self.panel;
        let id = p.get_proyecto_editando().to_string();
        let (nombre, nota) = (p.get_p_nombre().to_string(), p.get_p_nota().to_string());
        let color = COLORES.get(p.get_p_color() as usize).map(|c| c.to_string());
        let estado = ESTADOS.get(p.get_p_estado() as usize).copied();
        let r = self.cambiar(|a, hoy| {
            let id = if id == "nuevo" {
                a.crear_proyecto(&nombre, &nota, hoy)?
            } else {
                id
            };
            a.editar_proyecto(
                &id,
                CambiosProyecto {
                    nombre: Some(nombre),
                    nota: Some(nota),
                    color,
                    estado,
                },
            )
        });
        match r {
            Ok(()) => p.set_proyecto_editando("".into()),
            Err(e) => p.set_p_error(e.into()),
        }
    }

    /// Lo corre un lugar a la izquierda (-1) o a la derecha (1) en el tablero.
    fn mover_proyecto(&self, id: &str, n: i32) {
        let mut ids: Vec<String> = (self.agenda.borrow().en_tablero().iter())
            .map(|p| p.id.clone())
            .collect();
        let Some(i) = ids.iter().position(|x| x == id) else {
            return;
        };
        let j = i as i64 + n as i64;
        if j < 0 || j >= ids.len() as i64 {
            return;
        }
        ids.swap(i, j as usize);
        let r = self.cambiar(|a, _| a.ordenar_proyectos(&ids));
        self.avisar_si(r);
    }

    fn mover_mes(&self, n: i32) {
        let mes = if n == 0 {
            primero_del_mes(&hoy())
        } else {
            otro_mes(&self.mes.borrow(), n.into())
        };
        *self.mes.borrow_mut() = mes;
        self.pintar();
    }

    fn elegir_dia(&self, f: &str) {
        let p = &self.panel;
        p.set_dia_elegido(f.into());
        // Lo que se anote va para ese dia
        p.set_nueva_fecha(
            if f == hoy() {
                tr("today").into()
            } else {
                para_escribir(f)
            }
            .into(),
        );
        self.pintar();
    }

    fn teclado(&self) {
        unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
    }

    fn abrir(self: &Rc<Self>, m: Monitor) {
        calendario::mirar();
        let (p, med, k) = (&self.panel, &self.med, m.escala);
        let ancho = m.ancho as f32 / k - med.izquierda() - med.derecha();
        let alto = m.alto as f32 / k - med.arriba() - med.pie();
        crate::tamano::medir(p.window(), ancho, alto);
        p.window().set_position(slint::PhysicalPosition::new(
            m.x + (med.izquierda() * k).round() as i32,
            m.y + (med.arriba() * k).round() as i32,
        ));
        self.cierre.stop();
        if !p.get_abierto() {
            let hoy = hoy();
            *self.mes.borrow_mut() = primero_del_mes(&hoy);
            p.set_dia_elegido(hoy.into());
            p.set_editando("".into());
            p.set_proyecto_editando("".into());
            p.set_jira_abierta(false);
            p.set_jira_clave("".into());
            jira::soltar();
            self.abiertos.borrow_mut().clear();
        }
        self.repasar(true);
        monitores::mostrar(TITULO, true);
        self.teclado();
        p.invoke_enfocar();
        p.set_abierto(true);
        let yo = self.clone();
        self.vigia.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(2),
            move || {
                if yo.panel.get_editando().is_empty() && yo.panel.get_proyecto_editando().is_empty()
                {
                    yo.repasar(false);
                }
            },
        );
    }

    fn cerrar(&self) {
        self.vigia.stop();
        self.panel.set_abierto(false);
        self.cierre.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(200),
            || monitores::mostrar(TITULO, false),
        );
    }
}

/// Arma la ventana si esta PC tiene agenda (despues de ui_agenda::armar). Si no, el Weak queda vacio.
pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
) -> Result<slint::Weak<PanelAgendaCompleta>, slint::PlatformError> {
    let ruta = agenda::carpeta_personal().map(|c| agenda::ruta(&c));
    let (Some(ruta), true) = (ruta, ui_agenda::prendida()) else {
        return Ok(slint::Weak::default());
    };
    let panel = PanelAgendaCompleta::new()?;
    panel.set_radio(cfg.medidas.radio);
    panel.set_colores(ModelRc::new(VecModel::from(
        COLORES.iter().map(|c| color(c)).collect::<Vec<_>>(),
    )));
    panel.show()?;
    let debil = panel.as_weak();
    let c = Rc::new(Completa {
        panel,
        ruta,
        mons: mons.to_vec(),
        med: cfg.medidas,
        agenda: RefCell::new(Agenda::default()),
        visto: Cell::new(None),
        mes: RefCell::new(primero_del_mes(&hoy())),
        abiertos: RefCell::new(BTreeSet::new()),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
        de_jira: slint::Timer::default(),
        a_jira: slint::Timer::default(),
        dicho: Cell::new(None),
    });
    let p = &c.panel;
    pintar_jira(p);
    let yo = c.clone();
    p.on_jira_conectar(move || {
        let p = &yo.panel;
        let dato = |t: slint::SharedString| t.trim().to_string();
        let (correo, clave) = (dato(p.get_jira_correo()), dato(p.get_jira_clave()));
        let falta = |que: &str| {
            p.set_jira_error(true);
            p.set_jira_mensaje(que.into());
        };
        let Some(sitio) = jira::sitio_de(&p.get_jira_sitio()) else {
            return falta(tr(
                "That is not a Jira address: it looks like yours.atlassian.net.",
            ));
        };
        if correo.is_empty() || clave.is_empty() {
            return falta(tr("The email or the token is missing."));
        }
        elegir_jira(p, sitio, Some((correo, clave)));
    });
    let yo = c.clone();
    p.on_jira_elegir(move |s| elegir_jira(&yo.panel, s.into(), None));
    let yo = c.clone();
    p.on_jira_tildar(move |i| {
        let v = yo.panel.get_jira_proyectos();
        if let Some(mut x) = v.row_data(i as usize) {
            x.elegido = !x.elegido;
            v.set_row_data(i as usize, x);
        }
    });
    let yo = c.clone();
    p.on_jira_guardar(move || guardar_jira(&yo.panel));
    p.on_jira_soltar(jira::soltar);
    p.on_jira_actualizar(|| traer_jira(false));
    let yo = c.clone();
    p.on_jira_olvidar(move |s| {
        jira::olvidar(&s);
        pintar_jira(&yo.panel);
    });
    p.on_jira_pagina(|| sistema::abrir(jira::PAGINA));
    // Sin nada conectado no pide nada
    slint::Timer::single_shot(JIRA_AL_ABRIR, || traer_jira(true));
    c.de_jira
        .start(slint::TimerMode::Repeated, JIRA, || traer_jira(true));
    let yo = c.clone();
    let ms = Duration::from_secs(3);
    c.a_jira
        .start(slint::TimerMode::Repeated, ms, move || decirle_a_jira(&yo));
    let yo = c.clone();
    p.on_cerrar(move || yo.cerrar());
    let yo = c.clone();
    p.on_teclado(move || yo.teclado());
    let yo = c.clone();
    p.on_anotar(move |t| yo.anotar(&t));
    let yo = c.clone();
    p.on_tildar(move |id| {
        if ui_pendientes::hacer(&id, Que::Tildar) {
            return;
        }
        let r = yo.cambiar(|a, hoy| a.tildar(&id, true, hoy));
        yo.avisar_si(r);
    });
    let yo = c.clone();
    p.on_destildar(move |id| {
        let r = yo.cambiar(|a, hoy| a.tildar(&id, false, hoy));
        yo.avisar_si(r);
    });
    let yo = c.clone();
    p.on_borrar(move |id| {
        if ui_pendientes::hacer(&id, Que::Borrar) {
            return;
        }
        let r = yo.cambiar(|a, _| a.borrar_tarea(&id));
        yo.avisar_si(r);
    });
    let yo = c.clone();
    p.on_editar(move |id| yo.editar(&id));
    let yo = c.clone();
    p.on_guardar(move || yo.guardar());
    let yo = c.clone();
    p.on_entrenar(move |i| {
        let dia = ["lun", "mie", "vie"][(i as usize).min(2)];
        let r = yo.cambiar(|a, hoy| {
            let e = a.entreno_de(hoy);
            let hecho = [e.lun, e.mie, e.vie][(i as usize).min(2)];
            a.marcar_entreno(dia, !hecho, hoy)
        });
        yo.avisar_si(r);
    });
    let yo = c.clone();
    p.on_mover_proyecto(move |id, n| yo.mover_proyecto(&id, n));
    let yo = c.clone();
    p.on_editar_proyecto(move |id| yo.editar_proyecto(&id));
    let yo = c.clone();
    p.on_guardar_proyecto(move || yo.guardar_proyecto());
    let yo = c.clone();
    p.on_borrar_proyecto(move || {
        let id = yo.panel.get_proyecto_editando().to_string();
        match yo.cambiar(|a, _| a.borrar_proyecto(&id)) {
            Ok(_) => yo.panel.set_proyecto_editando("".into()),
            Err(e) => yo.panel.set_p_error(e.into()),
        }
    });
    let yo = c.clone();
    p.on_reabrir(move |id| {
        let cambio = CambiosProyecto {
            estado: Some(Estado::Activo),
            ..Default::default()
        };
        let r = yo.cambiar(|a, _| a.editar_proyecto(&id, cambio));
        yo.avisar_si(r);
    });
    let yo = c.clone();
    p.on_anotar_en(move |pid, t| {
        let n = Nueva {
            titulo: t.trim().to_string(),
            proyecto: pid.into(),
            ..Default::default()
        };
        let r = yo.cambiar(|a, hoy| a.anotar(n, hoy));
        yo.avisar_si(r);
    });
    let yo = c.clone();
    p.on_avance(move |pid| {
        let r = yo.cambiar(|a, hoy| {
            a.avance(&pid, hoy);
            Ok(())
        });
        yo.avisar_si(r);
        avisar(
            "\u{e8e5}",
            "Agenda",
            "Noted: you made progress today",
            Tipo::Comun,
        );
    });
    let yo = c.clone();
    p.on_ver_proyecto(move |pid| {
        yo.abiertos.borrow_mut().insert(pid.into());
        yo.pintar();
    });
    let yo = c.clone();
    p.on_mover_mes(move |n| yo.mover_mes(n));
    let yo = c.clone();
    p.on_elegir_dia(move |f| yo.elegir_dia(&f));
    LA_COMPLETA.set(Some(c));
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dias_y_secciones() {
        assert_eq!(dia_largo("2026-12-21"), "Monday, Dec 21");
        let mut a = Agenda::default();
        let hoy = "2026-12-21";
        let p = a.crear_proyecto("Redes", "", hoy).unwrap();
        for (t, f) in [
            ("hoy", Some(hoy)),
            ("pasado", Some("2026-12-23")),
            ("sin", None),
        ] {
            let n = Nueva {
                titulo: t.into(),
                proyecto: p.clone(),
                fecha: f.map(String::from),
                ..Default::default()
            };
            a.anotar(n, hoy).unwrap();
        }
        let v = lo_que_viene(&a, hoy);
        let titulos: Vec<_> = v.iter().map(|f| f.titulo.to_string()).collect();
        assert_eq!(titulos, ["TODAY", "hoy", "WEDNESDAY, DEC 23", "pasado"]);
        let c = mes_grande(&a, "2026-12-01", hoy);
        assert_eq!(c.len(), 42);
        assert!(c.iter().any(|d| d.hoy));
    }

    /// Dibuja la agenda entera con la agenda de verdad (sin cambiarla), en cada seccion:
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_la_agenda_completa -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_la_agenda_completa() {
        crate::pruebas::motor_de_dibujo();
        calendario::de_prueba(&hoy());
        let _utiles = ui_pendientes::de_prueba();
        let ruta = agenda::carpeta_personal()
            .map(|c| agenda::ruta(&c))
            .filter(|r| r.is_file())
            .unwrap_or_else(|| agenda::ruta(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))));
        let paneles: Vec<_> = (0..8)
            .map(|i| {
                let p = PanelAgendaCompleta::new().unwrap();
                let hoy = hoy();
                p.set_dia_elegido(hoy.as_str().into());
                p.set_colores(ModelRc::new(VecModel::from(
                    COLORES.iter().map(|c| color(c)).collect::<Vec<_>>(),
                )));
                let c = Completa {
                    panel: p,
                    ruta: ruta.clone(),
                    mons: Vec::new(),
                    med: crate::config::interna().medidas,
                    agenda: RefCell::new(Agenda::default()),
                    visto: Cell::new(None),
                    mes: RefCell::new(primero_del_mes(&hoy)),
                    abiertos: RefCell::new(BTreeSet::new()),
                    vigia: slint::Timer::default(),
                    cierre: slint::Timer::default(),
                    de_jira: slint::Timer::default(),
                    a_jira: slint::Timer::default(),
                    dicho: Cell::new(None),
                };
                c.repasar(true);
                // Las ultimas, con la ventanita de Jira: los sitios, conectar, y que proyectos
                c.panel.set_seccion(i % 4);
                c.panel.set_jira_abierta((4..7).contains(&i));
                match i {
                    4 => {
                        let uno = |sitio: &str, detalle: &str, conectada| SitioJira {
                            sitio: sitio.into(),
                            detalle: detalle.into(),
                            conectada,
                            a_mano: !conectada,
                        };
                        c.panel.set_jira_sitios(ModelRc::new(VecModel::from(vec![
                            uno("ejemplo.atlassian.net", "Tienda, Obra nueva", true),
                            uno("otro.atlassian.net", "", false),
                        ])));
                    }
                    5 => c.panel.set_jira_vista(1),
                    6 => {
                        let nombres = ["Tienda", "Obra nueva", "Soporte", "Sitio web", "Compras"];
                        let proyectos = (0..12).map(|n| jira::Elegible {
                            clave: format!("P{n}"),
                            nombre: nombres[n % 5].into(),
                            elegido: n < 2,
                        });
                        poner_opciones(
                            &c.panel,
                            jira::Opciones {
                                sitio: String::new(),
                                proyectos: proyectos.collect(),
                                solo_mias: true,
                                terminar: false,
                            },
                        );
                        c.panel.set_jira_mensaje("Mensaje de prueba".into());
                    }
                    // Con el tema vidrio, igual de opaca
                    7 => {
                        let t = c.panel.global::<crate::TintaMini>();
                        let s = t.get_superficie();
                        t.set_superficie(s.with_alpha(0.5));
                    }
                    _ => {}
                }
                c.panel.set_abierto(true);
                let w = c.panel.window();
                w.set_position(slint::PhysicalPosition::new(-30000, -30000));
                w.set_size(slint::LogicalSize::new(1830.0, 1060.0));
                c.panel.show().unwrap();
                c
            })
            .collect();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            for (i, c) in paneles.iter().enumerate() {
                let f = c.panel.window().take_snapshot().unwrap();
                if let Ok(d) = std::env::var("FERRARIA_VOLCAR") {
                    let color = image::ColorType::Rgba8;
                    let ruta = format!("{d}/completa-{i}.png");
                    image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
