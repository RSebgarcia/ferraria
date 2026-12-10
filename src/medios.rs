//! Lo que esta sonando (CAE-55), de cualquier programa que se lo cuente a Windows. Windows avisa cada
//! cambio: mientras no suena nada nuevo, no gasta.

use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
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

/// Lado de la tapa, en pixeles (se muestra a 64 px logicos).
const LADO: u32 = 128;

#[derive(Clone, Default)]
pub struct Cancion {
    pub titulo: String,
    pub artista: String,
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
        let mut ultima = None::<(String, String)>;
        let mut primera = true;
        loop {
            let c = sesion.as_ref().and_then(|s| leer(&s.0).ok());
            let c = c.filter(|c| !c.titulo.is_empty());
            let clave = c.as_ref().map(|c| (c.titulo.clone(), c.artista.clone()));
            let nueva = clave.is_some() && clave != ultima && !primera;
            if clave.is_some() {
                ultima = clave;
            }
            primera = false;
            pintar(c, nueva);

            let Ok(mut p) = rx.recv() else { return };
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

fn leer(s: &Sesion) -> windows::core::Result<Cancion> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let artista = p.Artist()?.to_string();
    Ok(Cancion {
        titulo: p.Title()?.to_string(),
        artista: if artista.is_empty() {
            p.AlbumTitle()?.to_string()
        } else {
            artista
        },
        suena: i.PlaybackStatus()? == Marcha::Playing,
        mezclar: c
            .IsShuffleEnabled()?
            .then(|| i.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false)),
        repetir: c.IsRepeatEnabled()?.then(|| repeticion(&i)),
        tapa: p.Thumbnail().ok().and_then(|t| tapa(&t)),
    })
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
        Pedido::Cambio | Pedido::Otra => return Ok(()),
    };
    r.join()?;
    Ok(())
}

/// La tapa: un cuadrado del centro, con las esquinas redondas (Slint no recorta imagenes).
fn tapa(t: &IRandomAccessStreamReference) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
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
    let i = image::load_from_memory(&datos().ok()?).ok()?;
    let i = i.resize_to_fill(LADO, LADO, image::imageops::FilterType::Triangle);
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(LADO, LADO);
    let destino = b.make_mut_slice().iter_mut();
    for (n, (d, p)) in destino.zip(i.to_rgba8().pixels()).enumerate() {
        let (x, y) = (n as u32 % LADO, n as u32 / LADO);
        *d = Rgba8Pixel {
            r: p[0],
            g: p[1],
            b: p[2],
            a: (p[3] as f32 * esquina(x, y)) as u8,
        };
    }
    Some(b)
}

/// Cuanto se ve ese pixel (0 a 1) con esquinas de un cuarto del lado.
fn esquina(x: u32, y: u32) -> f32 {
    let r = LADO as f32 / 4.0;
    let falta = |v: u32| {
        let v = v as f32 + 0.5;
        (r - v).max(v - (LADO as f32 - r)).max(0.0)
    };
    (r + 0.5 - falta(x).hypot(falta(y))).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tapa_tiene_esquinas_redondas() {
        assert_eq!(esquina(0, 0), 0.0);
        assert_eq!(esquina(LADO - 1, LADO - 1), 0.0);
        assert_eq!(esquina(LADO / 2, 0), 1.0);
        assert_eq!(esquina(LADO / 2, LADO / 2), 1.0);
    }
}
