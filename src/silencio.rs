//! El No molestar de Windows (CAE-117). Es el mismo interruptor que el de Ferraria: si fueran dos, al prender el
//! nuestro Windows seguiria mostrando su cartel con el mensaje entero.
//!
//! Windows deja leerlo pero no tiene una forma publicada de cambiarlo: se usa la que usan sus propios ajustes. Si
//! un dia deja de andar, `poner` falla y queda solo el nuestro.

use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::UI::Notifications::{ToastNotificationManager, ToastNotificationMode};
use windows_core::{interface, IUnknown, IUnknown_Vtbl, HRESULT};

const AJUSTES: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
const APAGADO: PCWSTR = w!("Microsoft.QuietHoursProfile.Unrestricted");
/// Solo pasan las alarmas. El otro modo deja pasar a los programas "con prioridad", y esto es para una reunion.
const CALLADO: PCWSTR = w!("Microsoft.QuietHoursProfile.AlarmsOnly");

#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    fn elegido(&self, perfil: *mut PWSTR) -> HRESULT;
    fn elegir(&self, perfil: PCWSTR) -> HRESULT;
}

fn ajustes() -> windows::core::Result<IQuietHoursSettings> {
    unsafe { CoCreateInstance(&AJUSTES, None, CLSCTX_ALL) }
}

/// Si alguien prendio el No molestar de Windows. Cuando Windows se calla por una regla suya (un video en pantalla
/// completa en el otro monitor) no cuenta: ahi la isla sigue saliendo.
pub fn leer() -> windows::core::Result<bool> {
    // Casi siempre no esta callado, y entonces no hace falta preguntar por que
    let modo = ToastNotificationManager::GetDefault()?.NotificationMode()?;
    if modo == ToastNotificationMode::Unrestricted {
        return Ok(false);
    }
    elegido(&ajustes()?)
}

fn elegido(a: &IQuietHoursSettings) -> windows::core::Result<bool> {
    unsafe {
        let mut p = PWSTR::null();
        a.elegido(&mut p).ok()?;
        if p.is_null() {
            return Ok(false);
        }
        let callado = p.as_wide() != APAGADO.as_wide();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(callado)
    }
}

pub fn poner(callado: bool) -> windows::core::Result<()> {
    let a = ajustes()?;
    // Si ya estaba callado con el modo que se eligio en Windows, se lo deja
    if elegido(&a)? == callado {
        return Ok(());
    }
    unsafe { a.elegir(if callado { CALLADO } else { APAGADO }).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cambia el No molestar de Windows de verdad, y lo deja como estaba. A mano:
    /// `cargo test silencio -- --ignored`
    #[test]
    #[ignore]
    fn prende_y_apaga_el_de_windows() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let estaba = leer().unwrap();
        for v in [true, false, true, estaba] {
            poner(v).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(1));
            assert_eq!(leer().unwrap(), v);
        }
    }
}
