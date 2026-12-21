//! La PC por dentro (CAE-57): procesador, memoria, discos, placa de video y red. Solo se mide con el tablero
//! abierto.

use crate::red;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::core::w;
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromGdiDisplayName, D3DKMTQueryAdapterInfo,
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME,
    D3DKMT_QUERYADAPTERINFO, KMTQAITYPE_ADAPTERPERFDATA,
};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, FILETIME};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_PRIMARY_DEVICE,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes, OpenProcessToken};

// --- Lo que no cambia ---

/// Lado de la foto, en pixeles (se muestra a 66 px logicos).
const FOTO: u32 = 66;

#[derive(Clone, Default)]
pub struct Ficha {
    pub sistema: String,
    pub cpu: String,
    pub gpu: String,
    pub foto: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

pub fn ficha(escala: f32) -> Ficha {
    const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let nombre = registro(WINDOWS, "ProductName").unwrap_or_else(|| "Windows".into());
    let version = registro(WINDOWS, "CurrentBuildNumber").and_then(|v| v.parse().ok());
    Ficha {
        // El registro de Windows 11 sigue diciendo 10
        sistema: if version.is_some_and(|v: u32| v >= 22000) {
            nombre.replace("Windows 10", "Windows 11")
        } else {
            nombre
        },
        cpu: registro(
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        )
        .map(|n| n.trim().to_string())
        .unwrap_or_default(),
        gpu: pantalla().map(|p| p.1).unwrap_or_default(),
        foto: foto((FOTO as f32 * escala) as u32),
    }
}

/// Como se llama quien usa la PC: el primer nombre de su cuenta, o su usuario.
pub fn nombre() -> String {
    const SESION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI";
    let cuenta = registro(SESION, "LastLoggedOnDisplayName").unwrap_or_default();
    match cuenta.split_whitespace().next() {
        Some(n) => n.to_string(),
        None => std::env::var("USERNAME").unwrap_or_default(),
    }
}

/// La foto de la cuenta de Windows.
pub fn ruta_foto() -> Option<String> {
    let clave = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{}",
        usuario()?
    );
    registro(&clave, "Image240").or_else(|| registro(&clave, "Image192"))
}

fn foto(lado: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    // La extension no siempre dice la verdad: se mira el contenido
    let i = image::load_from_memory(&std::fs::read(ruta_foto()?).ok()?).ok()?;
    Some(crate::medios::recortar(&i, (lado, lado), lado as f32 / 2.0))
}

/// El identificador de quien usa la PC, para encontrar su foto.
fn usuario() -> Option<String> {
    unsafe {
        let mut t = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 {
            return None;
        }
        // u64 para que quede alineado
        let mut datos = [0u64; 32];
        let mut n = 0;
        let p = datos.as_mut_ptr().cast();
        let ok = GetTokenInformation(t, TokenUser, p, size_of::<[u64; 32]>() as u32, &mut n);
        CloseHandle(t);
        let mut s = null_mut();
        if ok == 0
            || ConvertSidToStringSidW((*(datos.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s)
                == 0
        {
            return None;
        }
        let largo = (0..).take_while(|&i| *s.add(i) != 0).count();
        let r = String::from_utf16_lossy(std::slice::from_raw_parts(s, largo));
        LocalFree(s.cast());
        Some(r)
    }
}

fn registro(clave: &str, valor: &str) -> Option<String> {
    let a = |t: &str| -> Vec<u16> { t.encode_utf16().chain([0]).collect() };
    let mut d = [0u16; 512];
    let mut n = size_of::<[u16; 512]>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            a(clave).as_ptr(),
            a(valor).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            d.as_mut_ptr().cast(),
            &mut n,
        )
    };
    (r == 0).then(|| hasta_cero(&d))
}

fn hasta_cero(d: &[u16]) -> String {
    let n = d.iter().position(|&c| c == 0).unwrap_or(d.len());
    String::from_utf16_lossy(&d[..n])
}

/// El monitor principal, como lo llama Windows, y la placa de video que lo maneja.
fn pantalla() -> Option<([u16; 32], String)> {
    unsafe {
        for i in 0.. {
            let mut d: DISPLAY_DEVICEW = zeroed();
            d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(null(), i, &mut d, 0) == 0 {
                break;
            }
            if d.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0 {
                return Some((d.DeviceName, hasta_cero(&d.DeviceString)));
            }
        }
    }
    None
}

// --- Lo que se mide ---

#[derive(Clone, Debug, PartialEq)]
pub struct Disco {
    pub letra: char,
    pub usado: u64,
    pub total: u64,
}

#[derive(Clone, Default)]
pub struct Lectura {
    /// De 0 a 1
    pub cpu: f32,
    pub ram: (u64, u64),
    pub discos: Vec<Disco>,
    /// De 0 a 1. None = no se midio o no se puede
    pub gpu: Option<f32>,
    /// En grados
    pub gpu_temp: Option<f32>,
    /// Bytes por segundo; None = todavia falta una lectura
    pub trafico: Option<(f64, f64)>,
    /// Bytes bajados y subidos desde que se prendio la conexion
    pub total: (u64, u64),
    pub minutos_prendida: u64,
}

#[derive(Default)]
pub struct Medidor {
    cpu: Option<(u64, u64)>,
    red: Option<(Instant, u32, u64, u64)>,
    gpu: Option<Gpu>,
}

impl Medidor {
    pub fn leer(&mut self, con_gpu: bool) -> Lectura {
        if !con_gpu {
            self.gpu = None;
        } else if self.gpu.is_none() {
            self.gpu = Gpu::nuevo();
        }
        let (trafico, total) = self.red();
        Lectura {
            cpu: self.cpu(),
            ram: ram(),
            discos: discos(),
            gpu: self.gpu.as_mut().and_then(|g| g.uso()),
            gpu_temp: con_gpu.then(temperatura).flatten(),
            trafico,
            total,
            minutos_prendida: unsafe { GetTickCount64() } / 60_000,
        }
    }

    /// Cuanto trabajo el procesador desde la lectura anterior.
    fn cpu(&mut self) -> f32 {
        let junto = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        unsafe {
            let (mut libre, mut sistema, mut programas) = (zeroed(), zeroed(), zeroed());
            if GetSystemTimes(&mut libre, &mut sistema, &mut programas) == 0 {
                return 0.0;
            }
            // El tiempo del sistema ya incluye el libre
            let ahora = (junto(libre), junto(sistema) + junto(programas));
            let antes = self.cpu.replace(ahora).unwrap_or(ahora);
            let todo = ahora.1.saturating_sub(antes.1);
            if todo == 0 {
                return 0.0;
            }
            (1.0 - ahora.0.saturating_sub(antes.0) as f32 / todo as f32).clamp(0.0, 1.0)
        }
    }

    fn red(&mut self) -> (Option<(f64, f64)>, (u64, u64)) {
        let Some((placa, b, s)) = red::octetos() else {
            self.red = None;
            return (Some((0.0, 0.0)), (0, 0));
        };
        let ahora = Instant::now();
        let antes = self.red.replace((ahora, placa, b, s));
        let v = antes.filter(|a| a.1 == placa).map(|(t, _, b0, s0)| {
            let seg = ahora.duration_since(t).as_secs_f64().max(0.001);
            (
                b.saturating_sub(b0) as f64 / seg,
                s.saturating_sub(s0) as f64 / seg,
            )
        });
        (v, (b, s))
    }
}

fn ram() -> (u64, u64) {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        (
            m.ullTotalPhys.saturating_sub(m.ullAvailPhys),
            m.ullTotalPhys,
        )
    }
}

/// Los discos fijos: los de red o los USB pueden tardar en contestar.
fn discos() -> Vec<Disco> {
    const FIJO: u32 = 3;
    let hay = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| hay & (1 << i) != 0)
        .filter_map(|i| {
            let letra = (b'A' + i) as char;
            let raiz: Vec<u16> = format!("{letra}:\\\0").encode_utf16().collect();
            let (mut total, mut libre) = (0, 0);
            unsafe {
                (GetDriveTypeW(raiz.as_ptr()) == FIJO
                    && GetDiskFreeSpaceExW(raiz.as_ptr(), null_mut(), &mut total, &mut libre) != 0
                    && total > 0)
                    .then(|| Disco {
                        letra,
                        usado: total.saturating_sub(libre),
                        total,
                    })
            }
        })
        .collect()
}

/// El uso de la placa de video, con los contadores de Windows (sirve para cualquier marca).
struct Gpu {
    pedido: isize,
    contador: isize,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.pedido) };
    }
}

impl Gpu {
    fn nuevo() -> Option<Gpu> {
        unsafe {
            let mut g = Gpu {
                pedido: 0,
                contador: 0,
            };
            if PdhOpenQueryW(null(), 0, &mut g.pedido) != 0 {
                return None;
            }
            let cual = w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
            if PdhAddEnglishCounterW(g.pedido, cual, 0, &mut g.contador) != 0 {
                return None;
            }
            // La primera sola no dice nada: se mide entre una y otra
            PdhCollectQueryData(g.pedido);
            Some(g)
        }
    }

    /// La suma de lo que usa cada programa.
    fn uso(&mut self) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.pedido) != 0 {
                return None;
            }
            let (mut largo, mut cuantos) = (0u32, 0u32);
            let pedir = |l: &mut u32, c: &mut u32, d: *mut PDH_FMT_COUNTERVALUE_ITEM_W| {
                PdhGetFormattedCounterArrayW(self.contador, PDH_FMT_DOUBLE, l, c, d)
            };
            pedir(&mut largo, &mut cuantos, null_mut());
            if largo == 0 {
                return None;
            }
            let mut datos = vec![0u64; largo as usize / 8 + 1];
            let p = datos.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if pedir(&mut largo, &mut cuantos, p) != 0 {
                return None;
            }
            let todos = std::slice::from_raw_parts(p, cuantos as usize);
            // CStatus 0 y 1 son datos validos
            let buenos = todos.iter().filter(|i| i.FmtValue.CStatus <= 1);
            let suma: f64 = buenos.map(|i| i.FmtValue.Anonymous.doubleValue).sum();
            Some((suma as f32 / 100.0).clamp(0.0, 1.0))
        }
    }
}

/// La temperatura de la placa de video, de donde la saca el Administrador de tareas.
fn temperatura() -> Option<f32> {
    unsafe {
        let mut a: D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME = zeroed();
        a.DeviceName = pantalla()?.0;
        if D3DKMTOpenAdapterFromGdiDisplayName(&mut a) != 0 {
            return None;
        }
        let mut d: D3DKMT_ADAPTER_PERFDATA = zeroed();
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: a.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&mut d as *mut D3DKMT_ADAPTER_PERFDATA).cast(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let ok = D3DKMTQueryAdapterInfo(&mut q) == 0;
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: a.hAdapter,
        });
        // Viene en decimas
        (ok && d.Temperature > 0).then_some(d.Temperature as f32 / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mide_esta_pc() {
        let mut m = Medidor::default();
        m.leer(true);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let l = m.leer(true);
        assert!((0.0..=1.0).contains(&l.cpu));
        assert!(l.ram.0 > 0 && l.ram.0 < l.ram.1);
        assert!(l.discos.iter().any(|d| d.letra == 'C' && d.usado < d.total));
        println!(
            "cpu {} ram {:?} gpu {:?} temp {:?} red {:?} discos {:?}",
            l.cpu, l.ram, l.gpu, l.gpu_temp, l.trafico, l.discos
        );
    }
}
