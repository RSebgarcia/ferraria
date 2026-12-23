//! La conexion a internet (CAE-53, CAE-54): por donde sale, sus datos y cuanto baja y sube.

use crate::idioma::tr;
use std::mem::zeroed;
use std::ptr::null;
use std::time::Instant;
use windows::Networking::Connectivity::NetworkInformation;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetBestInterface, GetIfEntry2, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN, SOCKET_ADDRESS};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tipo {
    Cable,
    Vpn,
    /// Con cuantas barras, de 0 a 5
    Wifi(u8),
}

/// La placa por la que saldria un paquete a internet (no manda nada). None = sin conexion.
fn placa() -> Option<MIB_IF_ROW2> {
    unsafe {
        let mut f: MIB_IF_ROW2 = zeroed();
        let destino = u32::from_ne_bytes([8, 8, 8, 8]);
        (GetBestInterface(destino, &mut f.InterfaceIndex) == 0 && GetIfEntry2(&mut f) == 0)
            .then_some(f)
    }
}

/// La placa en uso y cuantos bytes bajo y subio (CAE-57).
pub fn octetos() -> Option<(u32, u64, u64)> {
    placa().map(|f| (f.InterfaceIndex, f.InOctets, f.OutOctets))
}

/// El tipo de conexion y, si es Wi-Fi, el nombre de la red.
pub fn leer() -> Option<(Tipo, String)> {
    Some(describir(&placa()?))
}

fn describir(f: &MIB_IF_ROW2) -> (Tipo, String) {
    match f.Type {
        // PPP, adaptador virtual y tunel
        23 | 53 | 131 => (Tipo::Vpn, String::new()),
        71 => {
            let perfil = NetworkInformation::GetInternetConnectionProfile().ok();
            let barras = perfil
                .as_ref()
                .and_then(|p| p.GetSignalBars().ok()?.Value().ok())
                .unwrap_or(0);
            let nombre = perfil
                .and_then(|p| p.ProfileName().ok())
                .map(|n| n.to_string())
                .unwrap_or_default();
            (Tipo::Wifi(barras), nombre)
        }
        _ => (Tipo::Cable, String::new()),
    }
}

/// Lo que muestra el minipanel. Sin conexion, todo vacio.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detalle {
    pub tipo: Option<Tipo>,
    pub nombre: String,
    /// (que es, cuanto vale)
    pub datos: Vec<(String, String)>,
    pub baja: String,
    pub sube: String,
}

/// Lee el detalle y mide el trafico entre una lectura y la otra.
#[derive(Default)]
pub struct Medidor {
    antes: Option<(Instant, u32, u64, u64)>,
    ultimo: Detalle,
}

impl Medidor {
    /// Una vez por segundo; si se llama antes, devuelve lo ultimo.
    pub fn detalle(&mut self) -> Detalle {
        let ahora = Instant::now();
        if let Some((t, ..)) = self.antes {
            if ahora.duration_since(t).as_millis() < 950 {
                return self.ultimo.clone();
            }
        }
        let Some(f) = placa() else {
            self.antes = Some((ahora, 0, 0, 0));
            self.ultimo = Detalle::default();
            return Detalle::default();
        };
        let (mut baja, mut sube) = ("—".to_string(), "—".to_string());
        if let Some((t, placa, b, s)) = self.antes {
            if placa == f.InterfaceIndex {
                let seg = ahora.duration_since(t).as_secs_f64();
                baja = velocidad(f.InOctets.saturating_sub(b) as f64 / seg);
                sube = velocidad(f.OutOctets.saturating_sub(s) as f64 / seg);
            }
        }
        self.antes = Some((ahora, f.InterfaceIndex, f.InOctets, f.OutOctets));
        let (tipo, red) = describir(&f);
        let (alias, mut datos) = direcciones(f.InterfaceIndex).unwrap_or_default();
        if let Tipo::Wifi(b) = tipo {
            datos.push((tr("Signal").into(), format!("{} %", b as u32 * 20)));
        }
        self.ultimo = Detalle {
            tipo: Some(tipo),
            nombre: if red.is_empty() { alias } else { red },
            datos,
            baja,
            sube,
        };
        self.ultimo.clone()
    }

    /// Al cerrar el minipanel: la proxima vez se mide de cero.
    pub fn soltar(&mut self) {
        *self = Medidor::default();
    }
}

/// El nombre de la conexion y sus datos.
fn direcciones(indice: u32) -> Option<(String, Vec<(String, String)>)> {
    unsafe {
        let mut largo = 32 * 1024u32;
        // u64 para que quede alineado
        let mut datos = vec![0u64; largo as usize / 8];
        let pedir = |d: &mut Vec<u64>, n: &mut u32| {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                null(),
                d.as_mut_ptr().cast(),
                n,
            )
        };
        let mut r = pedir(&mut datos, &mut largo);
        if r == 111 {
            // No entraba: Windows ya dijo cuanto hace falta
            datos = vec![0u64; largo as usize / 8 + 1];
            r = pedir(&mut datos, &mut largo);
        }
        if r != 0 {
            return None;
        }
        let mut a = datos.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() && (*a).Anonymous1.Anonymous.IfIndex != indice {
            a = (*a).Next;
        }
        let a = a.as_ref()?;
        let mut ip = None;
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() && ip.is_none() {
            ip = ipv4(&(*u).Address);
            u = (*u).Next;
        }
        let mut dns = Vec::new();
        let mut d = a.FirstDnsServerAddress;
        while !d.is_null() {
            dns.extend(ipv4(&(*d).Address));
            d = (*d).Next;
        }
        let mac: Vec<String> = a.PhysicalAddress[..a.PhysicalAddressLength.min(8) as usize]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let o = |s: String| if s.is_empty() { "—".to_string() } else { s };
        let dato = |q: &str, v: String| (tr(q).to_string(), o(v));
        Some((
            texto(a.FriendlyName),
            vec![
                dato("Adapter", texto(a.Description)),
                dato("IPv4 address", ip.unwrap_or_default()),
                dato("DNS", dns.join(", ")),
                dato("Speed", enlace(a.ReceiveLinkSpeed)),
                dato("MAC", mac.join(":")),
            ],
        ))
    }
}

unsafe fn ipv4(a: &SOCKET_ADDRESS) -> Option<String> {
    let s = a.lpSockaddr.as_ref()?;
    if s.sa_family != AF_INET {
        return None;
    }
    let b = (*(a.lpSockaddr as *const SOCKADDR_IN)).sin_addr.S_un.S_addr;
    Some(std::net::Ipv4Addr::from(b.to_ne_bytes()).to_string())
}

unsafe fn texto(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let n = (0..).take_while(|&i| *p.add(i) != 0).count();
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

/// Bytes por segundo.
pub fn velocidad(v: f64) -> String {
    cantidad(v) + "/s"
}

/// Como Stellaria: un decimal hasta 100.
pub fn cantidad(mut v: f64) -> String {
    let mut u = 0;
    while v >= 1024.0 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    let dec = if v >= 100.0 || u == 0 { 0 } else { 1 };
    format!("{v:.dec$} {}", ["B", "KB", "MB", "GB", "TB"][u])
}

fn enlace(bits: u64) -> String {
    match bits {
        0 | u64::MAX => String::new(),
        1_000_000_000.. => format!("{} Gb/s", (bits as f64 / 1e8).round() / 10.0),
        _ => format!("{} Mb/s", bits / 1_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velocidades() {
        assert_eq!(velocidad(0.0), "0 B/s");
        assert_eq!(velocidad(1536.0), "1.5 KB/s");
        assert_eq!(velocidad(200.0 * 1024.0 * 1024.0), "200 MB/s");
        assert_eq!(enlace(1_000_000_000), "1 Gb/s");
        assert_eq!(enlace(2_500_000_000), "2.5 Gb/s");
        assert_eq!(enlace(100_000_000), "100 Mb/s");
    }
}
