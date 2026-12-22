//! El estado del sistema para la barra (CAE-53): hora, teclado, Bloq Mayus, sonido, Bluetooth, bateria,
//! red y notificaciones. Un solo hilo lee todo, y solo lo que la barra muestra; avisa cuando algo cambio.
//! El volumen no se consulta a cada rato: Windows avisa cada cambio.

use crate::ajustes::{si, Opcion};
use crate::avisos;
use crate::red::{self, Tipo as Conexion};
use crate::sonido::{self, Nivel, Sonido};
use crate::teclado;
use crate::ui_avisos::{avisar, Tipo};
use crate::ui_notas;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Power::{
    GetSystemPowerStatus, SetSuspendState, SYSTEM_POWER_STATUS,
};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// El color de un icono: como los de Stellaria.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tono {
    Normal,
    /// Silenciado o bateria baja
    Alerta,
    /// Cargando
    Primario,
    Suave,
}

/// Un icono del grupo de estado.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub clave: String,
    pub visible: bool,
    /// De Material Symbols; vacio = solo texto
    pub icono: &'static str,
    pub texto: String,
    pub tono: Tono,
    pub contador: usize,
    /// El texto que aparece al pasar el mouse
    pub ayuda: String,
}

#[derive(Clone, PartialEq, Default)]
pub struct Vista {
    pub horas: String,
    pub minutos: String,
    /// Vacio si no se muestran
    pub segundos: String,
    pub fecha: String,
    pub items: Vec<Item>,
    pub niveles: Niveles,
    /// Lo que se esta mirando en un minipanel (CAE-54), y en que monitor
    pub detalle: Option<(usize, Detalle)>,
}

/// Los niveles de sonido, para el panel de volumen (CAE-56).
#[derive(Clone, PartialEq, Default)]
pub struct Niveles {
    /// Id de la salida, volumen y si esta silenciada
    pub salida: Option<(String, i32, bool)>,
    /// Nivel del microfono y si esta silenciado
    pub entrada: Option<(i32, bool)>,
}

/// Que se mira en un minipanel.
#[derive(Clone, Copy)]
pub enum Mirada {
    Sonido,
    Red,
    Teclado,
}

#[derive(Clone, PartialEq)]
pub enum Detalle {
    Sonido(sonido::Detalle),
    Red(red::Detalle),
    Teclado(Vec<teclado::Distribucion>),
}

pub enum Orden {
    /// Windows aviso que cambio el volumen: volver a leerlo
    Volumen,
    /// Cambio la salida o la entrada predeterminada
    Aparatos,
    SilenciarSalida,
    SilenciarMicrofono,
    /// Sumarle al volumen (puede ser negativo), en puntos de 0 a 100
    Subir(i32),
    /// Poner el volumen en ese punto, de 0 a 100
    Poner(i32),
    PonerMicrofono(i32),
    /// Lo mismo con un programa, por la ruta de su .exe
    PonerApp(String, i32),
    SilenciarApp(String),
    /// Usar esa salida o entrada, por su id
    Elegir(String),
    /// Se abrio un minipanel en ese monitor; None = se cerro
    Mirar(Option<(usize, Mirada)>),
    /// Cambiaron las notificaciones o No molestar: mirar ya
    Avisos,
    /// Otros iconos de estado, en orden (CAE-60)
    Partes(Vec<String>),
}

/// Arranca el hilo. `partes` son los iconos de estado que se muestran, en orden.
pub fn arrancar(mut partes: Vec<String>, pintar: impl Fn(Vista) + Send + 'static) -> Sender<Orden> {
    let (tx, rx) = channel();
    let para_sonido = tx.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut sonido = Some(Sonido::nuevo(para_sonido));
        let mut vista = Vista::default();
        let mut layout = 0;
        let mut mirando: Option<(usize, Mirada)> = None;
        let mut medidor = red::Medidor::default();
        let (mut red, mut bateria, mut bluetooth) =
            (item("red", "\u{e1da}", "Offline".into()), None, None);
        // Al arrancar se acomoda todo de a poco: hasta los 5 segundos no se avisa nada
        let inicio = Instant::now();
        let mut antes = Vigilado::default();
        let mut cada = [None::<Instant>; 4];
        // true si ya paso ese tiempo desde la ultima vez (o es la primera)
        let mut toca = |i: usize, s: u64| {
            let si = cada[i].is_none_or(|t| t.elapsed() >= Duration::from_secs(s));
            if si {
                cada[i] = Some(Instant::now());
            }
            si
        };
        loop {
            let tiene = |p: &str| partes.iter().any(|x| x == p);
            if tiene("red") && toca(0, 5) {
                red = leer_red();
            }
            if tiene("bateria") && toca(1, 10) {
                bateria = leer_bateria();
            }
            if tiene("bluetooth") && toca(2, 15) {
                bluetooth = leer_bluetooth();
            }
            // En una reunion o libre, para la otra PC de la casa (CAE-99)
            if ui_notas::emparejado() && toca(3, 2) {
                if let Some(m) = sonido.as_ref().and_then(|s| s.microfono_en_uso()) {
                    ui_notas::microfono(m);
                }
                ui_notas::inactividad();
            }
            // Las consolas no informan su distribucion: queda la ultima conocida
            if let Some(l) = teclado::actual() {
                layout = l;
            }
            let vigilado = Vigilado {
                salida: sonido.as_ref().and_then(|s| s.cual(true)),
                entrada: sonido.as_ref().and_then(|s| s.cual(false)),
                layout,
                mayus: prendida(VK_CAPITAL),
                numeros: prendida(VK_NUMLOCK),
                bateria: carga(),
            };
            if vigilado != antes {
                if inicio.elapsed() > Duration::from_secs(5) {
                    for (i, t, m, tipo) in
                        cambios(&antes, &vigilado, si(Opcion::Sistema), si(Opcion::Bateria))
                    {
                        avisar(i, &t, &m, tipo);
                    }
                }
                antes = vigilado;
            }
            let t = ahora();
            let sobre = crate::ui_mails::sobre();
            let nueva = Vista {
                horas: format!("{:02}", t.wHour),
                minutos: format!("{:02}", t.wMinute),
                segundos: if si(Opcion::Segundos) {
                    format!("{:02}", t.wSecond)
                } else {
                    String::new()
                },
                fecha: fecha(&t),
                items: con_sobre(
                    partes
                        .iter()
                        .filter_map(|p| {
                            Some(match p.as_str() {
                                "teclado" => item_teclado(&teclado::idioma(layout)),
                                "mayus" => Item {
                                    visible: antes.mayus,
                                    ..item("mayus", "\u{f7de}", "Caps Lock is on".into())
                                },
                                "microfono" => microfono(sonido.as_ref()?.leer(false)),
                                "volumen" => volumen(sonido.as_ref()?.leer(true)),
                                "bluetooth" => bluetooth.clone().unwrap_or_else(|| falta(p)),
                                "bateria" => bateria.clone().unwrap_or_else(|| falta(p)),
                                "red" => red.clone(),
                                "avisos" => campana(avisos::cuenta(), avisos::no_molestar()),
                                _ => return None,
                            })
                        })
                        .chain([la_otra_pc(ui_notas::otra())])
                        .collect(),
                    sobre,
                ),
                niveles: Niveles {
                    salida: sonido.as_ref().and_then(|s| {
                        let (_, v, mudo) = s.leer(true)?;
                        Some((s.cual(true)?.0, v, mudo))
                    }),
                    entrada: sonido
                        .as_ref()
                        .and_then(|s| s.leer(false))
                        .map(|(_, v, mudo)| (v, mudo)),
                },
                detalle: mirando.and_then(|(i, m)| {
                    let d = match m {
                        Mirada::Sonido => Detalle::Sonido(sonido.as_mut()?.detalle()),
                        Mirada::Red => Detalle::Red(medidor.detalle()),
                        Mirada::Teclado => Detalle::Teclado(teclado::lista(layout)),
                    };
                    Some((i, d))
                }),
            };
            if nueva != vista {
                vista = nueva.clone();
                pintar(nueva);
            }
            let mut orden = match rx.recv_timeout(Duration::from_millis(300)) {
                Ok(o) => Some(o),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // Todas las que haya juntas: al arrastrar un deslizador llegan muchas
            while let Some(o) = orden {
                match o {
                    // Con volver a mirar alcanza
                    Orden::Avisos => {}
                    Orden::Partes(v) => partes = v,
                    Orden::Mirar(m) => {
                        mirando = m;
                        medidor.soltar();
                        // Que se avise aunque sea igual a lo de la ultima vez
                        vista.detalle = None;
                    }
                    o => {
                        if let Some(s) = &mut sonido {
                            s.hacer(o);
                        }
                    }
                }
                orden = rx.try_recv().ok();
            }
        }
    });
    tx
}

fn item(clave: &str, icono: &'static str, ayuda: String) -> Item {
    Item {
        clave: clave.into(),
        visible: true,
        icono,
        texto: String::new(),
        tono: Tono::Normal,
        contador: 0,
        ayuda,
    }
}

/// Un icono de algo que esta PC no tiene: no se ve, pero guarda su lugar.
fn falta(clave: &str) -> Item {
    Item {
        visible: false,
        ..item(clave, "", String::new())
    }
}

// --- Hora y teclado ---

fn ahora() -> SYSTEMTIME {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    }
}

fn fecha(t: &SYSTEMTIME) -> String {
    const DIAS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    const MESES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!(
        "{}, {} {}, {}",
        DIAS[t.wDayOfWeek as usize % 7],
        MESES[(t.wMonth as usize + 11) % 12],
        t.wDay,
        t.wYear
    )
}

fn item_teclado(layout: &str) -> Item {
    // La region, como Stellaria; si es un numero (es-419, Latinoamerica), el idioma
    let corto = layout
        .rsplit('-')
        .find(|p| p.chars().all(char::is_alphabetic))
        .unwrap_or_default()
        .to_uppercase();
    Item {
        texto: if corto.is_empty() {
            "--".into()
        } else {
            corto.chars().take(2).collect()
        },
        tono: Tono::Suave,
        ..item("teclado", "", format!("Keyboard layout: {layout}"))
    }
}

// --- Sonido ---

fn nivel(n: &Nivel) -> String {
    if n.2 {
        format!("{}: muted", n.0)
    } else {
        format!("{}: {} %", n.0, n.1)
    }
}

pub fn icono_volumen(volumen: i32, mudo: bool) -> &'static str {
    match volumen {
        _ if mudo => "\u{e04f}", // volume_off
        0 => "\u{e04f}",
        1..34 => "\u{e04e}",  // volume_mute
        34..67 => "\u{e04d}", // volume_down
        _ => "\u{e050}",      // volume_up
    }
}

fn volumen(n: Option<Nivel>) -> Item {
    let Some(n) = n else {
        return item("volumen", "\u{e04f}", "No audio output".into());
    };
    let icono = icono_volumen(n.1, n.2);
    Item {
        tono: if n.2 { Tono::Alerta } else { Tono::Normal },
        ..item("volumen", icono, nivel(&n))
    }
}

/// Quien usa la otra PC de la casa (CAE-99). Sin otra PC, o apagada, no se ve.
fn la_otra_pc(otra: Option<(String, bool)>) -> Item {
    match otra {
        None => Item {
            visible: false,
            ..item("persona", "\u{e7fd}", String::new())
        },
        Some((n, false)) => item("persona", "\u{e7fd}", format!("{n} is free to talk")),
        Some((n, true)) => Item {
            tono: Tono::Alerta,
            ..item("persona", "\u{e311}", format!("{n} is in a meeting"))
        },
    }
}

fn microfono(n: Option<Nivel>) -> Item {
    match n {
        None => falta("microfono"),
        Some(n) if n.2 => Item {
            tono: Tono::Alerta,
            ..item("microfono", "\u{e02b}", nivel(&n))
        },
        Some(n) => item("microfono", "\u{e029}", nivel(&n)),
    }
}

// --- Red, Bluetooth y bateria ---

fn leer_red() -> Item {
    match red::leer() {
        None => item("red", "\u{e1da}", "Offline".into()),
        Some((Conexion::Vpn, _)) => item("red", "\u{e62f}", "VPN connected".into()),
        Some((Conexion::Cable, _)) => item("red", "\u{eb2f}", "Ethernet connected".into()),
        Some((Conexion::Wifi(b), n)) => item("red", wifi(b), format!("Wi-Fi: {n}")),
    }
}

/// Windows da de 0 a 5 barras; Stellaria muestra el icono lleno desde el 80 %.
fn wifi(barras: u8) -> &'static str {
    match barras {
        0 => "\u{f0b0}",
        1 => "\u{ebe4}",
        2 => "\u{ebd6}",
        3 => "\u{ebe1}",
        _ => "\u{f065}",
    }
}

fn leer_bluetooth() -> Option<Item> {
    let radios = Radio::GetRadiosAsync().ok()?.join().ok()?;
    let r = radios
        .into_iter()
        .find(|r| r.Kind() == Ok(RadioKind::Bluetooth))?;
    Some(if r.State() == Ok(RadioState::On) {
        item("bluetooth", "\u{e1a7}", "Bluetooth: on".into())
    } else {
        Item {
            tono: Tono::Suave,
            ..item("bluetooth", "\u{e1a9}", "Bluetooth: off".into())
        }
    })
}

fn estado_de_bateria() -> Option<SYSTEM_POWER_STATUS> {
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // 128 = no hay bateria; 255 = no se sabe
    if unsafe { GetSystemPowerStatus(&mut s) } == 0
        || s.BatteryFlag & 128 != 0
        || s.BatteryLifePercent > 100
    {
        return None;
    }
    Some(s)
}

/// El porcentaje y si esta enchufada.
fn carga() -> Option<(usize, bool)> {
    estado_de_bateria().map(|s| (s.BatteryLifePercent as usize, s.ACLineStatus == 1))
}

pub fn leer_bateria() -> Option<Item> {
    let s = estado_de_bateria()?;
    Some(bateria(
        s.BatteryLifePercent as usize,
        s.BatteryFlag & 8 != 0,
        (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime / 60),
    ))
}

fn bateria(por: usize, cargando: bool, minutos: Option<u32>) -> Item {
    let icono = if cargando {
        match por {
            0..=20 => "\u{f0a2}",
            21..=30 => "\u{f0a3}",
            31..=50 => "\u{f0a4}",
            51..=60 => "\u{f0a5}",
            61..=80 => "\u{f0a6}",
            81..=90 => "\u{f0a7}",
            _ => "\u{e1a3}",
        }
    } else {
        match por {
            95.. => "\u{e1a4}",
            0..=10 => "\u{e19c}", // battery_alert
            _ => [
                "\u{ebdc}", "\u{ebd9}", "\u{ebe0}", "\u{ebdd}", "\u{ebe2}", "\u{ebd4}", "\u{ebd2}",
            ][por * 7 / 100],
        }
    };
    let resto = match minutos {
        _ if cargando => "charging".into(),
        _ if por == 100 => "charged".into(),
        Some(m) if m >= 60 => format!("{} h {:02} min left", m / 60, m % 60),
        Some(m) => format!("{m} min left"),
        None => "on battery".into(),
    };
    Item {
        texto: por.to_string(),
        tono: match () {
            _ if cargando => Tono::Primario,
            _ if por <= 15 => Tono::Alerta,
            _ => Tono::Normal,
        },
        ..item("bateria", icono, format!("Battery: {por} %, {resto}"))
    }
}

// --- Notificaciones ---

/// El sobre de los mails (CAE-155): va despues del teclado, antes que los demas.
fn con_sobre(mut v: Vec<Item>, sobre: Option<(usize, bool)>) -> Vec<Item> {
    let Some((nuevos, afuera)) = sobre else {
        return v;
    };
    let ayuda = match nuevos {
        0 => "Mail".to_string(),
        n => format!("Mail ({n} unread)"),
    };
    let sobre = Item {
        contador: nuevos,
        tono: match () {
            _ if afuera => Tono::Alerta,
            _ if nuevos == 0 => Tono::Suave,
            _ => Tono::Normal,
        },
        ..item("correo", "\u{e158}", ayuda)
    };
    let lugar = (v.iter()).position(|i| !["teclado", "mayus"].contains(&i.clave.as_str()));
    v.insert(lugar.unwrap_or(v.len()), sobre);
    v
}

/// La campana, como en Stellaria. Lo que dicen las notificaciones esta en `avisos`.
fn campana((nuevas, todas): (usize, usize), callada: bool) -> Item {
    let icono = match () {
        _ if callada => "\u{e7f8}",    // notifications_paused
        _ if nuevas > 0 => "\u{f4fe}", // notifications_unread
        _ => "\u{e7f4}",
    };
    let mut ayuda = match nuevas {
        0 => "Notifications".to_string(),
        n => format!("Notifications ({n} unread)"),
    };
    if callada {
        ayuda += " · Do not disturb";
    }
    Item {
        contador: nuevas,
        tono: if callada || todas == 0 {
            Tono::Suave
        } else {
            Tono::Normal
        },
        ..item("avisos", icono, ayuda)
    }
}

// --- Avisos de cambios (CAE-55) ---

/// Lo que se vigila para avisar cuando cambia.
#[derive(Clone, PartialEq, Default)]
struct Vigilado {
    /// Id y nombre
    salida: Option<(String, String)>,
    entrada: Option<(String, String)>,
    layout: isize,
    mayus: bool,
    numeros: bool,
    /// Porcentaje y si esta enchufada
    bateria: Option<(usize, bool)>,
}

/// Icono, titulo, detalle y tipo.
type Dicho = (&'static str, String, String, Tipo);

/// Que hay para avisar entre una lectura y la siguiente.
fn cambios(a: &Vigilado, b: &Vigilado, sistema: bool, bateria: bool) -> Vec<Dicho> {
    let mut v: Vec<Dicho> = Vec::new();
    if sistema {
        let mut dice = |i, t: &str, m: &str| v.push((i, t.to_string(), m.to_string(), Tipo::Comun));
        // Solo si habia uno y hay otro: desenchufar el unico no es un cambio
        let otro = |a: &Option<(String, String)>, b: &Option<(String, String)>| match (a, b) {
            (Some(a), Some(b)) if a.0 != b.0 => Some(b.1.clone()),
            _ => None,
        };
        if let Some(n) = otro(&a.salida, &b.salida) {
            dice("\u{e32d}", "Audio output", &n);
        }
        if let Some(n) = otro(&a.entrada, &b.entrada) {
            dice("\u{e029}", "Audio input", &n);
        }
        if a.layout != b.layout && a.layout != 0 {
            let n = teclado::nombre_completo(b.layout);
            dice("\u{e312}", "Keyboard layout", &n);
        }
        if a.mayus != b.mayus {
            let t = ["Caps Lock off", "Caps Lock on"][b.mayus as usize];
            dice("\u{e318}", t, "");
        }
        if a.numeros != b.numeros {
            let t = ["Num Lock off", "Num Lock on"][b.numeros as usize];
            dice("\u{e0bc}", t, "");
        }
        if let (Some((_, antes)), Some((por, ahora))) = (a.bateria, b.bateria) {
            if antes != ahora {
                let (i, t) = if ahora {
                    ("\u{e63c}", "Charger plugged in")
                } else {
                    ("\u{e646}", "Charger unplugged")
                };
                dice(i, t, &format!("{por} %"));
            }
        }
    }
    if let (true, Some((antes, _)), Some((por, false))) = (bateria, a.bateria, b.bateria) {
        // El mas bajo que se haya cruzado
        if let Some(n) = [5, 10, 20].into_iter().find(|&n| antes > n && por <= n) {
            let (t, tipo) = if n == 5 {
                ("Very low battery", Tipo::Urgente)
            } else {
                ("Low battery", Tipo::Alerta)
            };
            let m = format!("Only {por} % left, plug in the charger");
            v.push(("\u{e19c}", t.to_string(), m, tipo));
        }
    }
    v
}

fn prendida(tecla: u16) -> bool {
    unsafe { GetKeyState(tecla as i32) & 1 != 0 }
}

// --- Abrir cosas de Windows ---

/// Abre una pagina de Windows, como "ms-settings:sound".
pub fn abrir(uri: &str) {
    let uri: Vec<u16> = uri.encode_utf16().chain([0]).collect();
    std::thread::spawn(move || unsafe {
        let nada = std::ptr::null();
        ShellExecuteW(
            std::ptr::null_mut(),
            nada,
            uri.as_ptr(),
            nada,
            nada,
            SW_SHOWNORMAL,
        );
    });
}

/// Abre un programa con esos parametros (CAE-127).
pub fn abrir_con(programa: &str, parametros: &str) {
    let a = |t: &str| -> Vec<u16> { t.encode_utf16().chain([0]).collect() };
    let (programa, parametros) = (a(programa), a(parametros));
    std::thread::spawn(move || unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            programa.as_ptr(),
            parametros.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    });
}

/// Abre la carpeta de ese archivo con el archivo elegido (CAE-95).
pub fn mostrar_en_su_carpeta(ruta: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{ruta}\""))
        .spawn();
}

/// Lo que se elige en el menu de sesion (CAE-56).
#[derive(Clone, Copy, Debug)]
pub enum Energia {
    Bloquear,
    Suspender,
    CerrarSesion,
    Reiniciar,
    Apagar,
}

/// Lo hace ya, sin preguntar, como Stellaria. Los programas con algo sin guardar lo pueden frenar.
pub fn energia(e: Energia) {
    // Para probar el menu sin apagar la maquina
    if std::env::var_os("FERRARIA_ENSAYO").is_some() {
        let que = format!("{e:?}");
        return avisar("\u{e88e}", "Dry run", &que, Tipo::Urgente);
    }
    let apagar = |args: &[&str]| {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("shutdown.exe")
            .args(args)
            .creation_flags(0x0800_0000) // sin consola
            .spawn();
    };
    match e {
        Energia::Bloquear => {
            unsafe { LockWorkStation() };
        }
        // No vuelve hasta que la maquina despierta
        Energia::Suspender => {
            std::thread::spawn(|| unsafe { SetSuspendState(0, 0, 0) });
        }
        Energia::CerrarSesion => apagar(&["/l"]),
        Energia::Reiniciar => apagar(&["/r", "/t", "0"]),
        // Con el inicio rapido, igual que el menu Inicio
        Energia::Apagar => apagar(&["/s", "/hybrid", "/t", "0"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumen_cambia_de_icono_como_en_stellaria() {
        let v = |n, mudo| volumen(Some(("Out".into(), n, mudo)));
        assert_eq!(v(0, false).icono, "\u{e04f}");
        assert_eq!(v(33, false).icono, "\u{e04e}");
        assert_eq!(v(34, false).icono, "\u{e04d}");
        assert_eq!(v(67, false).icono, "\u{e050}");
        assert_eq!(
            (v(80, true).icono, v(80, true).tono),
            ("\u{e04f}", Tono::Alerta)
        );
    }

    #[test]
    fn bateria_baja_cargando_y_llena() {
        assert_eq!(bateria(15, false, None).tono, Tono::Alerta);
        assert_eq!(bateria(10, false, None).icono, "\u{e19c}");
        assert_eq!(bateria(16, false, None).tono, Tono::Normal);
        assert_eq!(bateria(94, false, None).icono, "\u{ebd2}");
        assert_eq!(bateria(100, false, None).icono, "\u{e1a4}");
        assert_eq!(bateria(15, true, None).tono, Tono::Primario);
        assert!(bateria(50, false, Some(125))
            .ayuda
            .ends_with("2 h 05 min left"));
    }

    #[test]
    fn campana_callada_y_sin_ver() {
        assert_eq!(campana((2, 3), false).icono, "\u{f4fe}");
        assert_eq!(campana((2, 3), true).icono, "\u{e7f8}");
        assert_eq!(campana((2, 3), true).contador, 2);
        assert_eq!(campana((0, 3), false).ayuda, "Notifications");
    }

    #[test]
    fn avisa_bateria_y_cargador() {
        let con = |p, e| Vigilado {
            bateria: Some((p, e)),
            ..Default::default()
        };
        let dice = |a, b| -> Vec<String> {
            let v = cambios(&a, &b, true, true);
            v.into_iter().map(|d| d.1).collect()
        };
        assert_eq!(dice(con(21, false), con(20, false)), ["Low battery"]);
        assert!(dice(con(20, false), con(19, false)).is_empty());
        assert_eq!(dice(con(6, false), con(5, false)), ["Very low battery"]);
        assert!(dice(con(21, true), con(20, true)).is_empty());
        assert_eq!(dice(con(50, false), con(50, true)), ["Charger plugged in"]);
        assert!(dice(Vigilado::default(), con(4, false)).is_empty());
    }

    #[test]
    fn avisa_el_cambio_de_salida() {
        let con = |s: &str| Vigilado {
            salida: Some((s.into(), format!("Parlante {s}"))),
            ..Default::default()
        };
        let v = cambios(&con("a"), &con("b"), true, true);
        assert_eq!((v.len(), v[0].2.as_str()), (1, "Parlante b"));
        assert!(cambios(&Vigilado::default(), &con("b"), true, true).is_empty());
    }

    #[test]
    fn teclado_en_dos_letras() {
        assert_eq!(item_teclado("es-AR").texto, "AR");
        assert_eq!(item_teclado("es-419").texto, "ES");
        assert_eq!(item_teclado("").texto, "--");
    }
}
