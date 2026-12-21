//! Lo que Ferraria recuerda entre reinicios (CAE-21, CAE-65: el orden de la bandeja).
//! Vive en ferraria-estado.toml, al lado de ferraria.toml. No va al repo: es de cada PC.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
pub struct Estado {
    /// Orden elegido de los iconos de la bandeja (por clave); los que no estan van al final.
    #[serde(default)]
    pub orden: Vec<String>,
    /// Los iconos de la bandeja que no se muestran (CAE-116), por clave, y los que dibujan su propio menu.
    #[serde(default)]
    pub bandeja_ocultos: Vec<String>,
    #[serde(default)]
    pub bandeja_propios: Vec<String>,
    /// Hasta cuando se vieron las notificaciones (CAE-53), en la hora de Windows (100 ns desde 1601).
    #[serde(default)]
    pub avisos_vistos: i64,
    /// Las que se descartaron del historial (CAE-55), por la hora en que llegaron.
    #[serde(default)]
    pub avisos_descartados: Vec<i64>,
    #[serde(default)]
    pub no_molestar: bool,
    /// El modo juego y el pomodoro (CAE-59).
    #[serde(default)]
    pub juego: bool,
    #[serde(default)]
    pub pomodoro: Option<crate::pomodoro::Pomodoro>,
    /// En que formato copia el selector de color (CAE-59).
    #[serde(default)]
    pub color: usize,
    /// Los colores elegidos desde el lanzador (CAE-58).
    #[serde(default)]
    pub tema: Option<crate::tema::Elegido>,
    /// Cuando se apaga sola (CAE-141), en ms desde 1970.
    #[serde(default)]
    pub apagado: Option<i64>,
    #[serde(default)]
    pub lanzador: Lanzador,
    /// Como es la pantalla de inactividad (CAE-62), y cuando sale.
    #[serde(default)]
    pub inactividad: crate::inactividad::Diseno,
    /// Lo elegido en la ventana de ajustes (CAE-60), y si ya se mostro la bienvenida.
    #[serde(default)]
    pub ajustes: crate::ajustes::Guardados,
    #[serde(default)]
    pub bienvenida: bool,
    /// Si ya se ofrecieron los programas aparte (CAE-137): una sola vez.
    #[serde(default)]
    pub extras_ofrecidos: bool,
    #[serde(default)]
    pub actualizacion: crate::actualizar::Recuerdo,
    /// Como estaba la barra de tareas antes de que Ferraria la escondiera (CAE-61); None = no la escondio.
    #[serde(default)]
    pub barra_de_windows: Option<u32>,
}

/// Las apps del lanzador (CAE-58), por su identidad de Windows.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Lanzador {
    pub favoritas: Vec<String>,
    pub ocultas: Vec<String>,
    /// Cuantas veces se abrio cada una: las mas usadas van primero.
    pub veces: std::collections::BTreeMap<String, u32>,
}

fn ruta() -> PathBuf {
    crate::config::carpeta().join("ferraria-estado.toml")
}

pub fn leer() -> Estado {
    std::fs::read_to_string(ruta())
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

/// Cambia una parte y guarda, sin pisar lo que haya cambiado otro hilo.
pub fn cambiar(f: impl FnOnce(&mut Estado)) {
    static TURNO: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turno = TURNO.lock();
    let mut e = leer();
    f(&mut e);
    if let Ok(t) = toml::to_string(&e) {
        let _ = std::fs::write(ruta(), t);
    }
}
