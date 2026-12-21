//! Lo que esta sonando (CAE-55), de cualquier programa que se lo cuente a Windows. Windows avisa cada
//! cambio: mientras no suena nada nuevo, no gasta.

use crate::apps::{self, App};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Sesion,
    GlobalSystemMediaTransportControlsSessionManager as Sesiones,
    GlobalSystemMediaTransportControlsSessionPlaybackInfo as Info,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Marcha,
};
use windows::Media::MediaPlaybackAutoRepeatMode as Repetir;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Lado de la tapa de la isla, en pixeles (se muestra a 64 px logicos).
const LADO: u32 = 128;

static SUENA: AtomicBool = AtomicBool::new(false);

static TITULO: Mutex<String> = Mutex::new(String::new());

/// Como se llama lo que suena ahora; vacio = nada.
pub fn titulo() -> String {
    TITULO.lock().map(|t| t.clone()).unwrap_or_default()
}

/// Si algo esta sonando ahora.
pub fn suena() -> bool {
    SUENA.load(Ordering::Relaxed)
}

#[derive(Clone, Default)]
pub struct Cancion {
    pub titulo: String,
    pub artista: String,
    pub album: String,
    pub suena: bool,
    /// None = el programa no lo permite
    pub mezclar: Option<bool>,
    /// 0 no, 1 la lista, 2 la cancion
    pub repetir: Option<i32>,
    pub tapa: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

pub enum Pedido {
    /// Windows aviso que cambio algo de la sesion
    Cambio,
    /// Ahora manda otro programa
    Otra,
    Mezclar,
    Anterior,
    Pausa,
    Siguiente,
    Repetir,
    /// Que el tablero muestre ese reproductor, por su id
    Elegir(String),
    /// Pausa o sigue ese, sin elegirlo
    PausaDe(String),
}

impl Pedido {
    /// El de un boton de la isla o del tablero.
    pub fn de_boton(que: &str) -> Pedido {
        match que {
            "mezclar" => Pedido::Mezclar,
            "anterior" => Pedido::Anterior,
            "siguiente" => Pedido::Siguiente,
            "repetir" => Pedido::Repetir,
            _ => Pedido::Pausa,
        }
    }
}

/// Arranca el hilo. `pintar` recibe lo que suena y si es una cancion nueva; None = nada.
pub fn arrancar(pintar: impl Fn(Option<Cancion>, bool) + Send + 'static) -> Sender<Pedido> {
    let (tx, rx) = channel();
    let avisos = tx.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Ok(todas) = Sesiones::RequestAsync().and_then(|r| r.join()) else {
            return;
        };
        let a = avisos.clone();
        let _ = todas.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = a.send(Pedido::Otra);
            Ok(())
        }));
        let mut sesion = escuchar(&todas, &avisos);
        // La que ya sonaba al arrancar no es nueva
        let mut primera = true;
        // Lo ultimo de cada programa: volver al que ya sonaba tampoco es nuevo (CAE-134)
        let mut ultimas = HashMap::<String, (String, String)>::new();
        // La del navegador que todavia no se sabe si es una cancion, y desde cuando
        let mut dudosa = None::<((String, String), Instant)>;
        loop {
            let c = sesion.as_ref().and_then(|s| leer(&s.0, true).ok());
            let c = c.filter(|c| !c.titulo.is_empty());
            let clave = c.as_ref().map(|c| (c.titulo.clone(), c.artista.clone()));
            let id = (sesion
                .as_ref()
                .and_then(|s| s.0.SourceAppUserModelId().ok()))
            .map(|i| i.to_string())
            .unwrap_or_default();
            let mut nueva = clave.is_some() && clave.as_ref() != ultimas.get(&id) && !primera;
            let mut falta = None;
            if let (true, Some(s), Some(c), Some(k)) = (nueva, &sesion, &c, &clave) {
                if del_navegador(&id) {
                    let desde = match &dudosa {
                        Some((d, desde)) if d == k => *desde,
                        _ => Instant::now(),
                    };
                    dudosa = Some((k.clone(), desde));
                    falta = PRUDENTE.checked_sub(desde.elapsed());
                    let largo = tiempo(&s.0, false).map_or(0.0, |t| t.1);
                    nueva = falta.is_none() && es_cancion(c, largo);
                }
            }
            // Un Short o un anuncio no cuentan: al volver, lo de antes no es nuevo
            if let (true, Some(k)) = (primera || nueva, clave) {
                ultimas.insert(id, k);
            }
            primera = false;
            let sonando = c.as_ref().filter(|c| c.suena);
            SUENA.store(sonando.is_some(), Ordering::Relaxed);
            if let Ok(mut t) = TITULO.lock() {
                *t = sonando.map(|c| c.titulo.clone()).unwrap_or_default();
            }
            pintar(c, nueva);

            let mut p = match falta {
                Some(f) => match rx.recv_timeout(f) {
                    Ok(p) => p,
                    Err(RecvTimeoutError::Timeout) => Pedido::Cambio,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(p) => p,
                    Err(_) => return,
                },
            };
            // Los avisos llegan de a varios, y la tapa despues del titulo: se los espera juntos
            loop {
                match p {
                    Pedido::Otra => {
                        soltar(sesion.take());
                        sesion = escuchar(&todas, &avisos);
                    }
                    Pedido::Cambio => {}
                    p => {
                        if let Some(s) = &sesion {
                            let _ = hacer(&s.0, p);
                        }
                    }
                }
                match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(otro) => p = otro,
                    Err(_) => break,
                }
            }
        }
    });
    tx
}

type Escuchada = (Sesion, i64, i64);

/// Lo que se espera para saber cuanto dura lo del navegador: el titulo llega antes que el largo (CAE-134).
const PRUDENTE: Duration = Duration::from_millis(1000);

fn del_navegador(id: &str) -> bool {
    // La identidad de Firefox es un numero
    const OTROS: [&str; 3] = ["firefox", "308046b0af4a39cb", "opera"];
    let id = id.to_lowercase();
    (apps::NAVEGADORES.iter().chain(&OTROS)).any(|n| id.contains(n))
}

/// Si lo del navegador merece un aviso. Un Reel de Instagram no dice de quien es; un Short o un anuncio de YouTube
/// si, pero dura poco. Lo que no dice cuanto dura, en vivo o recien empezado, tampoco avisa.
// ponytail: un Short de mas de 2 minutos pasa por cancion; para distinguirlo hay que leer la direccion de la pagina
fn es_cancion(c: &Cancion, largo: f64) -> bool {
    c.suena && !c.artista.is_empty() && largo > 120.0
}

fn escuchar(todas: &Sesiones, avisos: &Sender<Pedido>) -> Option<Escuchada> {
    let s = todas.GetCurrentSession().ok()?;
    let (a, b) = (avisos.clone(), avisos.clone());
    let uno = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = a.send(Pedido::Cambio);
        Ok(())
    }));
    let dos = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        let _ = b.send(Pedido::Cambio);
        Ok(())
    }));
    Some((s, uno.unwrap_or(0), dos.unwrap_or(0)))
}

fn soltar(s: Option<Escuchada>) {
    if let Some((s, uno, dos)) = s {
        let _ = s.RemoveMediaPropertiesChanged(uno);
        let _ = s.RemovePlaybackInfoChanged(dos);
    }
}

fn leer(s: &Sesion, con_tapa: bool) -> windows::core::Result<Cancion> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let (artista, album) = (p.Artist()?.to_string(), p.AlbumTitle()?.to_string());
    Ok(Cancion {
        titulo: p.Title()?.to_string(),
        artista: if artista.is_empty() {
            album.clone()
        } else {
            artista
        },
        album,
        suena: i.PlaybackStatus()? == Marcha::Playing,
        mezclar: c
            .IsShuffleEnabled()?
            .then(|| i.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false)),
        repetir: c.IsRepeatEnabled()?.then(|| repeticion(&i)),
        tapa: if con_tapa {
            (p.Thumbnail().ok().and_then(|t| tapa(&t)))
                .map(|i| recortar(&i, (LADO, LADO), LADO as f32 / 4.0))
        } else {
            None
        },
    })
}

// --- El tablero (CAE-57) ---

/// Un programa que esta reproduciendo algo, o en pausa.
#[derive(Clone)]
pub struct Lector {
    pub id: String,
    pub app: App,
    pub titulo: String,
    pub artista: String,
    pub suena: bool,
}

/// Lo que muestra el tablero: el reproductor elegido y la lista de todos.
#[derive(Clone)]
pub struct Ahora {
    pub cancion: Option<Cancion>,
    /// Cual de los lectores es
    pub id: String,
    /// En segundos. El largo es 0 si el programa no lo dice
    pub posicion: f64,
    pub largo: f64,
    /// La tapa en circulo, chica y grande; None = la misma de antes
    pub tapas: Option<[Option<SharedPixelBuffer<Rgba8Pixel>>; 2]>,
    pub lectores: Vec<Lector>,
}

/// Mira todos los reproductores una vez por segundo, hasta que se suelta lo que devuelve.
/// `lados` son los tamanos de la tapa, en pixeles; `redonda`, el radio de las puntas (0.5 = un circulo).
pub fn mirar(
    mut elegido: String,
    lados: [u32; 2],
    redonda: f32,
    pintar: impl Fn(Ahora) + Send + 'static,
) -> Sender<Pedido> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Ok(todas) = Sesiones::RequestAsync().and_then(|r| r.join()) else {
            return;
        };
        // De que cancion es la tapa que se mando, si la tenia y cuantas veces se busco: llega despues del titulo
        let mut tapa_de = (String::new(), false, 0);
        let mut programas = HashMap::<String, App>::new();
        loop {
            let id = |s: &Sesion| s.SourceAppUserModelId().map(|i| i.to_string());
            let mut sesiones: Vec<(String, Sesion)> = Vec::new();
            for s in todas.GetSessions().into_iter().flatten() {
                let Ok(suya) = id(&s) else { continue };
                let app = || programa(&suya);
                programas.entry(suya.clone()).or_insert_with(app);
                // Dos perfiles del mismo navegador se llaman igual
                let iguales = |n: &(String, Sesion)| de_quien(&n.0) == suya;
                let n = sesiones.iter().filter(|s| iguales(s)).count();
                sesiones.push((
                    if n == 0 {
                        suya
                    } else {
                        format!("{suya}{OTRA}{n}")
                    },
                    s,
                ));
            }
            let actual = todas.GetCurrentSession().and_then(|s| id(&s)).ok();
            let cual = (sesiones.iter().find(|s| s.0 == elegido))
                .or_else(|| sesiones.iter().find(|s| Some(&s.0) == actual.as_ref()))
                .or(sesiones.first());
            let mut a = Ahora {
                cancion: None,
                id: cual.map(|s| s.0.clone()).unwrap_or_default(),
                posicion: 0.0,
                largo: 0.0,
                tapas: None,
                lectores: Vec::new(),
            };
            for (id, s) in &sesiones {
                let Ok(c) = leer(s, false) else { continue };
                if c.titulo.is_empty() {
                    continue;
                }
                a.lectores.push(Lector {
                    id: id.clone(),
                    app: (programas.get(de_quien(id)).cloned()).unwrap_or_else(|| programa(id)),
                    titulo: c.titulo.clone(),
                    artista: c.artista.clone(),
                    suena: c.suena,
                });
                if *id == a.id {
                    (a.posicion, a.largo) = tiempo(s, c.suena).unwrap_or_default();
                    a.cancion = Some(c);
                }
            }
            let clave = (a.cancion.as_ref())
                .map(|c| format!("{}\n{}\n{}", a.id, c.titulo, c.artista))
                .unwrap_or_default();
            if clave != tapa_de.0 {
                tapa_de = (clave, false, 0);
            }
            if !tapa_de.1 && tapa_de.2 < 4 {
                let i = cual.and_then(|s| {
                    let p = s.1.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
                    tapa(&p.Thumbnail().ok()?)
                });
                tapa_de.1 = i.is_some();
                tapa_de.2 += 1;
                a.tapas = Some(
                    lados.map(|l| i.as_ref().map(|i| recortar(i, (l, l), l as f32 * redonda))),
                );
            }
            pintar(a);

            let elegida = cual.map(|s| s.1.clone());
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Pedido::Elegir(id)) => elegido = id,
                Ok(Pedido::PausaDe(id)) => {
                    if let Some(s) = sesiones.iter().find(|s| s.0 == id) {
                        let _ = hacer(&s.1, Pedido::Pausa);
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
                Ok(p) => {
                    if let Some(s) = elegida {
                        let _ = hacer(&s, p);
                        // Lo que tarda el programa en contarlo
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    tx
}

const OTRA: &str = "\n";

/// La identidad del programa, sin el numero de los que se repiten.
fn de_quien(id: &str) -> &str {
    id.split(OTRA).next().unwrap_or(id)
}

/// El programa de un reproductor. Si no esta en el menu Inicio, la identidad suele ser el nombre de su .exe.
fn programa(id: &str) -> App {
    let mut a = apps::de_identidad(id);
    if a.icono.is_none() {
        let exe = id.rsplit('\\').next().unwrap_or(id).to_lowercase();
        let ruta = crate::tema::ruta_de_proceso(&[&exe, &format!("{exe}.exe")]);
        if let Some(b) = ruta.and_then(|r| apps::de_ruta(&r.to_string_lossy())) {
            a = b;
        }
    }
    if a.nombre.is_empty() {
        a.nombre = id.to_string();
    }
    a
}

/// Por donde va y cuanto dura, en segundos. Los programas lo informan cada tanto: se suma lo que paso desde ahi.
fn tiempo(s: &Sesion, suena: bool) -> windows::core::Result<(f64, f64)> {
    let t = s.GetTimelineProperties()?;
    let seg = |t: i64| t as f64 / 1e7;
    let inicio = t.StartTime()?.Duration;
    let largo = seg(t.EndTime()?.Duration - inicio).max(0.0);
    let mut va = seg(t.Position()?.Duration - inicio);
    let cuando = t.LastUpdatedTime()?.UniversalTime;
    if suena && cuando > 0 {
        // Windows cuenta desde 1601
        let desde_1970 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        va += (desde_1970.as_secs_f64() + 11_644_473_600.0 - seg(cuando)).max(0.0);
    }
    Ok((
        va.clamp(0.0, if largo > 0.0 { largo } else { f64::MAX }),
        largo,
    ))
}

fn repeticion(i: &Info) -> i32 {
    match i.AutoRepeatMode().and_then(|v| v.Value()) {
        Ok(Repetir::List) => 1,
        Ok(Repetir::Track) => 2,
        _ => 0,
    }
}

fn hacer(s: &Sesion, p: Pedido) -> windows::core::Result<()> {
    let r = match p {
        Pedido::Anterior => s.TrySkipPreviousAsync()?,
        Pedido::Pausa => s.TryTogglePlayPauseAsync()?,
        Pedido::Siguiente => s.TrySkipNextAsync()?,
        Pedido::Mezclar => {
            let va = s.GetPlaybackInfo()?.IsShuffleActive()?.Value()?;
            s.TryChangeShuffleActiveAsync(!va)?
        }
        Pedido::Repetir => {
            let sigue = [Repetir::List, Repetir::Track, Repetir::None];
            s.TryChangeAutoRepeatModeAsync(sigue[repeticion(&s.GetPlaybackInfo()?) as usize])?
        }
        Pedido::Cambio | Pedido::Otra | Pedido::Elegir(_) | Pedido::PausaDe(_) => return Ok(()),
    };
    r.join()?;
    Ok(())
}

fn tapa(t: &IRandomAccessStreamReference) -> Option<image::DynamicImage> {
    let datos = || -> windows::core::Result<Vec<u8>> {
        let s = t.OpenReadAsync()?.join()?;
        // Mas de 8 MB no es una tapa
        let largo = s.Size()?.min(8 << 20) as u32;
        let l = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
        let hay = l.LoadAsync(largo)?.join()?;
        let mut b = vec![0u8; hay as usize];
        l.ReadBytes(&mut b)?;
        Ok(b)
    };
    image::load_from_memory(&datos().ok()?).ok()
}

/// El centro de la imagen, de ese tamano y con las esquinas redondas.
pub fn recortar(
    i: &image::DynamicImage,
    (ancho, alto): (u32, u32),
    radio: f32,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let i = i.resize_to_fill(ancho, alto, image::imageops::FilterType::Triangle);
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(ancho, alto);
    let destino = b.make_mut_slice().iter_mut();
    for (n, (d, p)) in destino.zip(i.to_rgba8().pixels()).enumerate() {
        let donde = (n as u32 % ancho, n as u32 / ancho);
        *d = Rgba8Pixel {
            r: p[0],
            g: p[1],
            b: p[2],
            a: (p[3] as f32 * esquina(donde, (ancho, alto), radio)) as u8,
        };
    }
    b
}

/// Cuanto se ve ese pixel (0 a 1) con esquinas de ese radio.
fn esquina((x, y): (u32, u32), (ancho, alto): (u32, u32), r: f32) -> f32 {
    let falta = |v: u32, lado: u32| {
        let v = v as f32 + 0.5;
        (r - v).max(v - (lado as f32 - r)).max(0.0)
    };
    (r + 0.5 - falta(x, ancho).hypot(falta(y, alto))).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cuenta lo que avisaria la isla y los reproductores que ve el tablero, con lo que suene de verdad (CAE-134):
    /// `cargo test medios_en_vivo -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn medios_en_vivo() {
        let desde = Instant::now();
        let _isla = arrancar(move |c, nueva| {
            if let (true, Some(c)) = (nueva, c) {
                println!("{:?} AVISA {} / {}", desde.elapsed(), c.titulo, c.artista);
            }
        });
        let antes = std::sync::Mutex::new(String::new());
        let tablero = mirar(String::new(), [16, 16], 0.5, move |a| {
            let uno = |l: &Lector| format!("[{} {} suena {}]", l.app.nombre, l.titulo, l.suena);
            let todos: String = a.lectores.iter().map(uno).collect();
            let ve = format!("elegido {:?}: {todos}", a.id);
            let mut antes = antes.lock().unwrap();
            if *antes != ve {
                println!("{:?} {ve}", desde.elapsed());
                *antes = ve;
            }
        });
        let segundos = |v: &str| std::env::var(v).ok().and_then(|s| s.parse().ok());
        std::thread::sleep(Duration::from_secs(segundos("SEGUNDOS").unwrap_or(30)));
        if let Ok(id) = std::env::var("PAUSAR") {
            tablero.send(Pedido::PausaDe(id.clone())).unwrap();
            std::thread::sleep(Duration::from_secs(2));
            tablero.send(Pedido::Elegir(id)).unwrap();
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    #[test]
    fn un_short_no_es_una_cancion() {
        let c = |artista: &str| Cancion {
            titulo: "x".into(),
            artista: artista.into(),
            suena: true,
            ..Cancion::default()
        };
        assert!(es_cancion(&c("Rick Astley"), 213.0));
        assert!(!es_cancion(&c("El Stan18"), 20.7), "un Short");
        assert!(!es_cancion(&c(""), 180.0), "un Reel no dice de quien es");
        assert!(!es_cancion(&c("Rick Astley"), 0.0), "todavia no se sabe");
        assert!(del_navegador("MSEdge") && !del_navegador("spotifast.exe"));
        assert_eq!(de_quien("MSEdge\n1"), "MSEdge");
    }

    #[test]
    fn la_tapa_tiene_esquinas_redondas() {
        let esquina = |x, y| super::esquina((x, y), (LADO, LADO), LADO as f32 / 4.0);
        assert_eq!(esquina(0, 0), 0.0);
        assert_eq!(esquina(LADO - 1, LADO - 1), 0.0);
        assert_eq!(esquina(LADO / 2, 0), 1.0);
        assert_eq!(esquina(LADO / 2, LADO / 2), 1.0);
    }
}
