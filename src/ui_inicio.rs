//! El Inicio de la agenda (CAE-90): los widgets del segundo monitor, sobre el escritorio y detras de las ventanas,
//! acomodados como el Inicio de la "Mesa de trabajo": arriba a la izquierda la hora, el dia, el entreno y el foco; a
//! la derecha una columna con hoy, el mes, las notas y el boton que abre la agenda entera. El resto del monitor queda
//! libre (para los videos). Son dos ventanas, asi lo de en medio no ataja clics. En ese monitor no va el reloj de
//! escritorio: la hora ya esta aca.
//!
//! Solo existe donde existe la agenda (ver ui_agenda) y si se lo prendio en los ajustes. Mira cada 2 s si el archivo cambio (lo cambian el panel
//! express y Claude) y cada minuto si cambio el dia.

use crate::agenda::{self, Agenda};
use crate::config::Medidas;
use crate::idioma::{frase, mayuscula, tr, DIAS, MESES};
use crate::monitores::{self, Monitor};
use crate::ui_agenda::{self, arriba, con_todo, fila, hoy};
use crate::ui_avisos::{avisar, Tipo};
use crate::ui_pendientes::{self, Que};
use crate::videos::{self, Lugar, Sitio};
use crate::{ajustes, calendario};
use crate::{CabeceraInicio, DiaInicio, NotaInicio, PanelInicio};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, IsWindowVisible, SendMessageW, SetForegroundWindow, WM_COMMAND,
};

pub const TITULO: &str = "ferraria-inicio";
pub const ARRIBA: &str = "ferraria-inicio-arriba";
/// El ancho de la columna, el tamano de la cabecera y lo que queda libre contra los bordes (px logicos).
const ANCHO: f32 = 440.0;
const CABECERA: (f32, f32) = (640.0, 462.0);
const MARGEN: f32 = 36.0;
struct Inicio {
    panel: PanelInicio,
    cabecera: CabeceraInicio,
    ruta: PathBuf,
    /// En que monitor esta (el indice, para abrir ahi el panel express)
    monitor: usize,
    /// Donde van YouTube y Spotify
    lugar: Lugar,
    agenda: RefCell<Agenda>,
    visto: Cell<Option<SystemTime>>,
    dia: RefCell<String>,
    /// El primer dia del mes que se ve, como "2026-12-01"
    mes: RefCell<String>,
    reloj: slint::Timer,
}

thread_local! {
    static EL_INICIO: RefCell<Option<Rc<Inicio>>> = const { RefCell::new(None) };
}

/// Si esta puesto en el escritorio.
pub fn puesto() -> bool {
    EL_INICIO.with_borrow(|i| i.is_some())
}

/// Vuelve a pintarlo si esta puesto (cambio algo en los ajustes).
pub fn repasar() {
    if let Some(i) = EL_INICIO.with_borrow(|i| i.clone()) {
        i.repasar(true);
    }
}

/// El segundo monitor: el que no es el principal (el que no empieza en 0, 0). Con uno solo, ese.
fn segundo(mons: &[Monitor]) -> usize {
    (mons.iter())
        .position(|m| (m.x, m.y) != (0, 0))
        .unwrap_or(0)
}

/// Para las funciones de Windows: el texto con su 0 al final.
fn ancho(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// La ventana del escritorio que tiene los iconos (SHELLDLL_DefView). Cuelga de Progman o, si Windows armo el fondo
/// aparte, de alguna WorkerW.
fn vista_del_escritorio() -> HWND {
    let (vista, worker) = (ancho("SHELLDLL_DefView"), ancho("WorkerW"));
    let nada = std::ptr::null_mut();
    // SAFETY: solo se buscan ventanas por clase, con textos que terminan en 0.
    unsafe {
        let progman = FindWindowW(ancho("Progman").as_ptr(), std::ptr::null());
        let v = FindWindowExW(progman, nada, vista.as_ptr(), std::ptr::null());
        if !v.is_null() {
            return v;
        }
        let mut w = nada;
        loop {
            w = FindWindowExW(nada, w, worker.as_ptr(), std::ptr::null());
            if w.is_null() {
                return nada;
            }
            let v = FindWindowExW(w, nada, vista.as_ptr(), std::ptr::null());
            if !v.is_null() {
                return v;
            }
        }
    }
}

/// Si se ven los iconos del escritorio (como en la Mesa: el boton del ojo).
fn hay_iconos() -> bool {
    let v = vista_del_escritorio();
    // SAFETY: busca la lista de iconos adentro de esa ventana y pregunta si se ve.
    !v.is_null()
        && unsafe {
            let lista = FindWindowExW(
                v,
                std::ptr::null_mut(),
                ancho("SysListView32").as_ptr(),
                std::ptr::null(),
            );
            !lista.is_null() && IsWindowVisible(lista) != 0
        }
}

/// Los muestra o los oculta, igual que Ver > Mostrar iconos del escritorio en el menu del escritorio.
fn alternar_iconos() {
    let v = vista_del_escritorio();
    if !v.is_null() {
        // SAFETY: 0x7402 es el comando de ese menu; lo entiende la vista del escritorio.
        unsafe { SendMessageW(v, WM_COMMAND, 0x7402, 0) };
    }
}

/// "2026-12-21" -> "2026-12-01".
pub(crate) fn primero_del_mes(f: &str) -> String {
    format!("{}-01", f.get(..7).unwrap_or("2026-01"))
}

/// "December 2026".
pub(crate) fn mes_y_anio(mes: &str) -> String {
    let n: usize = mes.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
    let nombre = mayuscula(tr(MESES[(n.max(1) - 1).min(11)]));
    format!("{nombre} {}", mes.get(..4).unwrap_or(""))
}

/// Corre el mes: "2026-12-01", 1 -> "2027-01-01".
pub(crate) fn otro_mes(mes: &str, n: i64) -> String {
    let a: i64 = mes.get(..4).and_then(|s| s.parse().ok()).unwrap_or(2026);
    let m: i64 = mes.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
    let t = a * 12 + (m - 1) + n;
    format!("{:04}-{:02}-01", t.div_euclid(12), t.rem_euclid(12) + 1)
}

/// Las 42 casillas del mes (de lunes a domingo) y cuantas cosas sin hacer tiene cada dia.
fn casillas(a: &Agenda, mes: &str, hoy: &str) -> Vec<DiaInicio> {
    let Some(uno) = agenda::dia_de(mes) else {
        return Vec::new();
    };
    let desde = uno - agenda::de_la_semana(mes);
    let (d, h) = (agenda::fecha(desde), agenda::fecha(desde + 41));
    let cosas = a.calendario(&d, &h);
    (desde..desde + 42)
        .map(|n| {
            let f = agenda::fecha(n);
            let puntos = (cosas.iter())
                .filter(|(dia, t, _)| *dia == f && !t.hecha && a.a_la_vista(t))
                .count()
                .min(3);
            DiaInicio {
                numero: f.get(8..).and_then(|s| s.parse().ok()).unwrap_or(0),
                del_mes: f.get(..7) == mes.get(..7),
                hoy: f == hoy,
                puntos: puntos as i32,
                fecha: f.into(),
            }
        })
        .collect()
}

/// Un numero de 0 a 11 para el color y el giro de cada nota, de la mas nueva a la mas vieja. Sale del id, asi no cambia
/// al anotar otra, y se corre si repite el color de una de las dos anteriores (la de al lado y la de arriba).
fn tonos<'a>(ids: impl DoubleEndedIterator<Item = &'a str>) -> Vec<i32> {
    let mut v: Vec<i32> = Vec::new();
    for id in ids.rev() {
        let n = id.bytes().fold(2166136261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
        let n = ((n >> 16) % 12) as i32;
        let repite = |t: i32| (v.iter().rev().take(2)).any(|o| o % 4 == t % 4 || o % 3 == t % 3);
        let t = (n..n + 12).map(|t| t % 12).find(|t| !repite(*t));
        v.push(t.unwrap_or(n));
    }
    v.reverse();
    v
}

impl Inicio {
    fn repasar(&self, siempre: bool) {
        let hoy = hoy();
        let otro_dia = *self.dia.borrow() != hoy;
        let cambio = std::fs::metadata(&self.ruta)
            .and_then(|m| m.modified())
            .ok();
        if !siempre && !otro_dia && cambio == self.visto.get() {
            return;
        }
        if otro_dia {
            // Paso la medianoche: vuelve al mes y al dia de hoy
            *self.mes.borrow_mut() = primero_del_mes(&hoy);
            self.panel.set_dia_elegido(hoy.as_str().into());
            *self.dia.borrow_mut() = hoy.clone();
        }
        self.visto.set(cambio);
        // Si no se entiende, queda lo de antes: el error ya lo dice el panel express
        if let Ok(a) = agenda::leer(&self.ruta) {
            *self.agenda.borrow_mut() = a;
        }
        self.pintar();
    }

    fn pintar(&self) {
        let (p, a, hoy) = (&self.panel, self.agenda.borrow(), hoy());
        let con = con_todo(&a, &hoy);
        let de_hoy: Vec<_> = (con.de_hoy(&hoy).iter())
            .map(|t| fila(&con, t, 0, &hoy))
            .collect();
        let vencidas = de_hoy.iter().filter(|f| f.tono == 2).count();
        p.set_hoy_detalle(
            match (de_hoy.len(), vencidas) {
                (0, _) => String::new(),
                (n, 0) => frase("{} for today", &[&n]),
                (n, v) => frase("{}, {} from earlier days", &[&n, &v]),
            }
            .into(),
        );
        p.set_hoy(ModelRc::new(VecModel::from(de_hoy)));
        let (dia, debajo, entreno, toca) = arriba(&hoy, &a);
        let hechos = entreno.iter().filter(|e| **e).count();
        let c = &self.cabecera;
        c.set_fecha(dia.to_uppercase().into());
        c.set_debajo(debajo.into());
        c.set_entreno(ModelRc::new(VecModel::from(entreno.to_vec())));
        c.set_entreno_hoy(toca);
        c.set_con_entreno(ajustes::agenda().entreno);
        c.set_entreno_detalle(frase("{} of 3 this week", &[&hechos]).into());
        // El mes y el dia elegido
        let con = con_todo(&a, "");
        let mes = self.mes.borrow().clone();
        p.set_mes(mes_y_anio(&mes).into());
        let letra = |d: &str| {
            tr(d)
                .chars()
                .next()
                .unwrap_or(' ')
                .to_uppercase()
                .to_string()
        };
        let letras: Vec<slint::SharedString> = DIAS.iter().map(|d| letra(d).into()).collect();
        p.set_iniciales(ModelRc::new(VecModel::from(letras)));
        p.set_dias(ModelRc::new(VecModel::from(casillas(&con, &mes, &hoy))));
        let elegido = p.get_dia_elegido().to_string();
        let semana = tr(DIAS[agenda::de_la_semana(&elegido).clamp(0, 6) as usize]).to_uppercase();
        let numero = elegido
            .get(8..)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        p.set_dia_titulo(
            if elegido == hoy {
                format!("{}, {semana} {numero}", tr("TODAY"))
            } else {
                format!("{semana} {numero}")
            }
            .into(),
        );
        let del_dia: Vec<_> = (con.calendario(&elegido, &elegido).iter())
            .map(|(_, t, prevista)| {
                let mut f = fila(&con, t, 0, &hoy);
                // Lo hecho en gris; lo que vuelve ese dia, con su hora si tiene
                f.tono = if t.hecha { 2 } else { 0 };
                f.fecha = if *prevista {
                    tr("comes back").into()
                } else {
                    t.hora.as_deref().unwrap_or("").into()
                };
                f
            })
            .collect();
        p.set_dia_filas(ModelRc::new(VecModel::from(del_dia)));
        let mut notas: Vec<_> = a.notas.iter().collect();
        notas.sort_by_key(|n| std::cmp::Reverse(n.en));
        let tonos = tonos(notas.iter().map(|n| n.id.as_str()));
        let notas: Vec<_> = (notas.iter().zip(tonos))
            .map(|(n, tono)| NotaInicio {
                id: n.id.as_str().into(),
                texto: n.texto.as_str().into(),
                tono,
            })
            .collect();
        // Para los estilos de dos columnas: una nota a cada lado
        let mitad = |resto: usize| -> ModelRc<NotaInicio> {
            let v: Vec<_> = notas.iter().skip(resto).step_by(2).cloned().collect();
            ModelRc::new(VecModel::from(v))
        };
        p.set_notas_pares(mitad(0));
        p.set_notas_impares(mitad(1));
        p.set_notas_estilo(ajustes::agenda().notas.as_str().into());
        p.set_notas(ModelRc::new(VecModel::from(notas)));
        self.pintar_hora();
    }

    /// La hora y como va el foco (cada 2 s).
    fn pintar_hora(&self) {
        let c = &self.cabecera;
        let (h, m) = crate::ui_reloj::horas_y_minutos();
        c.set_horas(h.into());
        c.set_minutos(m.into());
        let (anda, pausa, reloj) = crate::ui_utilidades::como_va_pomodoro();
        let p = c;
        p.set_foco_anda(anda);
        p.set_foco_pausa(pausa);
        p.set_foco_reloj(reloj.into());
        self.panel.set_iconos(hay_iconos());
    }

    /// Cual de los dos se ve abajo a la izquierda.
    fn mirar_videos(&self) {
        let v = videos::mirar(self.lugar);
        self.cabecera.set_youtube(v == Some(Sitio::YouTube));
        self.cabecera.set_musica(v == Some(Sitio::Musica));
        self.cabecera
            .set_musica_nombre(videos::Musica::elegida().nombre().into());
    }

    fn cambiar<T>(&self, f: impl FnOnce(&mut Agenda, &str) -> Result<T, String>) {
        let hoy = hoy();
        if let Err(e) = agenda::cambiar(&self.ruta, |a| f(a, &hoy)) {
            avisar("\u{e000}", "Agenda", &e, Tipo::Pedido);
        }
        self.repasar(true);
    }
}

/// Arma los widgets si esta PC tiene agenda (despues de ui_agenda::armar). Si no, el Weak queda vacio.
pub fn armar(
    mons: &[Monitor],
    med: &Medidas,
) -> Result<(slint::Weak<PanelInicio>, slint::Weak<CabeceraInicio>), slint::PlatformError> {
    let ruta = agenda::carpeta_personal().map(|c| agenda::ruta(&c));
    let va = ui_agenda::prendida() && ajustes::agenda().inicio;
    let (Some(ruta), true) = (ruta, va) else {
        return Ok((slint::Weak::default(), slint::Weak::default()));
    };
    let i = segundo(mons);
    let m = mons[i];
    let k = m.escala;
    let px = |v: f32| (v * k).round() as i32;
    // La columna, contra el borde derecho, de arriba a abajo
    let alto = m.alto as f32 / k - med.arriba() - med.pie() - 2.0 * MARGEN;
    let panel = PanelInicio::new()?;
    crate::tamano::medir(panel.window(), ANCHO, alto);
    panel.window().set_position(slint::PhysicalPosition::new(
        m.x + m.ancho - px(ANCHO + med.derecha() + MARGEN),
        m.y + px(med.arriba() + MARGEN),
    ));
    // La cabecera, arriba a la izquierda
    let cabecera = CabeceraInicio::new()?;
    crate::tamano::medir(cabecera.window(), CABECERA.0, CABECERA.1);
    cabecera.window().set_position(slint::PhysicalPosition::new(
        m.x + px(med.izquierda() + MARGEN + 8.0),
        m.y + px(med.arriba() + MARGEN - 24.0),
    ));
    // Lo que queda libre abajo de la cabecera, hasta la columna: ahi van los videos
    let lugar = videos::lugar(
        &m,
        med.izquierda() + MARGEN + 8.0,
        med.arriba() + MARGEN - 24.0 + CABECERA.1 + 12.0,
        ANCHO + med.derecha() + 2.0 * MARGEN,
        med.pie() + MARGEN,
    );
    let hoy = hoy();
    panel.set_dia_elegido(hoy.as_str().into());
    panel.show()?;
    cabecera.show()?;
    crate::ui_reloj::sacar_de(i);
    let debiles = (panel.as_weak(), cabecera.as_weak());
    let s = Rc::new(Inicio {
        panel,
        cabecera,
        ruta,
        monitor: i,
        lugar,
        agenda: RefCell::new(Agenda::default()),
        visto: Cell::new(None),
        dia: RefCell::new(hoy.clone()),
        mes: RefCell::new(primero_del_mes(&hoy)),
        reloj: slint::Timer::default(),
    });
    let p = &s.panel;
    let yo = s.clone();
    p.on_tildar(move |id| {
        if !ui_pendientes::hacer(&id, Que::Tildar) {
            yo.cambiar(|a, hoy| a.tildar(&id, true, hoy).map(|_| ()));
        }
    });
    let yo = s.clone();
    p.on_borrar(move |id| {
        if !ui_pendientes::hacer(&id, Que::Borrar) {
            yo.cambiar(|a, _| a.borrar_tarea(&id).map(|_| ()));
        }
    });
    let yo = s.clone();
    p.on_editar(move |id| {
        if !calendario::abrir(&id) && !ui_pendientes::hacer(&id, Que::Abrir) {
            ui_agenda::editar_en(yo.monitor, &id);
        }
    });
    let c = &s.cabecera;
    let yo = s.clone();
    c.on_entrenar(move |i| {
        let dia = ["lun", "mie", "vie"][(i as usize).min(2)];
        yo.cambiar(|a, hoy| {
            let e = a.entreno_de(hoy);
            let hecho = [e.lun, e.mie, e.vie][(i as usize).min(2)];
            a.marcar_entreno(dia, !hecho, hoy)
        });
    });
    let yo = s.clone();
    c.on_foco(move || {
        crate::ui_utilidades::alternar_pomodoro();
        yo.pintar_hora();
    });
    let yo = s.clone();
    c.on_video(move |musica| {
        let sitio = if musica {
            Sitio::Musica
        } else {
            Sitio::YouTube
        };
        videos::tocar(sitio, yo.lugar);
    });
    let yo = s.clone();
    p.on_mover_mes(move |n| {
        let mes = otro_mes(&yo.mes.borrow(), n.into());
        *yo.mes.borrow_mut() = mes;
        yo.pintar();
    });
    let yo = s.clone();
    p.on_elegir_dia(move |f| {
        yo.panel.set_dia_elegido(f);
        yo.pintar();
    });
    let yo = s.clone();
    p.on_anotar_nota(move |t| {
        let en = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        yo.cambiar(|a, _| a.anotar_nota(&t, en).map(|_| ()));
    });
    let yo = s.clone();
    p.on_borrar_nota(move |id| yo.cambiar(|a, _| a.borrar_nota(&id).map(|_| ())));
    let yo = s.clone();
    p.on_abrir_agenda(move || crate::ui_agenda_completa::abrir(yo.monitor));
    let yo = s.clone();
    p.on_alternar_iconos(move || {
        alternar_iconos();
        // Windows tarda un instante en cambiarlos
        let yo = yo.clone();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            yo.panel.set_iconos(hay_iconos())
        });
    });
    p.on_teclado(|| unsafe {
        SetForegroundWindow(monitores::ventana(TITULO) as HWND);
    });
    s.repasar(true);
    // Cada 2 s: si cambio el archivo o el dia, y como va el foco
    let yo = s.clone();
    s.reloj.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(2),
        move || {
            yo.repasar(false);
            yo.pintar_hora();
            yo.mirar_videos();
        },
    );
    s.panel.set_prendido(true);
    s.cabecera.set_prendido(true);
    EL_INICIO.set(Some(s));
    Ok(debiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meses() {
        assert_eq!(primero_del_mes("2026-12-21"), "2026-12-01");
        assert_eq!(otro_mes("2026-12-01", 1), "2027-01-01");
        assert_eq!(otro_mes("2027-01-01", -1), "2026-12-01");
        assert_eq!(otro_mes("2026-12-01", -12), "2025-12-01");
        let a = Agenda::default();
        let c = casillas(&a, "2026-12-01", "2026-12-21");
        assert_eq!(c.len(), 42);
        // El 1/12/2026 es martes: la grilla empieza el lunes 30/11
        assert_eq!(c[0].fecha, "2026-11-30");
        assert!(!c[0].del_mes && c[1].del_mes);
        assert!(c.iter().any(|d| d.hoy && d.numero == 21));
    }

    #[test]
    fn los_colores_de_las_notas() {
        let ids: Vec<_> = (0..40).map(|i| format!("nota{i}")).collect();
        let v = tonos(ids.iter().map(|i| i.as_str()));
        assert!(v.iter().all(|t| (0..12).contains(t)));
        for t in v.windows(3) {
            assert!(t[0] % 4 != t[1] % 4 && t[0] % 4 != t[2] % 4, "{t:?}");
            assert!(t[0] % 3 != t[1] % 3 && t[0] % 3 != t[2] % 3, "{t:?}");
        }
        // Una nueva no cambia las que ya estaban
        assert_eq!(tonos(ids[1..].iter().map(|i| i.as_str())), v[1..]);
    }

    #[test]
    fn el_segundo_monitor() {
        let m = |x, y| Monitor {
            x,
            y,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        assert_eq!(segundo(&[m(0, 1080), m(0, 0)]), 0);
        assert_eq!(segundo(&[m(0, 0), m(1920, 0)]), 1);
        assert_eq!(segundo(&[m(0, 0)]), 0);
    }

    /// Encuentra los iconos del escritorio de esta PC, sin tocarlos: `cargo test mira_los_iconos -- --ignored`
    #[test]
    #[ignore]
    fn mira_los_iconos() {
        assert!(!vista_del_escritorio().is_null());
        println!("se ven los iconos: {}", hay_iconos());
    }

    /// Dibuja el Inicio con la agenda de verdad (sin cambiarla):
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_el_inicio -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_el_inicio() {
        crate::pruebas::motor_de_dibujo();
        let ruta = agenda::carpeta_personal()
            .map(|c| agenda::ruta(&c))
            .filter(|r| r.is_file())
            .unwrap_or_else(|| agenda::ruta(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))));
        let p = PanelInicio::new().unwrap();
        let hoy = hoy();
        p.set_dia_elegido(hoy.as_str().into());
        let s = Inicio {
            panel: p,
            cabecera: CabeceraInicio::new().unwrap(),
            ruta,
            monitor: 0,
            lugar: Lugar::entre(0, 0, 1, 1),
            agenda: RefCell::new(Agenda::default()),
            visto: Cell::new(None),
            dia: RefCell::new(hoy.clone()),
            mes: RefCell::new(primero_del_mes(&hoy)),
            reloj: slint::Timer::default(),
        };
        s.repasar(true);
        s.panel.set_prendido(true);
        s.cabecera.set_prendido(true);
        let w = s.panel.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(ANCHO, 1260.0));
        s.panel.show().unwrap();
        let w = s.cabecera.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(CABECERA.0, CABECERA.1));
        s.cabecera.show().unwrap();
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            let ventanas = [
                ("inicio", s.panel.window()),
                ("inicio-arriba", s.cabecera.window()),
            ];
            for (nombre, v) in ventanas {
                let f = v.take_snapshot().unwrap();
                if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                    let color = image::ColorType::Rgba8;
                    let ruta = format!("{c}/{nombre}.png");
                    image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
                }
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }

    /// Los cuatro estilos de las notas (CAE-190), con ninguna, pocas y muchas; y se anota, se abre una larga y se borra.
    /// `FERRARIA_VOLCAR=carpeta cargo test dibuja_las_notas -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_las_notas() {
        use slint::platform::{PointerEventButton, WindowEvent};
        crate::pruebas::motor_de_dibujo();
        let textos = [
            "Comprar pilas para la linterna",
            "Preguntar el horario del taller",
            "Idea: ordenar las fotos del verano por mes",
            "Medidas de la mesa: 160 x 80, y 75 de alto. Fijarse que entre entre la ventana y la biblioteca, dejando lugar para abrir la puerta",
            "Llevar la bici a inflar",
            "Regalo para Vera: libro de pájaros",
            "Receta: 500 de harina, 300 de agua, 10 de sal",
            "Devolver la escalera",
        ];
        let poner = |p: &PanelInicio, n: usize| {
            let ids: Vec<_> = (0..n).map(|i| format!("n{i}")).collect();
            let v: Vec<_> = (textos.iter().zip(&ids))
                .zip(tonos(ids.iter().map(|i| i.as_str())))
                .map(|((t, id), tono)| NotaInicio {
                    id: id.into(),
                    texto: (*t).into(),
                    tono,
                })
                .collect();
            let mitad = |r: usize| {
                let v: Vec<_> = v.iter().skip(r).step_by(2).cloned().collect();
                ModelRc::new(VecModel::from(v))
            };
            p.set_notas_pares(mitad(0));
            p.set_notas_impares(mitad(1));
            p.set_notas(ModelRc::new(VecModel::from(v)));
        };
        let volcar = |p: &PanelInicio, nombre: &str| {
            let f = p.window().take_snapshot().unwrap();
            if let Ok(c) = std::env::var("FERRARIA_VOLCAR") {
                let color = image::ColorType::Rgba8;
                let ruta = format!("{c}/{nombre}.png");
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
        };
        let esperar = |ms: u64| {
            slint::Timer::single_shot(Duration::from_millis(ms), || {
                slint::quit_event_loop().unwrap()
            });
            slint::run_event_loop().unwrap();
        };
        let p = PanelInicio::new().unwrap();
        let w = p.window();
        w.set_position(slint::PhysicalPosition::new(-30000, -30000));
        w.set_size(slint::LogicalSize::new(ANCHO, 1000.0));
        p.set_prendido(true);
        p.show().unwrap();
        let hechas = Rc::new(RefCell::new(Vec::new()));
        let h = hechas.clone();
        p.on_anotar_nota(move |t| h.borrow_mut().push(format!("anota {t}")));
        let h = hechas.clone();
        p.on_borrar_nota(move |t| h.borrow_mut().push(format!("borra {t}")));
        esperar(700);
        for estilo in ["papeles", "taco", "tarjeta", "igual"] {
            p.set_notas_estilo(estilo.into());
            for n in [0, 3, 8] {
                poner(&p, n);
                esperar(450);
                volcar(&p, &format!("{estilo}-{n}"));
            }
        }
        // Con el tema claro y en castellano, y una nota larga abierta
        let t = p.global::<crate::TintaMini>();
        let de = slint::Color::from_rgb_u8;
        let antes = (t.get_superficie(), t.get_texto(), t.get_contenedor_alto());
        t.set_superficie(de(0xff, 0xf8, 0xf7));
        t.set_texto(de(0x24, 0x18, 0x19));
        t.set_contenedor_alto(de(0xf3, 0xe2, 0xe2));
        t.set_primario(de(0x8f, 0x4a, 0x4b));
        t.set_secundario(de(0x77, 0x56, 0x56));
        t.set_terciario(de(0x75, 0x5a, 0x2f));
        for estilo in ["papeles", "taco", "tarjeta", "igual"] {
            p.set_notas_estilo(estilo.into());
            esperar(450);
            volcar(&p, &format!("{estilo}-claro"));
        }
        t.set_superficie(antes.0);
        t.set_texto(antes.1);
        t.set_contenedor_alto(antes.2);
        // Las notas ocupan 300 px, arriba del boton de 56 y su separacion de 14
        let arriba = 1000.0 - 56.0 - 14.0 - 300.0;
        let clic = |x: f32, y: f32| {
            let position = slint::LogicalPosition::new(x, arriba + y);
            let button = PointerEventButton::Left;
            w.dispatch_event(WindowEvent::PointerMoved { position });
            w.dispatch_event(WindowEvent::PointerPressed { position, button });
            w.dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        let escribir = |t: &str| {
            for c in t.chars() {
                let text: slint::SharedString = c.into();
                w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                w.dispatch_event(WindowEvent::KeyReleased { text });
            }
        };
        w.dispatch_event(WindowEvent::WindowActiveChanged(true));
        // Donde se escribe y la X de la mas nueva, en cada estilo
        for (estilo, campo, x) in [
            ("papeles", (80.0, 40.0), (416.0, 20.0)),
            ("taco", (80.0, 252.0), (390.0, 52.0)),
            ("tarjeta", (80.0, 68.0), (201.0, 113.0)),
            ("igual", (80.0, 68.0), (408.0, 114.0)),
        ] {
            p.set_notas_estilo(estilo.into());
            poner(&p, 3);
            esperar(300);
            clic(campo.0, campo.1);
            escribir("Una prueba");
            esperar(100);
            volcar(&p, &format!("{estilo}-escribe"));
            escribir("\n");
            assert_eq!(hechas.take(), ["anota Una prueba"], "{estilo}");
            clic(x.0, x.1);
            esperar(450);
            volcar(&p, &format!("{estilo}-borra"));
            clic(x.0 - 12.0, x.1 + 2.0);
            assert_eq!(hechas.take(), ["borra n0"], "{estilo}");
        }
    }
}
