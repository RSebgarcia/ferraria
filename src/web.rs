//! Pedidos a internet (el clima, CAE-53, y las letras de las canciones, CAE-57, y las versiones nuevas,
//! CAE-131) con lo que trae Windows.

use windows_sys::core::w;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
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
    mut todo: Vec<u8>,
    mut van: impl FnMut(usize),
) -> Option<Vec<u8>> {
    struct Manija(*mut std::ffi::c_void);
    impl Drop for Manija {
        fn drop(&mut self) {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
    let abierta = |h: *mut std::ffi::c_void| (!h.is_null()).then_some(Manija(h));
    let ruta: Vec<u16> = ruta.encode_utf16().chain([0]).collect();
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
        let conexion = abierta(WinHttpConnect(sesion.0, servidor, 443, 0))?;
        let pedido = abierta(WinHttpOpenRequest(
            conexion.0,
            if json.is_some() {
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
        let cuerpo = json.unwrap_or_default();
        let tipo = match json {
            Some(_) => w!("Content-Type: application/json\r\n"),
            None => nada,
        };
        let largo = cuerpo.len() as u32;
        // u32::MAX: el encabezado termina donde termina el texto
        let largo_tipo = if json.is_some() { u32::MAX } else { 0 };
        let datos = cuerpo.as_ptr().cast();
        if WinHttpSendRequest(pedido.0, tipo, largo_tipo, datos, largo, largo, 0) == 0
            || WinHttpReceiveResponse(pedido.0, std::ptr::null_mut()) == 0
        {
            return None;
        }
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
                return Some(todo);
            }
            todo.extend_from_slice(&parte[..n as usize]);
            if todo.len() > tope {
                return None;
            }
            van(todo.len());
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
