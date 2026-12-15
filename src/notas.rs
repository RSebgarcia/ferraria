//! Las notitas entre las dos PC de la casa (CAE-97): el cuaderno. Guarda lo escrito, lo que llego y con que clave se
//! habla con la otra PC. Vive en ferraria-notas.dat, cifrado con la cuenta de Windows: copiado a otro lado no se lee.

use crate::notas_red as red;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Cuantas se guardan, sin contar las que todavia no llegaron.
const MAXIMO: usize = 200;
/// Lo mas largo que puede ser una, en letras.
const LARGO: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nota {
    pub id: u64,
    pub mia: bool,
    pub texto: String,
    /// Como la de las notificaciones: pasos de 100 ns desde 1601
    pub hora: i64,
    /// Las mias: ya la tiene la otra PC
    pub entregada: bool,
    /// Las de la otra PC: ya se vio
    pub vista: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Libreta {
    pub clave: Option<[u8; 32]>,
    /// Esta PC mostro el codigo: espera a la otra. Si no, la busca.
    pub escucha: bool,
    /// El codigo que se muestra, hasta que la otra PC aparece
    pub codigo: String,
    /// Como se llama quien usa la otra PC; vacio hasta la primera vez que se hablan
    pub otro: String,
    /// Como le decimos aca, si no es ese
    pub apodo: String,
    pub notas: Vec<Nota>,
}

impl Libreta {
    pub fn nombre(&self) -> &str {
        match self.apodo.as_str() {
            "" => &self.otro,
            a => a,
        }
    }
}

pub enum Cambio {
    Llego(Nota),
    Otro,
}

/// Lo de este momento, que no se guarda.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Ahora {
    /// La otra PC esta del otro lado
    pub conectada: bool,
    /// Quien usa cada PC esta en una reunion (CAE-99)
    pub otro_reunido: bool,
    pub yo_reunido: bool,
}

pub struct Cuaderno {
    datos: Mutex<(Libreta, Ahora)>,
    ruta: PathBuf,
    al_cambiar: Box<dyn Fn(Cambio) + Send + Sync>,
}

impl Cuaderno {
    pub fn abrir(ruta: PathBuf, al_cambiar: impl Fn(Cambio) + Send + Sync + 'static) -> Self {
        let l = match std::fs::read(&ruta) {
            Ok(b) => red::destapar(&b)
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_else(|| {
                    // No se entiende: se aparta en vez de pisarlo
                    let _ = std::fs::rename(&ruta, ruta.with_extension("roto"));
                    Libreta::default()
                }),
            Err(_) => Libreta::default(),
        };
        Self {
            datos: Mutex::new((l, Ahora::default())),
            ruta,
            al_cambiar: Box::new(al_cambiar),
        }
    }

    fn datos(&self) -> MutexGuard<'_, (Libreta, Ahora)> {
        self.datos.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ver(&self) -> Libreta {
        self.datos().0.clone()
    }

    pub fn ahora(&self) -> Ahora {
        self.datos().1
    }

    pub fn poner_conectada(&self, si: bool) {
        self.poner_ahora(|a| {
            a.conectada = si;
            a.otro_reunido = false;
        });
    }

    /// Si cambio, avisa.
    pub fn poner_ahora(&self, f: impl FnOnce(&mut Ahora)) {
        let mut d = self.datos();
        let antes = d.1;
        f(&mut d.1);
        let cambio = d.1 != antes;
        drop(d);
        if cambio {
            (self.al_cambiar)(Cambio::Otro);
        }
    }

    /// Con la otra PC del otro lado: como se llama quien la usa, y si esta en una reunion.
    pub fn otra(&self) -> Option<(String, bool)> {
        let d = self.datos();
        (d.0.clave.is_some() && d.1.conectada).then(|| (d.0.nombre().into(), d.1.otro_reunido))
    }

    pub fn emparejado(&self) -> bool {
        self.datos().0.clave.is_some()
    }

    /// Cambia algo y lo guarda. Si no se pudo guardar, queda como estaba.
    pub fn cambiar<T>(&self, f: impl FnOnce(&mut Libreta) -> T) -> Option<T> {
        let mut d = self.datos();
        let mut l = d.0.clone();
        let r = f(&mut l);
        self.guardar(&l)?;
        d.0 = l;
        Some(r)
    }

    /// Primero a un archivo aparte: si se corta la luz, no queda por la mitad.
    fn guardar(&self, l: &Libreta) -> Option<()> {
        let b = red::tapar(&serde_json::to_vec(l).ok()?)?;
        let nuevo = self.ruta.with_extension("nuevo");
        std::fs::write(&nuevo, b).ok()?;
        std::fs::rename(&nuevo, &self.ruta).ok()
    }

    /// Anota una para la otra PC. Sale sola cuando se pueda.
    pub fn escribir(&self, texto: &str) -> bool {
        let texto = limpiar(texto);
        if texto.is_empty() {
            return false;
        }
        let nota = Nota {
            id: u64::from_le_bytes(red::al_azar()),
            mia: true,
            texto,
            hora: crate::avisos::ahora(),
            entregada: false,
            vista: true,
        };
        let ok = self.cambiar(|l| agregar(&mut l.notas, nota)).is_some();
        (self.al_cambiar)(Cambio::Otro);
        ok
    }

    /// Llego una. Da true si quedo guardada (o ya estaba): recien ahi se le confirma a la otra PC.
    pub fn recibir(&self, id: u64, texto: &str, hora: i64) -> bool {
        if self.datos().0.notas.iter().any(|n| !n.mia && n.id == id) {
            return true;
        }
        let nota = Nota {
            id,
            mia: false,
            texto: limpiar(texto),
            hora: hora.min(crate::avisos::ahora()),
            entregada: true,
            vista: false,
        };
        let ok = (self.cambiar(|l| agregar(&mut l.notas, nota.clone()))).is_some();
        if ok {
            (self.al_cambiar)(Cambio::Llego(nota));
        }
        ok
    }

    pub fn entregada(&self, id: u64) {
        self.cambiar(|l| {
            for n in l.notas.iter_mut().filter(|n| n.mia && n.id == id) {
                n.entregada = true;
            }
        });
        (self.al_cambiar)(Cambio::Otro);
    }

    pub fn pendientes(&self) -> Vec<Nota> {
        let d = self.datos();
        (d.0.notas.iter())
            .filter(|n| n.mia && !n.entregada)
            .cloned()
            .collect()
    }

    /// Se vieron todas.
    pub fn marcar_vistas(&self) {
        if self.datos().0.notas.iter().all(|n| n.vista) {
            return;
        }
        self.cambiar(|l| l.notas.iter_mut().for_each(|n| n.vista = true));
        (self.al_cambiar)(Cambio::Otro);
    }
}

/// Un renglon solo, sin caracteres raros y no muy largo.
pub fn limpiar(t: &str) -> String {
    let t: String = (t.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    t.trim().chars().take(LARGO).collect()
}

/// La suma al final y olvida las mas viejas, pero nunca una que falta entregar.
fn agregar(notas: &mut Vec<Nota>, n: Nota) {
    notas.push(n);
    while notas.len() > MAXIMO {
        let Some(i) = notas.iter().position(|n| n.entregada) else {
            break;
        };
        notas.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nota(id: u64, entregada: bool) -> Nota {
        Nota {
            id,
            mia: true,
            texto: String::new(),
            hora: 0,
            entregada,
            vista: true,
        }
    }

    #[test]
    fn olvida_las_viejas_pero_no_las_pendientes() {
        let mut v = vec![nota(0, false)];
        for i in 1..300 {
            agregar(&mut v, nota(i, true));
        }
        assert_eq!(v.len(), MAXIMO);
        assert_eq!((v[0].id, v[1].id), (0, 101));
    }

    #[test]
    fn limpia_el_texto() {
        assert_eq!(limpiar("  hola\nvos\u{7} "), "hola vos");
        assert_eq!(limpiar(&"ñ".repeat(900)).chars().count(), LARGO);
    }
}
