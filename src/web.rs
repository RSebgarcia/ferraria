//! Pedidos a internet (el clima, CAE-53, y las letras de las canciones, CAE-57, y las versiones nuevas,
//! CAE-131) con lo que trae Windows.

use windows_sys::core::w;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

/// GET por HTTPS de un texto. Como mucho 1 MB.
pub fn pedir(servidor: *const u16, ruta: &str) -> Option<String> {
    String::from_utf8(bajar(servidor, ruta, 1024 * 1024)?).ok()
}

/// GET por HTTPS. None tambien si pasa de `tope` bytes.
pub fn bajar(servidor: *const u16, ruta: &str, tope: usize) -> Option<Vec<u8>> {
    hablar(servidor, ruta, None, tope, Vec::new(), |_| {})
}

/// POST por HTTPS de un JSON, y lo que contesta. Como mucho 4 MB.
pub fn enviar(servidor: *const u16, ruta: &str, json: &str) -> Option<String> {
    const TOPE: usize = 4 * 1024 * 1024;
    String::from_utf8(hablar(
        servidor,
        ruta,
        Some(json),
        TOPE,
        Vec::new(),
        |_| {},
    )?)
    .ok()
}

/// GET por HTTPS de algo grande, que mide `bytes`: va contando cuanto lleva.
pub fn bajar_contando(
    servidor: *const u16,
    ruta: &str,
    bytes: usize,
    van: impl FnMut(usize),
) -> Option<Vec<u8>> {
    hablar(servidor, ruta, None, bytes, Vec::with_capacity(bytes), van).filter(|b| b.len() == bytes)
}

fn hablar(
    servidor: *const u16,
    ruta: &str,
    json: Option<&str>,
    tope: usize,
    todo: Vec<u8>,
    van: impl FnMut(usize),
) -> Option<Vec<u8>> {
    let tipo = match json {
        Some(_) => "Content-Type: application/json\r\n",
        None => "",
    };
    let r = Servidor::nuevo(servidor)?.hablar(ruta, tipo, json, tope, todo, van)?;
    Some(r.1)
}

struct Manija(*mut std::ffi::c_void);

impl Drop for Manija {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn abierta(h: *mut std::ffi::c_void) -> Option<Manija> {
    (!h.is_null()).then_some(Manija(h))
}

/// Un servidor al que se le piden varias cosas (CAE-152): la conexion queda abierta entre una y otra.
pub struct Servidor {
    // En este orden: la conexion se cierra antes que la sesion
    conexion: Manija,
    _sesion: Manija,
}

// SAFETY: WinHTTP deja usar la misma conexion desde varios hilos; cada pedido tiene su propia manija.
unsafe impl Send for Servidor {}
unsafe impl Sync for Servidor {}

impl Servidor {
    pub fn nuevo(servidor: *const u16) -> Option<Self> {
        let nada = std::ptr::null();
        unsafe {
            let sesion = abierta(WinHttpOpen(
                w!("Ferraria"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                nada,
                nada,
                0,
            ))?;
            WinHttpSetTimeouts(sesion.0, 10_000, 10_000, 10_000, 10_000);
            Some(Self {
                conexion: abierta(WinHttpConnect(sesion.0, servidor, 443, 0))?,
                _sesion: sesion,
            })
        }
    }

    /// GET, o POST si hay `cuerpo`. El codigo que contesto y lo que mando. Cada encabezado termina en "\r\n".
    pub fn pedir(
        &self,
        ruta: &str,
        encabezados: &str,
        cuerpo: Option<&str>,
        tope: usize,
    ) -> Option<(u32, Vec<u8>)> {
        self.hablar(ruta, encabezados, cuerpo, tope, Vec::new(), |_| {})
    }

    fn hablar(
        &self,
        ruta: &str,
        encabezados: &str,
        cuerpo: Option<&str>,
        tope: usize,
        mut todo: Vec<u8>,
        mut van: impl FnMut(usize),
    ) -> Option<(u32, Vec<u8>)> {
        let ancho = |t: &str| -> Vec<u16> { t.encode_utf16().chain([0]).collect() };
        let (ruta, renglones) = (ancho(ruta), ancho(encabezados));
        let nada = std::ptr::null();
        unsafe {
            let pedido = abierta(WinHttpOpenRequest(
                self.conexion.0,
                if cuerpo.is_some() {
                    w!("POST")
                } else {
                    w!("GET")
                },
                ruta.as_ptr(),
                nada,
                nada,
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            let cuerpo = cuerpo.unwrap_or_default();
            // u32::MAX: los encabezados terminan donde termina el texto
            let (renglones, largo_de_ellos) = match encabezados {
                "" => (nada, 0),
                _ => (renglones.as_ptr(), u32::MAX),
            };
            // Un mail con archivos (CAE-158) tarda lo que tarde la conexion
            if cuerpo.len() > 256 * 1024 || tope > 16 * 1024 * 1024 {
                WinHttpSetTimeouts(pedido.0, 10_000, 10_000, 600_000, 120_000);
            }
            let largo = cuerpo.len() as u32;
            let datos = cuerpo.as_ptr().cast();
            if WinHttpSendRequest(pedido.0, renglones, largo_de_ellos, datos, largo, largo, 0) == 0
                || WinHttpReceiveResponse(pedido.0, std::ptr::null_mut()) == 0
            {
                return None;
            }
            let (mut codigo, mut mide) = (0u32, 4u32);
            WinHttpQueryHeaders(
                pedido.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                nada,
                (&mut codigo as *mut u32).cast(),
                &mut mide,
                std::ptr::null_mut(),
            );
            let mut parte = vec![0u8; 64 * 1024];
            loop {
                let mut n = 0;
                if WinHttpReadData(
                    pedido.0,
                    parte.as_mut_ptr().cast(),
                    parte.len() as u32,
                    &mut n,
                ) == 0
                {
                    return None;
                }
                if n == 0 {
                    return Some((codigo, todo));
                }
                todo.extend_from_slice(&parte[..n as usize]);
                if todo.len() > tope {
                    return None;
                }
                van(todo.len());
            }
        }
    }
}

/// Un texto listo para ir dentro de una direccion.
pub fn escapar(t: &str) -> String {
    t.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
