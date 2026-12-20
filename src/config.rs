//! Configuracion (CAE-11): medidas y colores salen de ferraria.toml, no del codigo.
//!
//! Se busca el archivo al lado del ejecutable y en las carpetas de arriba (asi `cargo run` encuentra el
//! del repo). Si no esta o tiene un error, se usa la copia del repo que va adentro del programa,
//! y el problema queda anotado en ferraria.log.

use crate::widgets;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Copia del ferraria.toml del repo, metida en el ejecutable: el valor por defecto de todo.
const POR_DEFECTO: &str = include_str!("../ferraria.toml");

#[derive(Deserialize, Clone)]
pub struct Config {
    pub medidas: Medidas,
    /// En % (CAE-92).
    #[serde(default)]
    pub tamano: Tamano,
    pub colores: Colores,
    pub glazewm: GlazeWmRutas,
    /// Animaciones de los cajones (CAE-51).
    #[serde(default)]
    pub movimiento: Movimiento,
    /// Que partes muestra la barra y en que orden (CAE-50).
    #[serde(default)]
    pub barra: BarraOrden,
    #[serde(default)]
    pub clima: crate::clima::Ajustes,
    /// Isla y avisos (CAE-55).
    #[serde(default)]
    pub avisos: Avisos,
    /// Bordes sensibles y panel de volumen (CAE-56).
    #[serde(default)]
    pub bordes: Bordes,
    #[serde(default)]
    pub tablero: Tablero,
    #[serde(default)]
    pub utilidades: Utilidades,
    #[serde(default)]
    pub lanzador: Lanzador,
    #[serde(default)]
    pub windows: DeWindows,
    /// Lo que va sobre el fondo (CAE-62).
    #[serde(default)]
    pub escritorio: Escritorio,
    /// Colores Material You (CAE-49). Si falta la seccion, valen los de Stellaria.
    #[serde(default)]
    pub tema: crate::tema::Ajustes,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub struct Medidas {
    /// Grosor de la barra, en px a 96 ppp.
    pub barra: f32,
    /// Grosor del marco en los otros tres bordes.
    pub borde: f32,
    /// Radio de las esquinas interiores del marco.
    pub radio: f32,
    /// Radio de las curvas y esquinas de los cajones (CAE-51); el de Stellaria.
    #[serde(default = "radio_cajones")]
    pub cajones: f32,
    /// La barra va acostada en el borde de abajo, y no a la izquierda (CAE-130).
    #[serde(default)]
    pub abajo: bool,
}

impl Medidas {
    /// Lo que ocupa Ferraria a la izquierda: la barra o el marco.
    pub fn izquierda(&self) -> f32 {
        if self.abajo {
            self.borde
        } else {
            self.barra
        }
    }

    /// Lo que ocupa abajo.
    pub fn pie(&self) -> f32 {
        if self.abajo {
            self.barra
        } else {
            self.borde
        }
    }
}

/// El de la interfaz y el de lo que se despliega, cada uno por su lado.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct Tamano {
    pub interfaz: f32,
    pub popups: f32,
}

impl Default for Tamano {
    fn default() -> Self {
        Tamano {
            interfaz: 100.0,
            popups: 100.0,
        }
    }
}

fn radio_cajones() -> f32 {
    25.0
}

/// La barra de tareas de Windows (CAE-61) y las versiones nuevas (CAE-131).
#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct DeWindows {
    pub esconder_barra: bool,
    pub actualizar: bool,
}

impl Default for DeWindows {
    fn default() -> Self {
        DeWindows {
            esconder_barra: true,
            actualizar: true,
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Escritorio {
    /// El reloj grande abajo a la derecha.
    pub reloj: bool,
}

impl Default for Escritorio {
    fn default() -> Self {
        Escritorio { reloj: true }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Movimiento {
    /// false = los paneles aparecen y desaparecen de una, sin animarse.
    pub animaciones: bool,
}

impl Default for Movimiento {
    fn default() -> Self {
        Movimiento { animaciones: true }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct BarraOrden {
    /// De arriba hacia abajo; "|" empuja lo que sigue al pie. La parte que no esta, no se ve.
    pub orden: Vec<String>,
    /// Los iconos de estado (CAE-53), tambien de arriba hacia abajo.
    pub estado: Vec<String>,
    /// Segundos en el reloj.
    pub segundos: bool,
    /// Pasar el mouse por un icono abre su minipanel.
    pub minipaneles: bool,
    /// Dejar a la vista 4 iconos de la bandeja.
    pub plegar: bool,
}

impl Default for BarraOrden {
    fn default() -> Self {
        BarraOrden {
            orden: [
                "logo", "espacios", "tareas", "app", "|", "bandeja", "clima", "reloj", "estado",
                "apagado",
            ]
            .map(String::from)
            .to_vec(),
            estado: ["teclado", "mayus", "volumen", "bateria", "red", "avisos"]
                .map(String::from)
                .to_vec(),
            segundos: false,
            minipaneles: true,
            plegar: true,
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Avisos {
    pub isla: bool,
    /// Que la isla reemplace al cartel de Windows (CAE-118).
    pub solo_isla: bool,
    pub confirmaciones: bool,
    /// Avisar los cambios de audio, teclado y cargador.
    pub sistema: bool,
    pub bateria: bool,
    /// Que suenen las notitas al llegar, y las llamadas (CAE-110).
    pub sonido_notas: bool,
}

impl Default for Avisos {
    fn default() -> Self {
        Avisos {
            isla: true,
            solo_isla: true,
            confirmaciones: true,
            sistema: true,
            bateria: true,
            sonido_notas: true,
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Bordes {
    pub tablero: bool,
    pub volumen: bool,
    pub tareas: bool,
    pub utilidades: bool,
    pub al_cambiar_volumen: bool,
}

impl Default for Bordes {
    fn default() -> Self {
        Bordes {
            tablero: true,
            volumen: true,
            tareas: true,
            utilidades: true,
            al_cambiar_volumen: true,
        }
    }
}

/// El lanzador (CAE-58).
#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Lanzador {
    /// La tecla Win sola lo abre en vez del menu Inicio.
    pub tecla_win: bool,
    /// La franja de apps fijadas, arriba a la derecha (CAE-114).
    pub fijadas: bool,
    /// De donde salen los fondos si Wallpaper Engine no esta abierto.
    pub fondos: String,
}

impl Default for Lanzador {
    fn default() -> Self {
        Lanzador {
            tecla_win: true,
            fijadas: true,
            fondos: r"%USERPROFILE%\Pictures".into(),
        }
    }
}

/// El tablero (CAE-57).
#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Tablero {
    pub letras: bool,
    /// Que se ve en el inicio y en que orden (CAE-96).
    pub widgets: Vec<String>,
}

/// Las tarjetas del panel de utilidades (CAE-96), de arriba hacia abajo.
#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Utilidades {
    pub tarjetas: Vec<String>,
}

impl Default for Utilidades {
    fn default() -> Self {
        Utilidades {
            tarjetas: widgets::todos(widgets::UTILES.iter().map(|u| &u.0)),
        }
    }
}

impl Default for Tablero {
    fn default() -> Self {
        Tablero {
            letras: true,
            widgets: widgets::todos(widgets::DEL_TABLERO.iter()),
        }
    }
}

#[derive(Deserialize, Clone)]
pub struct Colores {
    pub superficie: String,
    pub primario: String,
    pub texto: String,
}

#[derive(Deserialize, Clone)]
pub struct GlazeWmRutas {
    pub cli: String,
    /// Puede llevar %VARIABLES% de Windows, como %USERPROFILE%.
    pub config: String,
    /// Abrir GlazeWM junto con Ferraria (CAE-70).
    #[serde(default)]
    pub abrir: bool,
    /// Los espacios de cada monitor, en el orden de monitores de GlazeWM, por su nombre.
    pub espacios: Vec<Vec<String>>,
}

/// Reemplaza las %VARIABLES% de Windows por su valor (las que no existen quedan como estan).
pub fn expandir(ruta: &str) -> String {
    let mut partes = ruta.split('%');
    let mut out = partes.next().unwrap_or_default().to_string();
    let mut dentro = true;
    for p in partes {
        match (dentro, std::env::var(p)) {
            (true, Ok(v)) => out.push_str(&v),
            (true, Err(_)) => {
                out.push('%');
                out.push_str(p);
                out.push('%');
            }
            (false, _) => out.push_str(p),
        }
        dentro = !dentro;
    }
    out
}

/// Lee la configuracion. Devuelve tambien un aviso si hubo que usar la copia interna.
pub fn cargar() -> (Config, Option<String>) {
    let Some(ruta) = buscar() else {
        return (
            interna(),
            Some("no se encontro ferraria.toml: uso la copia interna".into()),
        );
    };
    let leido = std::fs::read_to_string(&ruta)
        .map_err(|e| e.to_string())
        .and_then(|t| toml::from_str(&t).map_err(|e| e.to_string()));
    match leido {
        Ok(c) => (c, None),
        Err(e) => (
            interna(),
            Some(format!(
                "{} tiene un error ({e}): uso la copia interna",
                ruta.display()
            )),
        ),
    }
}

pub fn interna() -> Config {
    toml::from_str(POR_DEFECTO).expect("el ferraria.toml del repo tiene que ser valido")
}

/// La carpeta donde esta ferraria.toml (o la del programa, si no hay). Ahi se guarda el estado.
pub fn carpeta() -> PathBuf {
    buscar()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        })
        .unwrap_or_default()
}

/// El ferraria.toml que se usa. El instalador no lo pone: si no hay, se crea con los valores de fabrica.
pub fn archivo() -> PathBuf {
    let ruta = carpeta().join("ferraria.toml");
    if !ruta.exists() {
        let _ = std::fs::write(&ruta, POR_DEFECTO);
    }
    ruta
}

fn buscar() -> Option<PathBuf> {
    // Para probar sin tocar lo de verdad: FERRARIA_ENSAYO puede ser una carpeta con su propio ferraria.toml
    let ensayo =
        std::env::var_os("FERRARIA_ENSAYO").map(|c| PathBuf::from(c).join("ferraria.toml"));
    if let Some(t) = ensayo.filter(|t| t.is_file()) {
        return Some(t);
    }
    del_programa(&std::env::current_exe().ok()?)
}

/// La carpeta donde guarda lo suyo la Ferraria de ese programa.
pub fn carpeta_de(exe: &std::path::Path) -> PathBuf {
    let toml = del_programa(exe);
    (toml.as_deref().unwrap_or(exe).parent()).map_or_else(PathBuf::new, |d| d.to_path_buf())
}

fn del_programa(exe: &std::path::Path) -> Option<PathBuf> {
    exe.ancestors()
        .skip(1)
        .take(4)
        .map(|d| d.join("ferraria.toml"))
        .find(|p| p.is_file())
}

/// "#rrggbb" -> color de Slint. Un color mal escrito queda gris, a la vista, sin romper nada.
pub fn color(hex: &str) -> slint::Color {
    let h = hex.trim_start_matches('#');
    match (h.len(), u32::from_str_radix(h, 16)) {
        (6, Ok(v)) => slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8),
        _ => slint::Color::from_rgb_u8(128, 128, 128),
    }
}
