//! El apagado programado (CAE-141): cuando toca, cuanto falta y el aviso de un minuto antes. Se elige y se cancela en
//! el menu de apagado (`ui_sesion`). Queda anotado, asi reiniciar Ferraria no lo pierde.

use crate::idioma::frase;
use crate::sistema::{self, Energia};
use crate::ui_avisos::{avisar, Tipo};
use crate::{estado, ui_sesion};
use std::cell::Cell;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const MINUTO: i64 = 60_000;
/// Lo que se puede elegir, en minutos.
const MENOS: i64 = 5;
const MAS: i64 = 12 * 60;
/// Si la hora paso hace mas que esto, la PC estuvo suspendida o apagada: ya no corresponde.
const TARDE: i64 = 2 * MINUTO;

thread_local! {
    /// En ms desde 1970
    static HASTA: Cell<Option<i64>> = const { Cell::new(None) };
    static AVISADO: Cell<bool> = const { Cell::new(false) };
    static RELOJ: slint::Timer = slint::Timer::default();
}

fn ahora() -> i64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH);
    t.map_or(0, |t| t.as_millis() as i64)
}

/// Un poco mas o un poco menos: de a 5 minutos hasta la media hora, despues de a 15.
pub fn paso(minutos: i64, mas: bool) -> i64 {
    let salto = if minutos < 30 || (minutos == 30 && !mas) {
        5
    } else {
        15
    };
    let v = if mas {
        (minutos / salto + 1) * salto
    } else {
        (minutos - 1) / salto * salto
    };
    v.clamp(MENOS, MAS)
}

/// "1 h 30 min", "45 min", "52 s"
fn decir(ms: i64) -> String {
    if ms <= MINUTO {
        return format!("{} s", (ms.max(0) + 999) / 1000);
    }
    // Para arriba: recien puesto en una hora dice una hora
    let m = (ms + MINUTO - 1) / MINUTO;
    match (m / 60, m % 60) {
        (0, m) => frase("{} min", &[&m]),
        (h, 0) => format!("{h} h"),
        (h, m) => frase("{} h {} min", &[&h, &m]),
    }
}

/// La hora que va a ser dentro de ese rato: "23:45".
fn a_las(ms: i64) -> String {
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    let ya = i64::from(t.wHour) * 60 + i64::from(t.wMinute);
    let segundos = i64::from(t.wSecond) * 1000 + i64::from(t.wMilliseconds);
    let m = (ya + (segundos + ms) / MINUTO).rem_euclid(24 * 60);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Lo que muestra el menu: a que hora y en cuanto, para esos minutos.
pub fn seria(minutos: i64) -> (String, String) {
    let ms = minutos * MINUTO;
    (a_las(ms), frase("in {}", &[&decir(ms)]))
}

/// Lo mismo, de lo que esta programado.
pub fn programado() -> Option<(String, String)> {
    let falta = HASTA.get()? - ahora();
    // El segundo que se pierde al redondear no cambia la hora
    Some((a_las(falta + 500), frase("in {}", &[&decir(falta)])))
}

/// El ultimo minuto.
pub fn ya_casi() -> bool {
    HASTA.get().is_some_and(|h| h - ahora() <= MINUTO)
}

pub fn programar(minutos: i64) {
    poner(Some(ahora() + minutos.clamp(MENOS, MAS) * MINUTO));
    if let Some((hora, en)) = programado() {
        let que = frase("At {}, {}. Cancel it in the power menu", &[&hora, &en]);
        avisar("\u{e425}", "Shutdown scheduled", &que, Tipo::Pedido);
    }
}

pub fn demorar(minutos: i64) {
    if let Some(h) = HASTA.get() {
        poner(Some(h.max(ahora()) + minutos * MINUTO));
    }
}

pub fn cancelar() {
    if HASTA.get().is_some() {
        poner(None);
        let que = "The PC stays on";
        avisar("\u{e426}", "Shutdown canceled", que, Tipo::Pedido);
    }
}

fn poner(hasta: Option<i64>) {
    HASTA.set(hasta);
    AVISADO.set(false);
    estado::cambiar(|e| e.apagado = hasta);
    RELOJ.with(|r| match hasta {
        Some(_) => r.start(slint::TimerMode::Repeated, Duration::from_secs(1), tic),
        None => r.stop(),
    });
    ui_sesion::repasar();
}

#[derive(PartialEq, Debug)]
enum Toca {
    Esperar,
    Avisar,
    Apagar,
    Olvidar,
}

fn toca(falta: i64, avisado: bool) -> Toca {
    match falta {
        f if f < -TARDE => Toca::Olvidar,
        ..=0 => Toca::Apagar,
        MINUTO.. => Toca::Esperar,
        _ if avisado => Toca::Esperar,
        _ => Toca::Avisar,
    }
}

fn tic() {
    let Some(hasta) = HASTA.get() else { return };
    match toca(hasta - ahora(), AVISADO.get()) {
        Toca::Esperar => ui_sesion::repasar(),
        Toca::Avisar => {
            AVISADO.set(true);
            let que = "Save your work, or cancel it in the power menu";
            avisar("\u{e425}", "Shutting down in 1 minute", que, Tipo::Urgente);
            ui_sesion::avisar_apagado();
        }
        Toca::Apagar => {
            // Antes de pedirlo: al volver a prenderla no tiene que seguir anotado
            poner(None);
            sistema::energia(Energia::Apagar);
        }
        Toca::Olvidar => poner(None),
    }
}

/// Retoma el que habia si Ferraria se reinicio en el medio.
pub fn arrancar() {
    if let Some(h) = estado::leer().apagado {
        poner(Some(h).filter(|h| *h > ahora()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_pasos_van_y_vuelven() {
        let mut v = vec![5];
        while v.len() < 9 {
            v.push(paso(v[v.len() - 1], true));
        }
        assert_eq!(v, [5, 10, 15, 20, 25, 30, 45, 60, 75]);
        for p in v.windows(2) {
            assert_eq!(paso(p[1], false), p[0]);
        }
        assert_eq!((paso(5, false), paso(720, true)), (5, 720));
    }

    #[test]
    fn dice_cuanto_falta() {
        let dice = |s: i64| decir(s * 1000);
        assert_eq!(dice(3600), "1 h");
        assert_eq!(dice(3599), "1 h");
        assert_eq!(dice(5400), "1 h 30 min");
        assert_eq!(dice(61), "2 min");
        assert_eq!(dice(60), "60 s");
        assert_eq!(dice(-3), "0 s");
    }

    #[test]
    fn avisa_una_vez_y_apaga() {
        assert_eq!(toca(MINUTO + 1, false), Toca::Esperar);
        assert_eq!(toca(MINUTO - 1, false), Toca::Avisar);
        assert_eq!(toca(MINUTO - 1, true), Toca::Esperar);
        assert_eq!(toca(0, true), Toca::Apagar);
        // Suspendida toda la noche: no se apaga al despertarla
        assert_eq!(toca(-3 * MINUTO, true), Toca::Olvidar);
    }
}
