//! El estado del sistema para la barra (CAE-53): hora, teclado, Bloq Mayus, sonido, Bluetooth, bateria,
//! red y notificaciones. Un solo hilo lee todo, y solo lo que la barra muestra; avisa cuando algo cambio.
//! El volumen no se consulta a cada rato: Windows avisa cada cambio.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::{implement, GUID, PCWSTR};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, eMultimedia, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
    STGM_READ,
};
use windows::Win32::UI::Shell::{IShellDispatch, Shell};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::NotificationKinds;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::LCIDToLocaleName;
use windows_sys::Win32::NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, MIB_IF_ROW2};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, GetKeyboardLayout, VK_CAPITAL};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_SHOWNORMAL,
};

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
    /// Las notificaciones de hasta ahora ya se vieron
    AvisosVistos,
}

/// Arranca el hilo. `partes` son los iconos de estado que se muestran, en orden.
pub fn arrancar(
    partes: Vec<String>,
    segundos: bool,
    pintar: impl Fn(Vista) + Send + 'static,
) -> Sender<Orden> {
    let (tx, rx) = channel();
    let avisos = tx.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let tiene = |p: &str| partes.iter().any(|x| x == p);
        let mut sonido = (tiene("volumen") || tiene("microfono")).then(|| Sonido::nuevo(avisos));
        let mut vista = Vista::default();
        let mut layout = String::new();
        let (mut red, mut bateria, mut bluetooth, mut sin_ver) = (
            item("red", "\u{e1da}", "Offline".into()),
            None,
            None,
            item("avisos", "\u{e7f4}", "Notifications".into()),
        );
        let mut vistos = crate::estado::leer().avisos_vistos;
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
            if tiene("red") && toca(0, 5) {
                red = leer_red();
            }
            if tiene("bateria") && toca(1, 10) {
                bateria = leer_bateria();
            }
            if tiene("bluetooth") && toca(2, 15) {
                bluetooth = leer_bluetooth();
            }
            if tiene("avisos") && toca(3, 5) {
                sin_ver = leer_avisos(vistos);
            }
            // Las consolas no informan su distribucion: queda la ultima conocida
            if let Some(l) = distribucion() {
                layout = l;
            }
            let t = ahora();
            let nueva = Vista {
                horas: format!("{:02}", t.wHour),
                minutos: format!("{:02}", t.wMinute),
                segundos: if segundos {
                    format!("{:02}", t.wSecond)
                } else {
                    String::new()
                },
                fecha: fecha(&t),
                items: partes
                    .iter()
                    .filter_map(|p| {
                        Some(match p.as_str() {
                            "teclado" => teclado(&layout),
                            "mayus" => Item {
                                visible: unsafe { GetKeyState(VK_CAPITAL as i32) } & 1 != 0,
                                ..item("mayus", "\u{f7de}", "Caps Lock is on".into())
                            },
                            "microfono" => microfono(sonido.as_ref()?.leer(false)),
                            "volumen" => volumen(sonido.as_ref()?.leer(true)),
                            "bluetooth" => bluetooth.clone().unwrap_or_else(|| falta(p)),
                            "bateria" => bateria.clone().unwrap_or_else(|| falta(p)),
                            "red" => red.clone(),
                            "avisos" => sin_ver.clone(),
                            _ => return None,
                        })
                    })
                    .collect(),
            };
            if nueva != vista {
                vista = nueva.clone();
                pintar(nueva);
            }
            match rx.recv_timeout(Duration::from_millis(300)) {
                Ok(Orden::AvisosVistos) => {
                    vistos = ahora_universal();
                    crate::estado::cambiar(|e| e.avisos_vistos = vistos);
                    sin_ver = leer_avisos(vistos);
                }
                Ok(o) => {
                    if let Some(s) = &mut sonido {
                        s.hacer(o);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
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

/// La distribucion de teclado de la ventana activa, como "es-AR".
fn distribucion() -> Option<String> {
    unsafe {
        let hilo = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        let idioma = GetKeyboardLayout(hilo) as usize as u32 & 0xffff;
        if hilo == 0 || idioma == 0 {
            return None;
        }
        let mut b = [0u16; 85];
        let n = LCIDToLocaleName(idioma, b.as_mut_ptr(), b.len() as i32, 0);
        (n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
    }
}

fn teclado(layout: &str) -> Item {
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

#[implement(IAudioEndpointVolumeCallback)]
struct AvisoVolumen(Sender<Orden>);

impl IAudioEndpointVolumeCallback_Impl for AvisoVolumen_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = self.0.send(Orden::Volumen);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct AvisoAparatos(Sender<Orden>);

impl IMMNotificationClient_Impl for AvisoAparatos_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        rol: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        if rol == eMultimedia {
            let _ = self.0.send(Orden::Aparatos);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// La salida o la entrada predeterminada.
struct Aparato {
    nombre: String,
    control: IAudioEndpointVolume,
    aviso: IAudioEndpointVolumeCallback,
}

impl Drop for Aparato {
    fn drop(&mut self) {
        unsafe {
            let _ = self.control.UnregisterControlChangeNotify(&self.aviso);
        }
    }
}

/// Nombre, volumen de 0 a 100 y si esta en silencio.
type Nivel = (String, i32, bool);

struct Sonido {
    avisos: Sender<Orden>,
    lista: Option<(IMMDeviceEnumerator, IMMNotificationClient)>,
    salida: Option<Aparato>,
    entrada: Option<Aparato>,
}

impl Sonido {
    fn nuevo(avisos: Sender<Orden>) -> Sonido {
        let lista = unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }
        .ok()
        .map(|l| {
            let aviso: IMMNotificationClient = AvisoAparatos(avisos.clone()).into();
            unsafe {
                let _ = l.RegisterEndpointNotificationCallback(&aviso);
            }
            (l, aviso)
        });
        let mut s = Sonido {
            avisos,
            lista,
            salida: None,
            entrada: None,
        };
        s.buscar();
        s
    }

    fn buscar(&mut self) {
        self.salida = self.predeterminado(eRender);
        self.entrada = self.predeterminado(eCapture);
    }

    fn predeterminado(&self, flujo: EDataFlow) -> Option<Aparato> {
        // PKEY_Device_FriendlyName
        const NOMBRE: PROPERTYKEY = PROPERTYKEY {
            fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
            pid: 14,
        };
        unsafe {
            let a = self
                .lista
                .as_ref()?
                .0
                .GetDefaultAudioEndpoint(flujo, eMultimedia)
                .ok()?;
            let nombre = a
                .OpenPropertyStore(STGM_READ)
                .and_then(|p| p.GetValue(&NOMBRE))
                .map(|v| v.to_string())
                .unwrap_or_default();
            let control: IAudioEndpointVolume = a.Activate(CLSCTX_ALL, None).ok()?;
            let aviso: IAudioEndpointVolumeCallback = AvisoVolumen(self.avisos.clone()).into();
            let _ = control.RegisterControlChangeNotify(&aviso);
            Some(Aparato {
                nombre,
                control,
                aviso,
            })
        }
    }

    fn leer(&self, salida: bool) -> Option<Nivel> {
        let a = if salida { &self.salida } else { &self.entrada }.as_ref()?;
        unsafe {
            let v = a.control.GetMasterVolumeLevelScalar().ok()?;
            let mudo = a.control.GetMute().ok()?.as_bool();
            Some((a.nombre.clone(), (v * 100.0).round() as i32, mudo))
        }
    }

    fn hacer(&mut self, o: Orden) {
        let cual = match o {
            Orden::Aparatos => return self.buscar(),
            Orden::SilenciarSalida | Orden::Subir(_) => true,
            Orden::SilenciarMicrofono => false,
            Orden::Volumen | Orden::AvisosVistos => return,
        };
        let a = if cual { &self.salida } else { &self.entrada };
        let (Some(a), Some((_, v, mudo))) = (a, self.leer(cual)) else {
            return;
        };
        unsafe {
            let _ = match o {
                Orden::Subir(d) => a.control.SetMasterVolumeLevelScalar(
                    (v + d).clamp(0, 100) as f32 / 100.0,
                    std::ptr::null(),
                ),
                _ => a.control.SetMute(!mudo, std::ptr::null()),
            };
        }
    }
}

fn nivel(n: &Nivel) -> String {
    if n.2 {
        format!("{}: muted", n.0)
    } else {
        format!("{}: {} %", n.0, n.1)
    }
}

fn volumen(n: Option<Nivel>) -> Item {
    let Some(n) = n else {
        return item("volumen", "\u{e04f}", "No audio output".into());
    };
    let icono = match n.1 {
        _ if n.2 => "\u{e04f}", // volume_off
        0 => "\u{e04f}",
        1..34 => "\u{e04e}",  // volume_mute
        34..67 => "\u{e04d}", // volume_down
        _ => "\u{e050}",      // volume_up
    };
    Item {
        tono: if n.2 { Tono::Alerta } else { Tono::Normal },
        ..item("volumen", icono, nivel(&n))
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
    // Por donde saldria un paquete a internet (no manda nada)
    let tipo = unsafe {
        let mut f: MIB_IF_ROW2 = std::mem::zeroed();
        let destino = u32::from_ne_bytes([8, 8, 8, 8]);
        (GetBestInterface(destino, &mut f.InterfaceIndex) == 0 && GetIfEntry2(&mut f) == 0)
            .then_some(f.Type)
    };
    match tipo {
        None => item("red", "\u{e1da}", "Offline".into()),
        // PPP, adaptador virtual y tunel
        Some(23 | 53 | 131) => item("red", "\u{e62f}", "VPN connected".into()),
        Some(71) => {
            let perfil = NetworkInformation::GetInternetConnectionProfile().ok();
            let barras = perfil
                .as_ref()
                .and_then(|p| p.GetSignalBars().ok()?.Value().ok())
                .unwrap_or(0);
            let nombre = perfil
                .and_then(|p| p.ProfileName().ok())
                .map(|n| format!("Wi-Fi: {n}"))
                .unwrap_or("Wi-Fi connected".into());
            item("red", wifi(barras), nombre)
        }
        Some(_) => item("red", "\u{eb2f}", "Ethernet connected".into()),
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

fn leer_bateria() -> Option<Item> {
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // 128 = no hay bateria; 255 = no se sabe
    if unsafe { GetSystemPowerStatus(&mut s) } == 0
        || s.BatteryFlag & 128 != 0
        || s.BatteryLifePercent > 100
    {
        return None;
    }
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

/// La hora de ahora como la de las notificaciones: pasos de 100 ns desde 1601.
fn ahora_universal() -> i64 {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    d.as_nanos() as i64 / 100 + 116_444_736_000_000_000
}

/// Las del centro de notificaciones de Windows. Solo se cuentan: no se lee lo que dicen.
fn leer_avisos(vistos: i64) -> Item {
    let horas = || -> windows::core::Result<Vec<i64>> {
        let l = UserNotificationListener::Current()?;
        if l.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
            return Ok(Vec::new());
        }
        let lista = l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
        lista
            .into_iter()
            .map(|n| Ok(n.CreationTime()?.UniversalTime))
            .collect()
    };
    let nuevas = horas()
        .unwrap_or_default()
        .into_iter()
        .filter(|&h| h > vistos)
        .count();
    if nuevas == 0 {
        return item("avisos", "\u{e7f4}", "Notifications".into());
    }
    Item {
        contador: nuevas,
        ..item(
            "avisos",
            "\u{f4fe}",
            format!("Notifications ({nuevas} unread)"),
        )
    }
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

/// El cuadro de Windows para apagar, reiniciar o cerrar sesion (pregunta antes).
/// ponytail: hasta que este el menu de sesion propio (CAE-56).
pub fn cuadro_de_apagado() {
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(s) = CoCreateInstance::<_, IShellDispatch>(&Shell, None, CLSCTX_ALL) {
            let _ = s.ShutdownWindows();
        }
    });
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
    fn teclado_en_dos_letras() {
        assert_eq!(teclado("es-AR").texto, "AR");
        assert_eq!(teclado("es-419").texto, "ES");
        assert_eq!(teclado("").texto, "--");
    }
}
