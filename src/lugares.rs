//! De donde sale cada panel (CAE-142): uno de los ocho lugares alrededor de la pantalla. Aca estan las reglas de
//! que puede ir donde y las cuentas de la ventana; se elige en la pagina Positions de los ajustes.
//!
//! En las esquinas los paneles salen de arriba o de abajo; en el medio de un costado, de ese costado.

use crate::config::{Lado, Medidas};
use crate::monitores::Monitor;
use serde::{Deserialize, Serialize};
use slint::PhysicalPosition;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sitio {
    ArribaIzquierda,
    Arriba,
    ArribaDerecha,
    Izquierda,
    Derecha,
    AbajoIzquierda,
    Abajo,
    AbajoDerecha,
}

use Sitio::*;

impl Sitio {
    /// Donde se busca lugar para uno que se tuvo que ir, en orden.
    const LIBRES: [Sitio; 8] = [
        Arriba,
        Abajo,
        Derecha,
        Izquierda,
        ArribaDerecha,
        AbajoDerecha,
        ArribaIzquierda,
        AbajoIzquierda,
    ];

    /// (columna, renglon), de 0 a 2.
    pub fn celda(self) -> (i32, i32) {
        match self {
            ArribaIzquierda => (0, 0),
            Arriba => (1, 0),
            ArribaDerecha => (2, 0),
            Izquierda => (0, 1),
            Derecha => (2, 1),
            AbajoIzquierda => (0, 2),
            Abajo => (1, 2),
            AbajoDerecha => (2, 2),
        }
    }

    pub fn de_celda(c: (i32, i32)) -> Option<Sitio> {
        Self::LIBRES.into_iter().find(|s| s.celda() == c)
    }

    pub fn nombre(self) -> &'static str {
        match self {
            ArribaIzquierda => "Top left",
            Arriba => "Top",
            ArribaDerecha => "Top right",
            Izquierda => "Left",
            Derecha => "Right",
            AbajoIzquierda => "Bottom left",
            Abajo => "Bottom",
            AbajoDerecha => "Bottom right",
        }
    }

    /// El borde del que sale.
    pub fn lado(self) -> Lado {
        match self.celda() {
            (_, 0) => Lado::Arriba,
            (_, 2) => Lado::Abajo,
            (0, _) => Lado::Izquierda,
            _ => Lado::Derecha,
        }
    }

    /// Para `Cajon` (ui/cajon.slint): 0 = no esta en una esquina, 1 = en la derecha, 2 = en la izquierda.
    pub fn esquina(self) -> i32 {
        match self.celda() {
            (_, 1) | (1, _) => 0,
            (2, _) => 1,
            _ => 2,
        }
    }

    /// El medio del borde donde esta la barra: ahi no se puede abrir con el mouse.
    fn en_la_barra(self, barra: Lado) -> bool {
        self.lado() == barra && self.esquina() == 0
    }

    /// Lo que mide la ventana de un panel de ese tamano, con las curvas que lo unen al marco.
    pub fn con_curvas(self, (ancho, alto): (f32, f32), r: f32) -> (f32, f32) {
        match (self.esquina(), self.lado().acostado()) {
            (0, true) => (ancho + 2.0 * r, alto),
            (0, false) => (ancho, alto + 2.0 * r),
            _ => (ancho + r, alto + r),
        }
    }

    /// Donde va una ventana de ese tamano, pegada al marco o a la barra. En px logicos, y el resultado en pixeles.
    pub fn donde(self, m: &Monitor, med: &Medidas, (ancho, alto): (f32, f32)) -> PhysicalPosition {
        let px = |v: f32| (v * m.escala).round() as i32;
        let (columna, renglon) = self.celda();
        PhysicalPosition::new(
            match columna {
                0 => m.x + px(med.izquierda()),
                1 => (centro(m, med).0 - ancho * m.escala / 2.0) as i32,
                _ => m.x + m.ancho - px(med.derecha() + ancho),
            },
            match renglon {
                0 => m.y + px(med.arriba()),
                1 => (centro(m, med).1 - alto * m.escala / 2.0) as i32,
                _ => m.y + m.alto - px(med.pie() + alto),
            },
        )
    }

    /// Si ese punto esta sobre una ventana de ese tamano puesta ahi, con el marco y un poco de aire alrededor.
    pub fn encima(self, m: &Monitor, med: &Medidas, t: (f32, f32), (x, y): (i32, i32)) -> bool {
        let p = self.donde(m, med, t);
        let px = |v: f32| (v * m.escala).round() as i32;
        let aire = px(med.cajones);
        let entra = |celda, v, (desde, mide), (inicio, fin)| match celda {
            0 => (inicio..desde + mide + aire).contains(&v),
            1 => (desde..desde + mide).contains(&v),
            _ => (desde - aire..fin).contains(&v),
        };
        let (columna, renglon) = self.celda();
        entra(columna, x, (p.x, px(t.0)), (m.x, m.x + m.ancho))
            && entra(renglon, y, (p.y, px(t.1)), (m.y, m.y + m.alto))
    }
}

/// El centro del hueco de un monitor, sin contar la barra, en pixeles.
pub fn centro(m: &Monitor, med: &Medidas) -> (f32, f32) {
    let corre = |a: f32, b: f32| (a - b) * m.escala;
    (
        m.x as f32 + (m.ancho as f32 + corre(med.izquierda(), med.derecha())) / 2.0,
        m.y as f32 + (m.alto as f32 + corre(med.arriba(), med.pie())) / 2.0,
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    Tablero,
    Utilidades,
    Volumen,
    Lanzador,
    Sesion,
    Avisos,
    /// El panel express de la agenda personal (CAE-90). Solo existe en la PC que tiene agenda.
    Agenda,
}

/// Todos, con el nombre con que los llama la ventana de ajustes. Mejor `paneles()`, que saca los que no hay.
pub const PANELES: [(Panel, &str); 7] = [
    (Panel::Tablero, "tablero"),
    (Panel::Utilidades, "utilidades"),
    (Panel::Volumen, "volumen"),
    (Panel::Lanzador, "lanzador"),
    (Panel::Sesion, "sesion"),
    (Panel::Avisos, "avisos"),
    (Panel::Agenda, "agenda"),
];

/// Los que hay en esta PC: la agenda, solo donde esta prendida. Asi en las otras no ocupa lugar ni se ve.
pub fn paneles() -> impl Iterator<Item = &'static (Panel, &'static str)> {
    let agenda = crate::ui_agenda::prendida();
    PANELES
        .iter()
        .filter(move |p| agenda || p.0 != Panel::Agenda)
}

impl Panel {
    /// Se abre con el mouse en el borde: no puede compartir el lugar con otro asi.
    pub fn con_mouse(self) -> bool {
        matches!(
            self,
            Panel::Tablero | Panel::Utilidades | Panel::Volumen | Panel::Agenda
        )
    }

    pub fn puede(self, s: Sitio, barra: Lado) -> bool {
        !(self.con_mouse() && s.en_la_barra(barra))
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Lugares {
    tablero: Sitio,
    utilidades: Sitio,
    volumen: Sitio,
    lanzador: Sitio,
    sesion: Sitio,
    avisos: Sitio,
    agenda: Sitio,
}

impl Lugares {
    pub const DE_SIEMPRE: Lugares = Lugares {
        tablero: Arriba,
        utilidades: AbajoDerecha,
        volumen: Derecha,
        lanzador: Abajo,
        sesion: Derecha,
        avisos: AbajoDerecha,
        agenda: ArribaDerecha,
    };

    pub fn de(&self, p: Panel) -> Sitio {
        match p {
            Panel::Tablero => self.tablero,
            Panel::Utilidades => self.utilidades,
            Panel::Volumen => self.volumen,
            Panel::Lanzador => self.lanzador,
            Panel::Sesion => self.sesion,
            Panel::Avisos => self.avisos,
            Panel::Agenda => self.agenda,
        }
    }

    fn poner(&mut self, p: Panel, s: Sitio) {
        *match p {
            Panel::Tablero => &mut self.tablero,
            Panel::Utilidades => &mut self.utilidades,
            Panel::Volumen => &mut self.volumen,
            Panel::Lanzador => &mut self.lanzador,
            Panel::Sesion => &mut self.sesion,
            Panel::Avisos => &mut self.avisos,
            Panel::Agenda => &mut self.agenda,
        } = s;
    }

    /// El otro que se abre con el mouse y ya esta ahi.
    fn ocupa(&self, p: Panel, s: Sitio) -> Option<Panel> {
        let otros = paneles().map(|o| o.0).filter(|&o| o != p);
        let mut otros = otros.filter(|o| o.con_mouse() && p.con_mouse());
        otros.find(|&o| self.de(o) == s)
    }

    fn libre(&self, p: Panel, barra: Lado) -> Option<Sitio> {
        let sirve = |s: &Sitio| p.puede(*s, barra) && self.ocupa(p, *s).is_none();
        Sitio::LIBRES.into_iter().find(sirve)
    }

    /// Lleva uno a ese lugar. Si habia otro, cambian; devuelve el que se tuvo que mover.
    pub fn mover(&mut self, p: Panel, s: Sitio, barra: Lado) -> Option<Panel> {
        if !p.puede(s, barra) {
            return None;
        }
        let (era, otro) = (self.de(p), self.ocupa(p, s).filter(|_| self.de(p) != s));
        self.poner(p, s);
        let o = otro?;
        let va = if o.puede(era, barra) && self.ocupa(o, era).is_none() {
            Some(era)
        } else {
            self.libre(o, barra)
        };
        self.poner(o, va?);
        Some(o)
    }

    /// La barra se fue a ese borde: el que estaba en el medio pasa enfrente o, si hay otro, adonde estaba la barra.
    pub fn con_barra(&mut self, barra: Lado, era: Lado) -> Option<Panel> {
        let malo = |p: &Panel| !p.puede(self.de(*p), barra);
        let p = paneles().map(|p| p.0).find(malo)?;
        let medio = |l: Lado| Sitio::LIBRES.into_iter().find(|s| s.en_la_barra(l));
        let prefiere = [medio(barra.enfrente()), medio(era)];
        let sirve = |s: &Sitio| p.puede(*s, barra) && self.ocupa(p, *s).is_none();
        let va = prefiere.into_iter().flatten().find(sirve);
        self.poner(p, va.or_else(|| self.libre(p, barra))?);
        Some(p)
    }
}

impl Default for Lugares {
    fn default() -> Self {
        Self::DE_SIEMPRE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MED: Medidas = Medidas {
        barra: 48.0,
        borde: 8.0,
        radio: 8.0,
        cajones: 25.0,
        lado: Lado::Izquierda,
    };

    #[test]
    fn dos_con_mouse_no_comparten_lugar() {
        let mut l = Lugares::default();
        // Con el menu de apagado si se puede
        assert_eq!(l.mover(Panel::Utilidades, Derecha, Lado::Izquierda), {
            Some(Panel::Volumen)
        });
        assert_eq!(l.volumen, AbajoDerecha);
        assert_eq!(l.sesion, Derecha);
        // En el medio del borde de la barra no; en su esquina si
        let antes = l;
        assert_eq!(l.mover(Panel::Tablero, Izquierda, Lado::Izquierda), None);
        assert_eq!(l, antes);
        l.mover(Panel::Tablero, ArribaIzquierda, Lado::Izquierda);
        assert_eq!(l.tablero, ArribaIzquierda);
        // El lanzador va a cualquier lado
        l.mover(Panel::Lanzador, Izquierda, Lado::Izquierda);
        assert_eq!(l.lanzador, Izquierda);
        // Sin agenda en esta PC (CAE-90), su lugar no cuenta: otro se puede poner ahi sin moverla
        assert!(paneles().all(|p| p.0 != Panel::Agenda));
        assert_eq!(
            l.mover(Panel::Tablero, ArribaDerecha, Lado::Izquierda),
            None
        );
        assert_eq!(l.agenda, ArribaDerecha);
    }

    #[test]
    fn la_barra_corre_al_que_estaba() {
        let mut l = Lugares::default();
        assert_eq!(l.con_barra(Lado::Abajo, Lado::Izquierda), None);
        assert_eq!(
            l.con_barra(Lado::Arriba, Lado::Izquierda),
            Some(Panel::Tablero)
        );
        assert_eq!(l.tablero, Abajo);
        // Enfrente ya hay otro: va adonde estaba la barra
        let mut l = Lugares {
            volumen: Izquierda,
            tablero: Derecha,
            ..Lugares::default()
        };
        assert_eq!(
            l.con_barra(Lado::Derecha, Lado::Arriba),
            Some(Panel::Tablero)
        );
        assert_eq!(l.tablero, Arriba);
    }

    #[test]
    fn cada_uno_pegado_a_su_borde() {
        let m = Monitor {
            x: -1920,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        for lado in Lado::TODOS {
            let med = Medidas { lado, ..MED };
            for s in Sitio::LIBRES {
                let t = s.con_curvas((300.0, 200.0), 25.0);
                let p = s.donde(&m, &med, t);
                let (d, a) = (p.x + t.0 as i32, p.y + t.1 as i32);
                assert!(p.x >= -1920 + 8 && d <= -8, "{s:?} {lado:?}");
                assert!(p.y >= 8 && a <= 1080 - 8, "{s:?} {lado:?}");
                let pegado = match s.lado() {
                    Lado::Izquierda => p.x + 1920,
                    Lado::Arriba => p.y,
                    Lado::Derecha => -d,
                    Lado::Abajo => 1080 - a,
                };
                assert_eq!(pegado, if s.lado() == lado { 48 } else { 8 }, "{s:?}");
                assert!(s.encima(&m, &med, t, (p.x + 5, p.y + 5)));
                assert!(!s.encima(&m, &med, t, (d + 40, a + 40)) || s == AbajoDerecha);
            }
        }
        let med = Medidas {
            lado: Lado::Arriba,
            ..MED
        };
        assert_eq!(centro(&m, &med), (-960.0, 560.0));
    }

    /// Dibuja cada panel en los ocho lugares, sobre una pantalla de mentira con la barra en distintos bordes, y lo
    /// guarda en la carpeta FERRARIA_VOLCAR: `cargo test dibuja_los_lugares -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_lugares() {
        use crate::{FilaLanzador, PanelAvisos, PanelLanzador, PanelOsd, PanelSesion};
        use crate::{PanelTablero, PanelUtilidades, Tostada};
        use slint::{ComponentHandle, ModelRc, SharedPixelBuffer, VecModel};
        use std::time::Duration;
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        let m = Monitor {
            x: 0,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        type Foto = Box<dyn Fn() -> SharedPixelBuffer<slint::Rgba8Pixel>>;
        let mut fotos: Vec<(&str, Sitio, (f32, f32), Foto)> = Vec::new();
        macro_rules! poner {
            ($nombre:expr, $tipo:ident, $mide:expr, $arma:expr) => {
                for s in Sitio::LIBRES {
                    let p = $tipo::new().unwrap();
                    p.set_animar(false);
                    p.set_lado(s.lado() as i32);
                    p.set_esquina(s.esquina());
                    #[allow(clippy::redundant_closure_call)]
                    ($arma)(&p, s);
                    let t: (f32, f32) = ($mide)(s);
                    let w = p.window();
                    w.set_position(PhysicalPosition::new(-30000, -30000));
                    w.set_size(slint::LogicalSize::new(t.0, t.1));
                    p.show().unwrap();
                    let foto = move || p.window().take_snapshot().unwrap();
                    fotos.push(($nombre, s, t, Box::new(foto)));
                }
            };
        }
        let r = MED.cajones;
        poner!(
            "tablero",
            PanelTablero,
            |s: Sitio| s.con_curvas((1000.0 + 32.0, 560.0 + 94.0), r),
            |p: &PanelTablero, _| p.set_abierto(true)
        );
        poner!(
            "utilidades",
            PanelUtilidades,
            |s: Sitio| s.con_curvas((400.0, 520.0), r),
            |p: &PanelUtilidades, _| p.set_abierto(true)
        );
        poner!(
            "volumen",
            PanelOsd,
            |s: Sitio| s.con_curvas((158.0, 212.0), r),
            |p: &PanelOsd, _| {
                p.set_con_brillo(true);
                p.set_abierto(true);
            }
        );
        poner!(
            "sesion",
            PanelSesion,
            |s: Sitio| {
                let medio = s.lado().acostado() && s.esquina() == 0;
                s.con_curvas((if medio { 614.0 } else { 364.0 }, 642.0), r)
            },
            |p: &PanelSesion, s: Sitio| {
                p.set_programando(s.esquina() == 0);
                p.set_abierto(true);
            }
        );
        poner!(
            "lanzador",
            PanelLanzador,
            |s: Sitio| s.con_curvas((910.0, 574.0), r),
            |p: &PanelLanzador, s: Sitio| {
                let arriba = s.lado() == Lado::Arriba;
                let filas = (0..5).map(|i| FilaLanzador {
                    titulo: format!("App {}", i + 1).into(),
                    icono: "\u{e405}".into(),
                    seccion: if i == if arriba { 0 } else { 4 } {
                        "Apps".into()
                    } else {
                        "".into()
                    },
                    alto: if i == if arriba { 0 } else { 4 } {
                        82.0
                    } else {
                        56.0
                    },
                    pos: i as f32 * 60.0 + if arriba && i > 0 { 26.0 } else { 0.0 },
                    ..Default::default()
                });
                p.set_titulo("Applications".into());
                p.set_detalle("Type to search".into());
                p.set_filas(ModelRc::new(VecModel::from_iter(filas)));
                p.set_largo(322.0);
                p.set_abierto(true);
                p.invoke_al_principio();
            }
        );
        poner!(
            "avisos",
            PanelAvisos,
            |_| (392.0, 300.0),
            |p: &PanelAvisos, _| {
                let t = Tostada {
                    icono: "\u{e7f4}".into(),
                    titulo: "Screenshot saved".into(),
                    mensaje: "In Pictures".into(),
                    ..Default::default()
                };
                p.set_tostadas(ModelRc::new(VecModel::from(vec![t.clone(), t])));
            }
        );
        slint::Timer::single_shot(Duration::from_secs(2), move || {
            // Una hoja por panel, con sus ocho lugares de a dos, a la mitad
            let mut hojas = std::collections::BTreeMap::new();
            for (i, (nombre, s, t, foto)) in fotos.iter().enumerate() {
                let med = Medidas {
                    lado: Lado::TODOS[(i + i / 8) % 4],
                    ..MED
                };
                let (izq, arr) = (med.izquierda() as u32, med.arriba() as u32);
                let (der, pie) = (1920 - med.derecha() as u32, 1080 - med.pie() as u32);
                let mut pantalla = image::RgbaImage::from_fn(1920, 1080, |x, y| {
                    let hueco = (izq..der).contains(&x) && (arr..pie).contains(&y);
                    image::Rgba(if hueco {
                        [70, 110, 150, 255]
                    } else {
                        [0x1b, 0x14, 0x16, 255]
                    })
                });
                let f = foto();
                let f = image::RgbaImage::from_raw(f.width(), f.height(), f.as_bytes().to_vec());
                let p = s.donde(&m, &med, *t);
                image::imageops::overlay(&mut pantalla, &f.unwrap(), p.x as i64, p.y as i64);
                let filtro = image::imageops::FilterType::Triangle;
                let chica = image::imageops::resize(&pantalla, 760, 428, filtro);
                let hoja: &mut image::RgbaImage = hojas
                    .entry(*nombre)
                    .or_insert_with(|| image::RgbaImage::new(1528, 436 * 4));
                let n = (i % 8) as i64;
                image::imageops::overlay(hoja, &chica, n % 2 * 768, n / 2 * 436);
            }
            for (nombre, hoja) in hojas {
                hoja.save(format!("{carpeta}/lugar-{nombre}.png")).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop_until_quit().unwrap();
    }

    /// Un panel abierto con el mouse en la punta de la pantalla no se va mientras siga ahi (CAE-173).
    #[test]
    fn la_punta_cuenta_como_adentro() {
        let m = Monitor {
            x: -1920,
            y: 0,
            ancho: 1920,
            alto: 1080,
            escala: 1.0,
        };
        for lado in [Lado::Izquierda, Lado::Derecha, Lado::Arriba, Lado::Abajo] {
            let med = Medidas {
                barra: 48.0,
                borde: 8.0,
                radio: 8.0,
                cajones: 25.0,
                lado,
            };
            let t = (485.0, 925.0);
            assert!(Sitio::ArribaDerecha.encima(&m, &med, t, (-1, 0)));
            assert!(!Sitio::ArribaDerecha.encima(&m, &med, t, (-700, 0)));
        }
    }
}
