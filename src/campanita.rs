//! Los sonidos de las notitas (CAE-110): uno corto cuando llega un mensaje y otro que se repite mientras llaman. Se
//! arman aca, sin archivos; el de la llamada se puede cambiar por uno propio, y ese lo toca Windows.

use crate::config;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlayer, MediaPlayerAudioCategory};
use windows::Storage::StorageFile;
use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
};

const MUESTRAS: usize = 22_050;

/// Cada nota: cuando entra, en segundos, y su tono.
type Melodia = &'static [(f32, f32)];

const MENSAJE: Melodia = &[(0.0, 880.0), (0.11, 1318.5)];
/// El de los recordatorios de la agenda (CAE-90).
const RECORDATORIO: Melodia = &[(0.0, 659.3), (0.22, 880.0), (0.44, 987.8)];
const LLAMADA: Melodia = &[
    (0.0, 659.3),
    (0.14, 880.0),
    (0.28, 1108.7),
    (0.42, 1318.5),
    (0.84, 659.3),
    (0.98, 880.0),
    (1.12, 1108.7),
    (1.26, 1318.5),
];

/// Un WAV de un canal. Cada nota es un golpe suave que se apaga, como de marimba.
fn armar(m: Melodia, dura: f32) -> Vec<u8> {
    let n = (dura * MUESTRAS as f32) as usize;
    let datos = (n * 2) as u32;
    let mut b = Vec::with_capacity(44 + n * 2);
    b.extend(b"RIFF");
    b.extend((36 + datos).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    for v in [1u16, 1] {
        b.extend(v.to_le_bytes());
    }
    b.extend((MUESTRAS as u32).to_le_bytes());
    b.extend((MUESTRAS as u32 * 2).to_le_bytes());
    for v in [2u16, 16] {
        b.extend(v.to_le_bytes());
    }
    b.extend(b"data");
    b.extend(datos.to_le_bytes());
    for i in 0..n {
        let t = i as f32 / MUESTRAS as f32;
        let v: f32 = (m.iter().filter(|(entra, _)| t >= *entra))
            .map(|&(entra, tono)| {
                let t = t - entra;
                let onda = |k: f32| (std::f32::consts::TAU * tono * k * t).sin();
                // La entrada, de 4 ms, es para que no haga clic
                (t / 0.004).min(1.0)
                    * (-t * 9.0).exp()
                    * (onda(1.0) + 0.25 * onda(2.0) + 0.1 * onda(4.0))
            })
            .sum();
        // Y que tampoco lo haga al terminar
        let cola = ((dura - t) / 0.02).min(1.0);
        let v = (v * cola * 0.22).clamp(-1.0, 1.0) * i16::MAX as f32;
        b.extend((v as i16).to_le_bytes());
    }
    b
}

fn tocar(b: &'static [u8], como: u32) {
    let como = SND_MEMORY | SND_ASYNC | SND_NODEFAULT | como;
    unsafe { PlaySoundW(b.as_ptr().cast(), null_mut(), como) };
}

pub fn mensaje() {
    static S: OnceLock<Vec<u8>> = OnceLock::new();
    tocar(S.get_or_init(|| armar(MENSAJE, 0.8)), 0);
}

pub fn recordatorio() {
    static S: OnceLock<Vec<u8>> = OnceLock::new();
    tocar(S.get_or_init(|| armar(RECORDATORIO, 1.4)), 0);
}

/// Lo que suena ahora. El turno cambia al callar: lo que tardo en abrirse ya no suena.
struct Sonando {
    turno: u64,
    propio: Option<MediaPlayer>,
    probando: bool,
}

static SONANDO: Mutex<Sonando> = Mutex::new(Sonando {
    turno: 0,
    propio: None,
    probando: false,
});

fn sonando() -> MutexGuard<'static, Sonando> {
    SONANDO.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Se repite hasta `callar`.
pub fn llamada() {
    empezar(false);
}

pub fn callar() {
    callar_con(&mut sonando());
}

fn callar_con(s: &mut Sonando) {
    s.turno += 1;
    s.probando = false;
    if let Some(p) = s.propio.take() {
        let _ = p.Close();
    }
    unsafe { PlaySoundW(std::ptr::null(), null_mut(), 0) };
}

fn empezar(probando: bool) -> u64 {
    let mut s = sonando();
    callar_con(&mut s);
    s.probando = probando;
    let turno = s.turno;
    let Some(ruta) = propio() else {
        tocar_la_de_siempre();
        return turno;
    };
    std::thread::spawn(move || {
        let p = abrir(&ruta);
        let mut s = sonando();
        match p {
            Ok(p) if s.turno == turno && p.Play().is_ok() => s.propio = Some(p),
            Ok(p) => {
                let _ = p.Close();
            }
            // Un archivo que se rompio no deja la llamada muda
            Err(_) if s.turno == turno => tocar_la_de_siempre(),
            Err(_) => {}
        }
    });
    turno
}

fn tocar_la_de_siempre() {
    static S: OnceLock<Vec<u8>> = OnceLock::new();
    tocar(S.get_or_init(|| armar(LLAMADA, 3.2)), SND_LOOP);
}

// --- El sonido propio ---

/// Se guarda una copia al lado de las notitas: mover o borrar el original no cambia nada.
const PROPIO: &str = "ferraria-notas.llamada.";
const TOPE: u64 = 50 << 20;

fn en(carpeta: &Path) -> Vec<PathBuf> {
    let v = std::fs::read_dir(carpeta).into_iter().flatten().flatten();
    v.filter(|a| a.file_name().to_string_lossy().starts_with(PROPIO))
        .map(|a| a.path())
        .collect()
}

fn propio() -> Option<PathBuf> {
    en(&config::carpeta()).pop()
}

/// Como se llamaba el archivo elegido.
pub fn nombre_propio() -> Option<String> {
    let n = propio()?.file_name()?.to_string_lossy().into_owned();
    n.strip_prefix(PROPIO).map(Into::into)
}

/// Listo para sonar; falla si Windows no lo sabe leer.
fn abrir(ruta: &Path) -> windows::core::Result<MediaPlayer> {
    // Que Windows no descargue las librerias del sonido a mitad de uso: lo hace cuando termina el ultimo hilo que
    // usaba COM, aunque sea de otra cosa, y se cae el programa entero (CAE-131)
    static VIVO: OnceLock<bool> = OnceLock::new();
    VIVO.get_or_init(|| unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }.is_ok());
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(ruta))?.join()?;
    let fuente = MediaSource::CreateFromStorageFile(&f)?;
    fuente.OpenAsync()?.join()?;
    let p = MediaPlayer::new()?;
    // Que no aparezca como musica sonando
    p.CommandManager()?.SetIsEnabled(false)?;
    p.SetAudioCategory(MediaPlayerAudioCategory::Alerts)?;
    p.SetIsLoopingEnabled(true)?;
    // Una cancion viene mucho mas fuerte que los sonidos de aca
    p.SetVolume(0.6)?;
    p.SetSource(&fuente)?;
    Ok(p)
}

/// Deja ese archivo como sonido de la llamada. Puede tardar: no llamar desde la interfaz.
pub fn poner(ruta: &Path) -> Result<(), &'static str> {
    poner_en(ruta, &config::carpeta())
}

fn poner_en(ruta: &Path, carpeta: &Path) -> Result<(), &'static str> {
    if std::fs::metadata(ruta).map_or(0, |m| m.len()) > TOPE {
        return Err("That file is too big: 50 MB at most");
    }
    let p = abrir(ruta).map_err(|_| "That file is not a sound Windows can play")?;
    let _ = p.Close();
    let viejos = en(carpeta);
    if viejos.iter().any(|v| v == ruta) {
        return Ok(());
    }
    let no = "Could not save the sound";
    let nombre = ruta.file_name().ok_or(no)?.to_string_lossy();
    let nuevo = carpeta.join(format!("{PROPIO}{nombre}"));
    std::fs::copy(ruta, &nuevo).map_err(|_| no)?;
    for v in viejos.iter().filter(|v| **v != nuevo) {
        let _ = std::fs::remove_file(v);
    }
    Ok(())
}

/// Vuelve al de siempre.
pub fn sacar() {
    callar();
    for v in en(&config::carpeta()) {
        let _ = std::fs::remove_file(v);
    }
}

pub fn probando() -> bool {
    sonando().probando
}

/// Lo hace escuchar un rato y avisa al terminar.
pub fn probar(fin: impl FnOnce() + Send + 'static) {
    let turno = empezar(true);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        let mut s = sonando();
        if s.turno == turno {
            callar_con(&mut s);
            drop(s);
            fin();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_sonidos_no_saturan_y_terminan_en_silencio() {
        for (m, dura) in [(MENSAJE, 0.8), (LLAMADA, 3.2)] {
            let b = armar(m, dura);
            assert_eq!(b.len(), 44 + (dura * MUESTRAS as f32) as usize * 2);
            let v: Vec<i32> = (b[44..].chunks(2))
                .map(|p| i16::from_le_bytes([p[0], p[1]]) as i32)
                .collect();
            let pico = v.iter().map(|v| v.abs()).max().unwrap();
            assert!((3_000..20_000).contains(&pico), "{pico}");
            assert!(v[0].abs() < 100 && v[v.len() - 1].abs() < 100);
        }
    }

    #[test]
    fn el_sonido_propio_se_guarda_y_lo_que_no_suena_no() {
        let c = std::env::temp_dir().join(format!("ferraria-sonido-{}", std::process::id()));
        let guardados = c.join("guardados");
        std::fs::create_dir_all(&guardados).unwrap();
        let (uno, dos, malo) = (c.join("uno.wav"), c.join("dos.wav"), c.join("malo.mp3"));
        std::fs::write(&uno, armar(MENSAJE, 0.8)).unwrap();
        std::fs::write(&dos, armar(LLAMADA, 3.2)).unwrap();
        std::fs::write(&malo, "esto no es un sonido").unwrap();

        assert_eq!(poner_en(&uno, &guardados), Ok(()));
        assert_eq!(poner_en(&dos, &guardados), Ok(()));
        assert!(poner_en(&malo, &guardados).is_err());
        assert!(poner_en(&c.join("no esta.mp3"), &guardados).is_err());
        let queda = en(&guardados);
        assert_eq!(queda, [guardados.join(format!("{PROPIO}dos.wav"))]);
        // Elegir el mismo que ya esta guardado no lo pierde
        assert_eq!(poner_en(&queda[0], &guardados), Ok(()));
        assert_eq!(en(&guardados), queda);
        let _ = std::fs::remove_dir_all(c);
    }
}
