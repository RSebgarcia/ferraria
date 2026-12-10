//! El pomodoro del panel de utilidades (CAE-59): 25 minutos de concentracion y 5 de pausa, uno atras del otro
//! hasta que se lo frena. Aca esta solo la cuenta; la hora entra de afuera, en milisegundos.

use serde::{Deserialize, Serialize};

const MINUTO: i64 = 60_000;
/// Si termino hace mas que esto con Ferraria cerrada, ya no importa: se empieza de cero.
const VIEJO: i64 = MINUTO;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pomodoro {
    pub pausa: bool,
    /// Cuando termina esta parte; 0 = esta frenado.
    termina: i64,
    /// Lo que le quedaba al frenarlo.
    resta: i64,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Pomodoro {
            pausa: false,
            termina: 0,
            resta: minutos(false) * MINUTO,
        }
    }
}

pub fn minutos(pausa: bool) -> i64 {
    if pausa {
        5
    } else {
        25
    }
}

impl Pomodoro {
    pub fn anda(&self) -> bool {
        self.termina != 0
    }

    pub fn resta(&self, ahora: i64) -> i64 {
        // Si se atraso el reloj de Windows no queda mas que la parte entera
        let entera = minutos(self.pausa) * MINUTO;
        let r = if self.anda() {
            self.termina - ahora
        } else {
            self.resta
        };
        r.clamp(0, entera)
    }

    /// Cuanto paso de esta parte, de 0 a 1.
    pub fn avance(&self, ahora: i64) -> f32 {
        1.0 - self.resta(ahora) as f32 / (minutos(self.pausa) * MINUTO) as f32
    }

    /// Lo arranca o lo frena.
    pub fn alternar(&mut self, ahora: i64) {
        self.resta = self.resta(ahora);
        self.termina = if self.anda() { 0 } else { ahora + self.resta };
    }

    /// Si la parte termino, pasa a la otra y devuelve true.
    pub fn seguir(&mut self, ahora: i64) -> bool {
        if !self.anda() || self.resta(ahora) > 0 {
            return false;
        }
        self.pausa = !self.pausa;
        self.resta = minutos(self.pausa) * MINUTO;
        self.termina = ahora + self.resta;
        true
    }

    /// El que quedo guardado al cerrar Ferraria.
    pub fn retomar(self, ahora: i64) -> Self {
        if self.anda() && ahora - self.termina > VIEJO {
            return Pomodoro::default();
        }
        self
    }
}

/// "24:59"; el segundo empezado cuenta entero.
pub fn reloj(ms: i64) -> String {
    let s = (ms + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concentracion_pausa_y_de_nuevo() {
        let mut p = Pomodoro::default();
        assert_eq!(reloj(p.resta(1000)), "25:00");
        p.alternar(1000);
        assert_eq!(reloj(p.resta(1001)), "25:00");
        assert_eq!(reloj(p.resta(2000)), "24:59");
        assert!(!p.seguir(1000 + 25 * MINUTO - 1));
        assert!(p.seguir(1000 + 25 * MINUTO));
        assert!(p.pausa && p.anda());
        assert_eq!(p.resta(1000 + 25 * MINUTO), 5 * MINUTO);
        assert!(p.seguir(1000 + 30 * MINUTO));
        assert!(!p.pausa && p.anda());
    }

    #[test]
    fn frenado_no_avanza() {
        let mut p = Pomodoro::default();
        p.alternar(1);
        p.alternar(1 + 10 * MINUTO);
        assert!(!p.anda() && !p.seguir(i64::MAX / 2));
        assert_eq!(p.resta(99 * MINUTO), 15 * MINUTO);
        assert!((p.avance(0) - 0.4).abs() < 0.001);
        p.alternar(50 * MINUTO);
        assert_eq!(p.resta(51 * MINUTO), 14 * MINUTO);
    }

    #[test]
    fn el_guardado_viejo_empieza_de_cero() {
        let mut p = Pomodoro::default();
        p.alternar(1);
        assert_eq!(p.retomar(10 * MINUTO), p);
        assert_eq!(p.retomar(60 * MINUTO), Pomodoro::default());
    }
}
