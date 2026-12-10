//! Prender y apagar el Wi-Fi y el Bluetooth (CAE-59). Windows tarda: se llama desde un hilo aparte.

use windows::core::Result;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// En el orden en que se devuelven.
const CUALES: [RadioKind; 2] = [RadioKind::WiFi, RadioKind::Bluetooth];

fn buscar(i: usize) -> Result<Option<Radio>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let todas = Radio::GetRadiosAsync()?.join()?;
    Ok(todas.into_iter().find(|r| r.Kind() == Ok(CUALES[i])))
}

/// Si el Wi-Fi y el Bluetooth estan prendidos. None = la PC no tiene.
pub fn leer() -> [Option<bool>; 2] {
    [0, 1].map(|i| Some(buscar(i).ok()??.State().ok()? == RadioState::On))
}

/// Lo da vuelta. false = Windows no dejo.
pub fn alternar(i: usize) -> Result<bool> {
    let Some(r) = buscar(i)? else {
        return Ok(false);
    };
    if Radio::RequestAccessAsync()?.join()? != RadioAccessStatus::Allowed {
        return Ok(false);
    }
    let nuevo = if r.State()? == RadioState::On {
        RadioState::Off
    } else {
        RadioState::On
    };
    Ok(r.SetStateAsync(nuevo)?.join()? == RadioAccessStatus::Allowed)
}
