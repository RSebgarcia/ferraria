//! El brillo de cada monitor (CAE-56), hablandole al propio monitor por el cable (DDC/CI). Es lento, por eso
//! va en su hilo.
//! ponytail: la pantalla de una notebook no habla DDC/CI (se maneja por WMI): ahi no aparece el brillo.

use crate::monitores::Monitor;
use std::collections::BTreeMap;
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Sender};
use windows_sys::Win32::Devices::Display::{
    DestroyPhysicalMonitor, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, SetVCPFeature,
    PHYSICAL_MONITOR,
};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};

/// El codigo del brillo en DDC/CI.
const BRILLO: u8 = 0x10;

pub enum Pedido {
    Leer(usize),
    /// Monitor y brillo, de 0 a 100
    Poner(usize, i32),
}

/// Arranca el hilo, que empieza leyendo todos. `llego` recibe el monitor y su brillo (None = no se puede).
pub fn arrancar(
    mons: Vec<Monitor>,
    llego: impl Fn(usize, Option<i32>) + Send + 'static,
) -> Sender<Pedido> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for (i, m) in mons.iter().enumerate() {
            llego(i, leer(m));
        }
        while let Ok(p) = rx.recv() {
            // Al arrastrar llegan muchos: de cada monitor alcanza con el ultimo
            let mut poner = BTreeMap::new();
            let mut a_leer = None;
            for p in std::iter::once(p).chain(rx.try_iter()) {
                match p {
                    Pedido::Leer(i) => a_leer = Some(i),
                    Pedido::Poner(i, v) => {
                        poner.insert(i, v);
                    }
                }
            }
            for (i, v) in &poner {
                if let Some(m) = mons.get(*i) {
                    escribir(m, *v);
                }
            }
            if let Some(i) = a_leer.filter(|i| !poner.contains_key(i)) {
                if let Some(m) = mons.get(i) {
                    llego(i, leer(m));
                }
            }
        }
    });
    tx
}

/// Hace algo con el primer aparato conectado a ese monitor.
fn con_aparato<T>(
    m: &Monitor,
    f: impl FnOnce(&PHYSICAL_MONITOR, u32, u32) -> Option<T>,
) -> Option<T> {
    unsafe {
        let centro = POINT {
            x: m.x + m.ancho / 2,
            y: m.y + m.alto / 2,
        };
        let h = MonitorFromPoint(centro, MONITOR_DEFAULTTONEAREST);
        let mut cuantos = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut cuantos) == 0 || cuantos == 0 {
            return None;
        }
        let mut todos = vec![std::mem::zeroed::<PHYSICAL_MONITOR>(); cuantos as usize];
        if GetPhysicalMonitorsFromHMONITOR(h, cuantos, todos.as_mut_ptr()) == 0 {
            return None;
        }
        let (mut va, mut maximo) = (0, 0);
        // Se copia el numero: la estructura no esta alineada
        let aparato = todos[0].hPhysicalMonitor;
        let ok =
            GetVCPFeatureAndVCPFeatureReply(aparato, BRILLO, null_mut(), &mut va, &mut maximo) != 0;
        let r = (ok && maximo > 0)
            .then(|| f(&todos[0], va, maximo))
            .flatten();
        for t in &todos {
            let aparato = t.hPhysicalMonitor;
            DestroyPhysicalMonitor(aparato);
        }
        r
    }
}

fn leer(m: &Monitor) -> Option<i32> {
    con_aparato(m, |_, va, maximo| {
        Some((va as f32 * 100.0 / maximo as f32).round() as i32)
    })
}

fn escribir(m: &Monitor, v: i32) {
    con_aparato(m, |a, _, maximo| {
        let aparato = a.hPhysicalMonitor;
        let v = (v.clamp(0, 100) as f32 * maximo as f32 / 100.0).round() as u32;
        unsafe { SetVCPFeature(aparato, BRILLO, v) };
        Some(())
    });
}
