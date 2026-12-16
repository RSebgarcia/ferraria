//! El pomodoro del panel de utilidades (CAE-59): una parte de concentracion y una pausa, una atras de la otra
//! hasta que se lo frena, con los minutos que se elijan (CAE-104). Aca esta solo la cuenta; la hora entra de afuera, en milisegundos.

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
    /// Los minutos de cada parte.
    #[serde(default = "de_foco")]
    foco: i64,
    #[serde(default = "de_pausa")]
    descanso: i64,
}

/// Lo mas largo que puede ser una parte, en minutos.
const MAXIMO: i64 = 180;

fn de_foco() -> i64 {
    25
}

fn de_pausa() -> i64 {
    5
}

impl Default for Pomodoro {
    fn default() -> Self {
        Pomodoro::nuevo(de_foco(), de_pausa())
    }
}

impl Pomodoro {
    fn nuevo(foco: i64, descanso: i64) -> Self {
        Pomodoro {
            pausa: false,
            termina: 0,
            resta: foco * MINUTO,
            foco,
            descanso,
        }
    }

    pub fn minutos(&self, pausa: bool) -> i64 {
        // Lo guardado se pudo tocar a mano
        let n = if pausa { self.descanso } else { self.foco };
        n.clamp(1, MAXIMO)
    }

    fn entera(&self) -> i64 {
        self.minutos(self.pausa) * MINUTO
    }

    /// Desde el principio, con los mismos minutos.
    pub fn de_cero(&self) -> Self {
        Pomodoro::nuevo(self.minutos(false), self.minutos(true))
    }

    /// Cambia los minutos de una parte. Si es la de ahora, lo que ya paso sigue contando; si con eso ya habria
    /// terminado, queda un minuto.
    pub fn poner_minutos(&mut self, pausa: bool, n: i64, ahora: i64) {
        let paso = self.entera() - self.resta(ahora);
        let n = n.clamp(1, MAXIMO);
        if pausa {
            self.descanso = n;
        } else {
            self.foco = n;
        }
        if pausa == self.pausa {
            self.resta = (self.entera() - paso).max(MINUTO);
            if self.anda() {
                self.termina = ahora + self.resta;
            }
        }
    }

    pub fn anda(&self) -> bool {
        self.termina != 0
    }

    pub fn resta(&self, ahora: i64) -> i64 {
        // Si se atraso el reloj de Windows no queda mas que la parte entera
        let r = if self.anda() {
            self.termina - ahora
        } else {
            self.resta
        };
        r.clamp(0, self.entera())
    }

    /// Cuanto paso de esta parte, de 0 a 1.
    pub fn avance(&self, ahora: i64) -> f32 {
        1.0 - self.resta(ahora) as f32 / self.entera() as f32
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
        self.pasar(ahora);
        true
    }

    /// Arranca la otra parte desde el principio, sin esperar a que termine esta.
    pub fn pasar(&mut self, ahora: i64) {
        self.pausa = !self.pausa;
        self.resta = self.entera();
        self.termina = ahora + self.resta;
    }

    /// El que quedo guardado al cerrar Ferraria.
    pub fn retomar(self, ahora: i64) -> Self {
        if self.anda() && ahora - self.termina > VIEJO {
            return self.de_cero();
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
    fn el_descanso_se_puede_empezar_a_mano() {
        let mut p = Pomodoro::default();
        p.pasar(1);
        assert!(p.pausa && p.anda());
        assert_eq!(p.resta(1), 5 * MINUTO);
        p.pasar(1 + MINUTO);
        assert!(!p.pausa && p.anda());
        assert_eq!(p.resta(1 + MINUTO), 25 * MINUTO);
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
    fn con_otros_minutos() {
        let mut p = Pomodoro::default();
        p.poner_minutos(false, 50, 0);
        p.poner_minutos(true, 10, 0);
        assert_eq!(reloj(p.resta(0)), "50:00");
        p.alternar(1);
        // Andando, lo que ya paso sigue contando
        p.poner_minutos(false, 30, 1 + 20 * MINUTO);
        assert_eq!(p.resta(1 + 20 * MINUTO), 10 * MINUTO);
        p.poner_minutos(false, 15, 1 + 20 * MINUTO);
        assert_eq!(p.resta(1 + 20 * MINUTO), MINUTO);
        assert!(p.seguir(1 + 21 * MINUTO));
        assert_eq!(p.resta(1 + 21 * MINUTO), 10 * MINUTO);
        // Los de la otra parte no mueven la de ahora
        p.poner_minutos(false, 999, 1 + 22 * MINUTO);
        assert_eq!(p.resta(1 + 22 * MINUTO), 9 * MINUTO);
        assert_eq!(p.minutos(false), 180);
        // Reiniciar y volver mucho despues los conservan
        assert_eq!(p.de_cero().minutos(true), 10);
        assert_eq!(p.retomar(900 * MINUTO), p.de_cero());
        // Lo guardado por una version anterior
        let v: Pomodoro = toml::from_str("pausa = false\ntermina = 0\nresta = 1500000").unwrap();
        assert_eq!(v, Pomodoro::default());
    }

    #[test]
    fn el_guardado_viejo_empieza_de_cero() {
        let mut p = Pomodoro::default();
        p.alternar(1);
        assert_eq!(p.retomar(10 * MINUTO), p);
        assert_eq!(p.retomar(60 * MINUTO), Pomodoro::default());
    }
}
