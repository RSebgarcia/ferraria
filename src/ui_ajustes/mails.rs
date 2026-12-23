//! La pagina Mail de los ajustes (CAE-155): las cuentas, como se lee y se manda, y que avisa cuando llega uno. Lo
//! elegido vive en `buzon`; las cuentas, en `ui_mails`.

use super::*;
use crate::buzon::{self, CADA, DESHACER};
use crate::idioma::frase;
use crate::ui_mails::{self, Vista};

/// Lo que esta abierto en la pagina.
#[derive(Default)]
pub struct Abierto {
    cuenta: String,
    /// De que direccion es la firma que se ve; vacia = la primera
    firma_de: String,
    /// Se esta preguntando si la desconecta
    soltando: bool,
}

/// Las claves de las cuentas, que se arrastran.
const CUENTA: &str = "cuenta:";

fn pegadas(
    (clave, icono, titulo, detalle): (&str, &str, &str, &str),
    ancho: f32,
    v: Vec<OpcionAjuste>,
) -> FilaAjuste {
    FilaAjuste {
        paso: ancho,
        ..con_opciones(fila(5, clave, icono, titulo, detalle), v)
    }
}

/// Las direcciones de a dos por renglon: son largas.
fn direcciones(clave: &str, v: &Vista, elegida: &str) -> FilaAjuste {
    let v = las_de(v).into_iter().map(|d| {
        let es = d == elegida;
        opcion(&d, "", &d, es)
    });
    FilaAjuste {
        paso: 2.0,
        ..con_opciones(fila(4, clave, "", "", ""), v.collect())
    }
}

/// Las direcciones de una cuenta; mientras no se sepan, la suya.
fn las_de(v: &Vista) -> Vec<String> {
    match &v.direcciones[..] {
        [] => vec![v.id.clone()],
        d => d.iter().map(|r| r.correo.clone()).collect(),
    }
}

fn una_de(las: &[String], elegida: &str) -> String {
    let esta = las.iter().find(|d| *d == elegida);
    esta.or(las.first()).cloned().unwrap_or_default()
}

fn de_la_cuenta(v: &Vista, abierta: bool, lugar: Option<(usize, usize)>) -> FilaAjuste {
    let otras = las_de(v).len() - 1;
    let detalle = match otras {
        _ if v.afuera => "Google asks you to sign in again".to_string(),
        0 => v.id.clone(),
        1 => frase("{}, 1 alias", &[&v.id]),
        n => frase("{}, {} aliases", &[&v.id, &n]),
    };
    let clave = format!("{CUENTA}{}", v.id);
    let mut f = FilaAjuste {
        prendido: true,
        // La que esta abierta abajo queda marcada
        valor: abierta as i32 as f32,
        boton_icono: "\u{e5cc}".into(),
        lugar: lugar.map_or(-1, |l| l.0 as i32),
        ultimo: lugar.map_or(0, |l| l.1 as i32),
        ..fila(7, &clave, v.icono, &v.nombre, &detalle)
    };
    if v.afuera {
        f.boton = tr("Sign in").into();
        f.boton_icono = "\u{e898}".into();
        f.unidad = format!("mail_entrar:{}", v.id).into();
    }
    f
}

fn cuentas(v: &[Vista], entrando: bool, a: &Abierto) -> SeccionAjuste {
    let ultima = v.len().saturating_sub(1);
    let mut filas: Vec<_> = (v.iter().enumerate())
        // Con una sola no hay que ordenar
        .map(|(i, c)| de_la_cuenta(c, c.id == a.cuenta, (ultima > 0).then_some((i, ultima))))
        .collect();
    let t = if v.is_empty() {
        "Connect Gmail"
    } else {
        "Add account"
    };
    filas.push(if entrando {
        let b = ("\u{e5cd}", "Cancel");
        boton("mail_cancelar", "\u{e145}", t, "Finish in the browser", b)
    } else {
        let b = ("\u{e145}", "Add");
        let d = "You sign in on Google's page";
        boton("mail_entrar:", "\u{e158}", t, d, b)
    });
    seccion("Accounts", filas)
}

fn editor(v: &Vista, o: &buzon::Opciones, a: &Abierto) -> SeccionAjuste {
    let c = o.cuenta(&v.id).cloned().unwrap_or_default();
    let las = las_de(v);
    let iconos = buzon::ICONOS.iter().enumerate();
    let iconos = iconos.map(|(i, (icono, nombre))| {
        opcion(&i.to_string(), icono, nombre, i == c.icono) // Mismo orden
    });
    let mut filas = vec![
        fila(15, "", "", "Name", ""),
        FilaAjuste {
            texto: c.nombre.as_str().into(),
            ..fila(
                3,
                "mail_nombre",
                "",
                "Name",
                v.id.split('@').next().unwrap_or_default(),
            )
        },
        fila(15, "", "", "Icon", ""),
        FilaAjuste {
            paso: 6.0,
            ..con_opciones(fila(4, "mail_icono", "", "", ""), iconos.collect())
        },
    ];
    let varias = las.len() > 1;
    if varias {
        filas.push(fila(15, "", "", "New mail from", ""));
        filas.push(direcciones("mail_desde", v, &una_de(&las, &c.desde)));
    }
    let de = una_de(&las, &a.firma_de);
    filas.push(fila(15, "", "", "Signature", ""));
    if varias {
        filas.push(direcciones("mail_firma_de", v, &de));
    }
    filas.push(FilaAjuste {
        texto: o.firma(&v.id, &de).into(),
        ..fila(
            17,
            "mail_firma",
            "",
            "Signature",
            "Goes under what you write",
        )
    });
    filas.push(if a.soltando {
        let t = "Disconnect this account?";
        FilaAjuste {
            opciones: lista(vec![
                opcion("mail_soltar", "\u{e16f}", "Disconnect", true),
                opcion("mail_no_soltar", "\u{e5cd}", "Keep it", false),
            ]),
            ..fila(12, "", "", t, "")
        }
    } else {
        FilaAjuste {
            opciones: lista(vec![
                opcion("mail_traer", "\u{f090}", "Bring it from Gmail", false),
                opcion("mail_pregunta", "\u{e16f}", "Disconnect", false),
            ]),
            ..fila(12, "", "", "", "")
        }
    });
    if a.soltando {
        let t = "Your mail stays in Gmail. The name, icon and signatures saved here go away.";
        filas.push(fila(10, "", "", "", t));
    }
    seccion(&v.nombre, filas)
}

pub fn pagina(v: &[Vista], entrando: bool, a: &Abierto) -> Vec<SeccionAjuste> {
    let o = ajustes::mails();
    let mut s = vec![cuentas(v, entrando, a)];
    if v.is_empty() {
        return s;
    }
    if let Some(c) = v.iter().find(|c| c.id == a.cuenta) {
        s.push(editor(c, &o, a));
    }
    let dos = |si: bool| {
        vec![
            opcion("0", "", "Everything", !si),
            opcion("1", "", "Primary only", si),
        ]
    };
    let cuando = ["Right away", "After a second", "By hand"];
    let cuando = cuando.iter().enumerate();
    let cuando = cuando.map(|(i, t)| opcion(&i.to_string(), "", t, i == o.leido as usize));
    let sin_promos = "Primary leaves out promotions and social";
    s.push(seccion(
        "Reading",
        vec![
            pegadas(
                (
                    "mail_muestra",
                    "\u{e156}",
                    "What the inbox shows",
                    sin_promos,
                ),
                112.0,
                dos(o.principal),
            ),
            pegadas(
                ("mail_leido", "\u{f18c}", "Mark as read", "In Gmail too"),
                112.0,
                cuando.collect(),
            ),
        ],
    ));
    let segundos = DESHACER.map(|n| opcion(&n.to_string(), "", &format!("{n} s"), n == o.deshacer));
    s.push(seccion(
        "Sending",
        vec![
            pegadas(
                (
                    "mail_deshacer",
                    "\u{e166}",
                    "Time to undo",
                    "After you press Send",
                ),
                64.0,
                segundos.to_vec(),
            ),
            FilaAjuste {
                prendido: o.firma_al_responder,
                ..fila(
                    0,
                    "mail_firma_responder",
                    "\u{e746}",
                    "Signature in replies",
                    "New mails always carry it",
                )
            },
        ],
    ));
    let mut nuevo = vec![
        FilaAjuste {
            prendido: o.sobre,
            ..fila(
                0,
                "mail_sobre",
                "\u{e158}",
                "Envelope in the bar",
                "With how many are unread. Rest the mouse on it for the latest ones",
            )
        },
        FilaAjuste {
            prendido: o.avisa,
            ..fila(
                0,
                "mail_avisa",
                "\u{e7f4}",
                "Tell me when one arrives",
                "Quiet while Do not disturb is on",
            )
        },
    ];
    if o.avisa {
        if v.len() > 1 {
            let t = "Which accounts tell. The others only add to the envelope";
            nuevo.push(fila(15, "", "", t, ""));
            let las = v.iter().map(|c| {
                let callada = o.cuenta(&c.id).is_some_and(|c| c.callada);
                opcion(&c.id, c.icono, &c.nombre, !callada)
            });
            nuevo.push(con_opciones(
                fila(4, "mail_avisan", "", "", ""),
                las.collect(),
            ));
        }
        nuevo.push(pegadas(
            ("mail_avisa_todo", "\u{e152}", "Which mail", sin_promos),
            112.0,
            // La misma pregunta que en la bandeja, al reves
            dos(!o.avisa_todo),
        ));
    }
    if o.avisa || o.sobre {
        let cada = CADA.map(|n| opcion(&n.to_string(), "", &frase("{} min", &[&n]), n == o.cada));
        nuevo.push(pegadas(
            (
                "mail_cada",
                "\u{e8b5}",
                "Check every",
                "Also with the panel closed",
            ),
            72.0,
            cada.to_vec(),
        ));
    }
    s.push(seccion("New mail", nuevo));
    s
}

impl Ventana {
    pub(super) fn mails(&self) -> Vec<SeccionAjuste> {
        pagina(
            &ui_mails::cuentas(),
            ui_mails::entrando(),
            &self.mail.borrow(),
        )
    }

    fn cambiar_mails(self: &Rc<Self>, f: impl FnOnce(&mut buzon::Opciones)) {
        ajustes::cambiar_mails(f);
        ui_mails::repasar();
        self.pintar(false);
    }

    /// true = era de los mails.
    pub(super) fn alternar_mail(self: &Rc<Self>, clave: &str, v: bool) -> bool {
        match clave {
            "mail_firma_responder" => self.cambiar_mails(|o| o.firma_al_responder = v),
            "mail_sobre" => self.cambiar_mails(|o| o.sobre = v),
            "mail_avisa" => self.cambiar_mails(|o| o.avisa = v),
            _ => return false,
        }
        true
    }

    pub(super) fn elegir_mail(self: &Rc<Self>, clave: &str, id: &str) -> bool {
        let n = id.parse::<u64>().unwrap_or_default();
        let cuenta = self.mail.borrow().cuenta.clone();
        match clave {
            "mail_muestra" => self.cambiar_mails(|o| o.principal = n == 1),
            "mail_leido" => self.cambiar_mails(|o| o.leido = n.min(2) as u8),
            "mail_deshacer" => self.cambiar_mails(|o| o.deshacer = n),
            "mail_avisa_todo" => self.cambiar_mails(|o| o.avisa_todo = n == 0),
            "mail_cada" => self.cambiar_mails(|o| o.cada = n),
            "mail_avisan" => self.cambiar_mails(|o| {
                let c = o.de(id);
                c.callada = !c.callada;
            }),
            "mail_icono" => self.cambiar_mails(|o| o.de(&cuenta).icono = n as usize),
            "mail_desde" => self.cambiar_mails(|o| o.de(&cuenta).desde = id.into()),
            "mail_firma_de" => {
                self.mail.borrow_mut().firma_de = id.into();
                self.pintar(false);
            }
            _ => return false,
        }
        true
    }

    /// La cuenta abierta y la direccion de la firma que se ve.
    fn firma_abierta(&self) -> Option<(Vista, String)> {
        let a = self.mail.borrow();
        let v = ui_mails::cuentas().into_iter().find(|c| c.id == a.cuenta)?;
        let de = una_de(&las_de(&v), &a.firma_de);
        Some((v, de))
    }

    fn poner_firma(self: &Rc<Self>, texto: &str) {
        let Some((v, de)) = self.firma_abierta() else {
            return;
        };
        self.cambiar_mails(|o| {
            let f = &mut o.de(&v.id).firmas;
            if texto.is_empty() {
                f.remove(&de);
            } else {
                f.insert(de, texto.into());
            }
        });
    }

    /// Lo escrito ya viene sin espacios en las puntas.
    pub(super) fn escrito_mail(self: &Rc<Self>, clave: &str, t: &str) -> bool {
        match clave {
            "mail_nombre" => {
                let cuenta = self.mail.borrow().cuenta.clone();
                self.cambiar_mails(|o| o.de(&cuenta).nombre = t.into());
            }
            "mail_firma" => self.poner_firma(t),
            _ => return false,
        }
        true
    }

    pub(super) fn hacer_mail(self: &Rc<Self>, que: &str) -> bool {
        if let Some(c) = que.strip_prefix(CUENTA) {
            let mut a = self.mail.borrow_mut();
            let cuenta = if a.cuenta == c { "" } else { c };
            *a = Abierto {
                cuenta: cuenta.into(),
                ..Default::default()
            };
        } else if let Some(c) = que.strip_prefix("mail_entrar:") {
            ui_mails::entrar(c);
        } else {
            match que {
                "mail_cancelar" => ui_mails::cancelar(),
                "mail_traer" => {
                    let Some((v, de)) = self.firma_abierta() else {
                        return true;
                    };
                    let r = v.direcciones.iter().find(|r| r.correo == de);
                    match r.map_or("", |r| r.firma.trim()) {
                        "" => {
                            let t = "No signature in Gmail";
                            avisar("\u{e746}", t, &de, Tipo::Comun);
                        }
                        f => self.poner_firma(f),
                    }
                }
                "mail_pregunta" | "mail_no_soltar" => {
                    self.mail.borrow_mut().soltando = que == "mail_pregunta";
                }
                "mail_soltar" => {
                    let a = self.mail.take();
                    ui_mails::desconectar(&a.cuenta);
                }
                _ => return false,
            }
        }
        self.pintar(false);
        true
    }

    /// Se arrastro una cuenta a ese lugar. true = era una cuenta.
    pub(super) fn mover_cuenta(&self, clave: &str, a: usize) -> bool {
        let Some(id) = clave.strip_prefix(CUENTA) else {
            return false;
        };
        let las = ui_mails::cuentas().into_iter().map(|c| c.id).collect();
        let orden = llevar(las, id, a);
        ajustes::cambiar_mails(|o| {
            for c in &orden {
                o.de(c);
            }
            let lugar = |c: &str| orden.iter().position(|o| o == c);
            o.cuentas
                .sort_by_key(|c| lugar(&c.correo).unwrap_or(usize::MAX));
        });
        ui_mails::repasar();
        true
    }
}

#[cfg(test)]
pub fn abrir_de_prueba(v: &Ventana, cuenta: &str, soltando: bool) {
    let mut a = v.mail.borrow_mut();
    (a.cuenta, a.soltando) = (cuenta.into(), soltando);
}

pub fn es_cuenta(clave: &str) -> bool {
    clave.starts_with(CUENTA)
}
