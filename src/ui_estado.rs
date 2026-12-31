//! Reloj, clima, iconos de estado y apagado en la barra (CAE-53): pinta lo que leen `sistema` y `clima`
//! y conecta los clics, que hacen lo mismo que en Stellaria.

use crate::config::Config;
use crate::monitores::Monitor;
use crate::sistema::{self, Item, Orden, Tono};
use crate::{
    clima, ui_bandeja, ui_mini, ui_osd, ui_sesion, ui_tablero, Barra, IconoEstado, PanelBandeja,
    PanelMini,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::sync::mpsc::Sender;

fn a_slint(i: &Item) -> IconoEstado {
    IconoEstado {
        clave: i.clave.as_str().into(),
        visible: i.visible,
        icono: i.icono.into(),
        texto: i.texto.as_str().into(),
        tono: match i.tono {
            Tono::Normal => 0,
            Tono::Alerta => 1,
            Tono::Primario => 2,
            Tono::Suave => 3,
        },
        contador: i.contador as i32,
        ayuda: i.ayuda.as_str().into(),
    }
}

/// Cambia solo los iconos que cambiaron: rehacer la lista perderia donde esta el mouse.
fn pintar_items(b: &Barra, items: &[Item]) {
    let m = b.get_estado();
    if m.row_count() != items.len() {
        let todos: Vec<IconoEstado> = items.iter().map(a_slint).collect();
        b.set_estado(ModelRc::new(VecModel::from(todos)));
        return;
    }
    for (i, it) in items.iter().enumerate() {
        let nuevo = a_slint(it);
        if m.row_data(i).as_ref() != Some(&nuevo) {
            m.set_row_data(i, nuevo);
        }
    }
}

/// `globos` son los de la bandeja: el mismo tooltip sirve para todo lo de abajo. Los minipaneles van con los
/// monitores y las medidas de los popups.
pub fn armar(
    barras: &[Barra],
    globos: &[PanelBandeja],
    mons: &[Monitor],
    cfg: &Config,
    de_popups: (&[Monitor], &Config),
    activas: &ui_mini::Activas,
) -> Result<(Vec<PanelMini>, Sender<Orden>), slint::PlatformError> {
    let minis = ui_mini::crear(de_popups.0, de_popups.1)?;
    let todas: Vec<Weak<Barra>> = barras.iter().map(|b| b.as_weak()).collect();

    let t = todas.clone();
    let paneles: Vec<Weak<PanelMini>> = minis.iter().map(|p| p.as_weak()).collect();
    let tx = sistema::arrancar(cfg.barra.estado.clone(), move |v| {
        let t = t.clone();
        let panel = v
            .detalle
            .as_ref()
            .and_then(|(i, _)| paneles.get(*i).cloned());
        let _ = slint::invoke_from_event_loop(move || {
            for b in t.iter().filter_map(|b| b.upgrade()) {
                b.set_horas(v.horas.as_str().into());
                b.set_minutos(v.minutos.as_str().into());
                b.set_segundos(v.segundos.as_str().into());
                b.set_fecha(v.fecha.as_str().into());
                pintar_items(&b, &v.items);
            }
            ui_osd::niveles(&v.niveles);
            crate::ui_utilidades::niveles(&v.niveles);
            if let (Some(p), Some((_, d))) = (panel.and_then(|p| p.upgrade()), v.detalle) {
                ui_mini::pintar(&p, d);
            }
        });
    });

    let t = todas.clone();
    clima::arrancar(move |c| {
        let t = t.clone();
        let _ = slint::invoke_from_event_loop(move || {
            ui_tablero::clima(c.as_ref());
            crate::ui_inactividad::clima(c.as_ref());
            crate::ui_utilidades::clima(c.as_ref());
            let b = c
                .as_ref()
                .map(crate::ui_tiempo::en_la_barra)
                .unwrap_or_default();
            match &c {
                Some(c) => crate::ui_tiempo::avisar(c),
                None => crate::ui_rayos::sacar(),
            }
            // Sin grados, la barra no lo muestra
            let (icono, grados, ayuda) =
                c.map_or_else(Default::default, |c| (c.icono, c.temperatura, c.ayuda));
            let icono = if b.nivel > 0 { b.icono } else { icono };
            let ayuda = if b.ayuda.is_empty() {
                ayuda
            } else {
                format!("{ayuda}\n{}", b.ayuda)
            };
            let de_la_barra = b;
            for b in t.iter().filter_map(|b| b.upgrade()) {
                b.set_clima_icono(icono.into());
                b.set_clima_grados(grados.as_str().into());
                b.set_clima_ayuda(ayuda.as_str().into());
                b.set_clima_nivel(de_la_barra.nivel);
                b.set_rio_altura(de_la_barra.rio.as_str().into());
                b.set_rio_nivel(de_la_barra.rio_nivel);
                b.set_rio_ayuda(de_la_barra.rio_ayuda.as_str().into());
            }
        });
    });

    for (i, (b, p)) in barras.iter().zip(globos).enumerate() {
        let (p, m, med) = (p.as_weak(), mons[i], cfg.medidas);
        b.on_ayuda(move |texto, y| {
            if let Some(p) = p.upgrade() {
                ui_bandeja::ayuda(&p, i, &m, &med, &texto, y);
            }
        });

        let tx1 = tx.clone();
        b.on_estado_clic(move |clave, derecho| {
            let orden = match (clave.as_str(), derecho) {
                ("persona", _) => {
                    return ui_tablero::alternar(Some(i), Some(ui_tablero::INICIO));
                }
                ("volumen" | "microfono", true) => return sistema::abrir("ms-settings:sound"),
                (_, true) => return,
                ("volumen", _) => Orden::SilenciarSalida,
                ("microfono", _) => Orden::SilenciarMicrofono,
                ("teclado", _) => return sistema::abrir("ms-settings:regionlanguage"),
                ("bluetooth", _) => return sistema::abrir("ms-settings:bluetooth"),
                ("bateria", _) => return sistema::abrir("ms-settings:batterysaver"),
                ("red", _) => return sistema::abrir("ms-settings:network-status"),
                _ => return,
            };
            let _ = tx1.send(orden);
        });
        let tx2 = tx.clone();
        b.on_volumen_rueda(move |sube| {
            let _ = tx2.send(Orden::Subir(if sube { 2 } else { -2 }));
        });
        b.on_reloj_clic(move || ui_tablero::alternar(Some(i), Some(ui_tablero::INICIO)));
        b.on_clima_clic(move || ui_tablero::alternar(Some(i), Some(ui_tablero::TIEMPO)));
        b.on_apagar(move || ui_sesion::alternar(Some(i)));
    }
    ui_mini::conectar(barras, &minis, de_popups.0, de_popups.1, &tx, activas);
    Ok((minis, tx))
}
