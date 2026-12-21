//! La luz nocturna de Windows (CAE-106): la misma que la de sus ajustes rapidos, con la calidez que se eligio ahi.
//! Al ser la de Windows no toca los juegos, y si Ferraria se cierra la pantalla no queda tenida por culpa nuestra.
//!
//! No hay una forma publicada de prenderla. El estado esta en un dato del registro, que Windows vigila y aplica en
//! el momento: es lo que escriben sus propios ajustes. Si un dia cambia el formato, `leer` da None y el boton no sale.

use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::w;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY,
};

const CLAVE: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate");
const DATO: *const u16 = w!("Data");

/// Asi empieza el dato, y tambien el que va adentro.
const FIRMA: [u8; 4] = [0x43, 0x42, 1, 0];
/// Lo que hay adentro solo cuando esta prendida.
const PRENDIDA: [u8; 2] = [0x10, 0];

/// Si esta prendida. None: esta PC no la tiene, o Windows cambio el formato.
pub fn leer() -> Option<bool> {
    estado(&bajar()?)
}

/// La prende o la apaga. false: no se pudo.
pub fn poner(prender: bool) -> bool {
    let ahora = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let Some(nuevo) = bajar().and_then(|d| cambiar(&d, prender, ahora)) else {
        return false;
    };
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            CLAVE,
            DATO,
            REG_BINARY,
            nuevo.as_ptr().cast(),
            nuevo.len() as u32,
        ) == 0
    }
}

fn bajar() -> Option<Vec<u8>> {
    let mut d = vec![0u8; 512];
    let mut n = d.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            CLAVE,
            DATO,
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            d.as_mut_ptr().cast(),
            &mut n,
        )
    };
    d.truncate(n as usize);
    (r == 0).then_some(d)
}

/// Donde estan las partes: el fin de la fecha y el comienzo de lo de adentro (despues de su firma).
/// firma, 0A 02 01 00 2A 06, fecha, 2A 2B 0E, largo, firma, lo de adentro, 00 00 00
fn partes(d: &[u8]) -> Option<(usize, usize)> {
    const ANTES: [u8; 6] = [0x0a, 2, 1, 0, 0x2a, 6];
    if !d.starts_with(&FIRMA) || !d[4..].starts_with(&ANTES) {
        return None;
    }
    let fin = 10 + d[10..].iter().position(|b| b & 0x80 == 0)? + 1;
    let r = &d[fin..];
    let largo = *r.get(3)? as usize;
    let bien = r.starts_with(&[0x2a, 0x2b, 0x0e])
        && r[4..].starts_with(&FIRMA)
        && r.len() == 4 + largo + 3;
    bien.then_some((fin, fin + 8))
}

fn estado(d: &[u8]) -> Option<bool> {
    let (_, adentro) = partes(d)?;
    Some(d[adentro..].starts_with(&PRENDIDA))
}

/// El mismo dato con el estado cambiado y la fecha de ahora: sin fecha nueva, Windows no lo mira.
fn cambiar(d: &[u8], prender: bool, ahora: u64) -> Option<Vec<u8>> {
    let (fin, adentro) = partes(d)?;
    let estaba = estado(d)?;
    let resto = &d[if estaba { adentro + 2 } else { adentro }..];
    let mut n = d[..10].to_vec();
    let mut t = ahora;
    while t >= 0x80 {
        n.push(t as u8 | 0x80);
        t >>= 7;
    }
    n.push(t as u8);
    n.extend(&d[fin..fin + 3]);
    let suma = if prender { PRENDIDA.len() } else { 0 };
    // Lo de adentro sin los tres ceros del final, mas su firma
    n.push((FIRMA.len() + suma + resto.len() - 3) as u8);
    n.extend(FIRMA);
    n.extend(&PRENDIDA[..suma]);
    n.extend(resto);
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uno de verdad, apagada (Windows 11, 2026-12-21).
    const APAGADA: [u8; 41] = [
        0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 6, 0xfa, 0xae, 0xe3, 0xd8, 6, 0x2a, 0x2b, 0x0e,
        0x13, 0x43, 0x42, 1, 0, 0xd0, 0x0a, 2, 0xc6, 0x14, 0xf5, 0xd7, 0xe5, 0x81, 0xce, 0xf2,
        0xe1, 0xee, 1, 0, 0, 0, 0,
    ];

    #[test]
    fn prende_y_apaga_sin_perder_nada() {
        assert_eq!(estado(&APAGADA), Some(false));
        let si = cambiar(&APAGADA, true, 1_800_000_000).unwrap();
        assert_eq!(estado(&si), Some(true));
        assert_eq!((si.len(), si[18]), (43, 0x15));
        // La fecha del dato, para volver a escribir el mismo
        let fecha = [0x7a, 0x2e, 0x63, 0x58, 6u64]
            .iter()
            .rev()
            .fold(0, |s, b| s << 7 | b);
        assert_eq!(cambiar(&si, false, fecha).unwrap(), APAGADA);
        assert_eq!(cambiar(&si, true, 1_800_000_000).unwrap(), si);
    }

    #[test]
    fn un_formato_desconocido_no_se_toca() {
        for n in 0..APAGADA.len() {
            assert_eq!(estado(&APAGADA[..n]), None);
            assert_eq!(cambiar(&APAGADA[..n], true, 1), None);
        }
        let mut otro = APAGADA;
        otro[17] = 0x0f;
        assert_eq!(estado(&otro), None);
    }

    /// Prende la de Windows unos segundos y la deja como estaba. A mano, y desde una terminal comun:
    /// `cargo test nocturna -- --ignored`
    #[test]
    #[ignore]
    fn prende_la_de_windows() {
        let estaba = leer().unwrap();
        assert!(poner(!estaba));
        std::thread::sleep(std::time::Duration::from_secs(6));
        let quedo = leer();
        assert!(poner(estaba));
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!((quedo, leer()), (Some(!estaba), Some(estaba)));
    }
}
