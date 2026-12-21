//! El reloj de escritorio (CAE-62), como el de Stellaria: una ventana por monitor, abajo a la derecha,
//! sobre el fondo y detras de las ventanas. Se apaga en los ajustes ("Desktop clock").

use crate::ajustes::{si, Opcion};
use crate::config::Medidas;
use crate::monitores::Monitor;
use crate::PanelReloj;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::time::Duration;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// El tamano de la ventana, en px logicos (ui/panel-reloj.slint).
const ANCHO: f32 = 720.0;
const ALTO: f32 = 230.0;

const MESES: [&str; 12] = [
    "JANUARY",
    "FEBRUARY",
    "MARCH",
    "APRIL",
    "MAY",
    "JUNE",
    "JULY",
    "AUGUST",
    "SEPTEMBER",
    "OCTOBER",
    "NOVEMBER",
    "DECEMBER",
];
const DIAS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

thread_local! {
    static RELOJES: RefCell<Vec<PanelReloj>> = const { RefCell::new(Vec::new()) };
    static TIC: slint::Timer = slint::Timer::default();
    /// El monitor donde no va (CAE-90: ahi la agenda pone su propia hora)
    static SIN_RELOJ: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Saca el reloj de ese monitor (el Inicio de la agenda tiene su propia hora).
pub fn sacar_de(i: usize) {
    SIN_RELOJ.set(Some(i));
    repasar();
}

/// La hora de ahora, como "09" y "05".
pub fn horas_y_minutos() -> (String, String) {
    let t = ahora();
    (format!("{:02}", t.wHour), format!("{:02}", t.wMinute))
}

pub fn titulo(i: usize) -> String {
    format!("ferraria-reloj-{i}")
}

/// Crea los relojes, arriba de lo que reserva Ferraria abajo y a la derecha.
pub fn armar(
    mons: &[Monitor],
    med: &Medidas,
) -> Result<Vec<slint::Weak<PanelReloj>>, slint::PlatformError> {
    let mut v = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let p = PanelReloj::new()?;
        p.set_nombre(titulo(i).into());
        let k = m.escala;
        p.window().set_position(slint::PhysicalPosition::new(
            m.x + m.ancho - ((ANCHO + med.derecha()) * k).round() as i32,
            m.y + m.alto - ((ALTO + med.pie()) * k).round() as i32,
        ));
        p.show()?;
        v.push(p);
    }
    let debiles = v.iter().map(|p| p.as_weak()).collect();
    RELOJES.with(|r| *r.borrow_mut() = v);
    repasar();
    tic();
    Ok(debiles)
}

/// Prendido o apagado segun los ajustes.
pub fn repasar() {
    let (prendido, animar) = (si(Opcion::Reloj), si(Opcion::Animaciones));
    RELOJES.with(|r| {
        for (i, p) in r.borrow().iter().enumerate() {
            p.set_animar(animar);
            p.set_prendido(prendido && SIN_RELOJ.get() != Some(i));
        }
    });
}

fn ahora() -> SYSTEMTIME {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    }
}

/// Escribe la hora y espera al proximo minuto.
fn tic() {
    let t = ahora();
    RELOJES.with(|r| {
        for p in r.borrow().iter() {
            p.set_horas(format!("{:02}", t.wHour).into());
            p.set_minutos(format!("{:02}", t.wMinute).into());
            p.set_mes(MESES[(t.wMonth as usize).clamp(1, 12) - 1].into());
            p.set_dia(format!("{:02}", t.wDay).into());
            p.set_semana(DIAS[t.wDayOfWeek as usize % 7].into());
        }
    });
    let falta = 60_000 - (t.wSecond as u64 * 1000 + t.wMilliseconds as u64) + 20;
    TIC.with(|x| {
        x.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(falta),
            tic,
        )
    });
}
