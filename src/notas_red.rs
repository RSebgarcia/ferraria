//! Como se hablan las dos PC para las notitas (CAE-97): directo por la red de la casa, sin servidor.
//!
//! Una escucha (la que mostro el codigo) y la otra la busca con un grito a toda la red, asi no importa si el router
//! les cambia la direccion. Las dos saben la misma clave, que sale del codigo: todo va cifrado con AES-GCM (el de
//! Windows) y lo que no se descifra se descarta. Cada conexion arranca con un numero al azar de cada lado, que
//! entra en la cuenta de cada mensaje junto con su turno: uno grabado antes no sirve para despues.

use crate::idioma::tr;
use crate::notas::Cuaderno;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCryptDecrypt, BCryptDeriveKeyPBKDF2, BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom,
    BCryptGenerateSymmetricKey, CryptProtectData, CryptUnprotectData, BCRYPT_AES_GCM_ALG_HANDLE,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_HMAC_SHA256_ALG_HANDLE,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

pub const PUERTO: u16 = 47630;
/// Un mensaje nunca es mas grande que esto, cifrado.
const TOPE: usize = 64 * 1024;
/// Lo que entiende esta version. La 1 suma la foto y colgar (CAE-110); a una anterior no se le mandan, porque
/// cortaria la conexion.
const VERSION: u8 = 1;
/// Cada cuanto se dice "sigo aca", y cuanto se espera sin oir nada antes de dar por ida a la otra PC.
const LATIDO: Duration = Duration::from_secs(15);
const SILENCIO: Duration = Duration::from_secs(40);
/// Conexiones a la vez que todavia no mostraron la clave.
const SIN_PRESENTAR: usize = 8;

// --- El cifrado ---

pub fn al_azar<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    let r = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            b.as_mut_ptr(),
            N as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    assert!(r == 0, "Windows no dio numeros al azar");
    b
}

/// 32 signos, sin los que se confunden al copiarlos (I, O, 0, 1).
const SIGNOS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// "ABCD-EFGH-JKLM-NPQR": 80 bits, imposible de adivinar probando.
pub fn codigo_nuevo() -> String {
    let t: String = (al_azar::<16>().iter())
        .map(|b| SIGNOS[*b as usize % 32] as char)
        .collect();
    format!("{}-{}-{}-{}", &t[..4], &t[4..8], &t[8..12], &t[12..])
}

/// La clave que sale de un codigo, escrito con o sin guiones. None = no es un codigo.
pub fn clave_de(codigo: &str) -> Option<[u8; 32]> {
    let c: Vec<u8> = (codigo.bytes())
        .filter(|b| !b.is_ascii_whitespace() && *b != b'-')
        .map(|b| b.to_ascii_uppercase())
        .collect();
    if c.len() != 16 || !c.iter().all(|b| SIGNOS.contains(b)) {
        return None;
    }
    let (sal, mut clave) = (b"ferraria-notas-v1", [0; 32]);
    let r = unsafe {
        BCryptDeriveKeyPBKDF2(
            BCRYPT_HMAC_SHA256_ALG_HANDLE,
            c.as_ptr(),
            c.len() as u32,
            sal.as_ptr(),
            sal.len() as u32,
            200_000,
            clave.as_mut_ptr(),
            32,
            0,
        )
    };
    (r == 0).then_some(clave)
}

/// AES-256-GCM. `junto` no viaja, pero tiene que ser igual de los dos lados.
fn gcm(
    clave: &[u8; 32],
    nonce: &[u8; 12],
    junto: &[u8],
    datos: &[u8],
    sello: &mut [u8; 16],
    cifrar: bool,
) -> Option<Vec<u8>> {
    unsafe {
        let mut llave = std::ptr::null_mut();
        let r = BCryptGenerateSymmetricKey(
            BCRYPT_AES_GCM_ALG_HANDLE,
            &mut llave,
            std::ptr::null_mut(),
            0,
            clave.as_ptr(),
            32,
            0,
        );
        if r != 0 {
            return None;
        }
        let mut info: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO = std::mem::zeroed();
        info.cbSize = size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32;
        info.dwInfoVersion = 1;
        info.pbNonce = nonce.as_ptr().cast_mut();
        info.cbNonce = 12;
        info.pbAuthData = junto.as_ptr().cast_mut();
        info.cbAuthData = junto.len() as u32;
        info.pbTag = sello.as_mut_ptr();
        info.cbTag = 16;
        let mut sale = vec![0; datos.len()];
        let mut largo = 0;
        let f = if cifrar { BCryptEncrypt } else { BCryptDecrypt };
        let r = f(
            llave,
            datos.as_ptr(),
            datos.len() as u32,
            (&raw const info).cast(),
            std::ptr::null_mut(),
            0,
            sale.as_mut_ptr(),
            sale.len() as u32,
            &mut largo,
            0,
        );
        BCryptDestroyKey(llave);
        (r == 0 && largo as usize == datos.len()).then_some(sale)
    }
}

/// Cifrado y sellado: 12 bytes al azar, 16 de sello y los datos.
fn cerrar(clave: &[u8; 32], junto: &[u8], datos: &[u8]) -> Option<Vec<u8>> {
    let (nonce, mut sello) = (al_azar(), [0; 16]);
    let c = gcm(clave, &nonce, junto, datos, &mut sello, true)?;
    Some([&nonce[..], &sello, &c].concat())
}

/// None = no lo cerro alguien con la misma clave, o lo tocaron en el camino.
fn abrir(clave: &[u8; 32], junto: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (nonce, resto) = b.split_first_chunk::<12>()?;
    let (sello, datos) = resto.split_first_chunk::<16>()?;
    gcm(clave, nonce, junto, datos, &mut sello.clone(), false)
}

/// Cifra para guardar en el disco: solo lo abre esta cuenta de Windows en esta PC.
pub fn tapar(b: &[u8]) -> Option<Vec<u8>> {
    en_windows(b, true)
}

pub fn destapar(b: &[u8]) -> Option<Vec<u8>> {
    en_windows(b, false)
}

fn en_windows(b: &[u8], tapar: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    let entra = CRYPT_INTEGER_BLOB {
        cbData: b.len() as u32,
        pbData: b.as_ptr().cast_mut(),
    };
    let mut sale = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let f = CRYPTPROTECT_UI_FORBIDDEN;
    unsafe {
        let ok = if tapar {
            CryptProtectData(&entra, null(), null(), null(), null(), f, &mut sale)
        } else {
            CryptUnprotectData(&entra, null_mut(), null(), null(), null(), f, &mut sale)
        };
        if ok == 0 || sale.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(sale.pbData, sale.cbData as usize).to_vec();
        LocalFree(sale.pbData.cast());
        Some(v)
    }
}

// --- La conversacion ---

#[derive(Serialize, Deserialize)]
enum Mensaje {
    Hola {
        nombre: String,
        #[serde(default)]
        version: u8,
    },
    Nota {
        id: u64,
        texto: String,
        hora: i64,
        /// Suena como una llamada (CAE-110)
        #[serde(default)]
        llamada: bool,
    },
    Recibida {
        id: u64,
    },
    /// Si quien usa esta PC esta en una reunion (CAE-99). Nada mas: ni con que programa, ni con quien.
    Estado {
        reunido: bool,
        /// Hace rato que nadie toca la PC (CAE-123). Las versiones viejas no lo mandan ni lo leen
        #[serde(default)]
        ausente: bool,
    },
    Latido,
    /// La foto de perfil, como la arma `retrato`. Vacia = no tiene
    Foto {
        foto: String,
    },
    /// Esa llamada ya no suena: se corto o se contesto
    Colgar {
        id: u64,
    },
}

/// Un sentido de la conexion. A cada mensaje se le junta quien lo manda, los dos numeros al azar y el turno.
struct Sentido {
    clave: [u8; 32],
    marca: Vec<u8>,
    turno: u64,
}

impl Sentido {
    fn nuevo(clave: [u8; 32], del_que_escucha: bool, escucha: &[u8], busca: &[u8]) -> Self {
        Self {
            clave,
            marca: [&[del_que_escucha as u8][..], escucha, busca].concat(),
            turno: 0,
        }
    }

    fn junto(&mut self) -> Vec<u8> {
        self.turno += 1;
        [&self.marca[..], &self.turno.to_le_bytes()].concat()
    }

    fn mandar(&mut self, s: &mut TcpStream, m: &Mensaje) -> Option<()> {
        let junto = self.junto();
        let b = cerrar(&self.clave, &junto, &serde_json::to_vec(m).ok()?)?;
        s.write_all(&[&(b.len() as u32).to_le_bytes()[..], &b].concat())
            .ok()
    }

    fn recibir(&mut self, s: &mut TcpStream) -> Option<Mensaje> {
        let mut largo = [0; 4];
        s.read_exact(&mut largo).ok()?;
        let largo = u32::from_le_bytes(largo) as usize;
        if largo > TOPE {
            return None;
        }
        let mut b = vec![0; largo];
        s.read_exact(&mut b).ok()?;
        let junto = self.junto();
        serde_json::from_slice(&abrir(&self.clave, &junto, &b)?).ok()
    }
}

/// La conexion que esta viva. None por el canal = mirar si hay algo para mandar.
struct Sesion {
    numero: u64,
    avisa: Sender<Option<Mensaje>>,
    cable: TcpStream,
}

struct Casa {
    clave: [u8; 32],
    escucha: bool,
    puerto: u16,
    /// Para probar: todo dentro de esta PC, sin asomarse a la red
    solo_aca: bool,
    nombre: String,
    cuaderno: Arc<Cuaderno>,
    vivo: AtomicBool,
    sesion: Mutex<Option<Sesion>>,
    cuenta: AtomicU64,
    sin_presentar: AtomicUsize,
}

/// Mantiene la conexion con la otra PC; al soltarlo, la corta.
pub struct Enlace(Arc<Casa>);

impl Drop for Enlace {
    fn drop(&mut self) {
        self.0.vivo.store(false, Ordering::Relaxed);
        let sesion = self.0.sesion().take();
        if let Some(s) = sesion {
            let _ = s.cable.shutdown(Shutdown::Both);
            self.0.cuaderno.poner_conectada(false);
        }
    }
}

impl Enlace {
    /// None = todavia no se emparejo con ninguna.
    pub fn nuevo(
        cuaderno: Arc<Cuaderno>,
        nombre: &str,
        puerto: u16,
        solo_aca: bool,
    ) -> Option<Self> {
        let l = cuaderno.ver();
        let casa = Arc::new(Casa {
            clave: l.clave?,
            escucha: l.escucha,
            puerto,
            solo_aca,
            nombre: nombre.into(),
            cuaderno,
            vivo: AtomicBool::new(true),
            sesion: Mutex::default(),
            cuenta: AtomicU64::new(0),
            sin_presentar: AtomicUsize::new(0),
        });
        let c = casa.clone();
        std::thread::spawn(move || if c.escucha { c.escuchar() } else { c.buscar() });
        Some(Self(casa))
    }

    /// Hay algo nuevo para mandar.
    pub fn despertar(&self) {
        if let Some(s) = &*self.0.sesion() {
            let _ = s.avisa.send(None);
        }
    }
}

impl Casa {
    fn sesion(&self) -> MutexGuard<'_, Option<Sesion>> {
        self.sesion.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn vivo(&self) -> bool {
        self.vivo.load(Ordering::Relaxed)
    }

    /// Duerme de a poco, para frenar enseguida si se suelta el enlace.
    fn dormir(&self, ms: u64) {
        for _ in 0..ms / 250 {
            if self.vivo() {
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }

    /// La que mostro el codigo: contesta los gritos (UDP) y atiende (TCP), en el mismo puerto.
    fn escuchar(self: Arc<Self>) {
        let ip = if self.solo_aca {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        while self.vivo() {
            // Puede estar ocupado un rato por el enlace anterior
            let (Ok(tcp), Ok(udp)) = (
                TcpListener::bind((ip, self.puerto)),
                UdpSocket::bind((ip, self.puerto)),
            ) else {
                self.dormir(2000);
                continue;
            };
            let _ = tcp.set_nonblocking(true);
            let _ = udp.set_read_timeout(Some(Duration::from_millis(400)));
            let mut b = [0; 128];
            while self.vivo() {
                if let Ok((n, quien)) = udp.recv_from(&mut b) {
                    // Solo contesta a quien tiene la clave, y con algo que sirve nada mas que para ese grito
                    let r = abrir(&self.clave, b"busco", &b[..n])
                        .and_then(|v| cerrar(&self.clave, &[b"aca", &v[..]].concat(), b""));
                    if let Some(r) = r {
                        let _ = udp.send_to(&r, quien);
                    }
                }
                while let Ok((s, _)) = tcp.accept() {
                    let _ = s.set_nonblocking(false);
                    if self.sin_presentar.fetch_add(1, Ordering::Relaxed) >= SIN_PRESENTAR {
                        self.sin_presentar.fetch_sub(1, Ordering::Relaxed);
                        continue;
                    }
                    let yo = self.clone();
                    std::thread::spawn(move || yo.charlar(s));
                }
            }
        }
    }

    /// La que escribio el codigo: busca a la otra hasta encontrarla, y de nuevo cada vez que se va.
    fn buscar(self: Arc<Self>) {
        while self.vivo() {
            if let Some(d) = self.gritar() {
                if let Ok(s) = TcpStream::connect_timeout(&d, Duration::from_secs(3)) {
                    self.sin_presentar.fetch_add(1, Ordering::Relaxed);
                    self.charlar(s);
                }
            }
            self.dormir(3000);
        }
    }

    /// Pregunta en cada red de esta PC quien tiene la misma clave.
    fn gritar(&self) -> Option<SocketAddr> {
        let (mias, a) = if self.solo_aca {
            (vec![Ipv4Addr::LOCALHOST], Ipv4Addr::LOCALHOST)
        } else {
            (direcciones(), Ipv4Addr::BROADCAST)
        };
        let v: [u8; 16] = al_azar();
        let grito = cerrar(&self.clave, b"busco", &v)?;
        let bocas: Vec<UdpSocket> = (mias.into_iter())
            .filter_map(|ip| {
                let u = UdpSocket::bind((ip, 0)).ok()?;
                u.set_broadcast(true).ok()?;
                u.set_read_timeout(Some(Duration::from_millis(700))).ok()?;
                u.send_to(&grito, (a, self.puerto)).ok()?;
                Some(u)
            })
            .collect();
        let mut b = [0; 128];
        bocas.iter().find_map(|u| {
            let (n, quien) = u.recv_from(&mut b).ok()?;
            abrir(&self.clave, &[b"aca", &v[..]].concat(), &b[..n])?;
            Some(quien)
        })
    }

    /// Una conexion, desde el saludo hasta que se corta. Vuelve cuando termina.
    fn charlar(self: &Arc<Self>, mut s: TcpStream) {
        let hola = self.saludar(&mut s);
        self.sin_presentar.fetch_sub(1, Ordering::Relaxed);
        let Some((va, mut viene, otro, version)) = hola else {
            return;
        };
        let (Ok(cable), Ok(mut sale)) = (s.try_clone(), s.try_clone()) else {
            return;
        };
        let _ = s.set_read_timeout(Some(SILENCIO));

        let (tx, rx) = mpsc::channel();
        let numero = self.cuenta.fetch_add(1, Ordering::Relaxed);
        {
            let mut sesion = self.sesion();
            if !self.vivo() {
                return;
            }
            let nueva = Sesion {
                numero,
                avisa: tx.clone(),
                cable,
            };
            // Si quedaba una de antes, la otra PC ya la dio por perdida
            if let Some(vieja) = sesion.replace(nueva) {
                let _ = vieja.cable.shutdown(Shutdown::Both);
            }
        }
        // Ya se conocen: el codigo no se muestra mas
        self.cuaderno.cambiar(|l| {
            l.otro = otro;
            l.codigo.clear();
        });
        self.cuaderno.poner_conectada(true);

        let yo = self.clone();
        let manda = std::thread::spawn(move || {
            let _ = yo.mandar(va, &mut sale, rx, version);
            let _ = sale.shutdown(Shutdown::Both);
        });
        while let Some(m) = viene.recibir(&mut s) {
            match m {
                Mensaje::Nota {
                    id,
                    texto,
                    hora,
                    llamada,
                } => {
                    if self.cuaderno.recibir(id, &texto, hora, llamada) {
                        let _ = tx.send(Some(Mensaje::Recibida { id }));
                    }
                }
                Mensaje::Recibida { id } => self.cuaderno.entregada(id),
                Mensaje::Estado { reunido, ausente } => self
                    .cuaderno
                    .poner_ahora(|a| (a.otro_reunido, a.otro_ausente) = (reunido, ausente)),
                Mensaje::Foto { foto } => self.cuaderno.recibir_foto(foto),
                Mensaje::Colgar { id } => self.cuaderno.poner_ahora(|a| {
                    a.me_llaman.take_if(|l| *l == id);
                }),
                Mensaje::Hola { .. } | Mensaje::Latido => {}
            }
        }
        let _ = s.shutdown(Shutdown::Both);
        // Sin ninguna punta del canal, el hilo que manda termina
        drop(tx);
        let mia = {
            let mut sesion = self.sesion();
            let mia = sesion.as_ref().is_some_and(|s| s.numero == numero);
            mia.then(|| sesion.take()).is_some()
        };
        let _ = manda.join();
        // Si ya la reemplazo otra, el estado lo dice la que sigue
        if mia {
            self.cuaderno.poner_conectada(false);
        }
    }

    /// Los numeros al azar, el nombre y la version de cada uno. None = no tiene la clave.
    fn saludar(&self, s: &mut TcpStream) -> Option<(Sentido, Sentido, String, u8)> {
        let plazo = Some(Duration::from_secs(5));
        s.set_read_timeout(plazo).ok()?;
        s.set_write_timeout(plazo).ok()?;
        s.set_nodelay(true).ok()?;
        let (mio, mut suyo): ([u8; 16], _) = (al_azar(), [0; 16]);
        s.write_all(&mio).ok()?;
        s.read_exact(&mut suyo).ok()?;
        let (e, b) = if self.escucha {
            (mio, suyo)
        } else {
            (suyo, mio)
        };
        let mut va = Sentido::nuevo(self.clave, self.escucha, &e, &b);
        let mut viene = Sentido::nuevo(self.clave, !self.escucha, &e, &b);
        let nombre = self.nombre.clone();
        let version = VERSION;
        va.mandar(s, &Mensaje::Hola { nombre, version })?;
        let Mensaje::Hola { nombre, version } = viene.recibir(s)? else {
            return None;
        };
        let nombre: String = (nombre.chars())
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        let nombre = match nombre.trim() {
            "" => tr("The other PC"),
            n => n,
        };
        Some((va, viene, nombre.to_string(), version))
    }

    fn mandar(
        &self,
        mut va: Sentido,
        s: &mut TcpStream,
        rx: mpsc::Receiver<Option<Mensaje>>,
        version: u8,
    ) -> Option<()> {
        // Cada una sale una vez por conexion; si no la confirman, sale de nuevo en la que sigue
        let mut salieron = HashSet::new();
        let mut dicho = (false, false);
        let (mut foto_dicha, mut sonando) = (None, None);
        loop {
            let ahora = self.cuaderno.ahora();
            let (reunido, ausente) = (ahora.yo_reunido, ahora.yo_ausente);
            if (reunido, ausente) != dicho {
                dicho = (reunido, ausente);
                va.mandar(s, &Mensaje::Estado { reunido, ausente })?;
            }
            if version >= 1 {
                if let Some(id) = sonando.take_if(|id| ahora.llamo != Some(*id)) {
                    va.mandar(s, &Mensaje::Colgar { id })?;
                }
                let foto = self.cuaderno.mi_foto();
                if foto_dicha.as_ref() != Some(&foto) {
                    foto_dicha = Some(foto.clone());
                    va.mandar(s, &Mensaje::Foto { foto })?;
                }
            }
            for n in self.cuaderno.pendientes() {
                if salieron.insert(n.id) {
                    let (id, texto, hora) = (n.id, n.texto, n.hora);
                    // Se pregunta de nuevo: se pudo llamar despues de la vuelta anterior
                    let llamada = self.cuaderno.ahora().llamo == Some(id);
                    if llamada {
                        sonando = Some(id);
                    }
                    let m = Mensaje::Nota {
                        id,
                        texto,
                        hora,
                        llamada,
                    };
                    va.mandar(s, &m)?;
                }
            }
            match rx.recv_timeout(LATIDO) {
                Ok(Some(m)) => va.mandar(s, &m)?,
                Ok(None) => {}
                Err(RecvTimeoutError::Timeout) => va.mandar(s, &Mensaje::Latido)?,
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }
}

/// Las direcciones de esta PC, una por red: con una VPN hay mas de una y el grito tiene que salir por todas.
fn direcciones() -> Vec<Ipv4Addr> {
    let nombre = std::env::var("COMPUTERNAME").unwrap_or_default();
    (nombre.as_str(), 0)
        .to_socket_addrs()
        .into_iter()
        .flatten()
        .filter_map(|d| match d {
            SocketAddr::V4(d) if !d.ip().is_loopback() => Some(*d.ip()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn pc(nombre: &str, escucha: bool, codigo: &str) -> Arc<Cuaderno> {
        let n = u64::from_le_bytes(al_azar());
        let ruta = std::env::temp_dir().join(format!("ferraria-prueba-{n}-{nombre}.dat"));
        let c = Arc::new(Cuaderno::abrir(ruta, |_| {}));
        c.cambiar(|l| {
            l.clave = clave_de(codigo);
            l.escucha = escucha;
        });
        c
    }

    fn espera(que: &str, f: impl Fn() -> bool) -> Duration {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(12), "no paso: {que}");
            std::thread::sleep(Duration::from_millis(10));
        }
        t.elapsed()
    }

    fn textos(c: &Cuaderno) -> Vec<String> {
        (c.ver().notas.iter())
            .filter(|n| !n.mia)
            .map(|n| n.texto.clone())
            .collect()
    }

    #[test]
    fn el_cifrado_cierra_y_abre() {
        let k = clave_de("ABCD-EFGH-JKLM-NPQR").unwrap();
        assert_eq!(clave_de("abcdefgh jklmnpqr"), Some(k));
        assert_eq!(clave_de("ABCD-EFGH-JKLM-NPQ"), None);
        assert_eq!(clave_de("ABCD-EFGH-JKLM-NPQ0"), None);
        assert!(clave_de(&codigo_nuevo()).is_some_and(|n| n != k));

        let mut b = cerrar(&k, b"uno", "ñandú".as_bytes()).unwrap();
        assert_eq!(abrir(&k, b"uno", &b).unwrap(), "ñandú".as_bytes());
        assert!(abrir(&k, b"dos", &b).is_none());
        assert!(abrir(&[0; 32], b"uno", &b).is_none());
        *b.last_mut().unwrap() ^= 1;
        assert!(abrir(&k, b"uno", &b).is_none());
        assert!(abrir(&k, b"uno", &b[..20]).is_none());
        // Vacio, como la respuesta al grito
        let vacio = cerrar(&k, b"x", b"").unwrap();
        assert_eq!(abrir(&k, b"x", &vacio), Some(vec![]));
        assert!(abrir(&k, b"y", &vacio).is_none());
        assert_eq!(destapar(&tapar(b"hola").unwrap()).unwrap(), b"hola");
    }

    #[test]
    fn un_mensaje_no_sirve_dos_veces_ni_de_vuelta() {
        let k = [7; 32];
        let b = cerrar(&k, &Sentido::nuevo(k, true, b"e", b"b").junto(), b"x").unwrap();
        let mut viene = Sentido::nuevo(k, true, b"e", b"b");
        assert!(abrir(&k, &viene.junto(), &b).is_some());
        assert!(abrir(&k, &viene.junto(), &b).is_none());
        assert!(abrir(&k, &Sentido::nuevo(k, false, b"e", b"b").junto(), &b).is_none());
        assert!(abrir(&k, &Sentido::nuevo(k, true, b"E", b"b").junto(), &b).is_none());
    }

    #[test]
    fn dos_pc_se_hablan() {
        let codigo = codigo_nuevo();
        let (a, b) = (pc("ana", true, &codigo), pc("beto", false, &codigo));
        // Escrita con la otra apagada: espera
        a.escribir("escrita antes");
        let ea = Enlace::nuevo(a.clone(), "Ana", 47631, true).unwrap();
        let eb = Enlace::nuevo(b.clone(), "Beto", 47631, true).unwrap();
        espera("llega la de antes", || textos(&b) == ["escrita antes"]);
        espera("se confirma", || a.pendientes().is_empty());
        assert_eq!((a.ver().otro, b.ver().otro), ("Beto".into(), "Ana".into()));

        // Conectadas, en los dos sentidos
        a.escribir("hola ñ 🐈");
        ea.despertar();
        let t = espera("va", || textos(&b).len() == 2);
        assert!(t < Duration::from_secs(1), "tardo {t:?}");
        b.escribir("respuesta");
        eb.despertar();
        espera("vuelve", || textos(&a) == ["respuesta"]);

        // En una reunion y libre de nuevo (CAE-99)
        for si in [true, false, true] {
            a.poner_ahora(|a| a.yo_reunido = si);
            ea.despertar();
            espera("se sabe", || b.otra() == Some(("Ana".into(), si)));
        }

        // La otra se apaga, se le escribe, y al volver le llega una sola vez
        drop(eb);
        assert!(!b.ahora().conectada);
        espera("se entera", || !a.ahora().conectada);
        a.escribir("mientras no estabas");
        ea.despertar();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(a.pendientes().len(), 1);
        let _eb = Enlace::nuevo(b.clone(), "Beto", 47631, true).unwrap();
        espera("llega al volver", || textos(&b).len() == 3);
        espera("se confirma", || a.pendientes().is_empty());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(textos(&b).len(), 3);
        // Al volver se entera de que sigue reunida
        assert!(b.ahora().otro_reunido);
    }

    /// CAE-110
    #[test]
    fn la_foto_y_la_llamada() {
        let codigo = codigo_nuevo();
        let (a, b) = (pc("ana", true, &codigo), pc("beto", false, &codigo));
        assert!(!a.llamar("estas?"), "no hay nadie del otro lado");
        let foto = std::env::temp_dir().join(format!("{}.png", codigo_nuevo()));
        image::RgbImage::from_pixel(300, 200, image::Rgb([200, 40, 40]))
            .save(&foto)
            .unwrap();
        let foto = crate::retrato::de_archivo(&foto).unwrap();
        a.poner_mi_foto(foto.clone());
        let ea = Enlace::nuevo(a.clone(), "Ana", 47633, true).unwrap();
        let eb = Enlace::nuevo(b.clone(), "Beto", 47633, true).unwrap();
        espera("llega la foto", || b.ver().foto == foto);
        a.poner_mi_foto(String::new());
        ea.despertar();
        espera("se saca la foto", || b.ver().foto.is_empty());

        // Llama, y contestan
        assert!(a.llamar("estas?"));
        ea.despertar();
        espera("suena", || b.ahora().me_llaman.is_some());
        assert!(b.contestar("si"));
        eb.despertar();
        espera("se entera", || a.ahora().llamo.is_none());
        assert_eq!(
            (textos(&b), textos(&a)),
            (vec!["estas?".into()], vec!["si".into()])
        );
        assert!(b.ver().notas.iter().all(|n| n.vista) && !b.contestar("de nuevo"));

        // Llama y se arrepiente: deja de sonar, y la pregunta queda sin ver
        assert!(a.llamar("y ahora?"));
        ea.despertar();
        espera("suena", || b.ahora().me_llaman.is_some());
        a.poner_ahora(|a| a.llamo = None);
        ea.despertar();
        espera("deja de sonar", || b.ahora().me_llaman.is_none());
        assert!(b.ver().notas.iter().any(|n| !n.vista));
    }

    /// Una PC sin actualizar y una actualizada se entienden (CAE-110).
    #[test]
    fn se_entiende_con_la_version_anterior() {
        #[derive(Serialize, Deserialize)]
        enum Viejo {
            Hola { nombre: String },
            Nota { id: u64, texto: String, hora: i64 },
        }
        let ida = |m: &Mensaje| serde_json::from_slice::<Viejo>(&serde_json::to_vec(m).unwrap());
        let hola = Mensaje::Hola {
            nombre: "Ana".into(),
            version: VERSION,
        };
        assert!(matches!(ida(&hola), Ok(Viejo::Hola { .. })));
        let nota = Mensaje::Nota {
            id: 1,
            texto: "x".into(),
            hora: 2,
            llamada: true,
        };
        assert!(matches!(ida(&nota), Ok(Viejo::Nota { id: 1, .. })));
        let vuelta = |v: &Viejo| serde_json::from_slice(&serde_json::to_vec(v).unwrap()).unwrap();
        let nombre = "Ana".into();
        assert!(matches!(
            vuelta(&Viejo::Hola { nombre }),
            Mensaje::Hola { version: 0, .. }
        ));
        let (id, texto, hora) = (1, "x".into(), 2);
        assert!(matches!(
            vuelta(&Viejo::Nota { id, texto, hora }),
            Mensaje::Nota { llamada: false, .. }
        ));
    }

    #[test]
    fn con_otro_codigo_no_entra() {
        let (a, b) = (
            pc("ana", true, &codigo_nuevo()),
            pc("intruso", false, &codigo_nuevo()),
        );
        a.escribir("secreta");
        let _ea = Enlace::nuevo(a.clone(), "Ana", 47632, true).unwrap();
        let eb = Enlace::nuevo(b.clone(), "X", 47632, true).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        // Ni aunque sepa adonde conectarse
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, 47632)).unwrap();
        assert!(eb.0.saludar(&mut s).is_none());
        assert!(!a.ahora().conectada && !b.ahora().conectada);
        assert!(textos(&b).is_empty() && a.pendientes().len() == 1);
    }

    /// No es una prueba: hace de la otra PC para mirar las notitas en pantalla. Con Ferraria abierto con
    /// FERRARIA_ENSAYO=1: NOTAS_CODIGO=... cargo test -- --ignored --nocapture otra_pc
    /// Vive NOTAS_SEGUNDOS, se presenta como Ana y contesta "Got it: ..." a cada una. Con una que diga "meeting",
    /// entra o sale de una reunion; con una que diga "call", llama ella. NOTAS_FOTO es la ruta de su foto.
    /// Con NOTAS_LLAMA llama sola, cada esos segundos.
    #[test]
    #[ignore]
    fn otra_pc_de_mentira() {
        let codigo = std::env::var("NOTAS_CODIGO").unwrap();
        let segundos = std::env::var("NOTAS_SEGUNDOS").map_or(60, |s| s.parse().unwrap());
        let a = pc("ana", std::env::var_os("NOTAS_BUSCA").is_none(), &codigo);
        if let Some(f) = std::env::var_os("NOTAS_FOTO") {
            a.poner_mi_foto(crate::retrato::de_archivo(f.as_ref()).unwrap());
        }
        let e = Enlace::nuevo(a.clone(), "Ana", PUERTO, true).unwrap();
        a.escribir("Are you coming down for dinner? I made pizza and it is getting cold");
        let (mut vistas, mut preguntas) = (0, 0);
        let llama = std::env::var("NOTAS_LLAMA").map_or(0, |s| s.parse::<u64>().unwrap() * 10);
        for i in 1..=segundos * 10 {
            if llama > 0 && i % llama == 0 {
                println!("llama: {}", a.llamar("Are you there?"));
                e.despertar();
            }
            let t = textos(&a);
            for n in &t[vistas..] {
                println!("llego: {n}");
                if n.contains("call") {
                    a.llamar("Are you there?");
                } else if n.contains("there") {
                    // Una llamada: la primera la contesta al rato, la que sigue no
                    preguntas += 1;
                    if preguntas % 2 == 1 {
                        std::thread::sleep(Duration::from_secs(5));
                        a.escribir("Yes");
                    }
                } else {
                    a.escribir(&format!("Got it: {n}"));
                }
                if n.contains("meeting") {
                    a.poner_ahora(|a| a.yo_reunido = !a.yo_reunido);
                }
                e.despertar();
            }
            vistas = t.len();
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("sin confirmar: {}", a.pendientes().len());
    }
}
