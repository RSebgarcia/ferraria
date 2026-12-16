//! Los sonidos de las notitas (CAE-110): uno corto cuando llega un mensaje y otro que se repite mientras llaman. Se
//! arman aca, sin archivos.

use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
};

const MUESTRAS: usize = 22_050;

/// Cada nota: cuando entra, en segundos, y su tono.
type Melodia = &'static [(f32, f32)];

const MENSAJE: Melodia = &[(0.0, 880.0), (0.11, 1318.5)];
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

/// Se repite hasta `callar`.
pub fn llamada() {
    static S: OnceLock<Vec<u8>> = OnceLock::new();
    tocar(S.get_or_init(|| armar(LLAMADA, 3.2)), SND_LOOP);
}

pub fn callar() {
    unsafe { PlaySoundW(std::ptr::null(), null_mut(), 0) };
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
}
