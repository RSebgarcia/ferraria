//! Lo que se cambia desde la ventana de ajustes (CAE-60). Arranca con lo que dice ferraria.toml; lo elegido en la
//! ventana se guarda en ferraria-estado.toml y vale mas que el archivo.
//!
//! Los si o no se leen de cualquier hilo en el momento de usarlos: asi el cambio se nota enseguida.

use crate::buzon;
use crate::config::{Config, Medidas, Tamano};
use crate::estado;
use crate::lugares::{Lugares, Panel, Sitio};
use crate::widgets::Encabezados;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Opcion {
    Animaciones,
    Isla,
    Esquina,
    Segundos,
    GlazeWm,
    Tablero,
    Volumen,
    Utilidades,
    Minipaneles,
    AlCambiarVolumen,
    Confirmaciones,
    Sistema,
    Bateria,
    Clima,
    Letras,
    TeclaWin,
    Plegar,
    BarraWindows,
    Reloj,
    SonidoNotas,
    Fijadas,
    SoloIsla,
    Actualizar,
    ClimaAlertas,
    ClimaRio,
    ClimaRayos,
}

use Opcion::*;

/// Cada una con el nombre con que se guarda, en el orden del enum.
const TODAS: [(Opcion, &str); 26] = [
    (Animaciones, "animaciones"),
    (Isla, "isla"),
    (Esquina, "esquina"),
    (Segundos, "segundos"),
    (GlazeWm, "glazewm"),
    (Tablero, "tablero"),
    (Volumen, "volumen"),
    (Utilidades, "utilidades"),
    (Minipaneles, "minipaneles"),
    (AlCambiarVolumen, "al_cambiar_volumen"),
    (Confirmaciones, "confirmaciones"),
    (Sistema, "sistema"),
    (Bateria, "bateria"),
    (Clima, "clima"),
    (Letras, "letras"),
    (TeclaWin, "tecla_win"),
    (Plegar, "plegar"),
    (BarraWindows, "barra_windows"),
    (Reloj, "reloj_escritorio"),
    (SonidoNotas, "sonido_notas"),
    (Fijadas, "fijadas"),
    (SoloIsla, "solo_isla"),
    (Actualizar, "actualizar"),
    (ClimaAlertas, "clima_alertas"),
    (ClimaRio, "clima_rio"),
    (ClimaRayos, "clima_rayos"),
];

static VALORES: [AtomicBool; TODAS.len()] = [const { AtomicBool::new(true) }; TODAS.len()];

/// Lo elegido en la ventana; lo que no esta, sale de ferraria.toml.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Guardados {
    orden: Option<Vec<String>>,
    estado: Option<Vec<String>>,
    fondos: Option<String>,
    ciudad: Option<Ciudad>,
    widgets: Option<Vec<String>>,
    utiles: Option<Vec<String>>,
    medidas: Option<Medidas>,
    tamano: Option<Tamano>,
    lugares: Option<Lugares>,
    encabezados: Option<Encabezados>,
    mails: Option<buzon::Opciones>,
    /// "en" o "es" (CAE-161)
    idioma: Option<String>,
    agenda: Option<DeAgenda>,
    busqueda: Option<Busqueda>,
    si: BTreeMap<String, bool>,
}

/// Que archivos encuentra el lanzador (CAE-185). De fabrica, los de todos los discos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Busqueda {
    pub prendida: bool,
    /// "E:\\"
    pub sin_discos: Vec<String>,
    /// Enteras, con todo lo de adentro
    pub sin_carpetas: Vec<String>,
}

impl Default for Busqueda {
    fn default() -> Self {
        Busqueda {
            prendida: true,
            sin_discos: Vec::new(),
            sin_carpetas: Vec::new(),
        }
    }
}

/// Para el clima. Sin lugar = la ciudad aproximada, por la conexion a internet.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ciudad {
    pub nombre: String,
    /// [latitud, longitud]
    pub lugar: Vec<f64>,
}

/// La agenda (CAE-162). De fabrica, como en la PC que ya la tenia: todo prendido.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeAgenda {
    pub prendida: bool,
    /// Los widgets sobre el escritorio del segundo monitor
    pub inicio: bool,
    /// Se abre con el mouse en su rincon
    pub rincon: bool,
    /// Abierto asi, queda hasta hacer clic en otro lado (CAE-173). En la PC que ya tenia la agenda se va con el mouse,
    /// como siempre; las que se crearon desde Ferraria antes de esto no lo tienen escrito, y vale que si
    #[serde(default = "queda_fijo")]
    pub fijo: bool,
    /// Los carteles a la hora de cada recordatorio
    pub avisos: bool,
    pub entreno: bool,
    /// Lo de hoy, tambien en la lista de pendientes (CAE-166). Lo prende quien lo quiera
    pub en_pendientes: bool,
    /// Que abre el boton de musica del Inicio: "spotify", "spotifast" o "aeri" (CAE-167)
    pub musica: String,
    /// La ventana de YouTube del Inicio, sin titulo ni borde (CAE-168)
    pub sin_bordes: bool,
    /// Como se ven las notas del Inicio (CAE-190): "papeles", "taco", "tarjeta" o "igual", como las otras tarjetas
    pub notas: String,
    /// Desde que hora se ofrece pasar a mañana lo que quedo; vacia, nunca
    pub cierre: String,
}

fn queda_fijo() -> bool {
    true
}

impl Default for DeAgenda {
    fn default() -> Self {
        DeAgenda {
            prendida: true,
            inicio: true,
            rincon: true,
            fijo: false,
            avisos: true,
            entreno: true,
            en_pendientes: false,
            musica: "spotify".into(),
            sin_bordes: false,
            notas: "igual".into(),
            cierre: "20:00".into(),
        }
    }
}

impl DeAgenda {
    /// Para quien la crea desde el lanzador o los ajustes: sin nada que aparezca donde no se lo pidio.
    pub fn nueva(prendida: bool) -> Self {
        DeAgenda {
            prendida,
            inicio: false,
            rincon: false,
            fijo: true,
            entreno: false,
            ..DeAgenda::default()
        }
    }
}

/// Los que no son si o no.
#[derive(Clone, Default)]
pub struct Otros {
    /// Las partes de la barra y los iconos de estado, en orden
    pub orden: Vec<String>,
    pub estado: Vec<String>,
    /// La carpeta de los fondos
    pub fondos: String,
    pub ciudad: Ciudad,
    /// Lo del tablero y lo de las utilidades (CAE-96), en orden
    pub widgets: Vec<String>,
    pub utiles: Vec<String>,
    /// De donde sale cada panel (CAE-142)
    pub lugares: Lugares,
    /// Los encabezados de los paneles (CAE-145)
    pub encabezados: Encabezados,
    /// Lo de los mails (CAE-155)
    pub mails: buzon::Opciones,
    pub agenda: DeAgenda,
    pub busqueda: Busqueda,
}

static OTROS: LazyLock<Mutex<Otros>> = LazyLock::new(Mutex::default);

fn campo(c: &mut Config, o: Opcion) -> &mut bool {
    match o {
        Animaciones => &mut c.movimiento.animaciones,
        Isla => &mut c.avisos.isla,
        SoloIsla => &mut c.avisos.solo_isla,
        Esquina => &mut c.bordes.tareas,
        Segundos => &mut c.barra.segundos,
        GlazeWm => &mut c.glazewm.abrir,
        Tablero => &mut c.bordes.tablero,
        Volumen => &mut c.bordes.volumen,
        Utilidades => &mut c.bordes.utilidades,
        Minipaneles => &mut c.barra.minipaneles,
        AlCambiarVolumen => &mut c.bordes.al_cambiar_volumen,
        Confirmaciones => &mut c.avisos.confirmaciones,
        Sistema => &mut c.avisos.sistema,
        Bateria => &mut c.avisos.bateria,
        Clima => &mut c.clima.activo,
        ClimaAlertas => &mut c.clima.alertas,
        ClimaRio => &mut c.clima.rio,
        ClimaRayos => &mut c.clima.rayos,
        Letras => &mut c.tablero.letras,
        TeclaWin => &mut c.lanzador.tecla_win,
        Plegar => &mut c.barra.plegar,
        BarraWindows => &mut c.windows.esconder_barra,
        Reloj => &mut c.escritorio.reloj,
        SonidoNotas => &mut c.avisos.sonido_notas,
        Fijadas => &mut c.lanzador.fijadas,
        Actualizar => &mut c.windows.actualizar,
    }
}

/// Le pone a la configuracion lo elegido en la ventana y lo deja listo para leer.
pub fn arrancar(c: &mut Config) {
    let guardados = estado::leer().ajustes;
    let mut lugares = guardados.lugares.unwrap_or_default();
    let encabezados = guardados.encabezados.clone().unwrap_or_default();
    let mails = guardados.mails.clone().unwrap_or_default();
    let busqueda = guardados.busqueda.clone().unwrap_or_default();
    let agenda = (guardados.agenda.clone()).unwrap_or_else(|| DeAgenda::nueva(false));
    mezclar(c, guardados);
    // El borde de la barra tambien se puede cambiar en el archivo
    lugares.con_barra(c.medidas.lado, c.medidas.lado);
    for (o, _) in TODAS {
        VALORES[o as usize].store(*campo(c, o), Ordering::Relaxed);
    }
    cargar(c);
    con(|o| {
        (o.lugares, o.encabezados, o.mails) = (lugares, encabezados, mails);
        (o.agenda, o.busqueda) = (agenda, busqueda);
    });
}

/// La primera vez con esta version se decide como queda: donde ya habia una agenda (estaba toda en castellano) sigue
/// todo igual, y Ferraria pasa a ese idioma si nadie eligio otro. En las demas queda apagada, aunque despues aparezca
/// el archivo porque lo escribio Claude.
pub fn la_agenda_de_antes(hay: bool) {
    let g = estado::leer().ajustes;
    if g.agenda.is_some() {
        return;
    }
    let v = if hay {
        DeAgenda::default()
    } else {
        DeAgenda::nueva(false)
    };
    con(|o| o.agenda = v.clone());
    estado::cambiar(|e| {
        e.ajustes.agenda = Some(v);
        if hay {
            e.ajustes.idioma.get_or_insert_with(|| "es".into());
        }
    });
}

pub fn agenda() -> DeAgenda {
    con(|o| o.agenda.clone())
}

pub fn cambiar_agenda(f: impl FnOnce(&mut DeAgenda)) {
    let v = con(|o| {
        f(&mut o.agenda);
        o.agenda.clone()
    });
    estado::cambiar(|e| e.ajustes.agenda = Some(v));
}

/// Sin guardarlo, para las pruebas.
#[cfg(test)]
pub fn agenda_de_prueba(f: impl FnOnce(&mut DeAgenda)) {
    con(|o| f(&mut o.agenda));
}

/// Lo que no son llaves, tal como esta en la configuracion.
pub fn cargar(c: &Config) {
    con(|g| {
        *g = Otros {
            orden: c.barra.orden.clone(),
            estado: c.barra.estado.clone(),
            fondos: c.lanzador.fondos.clone(),
            ciudad: Ciudad {
                nombre: c.clima.ciudad.clone(),
                lugar: c.clima.lugar.clone(),
            },
            widgets: c.tablero.widgets.clone(),
            utiles: c.utilidades.tarjetas.clone(),
            lugares: Lugares::default(),
            encabezados: Encabezados::default(),
            mails: buzon::Opciones::default(),
            agenda: DeAgenda::default(),
            busqueda: Busqueda::default(),
        }
    });
}

fn mezclar(c: &mut Config, g: Guardados) {
    for (o, nombre) in TODAS {
        if let Some(v) = g.si.get(nombre) {
            *campo(c, o) = *v;
        }
    }
    if let Some(v) = g.orden {
        c.barra.orden = v;
    }
    if let Some(v) = g.estado {
        c.barra.estado = v;
    }
    if let Some(v) = g.fondos {
        c.lanzador.fondos = v;
    }
    if let Some(v) = g.ciudad {
        (c.clima.ciudad, c.clima.lugar) = (v.nombre, v.lugar);
    }
    if let Some(v) = g.widgets {
        c.tablero.widgets = v;
    }
    if let Some(v) = g.utiles {
        c.utilidades.tarjetas = v;
    }
    if let Some(v) = g.medidas {
        c.medidas = v;
    }
    if let Some(v) = g.tamano {
        c.tamano = v;
    }
}

pub fn si(o: Opcion) -> bool {
    VALORES[o as usize].load(Ordering::Relaxed)
}

pub fn poner(o: Opcion, v: bool) {
    VALORES[o as usize].store(v, Ordering::Relaxed);
    let nombre = TODAS[o as usize].1;
    estado::cambiar(|e| {
        e.ajustes.si.insert(nombre.into(), v);
    });
}

pub fn por_nombre(n: &str) -> Option<Opcion> {
    TODAS.iter().find(|t| t.1 == n).map(|t| t.0)
}

fn con<T>(f: impl FnOnce(&mut Otros) -> T) -> T {
    f(&mut OTROS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn otros() -> Otros {
    con(|o| o.clone())
}

pub fn en_barra(parte: &str) -> bool {
    con(|o| o.orden.iter().any(|p| p == parte))
}

pub fn poner_orden(v: Vec<String>) {
    con(|o| o.orden = v.clone());
    estado::cambiar(|e| e.ajustes.orden = Some(v));
}

pub fn poner_estado(v: Vec<String>) {
    con(|o| o.estado = v.clone());
    estado::cambiar(|e| e.ajustes.estado = Some(v));
}

pub fn poner_fondos(v: String) {
    con(|o| o.fondos = v.clone());
    estado::cambiar(|e| e.ajustes.fondos = Some(v));
}

pub fn poner_ciudad(v: Ciudad) {
    con(|o| o.ciudad = v.clone());
    estado::cambiar(|e| e.ajustes.ciudad = Some(v));
}

pub fn en_tablero(widget: &str) -> bool {
    con(|o| o.widgets.iter().any(|w| w == widget))
}

pub fn en_utiles(tarjeta: &str) -> bool {
    con(|o| o.utiles.iter().any(|t| t == tarjeta))
}

pub fn poner_widgets(v: Vec<String>) {
    con(|o| o.widgets = v.clone());
    estado::cambiar(|e| e.ajustes.widgets = Some(v));
}

pub fn poner_utiles(v: Vec<String>) {
    con(|o| o.utiles = v.clone());
    estado::cambiar(|e| e.ajustes.utiles = Some(v));
}

/// De donde sale ese panel ahora.
pub fn sitio(p: Panel) -> Sitio {
    con(|o| o.lugares.de(p))
}

pub fn poner_lugares(v: Lugares) {
    con(|o| o.lugares = v);
    estado::cambiar(|e| e.ajustes.lugares = Some(v));
}

pub fn encabezados() -> Encabezados {
    con(|o| o.encabezados.clone())
}

pub fn cambiar_encabezados(f: impl FnOnce(&mut Encabezados)) {
    let v = con(|o| {
        f(&mut o.encabezados);
        o.encabezados.clone()
    });
    estado::cambiar(|e| e.ajustes.encabezados = Some(v));
}

pub fn mails() -> buzon::Opciones {
    con(|o| o.mails.clone())
}

pub fn busqueda() -> Busqueda {
    con(|o| o.busqueda.clone())
}

pub fn cambiar_busqueda(f: impl FnOnce(&mut Busqueda)) {
    let v = con(|o| {
        f(&mut o.busqueda);
        o.busqueda.clone()
    });
    estado::cambiar(|e| e.ajustes.busqueda = Some(v));
}

/// Mira algo de lo de los mails sin copiarlo todo.
pub fn de_mails<T>(f: impl FnOnce(&buzon::Opciones) -> T) -> T {
    con(|o| f(&o.mails))
}

pub fn cambiar_mails(f: impl FnOnce(&mut buzon::Opciones)) {
    let v = con(|o| {
        f(&mut o.mails);
        o.mails.clone()
    });
    estado::cambiar(|e| e.ajustes.mails = Some(v));
}

/// El elegido, que vale al volver a abrir Ferraria (CAE-161). El que se ve ahora es `idioma::actual`.
pub fn idioma() -> &'static str {
    crate::idioma::de_los_que_hay(&estado::leer().ajustes.idioma.unwrap_or_default())
}

pub fn poner_idioma(v: &str) {
    estado::cambiar(|e| e.ajustes.idioma = Some(v.into()));
}

/// Valen al volver a abrir Ferraria.
pub fn poner_medidas(v: Medidas) {
    estado::cambiar(|e| e.ajustes.medidas = Some(v));
}

pub fn poner_tamano(v: Tamano) {
    estado::cambiar(|e| e.ajustes.tamano = Some(v));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_elegido_vale_mas_que_el_archivo() {
        let mut c = crate::config::interna();
        let g: Guardados = toml::from_str(
            "orden = ['reloj']\n[si]\nletras = false\nno_existe = true\n[medidas]\nbarra = 60\nborde = 4\nradio = 12",
        )
        .unwrap();
        mezclar(&mut c, g);
        assert_eq!(c.barra.orden, ["reloj"]);
        assert_eq!((c.medidas.barra, c.medidas.cajones), (60.0, 25.0));
        assert!(!c.tablero.letras);
        // Lo que no se toco queda como en el archivo
        assert!(c.avisos.isla && !c.barra.estado.is_empty());
    }

    #[test]
    fn el_orden_de_la_lista_es_el_del_enum() {
        for (i, (o, nombre)) in TODAS.into_iter().enumerate() {
            assert_eq!(o as usize, i);
            assert_eq!(por_nombre(nombre), Some(o));
        }
    }

    #[test]
    fn el_panel_queda_fijo_salvo_en_la_de_antes() {
        let vieja: DeAgenda = serde_json::from_str(r#"{"prendida":true,"rincon":true}"#).unwrap();
        assert!(vieja.fijo && DeAgenda::nueva(true).fijo);
        assert!(!DeAgenda::default().fijo);
        assert!(!vieja.sin_bordes && !DeAgenda::nueva(true).sin_bordes);
        assert!(!vieja.en_pendientes && !DeAgenda::nueva(true).en_pendientes);
    }
}
