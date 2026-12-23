//! Gmail para /mail: entrar con Google, traer la lista, buscar y leer (CAE-152); archivar, borrar y mandar (CAE-154).
//!
//! - La contrasena se escribe en la pagina de Google, en el navegador. Google contesta a una direccion de esta PC
//!   (127.0.0.1) con un codigo que solo sirve junto con el secreto que Ferraria invento para esa vez (PKCE).
//! - Lo que queda guardado es el permiso, en ferraria-correo.dat, cifrado con la cuenta de Windows. Los mails no se
//!   escriben en el disco: asi lo dice la politica de privacidad (sitio/privacy.html).
//! - El registro de Ferraria en Google no esta en el repo: la version publicada lo trae adentro, desde un secreto de
//!   GitHub (CAE-156), y una compilada en casa lo lee de ferraria-google.json, al lado de ferraria.toml. Dice que
//!   programa es, no abre ninguna cuenta. Sin ninguno de los dos, /mail no aparece.

use crate::adjuntos::{self, Archivo};
use crate::idioma::tr;
use crate::notas_red::{al_azar, destapar, tapar};
use crate::web::{escapar, Servidor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::core::w;

const PERMISO: &str = "https://www.googleapis.com/auth/gmail.modify";
/// Lo que se le pide a quien conecta el calendario (CAE-140): verlo y nada mas.
const CALENDARIO: &str = "https://www.googleapis.com/auth/calendar.readonly";
/// La bandeja sin las promociones ni lo social (CAE-155).
const PRINCIPAL: &str = "&q=-category%3Apromotions%20-category%3Asocial";
/// De cuantos sin leer se trae quien los manda.
pub const ULTIMOS: usize = 8;
/// Cuantos trae cada vez.
pub const TANDA: usize = 50;
/// Lo que se espera a que la persona termine en el navegador.
const PACIENCIA: Duration = Duration::from_secs(5 * 60);
/// Mas largo que esto se corta: dibujarlo entero trabaria la ventana.
const LARGO: usize = 40_000;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Fallo {
    /// No se pudo hablar con Google
    SinRed,
    /// Google pide entrar de nuevo
    Afuera,
    /// Se cancelo, o paso el tiempo
    Cancelado,
    /// Entro sin dar el permiso, o el que hay es el de antes, que solo leia
    SinPermiso,
    /// Demasiados pedidos juntos
    Apurado,
    /// No se pudo leer un archivo de los que se mandan
    SinArchivo,
    Otro(u32),
}

#[derive(Serialize, Deserialize, Clone)]
struct Guardada {
    correo: String,
    permiso: String,
    /// El permiso es el que deja archivar y mandar. Los de CAE-152 no lo dicen: solo leen
    #[serde(default)]
    maneja: bool,
}

struct Registro {
    id: String,
    secreto: String,
}

/// El que puso GitHub al compilar la version (.github/workflows/version.yml).
const DE_FABRICA: Option<&str> = option_env!("FERRARIA_GOOGLE");

impl Registro {
    fn leer(json: &[u8]) -> Option<Self> {
        let v: Value = serde_json::from_slice(json).ok()?;
        let dato = |n: &str| Some(v["installed"][n].as_str()?.to_string());
        Some(Self {
            id: dato("client_id")?,
            secreto: dato("client_secret")?,
        })
    }

    /// El archivo de esta PC gana; si falta o esta mal, el de fabrica.
    fn elegir(archivo: Option<&[u8]>, de_fabrica: Option<&str>) -> Option<Self> {
        (archivo.and_then(Self::leer)).or_else(|| Self::leer(de_fabrica?.as_bytes()))
    }
}

/// Un mail en la lista.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Llegado {
    pub clave: String,
    pub hilo: String,
    pub de: String,
    pub correo: String,
    pub asunto: String,
    /// Las direcciones a las que se lo mandaron, en minuscula
    pub destinos: Vec<String>,
    pub resumen: String,
    /// En ms desde 1970
    pub cuando: i64,
    pub nueva: bool,
    pub en_bandeja: bool,
    /// Ni promocion ni social
    pub principal: bool,
}

/// Los que estan sin leer en la bandeja.
pub struct SinLeer {
    pub cuantos: i32,
    /// Del mas nuevo al mas viejo; si `todas` es false, solo los primeros
    pub claves: Vec<String>,
    pub todas: bool,
    /// Los ultimos que no se conocian
    pub mails: Vec<Llegado>,
    /// El numero que cambia cada vez que algo cambia en esa cuenta
    pub historia: String,
}

pub struct Tanda {
    pub mails: Vec<Llegado>,
    /// Con que pedir los que siguen
    pub sigue: Option<String>,
    /// Los que hay sin leer en la bandeja, si se pregunto
    pub sin_leer: Option<i32>,
}

/// Un archivo que trae un mail.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Adjunto {
    /// Ya sin nada raro (ver `adjuntos::nombre`)
    pub nombre: String,
    pub bytes: u64,
    /// Con que se pide. Los muy chicos vienen con el mail, en base64
    pub clave: String,
    pub datos: String,
}

#[derive(Default, Debug, PartialEq)]
pub struct Cuerpo {
    pub texto: String,
    pub con_fotos: bool,
    pub adjuntos: Vec<Adjunto>,
    /// Donde pide que le contesten, si no es de donde lo mando
    pub responder_a: String,
    /// Con que se arma la conversacion al contestar
    pub mensaje: String,
    pub referencias: String,
}

/// Una direccion desde la que se puede mandar, con el nombre que lleva.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Remitente {
    pub correo: String,
    pub nombre: String,
    /// La firma que tiene en Gmail, sin su diseno
    pub firma: String,
}

/// Lo que se manda.
#[derive(Default)]
pub struct Carta {
    pub de: Remitente,
    pub para: String,
    pub asunto: String,
    pub texto: String,
    /// La conversacion, si es una respuesta: su clave en esa cuenta, a que mail contesta y los de antes
    pub hilo: String,
    pub mensaje: String,
    pub referencias: String,
    pub archivos: Vec<Archivo>,
}

/// Las cuentas de Google de esta PC para una cosa: los mails, o el calendario.
pub struct Correo {
    /// Lo que se le pide a Google
    permiso: &'static str,
    registro: Registro,
    ruta: PathBuf,
    cuentas: Mutex<Vec<Guardada>>,
    /// Los pases de cada cuenta, que duran una hora: solo en memoria
    pases: Mutex<HashMap<String, (String, Instant)>>,
    gmail: Servidor,
    cancelar: AtomicBool,
}

fn cerrojo<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Correo {
    /// None = esta PC no tiene el registro de Google.
    pub fn abrir(carpeta: &Path) -> Option<Self> {
        let gmail = Servidor::nuevo(w!("gmail.googleapis.com"))?;
        Self::con(carpeta, PERMISO, "ferraria-correo.dat", gmail)
    }

    /// Las del calendario van aparte: entrar o salir de unas no toca a las otras.
    pub fn del_calendario(carpeta: &Path) -> Option<Self> {
        let google = Servidor::nuevo(w!("www.googleapis.com"))?;
        Self::con(carpeta, CALENDARIO, "ferraria-calendario.dat", google)
    }

    fn con(carpeta: &Path, permiso: &'static str, donde: &str, gmail: Servidor) -> Option<Self> {
        let archivo = std::fs::read(carpeta.join("ferraria-google.json")).ok();
        let registro = Registro::elegir(archivo.as_deref(), DE_FABRICA)?;
        let ruta = carpeta.join(donde);
        let cuentas = std::fs::read(&ruta)
            .ok()
            .and_then(|b| serde_json::from_slice(&destapar(&b)?).ok())
            .unwrap_or_default();
        Some(Self {
            permiso,
            registro,
            ruta,
            cuentas: Mutex::new(cuentas),
            pases: Mutex::default(),
            gmail,
            cancelar: AtomicBool::new(false),
        })
    }

    /// Las cuentas y si se pueden manejar, o solo leer.
    pub fn cuentas(&self) -> Vec<(String, bool)> {
        (cerrojo(&self.cuentas).iter())
            .map(|c| (c.correo.clone(), c.maneja))
            .collect()
    }

    /// Escribe al lado y cambia de una: si se corta la luz, queda lo de antes.
    fn guardar(&self, v: &[Guardada]) -> bool {
        let nuevo = self.ruta.with_extension("nuevo");
        serde_json::to_vec(v)
            .ok()
            .and_then(|t| tapar(&t))
            .is_some_and(|b| {
                std::fs::write(&nuevo, b).is_ok() && std::fs::rename(&nuevo, &self.ruta).is_ok()
            })
    }

    /// Borra el permiso de esta PC.
    pub fn olvidar(&self, correo: &str) {
        let mut c = cerrojo(&self.cuentas);
        c.retain(|c| c.correo != correo);
        if c.is_empty() {
            let _ = std::fs::remove_file(&self.ruta);
        } else {
            self.guardar(&c);
        }
        cerrojo(&self.pases).remove(correo);
    }

    // --- Entrar ---

    pub fn cancelar(&self) {
        self.cancelar.store(true, Ordering::Relaxed);
    }

    /// Abre el navegador y espera. Tarda lo que tarde la persona: va en un hilo aparte. Devuelve la cuenta.
    pub fn entrar(&self, sugerida: &str) -> Result<String, Fallo> {
        self.cancelar.store(false, Ordering::Relaxed);
        let escucha = TcpListener::bind("127.0.0.1:0").map_err(|_| Fallo::Otro(0))?;
        let puerto = escucha.local_addr().map_err(|_| Fallo::Otro(0))?.port();
        let vuelta = format!("http://127.0.0.1:{puerto}");
        let (secreto, estado) = (base64(&al_azar::<32>()), base64(&al_azar::<16>()));
        let mut pagina = format!(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={estado}&access_type=offline&prompt={}",
            escapar(&self.registro.id),
            escapar(&vuelta),
            escapar(self.permiso),
            base64(&huella(secreto.as_bytes()).ok_or(Fallo::Otro(0))?),
            escapar(match self.permiso {
                // Con una de los mails ya se sabe cual es: va directo a pedir el permiso
                CALENDARIO if !sugerida.is_empty() => "consent",
                _ => "consent select_account",
            }),
        );
        if !sugerida.is_empty() {
            pagina += &format!("&login_hint={}", escapar(sugerida));
        }
        crate::sistema::abrir(&pagina);
        let codigo = esperar(&escucha, &estado, &self.cancelar, PACIENCIA)?;
        let v = self.pase(&format!(
            "grant_type=authorization_code&code={}&code_verifier={secreto}&redirect_uri={}",
            escapar(&codigo),
            escapar(&vuelta),
        ))?;
        // En la pagina de Google se puede destildar el permiso y seguir igual
        if !v["scope"]
            .as_str()
            .unwrap_or_default()
            .contains(self.permiso)
        {
            return Err(Fallo::SinPermiso);
        }
        let (Some(pase), Some(permiso)) = (v["access_token"].as_str(), v["refresh_token"].as_str())
        else {
            return Err(Fallo::Otro(0));
        };
        let (donde, dato) = match self.permiso {
            // El calendario principal lleva la direccion de la cuenta
            CALENDARIO => ("/calendar/v3/users/me/calendarList/primary", "id"),
            _ => ("/gmail/v1/users/me/profile", "emailAddress"),
        };
        let quien = self.con_pase(pase, donde, None)?;
        let correo = quien[dato].as_str().ok_or(Fallo::Otro(0))?;
        {
            let mut c = cerrojo(&self.cuentas);
            let nueva = Guardada {
                correo: correo.into(),
                permiso: permiso.into(),
                maneja: true,
            };
            match c.iter_mut().find(|c| c.correo == correo) {
                Some(c) => *c = nueva,
                None => c.push(nueva),
            }
            if !self.guardar(&c) {
                crate::registro::anotar("correo: no se pudo guardar el permiso");
            }
        }
        self.recordar(correo, pase, &v);
        Ok(correo.into())
    }

    /// Le pide un pase a Google. En `que`, de donde sale.
    fn pase(&self, que: &str) -> Result<Value, Fallo> {
        let cuerpo = format!(
            "{que}&client_id={}&client_secret={}",
            escapar(&self.registro.id),
            escapar(&self.registro.secreto)
        );
        let r = Servidor::nuevo(w!("oauth2.googleapis.com"))
            .and_then(|s| {
                s.pedir(
                    "/token",
                    "Content-Type: application/x-www-form-urlencoded\r\n",
                    Some(&cuerpo),
                    256 * 1024,
                )
            })
            .ok_or(Fallo::SinRed)?;
        let v: Value = serde_json::from_slice(&r.1).unwrap_or_default();
        match r.0 {
            200 => Ok(v),
            400 | 401 if v["error"] == "invalid_grant" => Err(Fallo::Afuera),
            c => {
                // Solo el nombre del error: nada de la cuenta
                let e = v["error"].as_str().unwrap_or_default();
                crate::registro::anotar(&format!("correo: Google contesto {c} {e}"));
                Err(Fallo::Otro(c))
            }
        }
    }

    fn recordar(&self, correo: &str, pase: &str, v: &Value) {
        // Un minuto antes de que venza ya se pide otro
        let dura = v["expires_in"].as_u64().unwrap_or(0).saturating_sub(60);
        let hasta = Instant::now() + Duration::from_secs(dura);
        cerrojo(&self.pases).insert(correo.into(), (pase.into(), hasta));
    }

    fn pase_de(&self, correo: &str) -> Result<String, Fallo> {
        if let Some((p, hasta)) = cerrojo(&self.pases).get(correo) {
            if Instant::now() < *hasta {
                return Ok(p.clone());
            }
        }
        let permiso = (cerrojo(&self.cuentas).iter())
            .find(|c| c.correo == correo)
            .map(|c| c.permiso.clone())
            .ok_or(Fallo::Afuera)?;
        let v = self.pase(&format!(
            "grant_type=refresh_token&refresh_token={}",
            escapar(&permiso)
        ))?;
        let pase = v["access_token"].as_str().ok_or(Fallo::Otro(0))?;
        self.recordar(correo, pase, &v);
        Ok(pase.into())
    }

    // --- Leer ---

    /// Con `json` manda eso; si no, solo pide.
    fn con_pase(&self, pase: &str, ruta: &str, json: Option<&str>) -> Result<Value, Fallo> {
        self.con_pase_de(pase, ruta, "application/json", json, 16 * 1024 * 1024)
    }

    fn con_pase_de(
        &self,
        pase: &str,
        ruta: &str,
        tipo: &str,
        cuerpo: Option<&str>,
        tope: usize,
    ) -> Result<Value, Fallo> {
        let r = (self.gmail)
            .pedir(
                ruta,
                &format!("Authorization: Bearer {pase}\r\nContent-Type: {tipo}\r\n"),
                cuerpo,
                tope,
            )
            .ok_or(Fallo::SinRed)?;
        let dice = |t| String::from_utf8_lossy(&r.1).contains(t);
        match r.0 {
            // Al cambiar algo contesta vacio
            200..=299 if r.1.is_empty() => Ok(Value::Null),
            200..=299 => serde_json::from_slice(&r.1).map_err(|_| Fallo::Otro(r.0)),
            401 => Err(Fallo::Afuera),
            403 if dice("ateLimitExceeded") => Err(Fallo::Apurado),
            403 if dice("SCOPE_INSUFFICIENT") || dice("insufficientPermissions") => {
                Err(Fallo::SinPermiso)
            }
            429 => Err(Fallo::Apurado),
            c => Err(Fallo::Otro(c)),
        }
    }

    /// Con la ruta entera, para lo que no es Gmail.
    pub fn del_servidor(&self, correo: &str, ruta: &str) -> Result<Value, Fallo> {
        self.insistir(correo, |pase| self.con_pase(pase, ruta, None))
    }

    fn pedir(&self, correo: &str, ruta: &str) -> Result<Value, Fallo> {
        self.hablar(correo, ruta, None)
    }

    fn hablar(&self, correo: &str, ruta: &str, json: Option<&str>) -> Result<Value, Fallo> {
        let ruta = format!("/gmail/v1/users/me/{ruta}");
        self.insistir(correo, |pase| self.con_pase(pase, &ruta, json))
    }

    fn insistir(
        &self,
        correo: &str,
        que: impl Fn(&str) -> Result<Value, Fallo>,
    ) -> Result<Value, Fallo> {
        match que(&self.pase_de(correo)?) {
            // El pase no va mas: con otro, una sola vez
            Err(Fallo::Afuera) => {
                cerrojo(&self.pases).remove(correo);
                que(&self.pase_de(correo)?)
            }
            r => r,
        }
    }

    /// Los de la bandeja de entrada, los mas nuevos primero, desde esa pagina.
    pub fn bandeja(
        &self,
        correo: &str,
        principal: bool,
        pagina: Option<&str>,
    ) -> Result<Tanda, Fallo> {
        let cuales = format!("labelIds=INBOX{}", if principal { PRINCIPAL } else { "" });
        let mut t = self.tanda(correo, &cuales, pagina)?;
        if pagina.is_none() {
            t.sin_leer = Some(self.contar(correo, principal)?.0);
        }
        Ok(t)
    }

    /// Solo los sin leer de la bandeja de entrada, desde esa pagina (CAE-176).
    pub fn no_leidos(
        &self,
        correo: &str,
        principal: bool,
        pagina: Option<&str>,
    ) -> Result<Tanda, Fallo> {
        let q = if principal { PRINCIPAL } else { "" };
        self.tanda(
            correo,
            &format!("labelIds=INBOX&labelIds=UNREAD{q}"),
            pagina,
        )
    }

    /// Cuantos hay sin leer, las claves de los primeros 500 y si son todas.
    fn contar(&self, correo: &str, principal: bool) -> Result<(i32, Vec<String>, bool), Fallo> {
        let q = if principal { PRINCIPAL } else { "" };
        let v = self.pedir(
            correo,
            &format!("messages?maxResults=500&fields=nextPageToken,messages/id&labelIds=INBOX&labelIds=UNREAD{q}"),
        )?;
        let ids = v["messages"].as_array().into_iter().flatten();
        let claves: Vec<_> = ids
            .filter_map(|m| m["id"].as_str().map(String::from))
            .collect();
        let todas = v["nextPageToken"].is_null();
        let mut cuantos = claves.len() as i32;
        if !todas && !principal {
            let v = self.pedir(correo, "labels/INBOX")?;
            cuantos = v["messagesUnread"].as_i64().map_or(cuantos, |n| n as i32);
        }
        Ok((cuantos, claves, todas))
    }

    /// Para saber si llego algo, sin traer la bandeja. None = nada cambio desde `historia`: es un solo pedido, y la
    /// respuesta no llega a 200 letras.
    pub fn sin_leer(
        &self,
        correo: &str,
        principal: bool,
        conocidos: &HashSet<String>,
        historia: &str,
    ) -> Result<Option<SinLeer>, Fallo> {
        // Antes que los mails: si cambia algo en el medio, se ve la proxima
        let v = self.pedir(correo, "profile")?;
        let nueva = v["historyId"].as_str().unwrap_or_default().to_string();
        if !nueva.is_empty() && nueva == historia {
            return Ok(None);
        }
        let (cuantos, claves, todas) = self.contar(correo, principal)?;
        let faltan: Vec<&str> = (claves.iter().take(ULTIMOS))
            .filter(|c| !conocidos.contains(*c))
            .map(String::as_str)
            .collect();
        let mails = self.encabezados(correo, &faltan)?;
        Ok(Some(SinLeer {
            cuantos,
            claves,
            todas,
            mails,
            historia: nueva,
        }))
    }

    /// Los que encuentra Gmail, esten donde esten.
    pub fn buscar(&self, correo: &str, que: &str) -> Result<Tanda, Fallo> {
        self.tanda(correo, &format!("q={}", escapar(que)), None)
    }

    fn tanda(&self, correo: &str, cuales: &str, pagina: Option<&str>) -> Result<Tanda, Fallo> {
        let mut ruta = format!("messages?maxResults={TANDA}&{cuales}");
        if let Some(p) = pagina {
            ruta += &format!("&pageToken={}", escapar(p));
        }
        let v = self.pedir(correo, &ruta)?;
        let claves: Vec<&str> = (v["messages"].as_array().into_iter().flatten())
            .filter_map(|m| m["id"].as_str())
            .collect();
        Ok(Tanda {
            mails: self.encabezados(correo, &claves)?,
            sigue: v["nextPageToken"].as_str().map(Into::into),
            sin_leer: None,
        })
    }

    /// Quien los manda, el asunto y como empiezan.
    fn encabezados(&self, correo: &str, claves: &[&str]) -> Result<Vec<Llegado>, Fallo> {
        // La lista trae solo las claves. De a cuatro a la vez, por la misma conexion
        let (va, hechos) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|s| {
            for _ in 0..claves.len().min(4) {
                s.spawn(|| {
                    while let Some(c) = claves.get(va.fetch_add(1, Ordering::Relaxed)) {
                        let r = self.pedir(
                            correo,
                            &format!("messages/{c}?format=metadata&metadataHeaders=From&metadataHeaders=Subject&metadataHeaders=To&metadataHeaders=Cc"),
                        );
                        let mal = r.as_ref().is_err_and(|f| *f != Fallo::Otro(404));
                        cerrojo(&hechos).push(r);
                        if mal {
                            va.store(claves.len(), Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        let mut mails = Vec::new();
        for r in hechos.into_inner().unwrap_or_default() {
            match r {
                Ok(v) => mails.extend(llegado(&v)),
                // Se borro justo en el medio
                Err(Fallo::Otro(404)) => {}
                Err(f) => return Err(f),
            }
        }
        mails.sort_by_key(|m| std::cmp::Reverse(m.cuando));
        Ok(mails)
    }

    pub fn leer(&self, correo: &str, clave: &str) -> Result<Cuerpo, Fallo> {
        let v = self.pedir(correo, &format!("messages/{clave}?format=full"))?;
        Ok(cuerpo(&v["payload"]))
    }

    /// Lo que tiene adentro un archivo de ese mail (CAE-158).
    pub fn adjunto(&self, correo: &str, mail: &str, a: &Adjunto) -> Result<Vec<u8>, Fallo> {
        if a.clave.is_empty() {
            // Vino con el mail. Vacio de verdad, o Gmail no dice con que pedirlo
            return match a.datos.as_str() {
                "" if a.bytes > 0 => Err(Fallo::Otro(0)),
                d => Ok(de_base64(d)),
            };
        }
        let ruta = format!(
            "/gmail/v1/users/me/messages/{mail}/attachments/{}",
            escapar(&a.clave)
        );
        // Lo que se recibe puede medir mas de lo que se deja mandar
        const MUCHO: usize = 80 * 1024 * 1024;
        let v = self.insistir(correo, |pase| {
            self.con_pase_de(pase, &ruta, "application/json", None, MUCHO)
        })?;
        v["data"].as_str().map(de_base64).ok_or(Fallo::Otro(0))
    }

    // --- Cambiar y mandar (CAE-154) ---

    /// Les pone y les saca marcas a esos mails: INBOX, UNREAD, TRASH.
    pub fn marcar(
        &self,
        correo: &str,
        claves: &[String],
        pone: &[&str],
        saca: &[&str],
    ) -> Result<(), Fallo> {
        // Gmail acepta hasta mil por vez
        for c in claves.chunks(1000) {
            let j = serde_json::json!({ "ids": c, "addLabelIds": pone, "removeLabelIds": saca });
            self.hablar(correo, "messages/batchModify", Some(&j.to_string()))?;
        }
        Ok(())
    }

    /// Todos los de la bandeja, tambien los que no se bajaron.
    pub fn todo_leido(&self, correo: &str, principal: bool) -> Result<(), Fallo> {
        let q = if principal { PRINCIPAL } else { "" };
        let (mut claves, mut pagina) = (Vec::new(), String::new());
        loop {
            let v = self.pedir(
                correo,
                &format!("messages?maxResults=500&labelIds=INBOX&labelIds=UNREAD{q}{pagina}"),
            )?;
            let ids = v["messages"].as_array().into_iter().flatten();
            claves.extend(ids.filter_map(|m| m["id"].as_str().map(String::from)));
            let Some(p) = v["nextPageToken"].as_str() else {
                break;
            };
            pagina = format!("&pageToken={}", escapar(p));
        }
        self.marcar(correo, &claves, &[], &["UNREAD"])
    }

    /// Las direcciones desde las que esa cuenta puede mandar; primero la que usa siempre.
    pub fn remitentes(&self, correo: &str) -> Result<Vec<Remitente>, Fallo> {
        Ok(remitentes(&self.pedir(correo, "settings/sendAs")?))
    }

    pub fn mandar(&self, correo: &str, c: &Carta) -> Result<(), Fallo> {
        let mut j = serde_json::json!({});
        if !c.hilo.is_empty() {
            j["threadId"] = c.hilo.as_str().into();
        }
        if !c.archivos.is_empty() {
            // Adentro del JSON no entran mas de 5 MB: va por la puerta de los grandes, los datos y el mail
            let mail = armada(c).ok_or(Fallo::SinArchivo)?;
            let corte = corte();
            let todo = format!("--{corte}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{j}\r\n--{corte}\r\nContent-Type: message/rfc822\r\n\r\n{mail}\r\n--{corte}--\r\n");
            drop(mail);
            let ruta = "/upload/gmail/v1/users/me/messages/send?uploadType=multipart";
            let tipo = format!("multipart/related; boundary=\"{corte}\"");
            self.insistir(correo, |pase| {
                self.con_pase_de(pase, ruta, &tipo, Some(&todo), 1024 * 1024)
            })?;
            return Ok(());
        }
        let mail = armada(c).ok_or(Fallo::SinArchivo)?;
        j["raw"] = base64(mail.as_bytes()).into();
        self.hablar(correo, "messages/send", Some(&j.to_string()))?;
        Ok(())
    }
}

fn remitentes(v: &Value) -> Vec<Remitente> {
    let mut r: Vec<_> = (v["sendAs"].as_array().into_iter().flatten())
        // Las que no se confirmaron, Gmail no las deja usar
        .filter(|a| a["isPrimary"] == true || a["verificationStatus"] == "accepted")
        .collect();
    r.sort_by_key(|a| a["isDefault"] != true);
    let t = |v: &Value| v.as_str().unwrap_or_default().to_string();
    (r.into_iter())
        .map(|a| Remitente {
            correo: t(&a["sendAsEmail"]),
            nombre: t(&a["displayName"]),
            firma: de_html(a["signature"].as_str().unwrap_or_default()),
        })
        .collect()
}

/// Lo que separa las partes de un mail: algo que no puede estar adentro de ninguna.
fn corte() -> String {
    format!("ferraria_{}", base64(&al_azar::<24>()))
}

/// El base64 en renglones.
fn en_renglones(t: &mut String, b: &[u8]) {
    let b = base64_de_mail(b);
    t.reserve(b.len() + b.len() / 38 + 2);
    let mut resto = b.as_str();
    while !resto.is_empty() {
        let (r, sigue) = resto.split_at(resto.len().min(76));
        t.push_str(r);
        t.push_str("\r\n");
        resto = sigue;
    }
}

/// El nombre de un archivo con cualquier letra (RFC 2231), en pedazos cortos.
fn nombre_que_viaja(n: &str) -> String {
    let llano = |c: char| c.is_ascii_alphanumeric() || "-_. ()".contains(c);
    if n.len() <= 60 && n.chars().all(llano) {
        return format!(";\r\n filename=\"{n}\"");
    }
    let (mut partes, mut va) = (Vec::new(), String::new());
    for c in n.chars() {
        let c = escapar(c.encode_utf8(&mut [0; 4]));
        if va.len() + c.len() > 50 {
            partes.push(std::mem::take(&mut va));
        }
        va += &c;
    }
    partes.push(va);
    (partes.iter().enumerate())
        .map(|(i, p)| {
            let idioma = if i == 0 { "UTF-8''" } else { "" };
            format!(";\r\n filename*{i}*={idioma}{p}")
        })
        .collect()
}

/// El mail como viaja (RFC 5322). None = no se pudo leer un archivo.
fn armada(c: &Carta) -> Option<String> {
    // Nada de lo escrito puede agregar un encabezado
    let uno = |t: &str| t.replace(['\r', '\n'], " ").trim().to_string();
    let mut t = match c.de.nombre.as_str() {
        "" => format!("From: {}\r\n", uno(&c.de.correo)),
        n => format!("From: {} <{}>\r\n", codificado(&uno(n)), uno(&c.de.correo)),
    };
    t += &format!("To: {}\r\n", uno(&c.para));
    t += &format!("Subject: {}\r\n", codificado(&uno(&c.asunto)));
    if !c.mensaje.is_empty() {
        let m = uno(&c.mensaje);
        t += &format!("In-Reply-To: {m}\r\n");
        // Una por renglon: un renglon no puede pasar de 998
        let todas = format!("{} {m}", uno(&c.referencias));
        let todas: Vec<_> = todas.split_whitespace().collect();
        t += &format!("References: {}\r\n", todas.join("\r\n "));
    }
    t += "MIME-Version: 1.0\r\n";
    let corte = corte();
    if !c.archivos.is_empty() {
        t += &format!(
            "Content-Type: multipart/mixed;\r\n boundary=\"{corte}\"\r\n\r\n--{corte}\r\n"
        );
    }
    t += "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n";
    let texto = c.texto.replace("\r\n", "\n").replace('\n', "\r\n");
    en_renglones(&mut t, texto.as_bytes());
    for a in &c.archivos {
        let b = std::fs::read(&a.ruta).ok()?;
        t += &format!(
            "--{corte}\r\nContent-Type: {}\r\nContent-Disposition: attachment{}\r\nContent-Transfer-Encoding: base64\r\n\r\n",
            adjuntos::tipo(&a.nombre),
            nombre_que_viaja(&a.nombre)
        );
        en_renglones(&mut t, &b);
    }
    if !c.archivos.is_empty() {
        t += &format!("--{corte}--\r\n");
    }
    Some(t)
}

/// El base64 comun, con su relleno.
fn base64_de_mail(b: &[u8]) -> String {
    let mut t = base64(b).replace('-', "+").replace('_', "/");
    while !t.len().is_multiple_of(4) {
        t.push('=');
    }
    t
}

/// Un encabezado con cualquier letra (RFC 2047), en pedazos de menos de 75.
fn codificado(t: &str) -> String {
    if t.is_empty() {
        return String::new();
    }
    let (mut partes, mut va) = (Vec::new(), String::new());
    for c in t.chars() {
        if va.len() + c.len_utf8() > 42 {
            partes.push(std::mem::take(&mut va));
        }
        va.push(c);
    }
    partes.push(va);
    let v: Vec<_> = (partes.iter())
        .map(|p| format!("=?UTF-8?B?{}?=", base64_de_mail(p.as_bytes())))
        .collect();
    v.join("\r\n ")
}

/// La pagina de Gmail con ese mail, en esa cuenta.
pub fn en_el_navegador(correo: &str, hilo: &str) -> String {
    format!(
        "https://mail.google.com/mail/?authuser={}#all/{hilo}",
        escapar(correo)
    )
}

// --- La vuelta del navegador ---

fn esperar(
    escucha: &TcpListener,
    estado: &str,
    cancelar: &AtomicBool,
    cuanto: Duration,
) -> Result<String, Fallo> {
    let hasta = Instant::now() + cuanto;
    escucha.set_nonblocking(true).map_err(|_| Fallo::Otro(0))?;
    while Instant::now() < hasta && !cancelar.load(Ordering::Relaxed) {
        match escucha.accept() {
            Ok((c, _)) => {
                if let Some(r) = atender(c, estado) {
                    return r;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    Err(Fallo::Cancelado)
}

/// None = era otra cosa (el navegador pide tambien el icono): se sigue esperando.
fn atender(mut c: TcpStream, estado: &str) -> Option<Result<String, Fallo>> {
    c.set_nonblocking(false).ok()?;
    c.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let (mut todo, mut parte) = (Vec::new(), [0; 2048]);
    while !todo.windows(4).any(|v| v == b"\r\n\r\n") && todo.len() < 16 * 1024 {
        match c.read(&mut parte) {
            Ok(n) if n > 0 => todo.extend_from_slice(&parte[..n]),
            _ => break,
        }
    }
    let pedido = String::from_utf8_lossy(&todo);
    let r = vuelta(pedido.lines().next().unwrap_or_default(), estado);
    let (titulo, detalle) = match &r {
        Some(Ok(_)) => (
            "You're almost there",
            "You can close this tab and go back to Ferraria.",
        ),
        Some(Err(_)) => (
            "Ferraria was not connected",
            "You can close this tab. Nothing was saved.",
        ),
        None => ("Nothing here", ""),
    };
    let (titulo, detalle) = (tr(titulo), tr(detalle));
    let html = format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Ferraria</title><style>body{{margin:0;min-height:100dvh;display:grid;place-content:center;text-align:center;background:#1a1213;color:#f1e3e4;font:18px/1.6 'Segoe UI Variable','Segoe UI',sans-serif}}h1{{margin:0;font-size:36px;letter-spacing:-.02em}}p{{margin:8px 0;color:#cdb8ba}}</style><div><h1>{titulo}</h1><p>{detalle}</p></div></html>"
    );
    let codigo = if r.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let _ = write!(
        c,
        "HTTP/1.1 {codigo}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    r
}

/// Lo que dice el primer renglon del pedido: "GET /?state=...&code=... HTTP/1.1".
fn vuelta(renglon: &str, estado: &str) -> Option<Result<String, Fallo>> {
    let ruta = renglon.strip_prefix("GET /?")?.split(' ').next()?;
    let dato = |n: &str| {
        ruta.split('&')
            .find_map(|p| p.strip_prefix(n)?.strip_prefix('='))
            .map(desescapar)
    };
    // Sin el numero de esta vez, no lo mando Google
    if dato("state")? != estado {
        return None;
    }
    match dato("code") {
        Some(c) => Some(Ok(c)),
        None => Some(Err(Fallo::Cancelado)),
    }
}

fn desescapar(t: &str) -> String {
    let (b, mut v, mut i) = (t.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let par = (b[i] == b'%')
            .then(|| u8::from_str_radix(t.get(i + 1..i + 3)?, 16).ok())
            .flatten();
        v.push(par.unwrap_or(b[i]));
        i += if par.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&v).into_owned()
}

fn huella(b: &[u8]) -> Option<[u8; 32]> {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut h = [0; 32];
    let r = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            b.as_ptr(),
            b.len() as u32,
            h.as_mut_ptr(),
            32,
        )
    };
    (r == 0).then_some(h)
}

const LETRAS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 del que va en las direcciones, sin relleno.
fn base64(b: &[u8]) -> String {
    let mut t = String::new();
    for p in b.chunks(3) {
        let n = (p[0] as u32) << 16
            | (*p.get(1).unwrap_or(&0) as u32) << 8
            | *p.get(2).unwrap_or(&0) as u32;
        for i in 0..=p.len() {
            t.push(LETRAS[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    t
}

fn de_base64(t: &str) -> Vec<u8> {
    let (mut v, mut n, mut bits) = (Vec::with_capacity(t.len() * 3 / 4), 0u32, 0);
    for b in t.bytes() {
        let b = match b {
            b'+' => b'-',
            b'/' => b'_',
            b => b,
        };
        // Un archivo son millones: buscarla en la lista tardaria
        let i = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => continue,
        };
        n = n << 6 | i as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            v.push((n >> bits) as u8);
        }
    }
    v
}

// --- Entender lo que manda Gmail ---

fn encabezado<'a>(p: &'a Value, cual: &str) -> &'a str {
    (p["headers"].as_array().into_iter().flatten())
        .find(|h| {
            h["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(cual))
        })
        .and_then(|h| h["value"].as_str())
        .unwrap_or_default()
}

fn llegado(v: &Value) -> Option<Llegado> {
    let marca =
        |m: &str| (v["labelIds"].as_array().into_iter().flatten()).any(|l| l.as_str() == Some(m));
    let (de, correo) = remitente(encabezado(&v["payload"], "From"));
    let asunto = encabezado(&v["payload"], "Subject").trim();
    Some(Llegado {
        clave: v["id"].as_str()?.into(),
        hilo: v["threadId"].as_str().unwrap_or_default().into(),
        de,
        correo,
        asunto: if asunto.is_empty() {
            tr("(no subject)").into()
        } else {
            asunto.into()
        },
        destinos: direcciones(&format!(
            "{},{}",
            encabezado(&v["payload"], "To"),
            encabezado(&v["payload"], "Cc")
        )),
        resumen: entidades(v["snippet"].as_str().unwrap_or_default()),
        cuando: v["internalDate"].as_str()?.parse().ok()?,
        nueva: marca("UNREAD"),
        en_bandeja: marca("INBOX"),
        principal: !marca("CATEGORY_PROMOTIONS") && !marca("CATEGORY_SOCIAL"),
    })
}

/// `"Lucia" <lucia@x.com>` -> (Lucia, lucia@x.com). Sin nombre, la direccion en los dos.
fn remitente(t: &str) -> (String, String) {
    let (nombre, correo) = match t.rsplit_once('<') {
        Some((n, c)) => (n, c.split('>').next().unwrap_or_default().trim()),
        None => ("", t.trim()),
    };
    let nombre = nombre.trim().trim_matches('"').replace("\\\"", "\"");
    if nombre.trim().is_empty() {
        (correo.into(), correo.into())
    } else {
        (nombre, correo.into())
    }
}

/// Todas las direcciones de un "To", sin los nombres ni repetidas.
fn direcciones(t: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for d in t.split(|c: char| c.is_whitespace() || "<>,;\"'()".contains(c)) {
        let d = d.to_lowercase();
        let entera = (d.split_once('@')).is_some_and(|(a, b)| !a.is_empty() && !b.is_empty());
        if entera && !v.contains(&d) {
            v.push(d);
        }
    }
    v
}

fn cuerpo(p: &Value) -> Cuerpo {
    let mut partes = (String::new(), String::new());
    let mut c = Cuerpo::default();
    recorrer(p, &mut partes, &mut c.adjuntos, 0);
    let (plano, html) = partes;
    c.responder_a = remitente(encabezado(p, "Reply-To")).1;
    c.mensaje = encabezado(p, "Message-ID").into();
    c.referencias = encabezado(p, "References").into();
    c.con_fotos = html.to_ascii_lowercase().contains("<img");
    // Primero el HTML: el texto plano suele venir cortado cada 78 letras
    c.texto = de_html(&html);
    if c.texto.is_empty() {
        c.texto = limpio(&plano);
    }
    if let Some((i, _)) = c.texto.char_indices().nth(LARGO) {
        c.texto.truncate(i);
        c.texto += "\n\n";
        c.texto += tr("This mail is longer. Open it in the browser to read the rest.");
    }
    c
}

fn recorrer(p: &Value, partes: &mut (String, String), adjuntos: &mut Vec<Adjunto>, hondo: u8) {
    if hondo > 20 {
        return;
    }
    let tipo = p["mimeType"].as_str().unwrap_or_default();
    let nombre = p["filename"].as_str().unwrap_or_default();
    if !nombre.is_empty() {
        // Las fotos que van adentro del texto no son adjuntos
        let adentro = !encabezado(p, "Content-ID").is_empty()
            && !encabezado(p, "Content-Disposition").starts_with("attachment");
        if !(adentro && tipo.starts_with("image/")) {
            let t = |v: &Value| v.as_str().unwrap_or_default().to_string();
            adjuntos.push(Adjunto {
                nombre: adjuntos::nombre(nombre),
                bytes: p["body"]["size"].as_u64().unwrap_or(0),
                clave: t(&p["body"]["attachmentId"]),
                datos: t(&p["body"]["data"]),
            });
        }
        return;
    }
    if tipo == "text/plain" || tipo == "text/html" {
        let b = de_base64(p["body"]["data"].as_str().unwrap_or_default());
        // Gmail lo pasa a UTF-8; por si alguno no, cada byte es su letra
        let t = String::from_utf8(b)
            .unwrap_or_else(|e| e.as_bytes().iter().map(|b| *b as char).collect());
        let donde = if tipo == "text/html" {
            &mut partes.1
        } else {
            &mut partes.0
        };
        if !donde.is_empty() && !t.is_empty() {
            donde.push('\n');
        }
        donde.push_str(&t);
    }
    for h in p["parts"].as_array().into_iter().flatten() {
        recorrer(h, partes, adjuntos, hondo + 1);
    }
}

/// El texto de una pagina, sin nada de su diseno.
fn de_html(html: &str) -> String {
    const SIN_FIN: [&str; 12] = [
        "br", "img", "hr", "meta", "link", "input", "col", "area", "base", "wbr", "source", "embed",
    ];
    let mut t = String::new();
    // La etiqueta que se esta salteando y cuantas iguales tiene adentro
    let mut salteo: Option<(String, u32)> = None;
    let mut resto = html;
    while let Some(i) = resto.find('<') {
        if salteo.is_none() {
            junto(&mut t, &resto[..i]);
        }
        resto = &resto[i..];
        if resto.starts_with("<!--") {
            resto = resto.find("-->").map_or("", |f| &resto[f + 3..]);
            continue;
        }
        // "a < b" no es una etiqueta
        if !resto[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            if salteo.is_none() {
                t.push('<');
            }
            resto = &resto[1..];
            continue;
        }
        let Some(f) = fin_de_etiqueta(resto) else {
            resto = "";
            break;
        };
        let adentro = &resto[1..f];
        resto = &resto[f + 1..];
        let cierra = adentro.starts_with('/');
        let nombre: String = (adentro.trim_start_matches('/').chars())
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if let Some((cual, n)) = &mut salteo {
            if *cual == nombre {
                if !cierra {
                    *n += 1;
                } else if *n > 1 {
                    *n -= 1;
                } else {
                    salteo = None;
                }
            }
            continue;
        }
        let oculta = || {
            let a = adentro.to_ascii_lowercase().replace(' ', "");
            a.contains("display:none")
        };
        if !cierra
            && (["head", "style", "script", "title"].contains(&nombre.as_str())
                || !SIN_FIN.contains(&nombre.as_str()) && !adentro.ends_with('/') && oculta())
        {
            salteo = Some((nombre, 1));
            continue;
        }
        match nombre.as_str() {
            "br" => t.push('\n'),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "blockquote" | "hr"
            | "table" => aparte(&mut t, 2),
            "div" | "tr" | "section" | "article" | "header" | "footer" | "pre" => aparte(&mut t, 1),
            "li" if !cierra => {
                aparte(&mut t, 1);
                t.push_str("• ");
            }
            "td" | "th" if cierra => t.push(' '),
            _ => {}
        }
    }
    if salteo.is_none() {
        junto(&mut t, resto);
    }
    limpio(&t)
}

/// Donde termina la etiqueta que empieza ahi: un ">" entre comillas no la cierra.
fn fin_de_etiqueta(t: &str) -> Option<usize> {
    let mut comilla = None;
    for (i, c) in t.char_indices() {
        match (comilla, c) {
            (None, '>') => return Some(i),
            (None, '"' | '\'') => comilla = Some(c),
            (Some(q), c) if q == c => comilla = None,
            _ => {}
        }
    }
    // Una comilla sin cerrar: hasta el primer ">"
    t.find('>')
}

/// Suma un pedazo de texto: en una pagina, los renglones del codigo no son renglones.
fn junto(t: &mut String, pedazo: &str) {
    for c in entidades(pedazo).chars() {
        // El espacio duro no se junta con los otros, pero al final es un espacio
        if c.is_whitespace() && c != '\u{a0}' {
            if !t.is_empty() && !t.ends_with(char::is_whitespace) {
                t.push(' ');
            }
        } else {
            t.push(c);
        }
    }
}

/// Lo que sigue va en otro renglon (1) o en otro parrafo (2).
fn aparte(t: &mut String, renglones: usize) {
    let hay = t.trim_end_matches([' ', '\u{a0}']);
    let largo = hay.len();
    let ya = hay.len() - hay.trim_end_matches('\n').len();
    if largo > 0 {
        t.truncate(largo);
        (ya..renglones).for_each(|_| t.push('\n'));
    }
}

/// Sin letras invisibles, sin espacios al borde y con un renglon vacio como mucho.
fn limpio(t: &str) -> String {
    let t: String = (t.chars())
        .filter(|c| {
            !matches!(c, '\r' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{feff}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}')
        })
        .map(|c| if matches!(c, '\u{a0}' | '\t') { ' ' } else { c })
        .collect();
    let mut sale = String::new();
    let mut vacios = 0;
    for l in t.lines().map(str::trim) {
        if l.is_empty() {
            vacios += 1;
            continue;
        }
        if !sale.is_empty() {
            sale.push_str(if vacios > 0 { "\n\n" } else { "\n" });
        }
        vacios = 0;
        sale.push_str(l);
    }
    sale
}

fn entidades(t: &str) -> String {
    let (mut sale, mut resto) = (String::with_capacity(t.len()), t);
    while let Some(i) = resto.find('&') {
        sale.push_str(&resto[..i]);
        resto = &resto[i..];
        let fin = resto.char_indices().take(12).find(|(_, c)| *c == ';');
        let letra = fin.and_then(|(f, _)| Some((f, entidad(&resto[1..f])?)));
        match letra {
            Some((f, c)) => {
                sale.push(c);
                resto = &resto[f + 1..];
            }
            None => {
                sale.push('&');
                resto = &resto[1..];
            }
        }
    }
    sale + resto
}

fn entidad(n: &str) -> Option<char> {
    if let Some(n) = n.strip_prefix('#') {
        let n = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16),
            None => n.parse(),
        };
        return char::from_u32(n.ok()?);
    }
    const NOMBRES: &str = "amp& lt< gt> quot\" apos' iexcl¡ iquest¿ copy© reg® trade™ hellip… mdash— ndash– lsquo‘ rsquo’ ldquo“ rdquo” laquo« raquo» bull• middot· euro€ pound£ deg° ordmº ordfª aacuteá eacuteé iacuteí oacuteó uacuteú ntildeñ uumlü AacuteÁ EacuteÉ IacuteÍ OacuteÓ UacuteÚ NtildeÑ UumlÜ agraveà egraveè ograveò ccedilç CcedilÇ atildeã otildeõ acircâ ecircê ocircô aumlä oumlö rarr→ larr← times× hearts♥ check✓";
    if n == "nbsp" {
        return Some('\u{a0}');
    }
    if ["zwnj", "zwj", "shy", "lrm", "rlm"].contains(&n) {
        return Some('\u{200b}');
    }
    NOMBRES
        .split(' ')
        .find_map(|p| p.strip_prefix(n))
        .and_then(|c| {
            let mut c = c.chars();
            c.next()
                .filter(|l| !l.is_ascii_alphabetic() && c.next().is_none())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn el_registro_del_archivo_gana() {
        let r = |id: &str| format!(r#"{{"installed":{{"client_id":"{id}","client_secret":"x"}}}}"#);
        let id = |a: Option<&str>, f: Option<&str>| {
            Registro::elegir(a.map(str::as_bytes), f).map(|r| r.id)
        };
        let (mio, fabrica) = (r("mio"), r("fabrica"));
        assert_eq!(id(Some(&mio), Some(&fabrica)), Some("mio".into()));
        assert_eq!(id(None, Some(&fabrica)), Some("fabrica".into()));
        assert_eq!(id(Some("roto"), Some(&fabrica)), Some("fabrica".into()));
        assert_eq!(id(None, Some("")), None);
        assert_eq!(id(None, None), None);
    }

    #[test]
    fn cifra_como_pide_google() {
        // El ejemplo de la norma de PKCE (RFC 7636)
        let h = huella(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap();
        assert_eq!(base64(&h), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        for t in ["", "a", "ab", "abc", "año ñandú"] {
            assert_eq!(de_base64(&base64(t.as_bytes())), t.as_bytes());
        }
    }

    #[test]
    fn entiende_la_vuelta() {
        let v = |r| vuelta(r, "abc");
        assert_eq!(
            v("GET /?state=abc&code=4%2F0A&scope=x HTTP/1.1"),
            Some(Ok("4/0A".into()))
        );
        assert_eq!(
            v("GET /?error=access_denied&state=abc HTTP/1.1"),
            Some(Err(Fallo::Cancelado))
        );
        assert_eq!(v("GET /?state=otro&code=x HTTP/1.1"), None);
        assert_eq!(v("GET /?code=x HTTP/1.1"), None);
        assert_eq!(v("GET /favicon.ico HTTP/1.1"), None);
    }

    /// El navegador de verdad pide antes otras cosas, y alguien podria mandar un codigo que no es de esta vez.
    #[test]
    fn espera_al_navegador() {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let donde = escucha.local_addr().unwrap();
        let navegador = std::thread::spawn(move || {
            let pedir = |ruta: &str| {
                let mut c = TcpStream::connect(donde).unwrap();
                write!(c, "GET {ruta} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut t = String::new();
                c.read_to_string(&mut t).unwrap();
                t
            };
            assert!(pedir("/favicon.ico").starts_with("HTTP/1.1 404"));
            assert!(pedir("/?state=malo&code=robado").starts_with("HTTP/1.1 404"));
            assert!(pedir("/?state=bien&code=este").contains("go back to Ferraria"));
        });
        let no = AtomicBool::new(false);
        let r = esperar(&escucha, "bien", &no, Duration::from_secs(10));
        assert_eq!(r, Ok("este".into()));
        navegador.join().unwrap();
        // Cancelar corta la espera
        no.store(true, Ordering::Relaxed);
        let r = esperar(&escucha, "bien", &no, Duration::from_secs(10));
        assert_eq!(r, Err(Fallo::Cancelado));
    }

    #[test]
    fn entiende_un_mail() {
        let m = llegado(&json!({
            "id": "18a", "threadId": "17f", "labelIds": ["UNREAD", "INBOX"],
            "snippet": "Don&#39;t miss it", "internalDate": "1766420000000",
            "payload": { "headers": [
                { "name": "from", "value": "\"Ferreyra, Lucía\" <lucia@ferreyra.example>" },
                { "name": "To", "value": "\"Yo, el\" <Ventas@y.example>, a@b.example" },
                { "name": "Cc", "value": "undisclosed-recipients:;, A@b.example" },
                { "name": "Subject", "value": "Hola" } ] }
        }))
        .unwrap();
        assert_eq!(
            (m.de.as_str(), m.correo.as_str()),
            ("Ferreyra, Lucía", "lucia@ferreyra.example")
        );
        assert_eq!(m.resumen, "Don't miss it");
        assert_eq!(m.destinos, ["ventas@y.example", "a@b.example"]);
        assert!(m.nueva && m.en_bandeja);
        assert_eq!(remitente("a@b.example").0, "a@b.example");
        assert_eq!(remitente("<a@b.example>").0, "a@b.example");
    }

    #[test]
    fn arma_lo_que_manda() {
        let de = Remitente {
            correo: "a@b.example".into(),
            nombre: "Marina".into(),
            ..Default::default()
        };
        let t = armada(&Carta {
            de,
            para: "x@y.example\r\nBcc: colado@z.example".into(),
            asunto: "Ñandú ".repeat(12),
            texto: "Hola\nchau ñ".into(),
            hilo: "h".into(),
            mensaje: "<2@x>".into(),
            referencias: "<0@x>\r\n <1@x>".into(),
            ..Default::default()
        })
        .unwrap();
        let (arriba, abajo) = t.split_once("\r\n\r\n").unwrap();
        assert_eq!(de_base64(abajo), "Hola\r\nchau ñ".as_bytes());
        assert!(arriba.starts_with("From: =?UTF-8?B?TWFyaW5h?= <a@b.example>\r\n"));
        assert!(!arriba.contains("\nBcc"));
        assert!(arriba.contains("In-Reply-To: <2@x>\r\nReferences: <0@x>\r\n <1@x>\r\n <2@x>\r\n"));
        assert!(arriba.lines().all(|l| l.len() < 78), "{arriba}");
        // El asunto, junto otra vez
        let a = arriba.split("Subject: ").nth(1).unwrap();
        let a = a.split("\r\nIn-Reply").next().unwrap();
        let junto: Vec<u8> = (a.split("\r\n "))
            .flat_map(|p| de_base64(&p["=?UTF-8?B?".len()..p.len() - 2]))
            .collect();
        assert_eq!(junto, "Ñandú ".repeat(12).trim().as_bytes());
        assert_eq!(base64_de_mail(b"a"), "YQ==");
        // Sin respuesta, sin conversacion
        assert!(!armada(&Carta::default()).unwrap().contains("In-Reply-To"));
    }

    #[test]
    fn manda_los_archivos_enteros() {
        let ruta = std::env::temp_dir().join(format!("ferraria-manda-{}", std::process::id()));
        let datos: Vec<u8> = (0..70_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&ruta, &datos).unwrap();
        let uno = |n: &str| Archivo {
            ruta: ruta.clone(),
            nombre: n.into(),
            bytes: 0,
        };
        let raro = "Presupuesto año \"2027\" ñandú y lo que falta.pdf";
        let mut c = Carta {
            texto: "Va".into(),
            archivos: vec![uno("Brief.pdf"), uno(raro)],
            ..Default::default()
        };
        let t = armada(&c).unwrap();
        std::fs::remove_file(&ruta).unwrap();
        assert!(t.lines().all(|l| l.len() < 100));
        let corte = t.split("boundary=\"").nth(1).unwrap();
        let corte = format!("--{}", corte.split('"').next().unwrap());
        let partes: Vec<_> = t.split(&corte).collect();
        assert_eq!((partes.len(), partes[4]), (5, "--\r\n"));
        let adentro = |i: usize| de_base64(partes[i].split_once("\r\n\r\n").unwrap().1);
        assert_eq!(adentro(1), b"Va");
        assert!(
            partes[2].contains("application/pdf") && partes[2].contains("filename=\"Brief.pdf\"")
        );
        assert!(adentro(2) == datos && adentro(3) == datos);
        // El nombre, junto otra vez
        let n: String = (partes[3].split("filename*").skip(1))
            .map(|p| p.split_once('=').unwrap().1)
            .map(|p| p.split([';', '\r']).next().unwrap())
            .collect();
        assert_eq!(n, format!("UTF-8''{}", escapar(raro)));
        // Si ya no esta, no sale nada
        c.archivos.truncate(1);
        assert!(armada(&c).is_none());
    }

    #[test]
    fn elige_de_donde_mandar() {
        let r = remitentes(&json!({ "sendAs": [
            { "sendAsEmail": "yo@g.example", "displayName": "", "isPrimary": true },
            { "sendAsEmail": "no@c.example", "verificationStatus": "pending" },
            { "sendAsEmail": "yo@e.example", "displayName": "Yo", "isDefault": true, "signature": "<div>Yo<br>Taller</div>",
              "verificationStatus": "accepted" } ] }));
        assert_eq!(
            (r[0].firma.as_str(), r[1].firma.as_str()),
            ("Yo\nTaller", "")
        );
        let r: Vec<_> = r.iter().map(|r| r.correo.as_str()).collect();
        assert_eq!(r, ["yo@e.example", "yo@g.example"]);
        // Los permisos guardados antes de poder manejar
        let g: Guardada = serde_json::from_str(r#"{"correo":"a","permiso":"b"}"#).unwrap();
        assert!(!g.maneja);
    }

    #[test]
    fn saca_el_texto_del_diseno() {
        let t = de_html(
            "<html><head><title>No</title><style>p > a { color: red }</style></head><body>\n\
             <div style='display: none'>Preheader <div>dentro</div></div><!-- <p>no</p> -->\n\
             <p>Hola&nbsp;Luc&iacute;a,\n  &iquest;c&oacute;mo est&aacute;s?</p><p>3 < 5 &amp; listo<br>chau</p>\n\
             <ul><li>uno</li><li><a href=\"x?a>b\">dos</a></li></ul>\n\
             <table><tr><td>Total</td><td>$ 10</td></tr></table>&zwnj;&#8204;&bogus;</body></html>",
        );
        assert_eq!(
            t,
            "Hola Lucía, ¿cómo estás?\n\n3 < 5 & listo\nchau\n\n• uno\n• dos\n\nTotal $ 10\n\n&bogus;"
        );
        assert_eq!(de_html("<p>sin cerrar <b"), "sin cerrar");
        assert_eq!(de_html(""), "");
        assert_eq!(entidades("&Aacute;&ntilde;&eur;&#x1F600;&"), "Áñ&eur;😀&");
        assert_eq!(entidades("&ordm;&a;&;"), "º&a;&;");
    }

    #[test]
    fn arma_el_cuerpo_y_los_adjuntos() {
        let b = |t: &str| json!({ "data": base64(t.as_bytes()) });
        let c = cuerpo(
            &json!({ "mimeType": "multipart/mixed", "filename": "", "parts": [
            { "mimeType": "multipart/alternative", "parts": [
                { "mimeType": "text/plain", "body": b("cortado\nacá") },
                { "mimeType": "text/html", "body": b("<p>cortado acá</p><img src=cid:1>") } ] },
            { "mimeType": "image/png", "filename": "logo.png", "headers": [
                { "name": "Content-ID", "value": "<1>" },
                { "name": "Content-Disposition", "value": "inline" } ] },
            { "mimeType": "application/pdf", "filename": "..\\Brief.pdf",
              "body": { "attachmentId": "ANG", "size": 1200 } } ] }),
        );
        assert_eq!(c.texto, "cortado acá");
        assert!(c.con_fotos);
        let brief = Adjunto {
            nombre: "Brief.pdf".into(),
            bytes: 1200,
            clave: "ANG".into(),
            ..Default::default()
        };
        assert_eq!(c.adjuntos, [brief]);
        let c = cuerpo(&json!({ "mimeType": "text/plain", "body": b("solo\r\n\r\n\r\ntexto") }));
        assert_eq!((c.texto.as_str(), c.con_fotos), ("solo\n\ntexto", false));
        let c = cuerpo(&json!({ "mimeType": "text/plain", "body": b(&"ñ".repeat(LARGO + 5)) }));
        assert!(c.texto.ends_with("read the rest."));
    }

    /// Le pregunta a Google de verdad con un permiso inventado: tiene que contestar que hay que entrar de nuevo, y no
    /// que no conoce a Ferraria. `FERRARIA_CORREO=<carpeta con ferraria-google.json>`
    #[test]
    #[ignore]
    fn google_conoce_a_ferraria() {
        let carpeta = std::env::var("FERRARIA_CORREO").expect("falta FERRARIA_CORREO");
        let mut c = Correo::abrir(Path::new(&carpeta)).unwrap();
        c.ruta = std::env::temp_dir().join("ferraria-correo-prueba.dat");
        c.cuentas = Mutex::new(vec![Guardada {
            correo: "a@b.example".into(),
            permiso: "1//inventado".into(),
            maneja: true,
        }]);
        assert_eq!(
            c.bandeja("a@b.example", false, None).err(),
            Some(Fallo::Afuera)
        );
        let r = c.con_pase("inventado", "/gmail/v1/users/me/profile", None);
        assert_eq!(r, Err(Fallo::Afuera));
        // Lo guardado vuelve igual, y no se lee a simple vista
        assert!(c.guardar(&cerrojo(&c.cuentas)));
        let b = std::fs::read(&c.ruta).unwrap();
        assert!(!b.windows(9).any(|v| v == b"inventado"));
        let v: Vec<Guardada> = serde_json::from_slice(&destapar(&b).unwrap()).unwrap();
        assert_eq!(v[0].permiso, "1//inventado");
        c.olvidar("a@b.example");
        assert!(!c.ruta.exists() && c.cuentas().is_empty());
    }
}
