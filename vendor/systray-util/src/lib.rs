//! Copia de systray-util 0.2.0 (glzr, licencia MIT) con un arreglo de Ferraria (CAE-68): convivir
//! con otro programa que use la misma libreria (Zebar, y por lo tanto Stellaria). Lo cambiado esta
//! en `Util::find_tray_window` y `TraySpy::bring_to_top`. Con CAE-36 se sumo `explorer_first`, y la
//! ventana que espia no tiene tamano. El resto queda como vino.
#![allow(warnings, clippy::all)]

mod error;
mod systray;
mod tray_spy;
mod util;

pub use error::*;
pub use systray::*;
pub use tray_spy::explorer_first;
pub(crate) use tray_spy::*;
pub(crate) use util::*;

pub type Result<T> = std::result::Result<T, Error>;
