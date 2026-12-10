//! La lista de un grupo de tareas (CAE-71): sus ventanas y, si es un navegador, las pestanas de cada una.
//!
//! Para Windows, un navegador con 20 pestanas es una sola ventana. Las pestanas se leen con la interfaz
//! de accesibilidad (UI Automation), solo al abrir la lista y sin entrar en las paginas: entrar haria que
//! el navegador prepare la accesibilidad de cada una, que es caro. Al cerrar la lista se suelta todo.

use crate::ventanas;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern, TreeScope_Children,
    UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_InvokePatternId, UIA_NamePropertyId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
};

/// Un renglon de la lista: una pestana, o una ventana entera.
pub struct Fila {
    pub titulo: String,
    /// La pestana que se ve en su ventana, o la ventana que tiene el teclado.
    pub activa: bool,
    /// Si empieza otra ventana del navegador: la lista la separa con una linea.
    pub corte: bool,
}

/// Una ventana del grupo.
#[derive(Clone)]
pub struct Ventana {
    pub hwnd: isize,
    pub titulo: String,
}

type Listo = Box<dyn FnOnce(Vec<Fila>) + Send>;

enum Pedido {
    Leer(i32, Vec<Ventana>, bool, Listo),
    Elegir(i32, usize),
    Cerrar(i32, usize),
    Soltar(i32),
}

/// El hilo que habla con los navegadores: si uno tarda en contestar, la barra no se traba.
pub struct Pestanas(Sender<Pedido>);

impl Pestanas {
    /// `traer` trae una ventana al frente; puede tardar.
    pub fn arrancar(traer: Arc<dyn Fn(isize) + Send + Sync>) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut uia: Option<IUIAutomation> = None;
            // Lo que se ve en la lista `serie`: cada renglon, su ventana y su pestana
            let mut serie = 0;
            let mut filas: Vec<(isize, Option<IUIAutomationElement>)> = Vec::new();
            while let Ok(p) = rx.recv() {
                match p {
                    Pedido::Leer(s, ventanas, navegador, listo) => {
                        serie = s;
                        filas.clear();
                        if navegador && uia.is_none() {
                            uia = conectar().ok();
                        }
                        let frente = ventanas::activa();
                        let mut salida = Vec::new();
                        for (n, v) in ventanas.iter().enumerate() {
                            let pestanas = match &uia {
                                Some(u) if navegador => leer(u, v.hwnd).unwrap_or_default(),
                                _ => Vec::new(),
                            };
                            // En pantalla completa el navegador no muestra pestanas: va la ventana
                            if pestanas.is_empty() {
                                salida.push(Fila {
                                    titulo: v.titulo.clone(),
                                    activa: v.hwnd == frente,
                                    corte: navegador && n > 0,
                                });
                                filas.push((v.hwnd, None));
                            }
                            for (i, (titulo, activa, e)) in pestanas.into_iter().enumerate() {
                                salida.push(Fila {
                                    titulo,
                                    activa,
                                    corte: i == 0 && n > 0,
                                });
                                filas.push((v.hwnd, Some(e)));
                            }
                        }
                        listo(salida);
                    }
                    // Si la lista ya es otra, el renglon no es el que se toco: no se hace nada
                    Pedido::Elegir(s, i) if s == serie => {
                        if let Some((hwnd, e)) = filas.get(i) {
                            if let Some(e) = e {
                                let _ = elegir(e);
                            }
                            let (traer, hwnd) = (traer.clone(), *hwnd);
                            std::thread::spawn(move || traer(hwnd));
                        }
                    }
                    Pedido::Cerrar(s, i) if s == serie => match filas.get(i) {
                        Some((_, Some(e))) => {
                            if let Some(u) = &uia {
                                let _ = cerrar(u, e);
                            }
                        }
                        Some((hwnd, None)) => ventanas::cerrar(*hwnd),
                        None => {}
                    },
                    Pedido::Soltar(s) if s == serie => {
                        filas.clear();
                        uia = None;
                    }
                    _ => {}
                }
            }
        });
        Pestanas(tx)
    }

    /// Arma la lista `serie` y se la pasa a `listo` (en el hilo de las pestanas).
    pub fn leer(
        &self,
        serie: i32,
        ventanas: Vec<Ventana>,
        navegador: bool,
        listo: impl FnOnce(Vec<Fila>) + Send + 'static,
    ) {
        let p = Pedido::Leer(serie, ventanas, navegador, Box::new(listo));
        let _ = self.0.send(p);
    }

    /// Muestra la pestana o la ventana del renglon `i`.
    pub fn elegir(&self, serie: i32, i: usize) {
        let _ = self.0.send(Pedido::Elegir(serie, i));
    }

    /// Cierra la pestana o la ventana del renglon `i`.
    pub fn cerrar(&self, serie: i32, i: usize) {
        let _ = self.0.send(Pedido::Cerrar(serie, i));
    }

    /// La lista se cerro: se suelta la conexion con el navegador.
    pub fn soltar(&self, serie: i32) {
        let _ = self.0.send(Pedido::Soltar(serie));
    }
}

fn conectar() -> Result<IUIAutomation> {
    unsafe {
        let u: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        // Un navegador colgado no puede frenar la lista mas que esto
        u.SetConnectionTimeout(500)?;
        u.SetTransactionTimeout(500)?;
        u.cast()
    }
}

/// Un pedido sobre la vista completa de la ventana: en la comun, si esta minimizada no hay pestanas.
fn pedido(u: &IUIAutomation) -> Result<IUIAutomationCacheRequest> {
    unsafe {
        let p = u.CreateCacheRequest()?;
        p.SetTreeFilter(&u.RawViewCondition()?)?;
        Ok(p)
    }
}

/// Una pestana: titulo, si es la que se ve, y la pestana en si.
type Pestana = (String, bool, IUIAutomationElement);

/// Las pestanas de una ventana.
fn leer(u: &IUIAutomation, hwnd: isize) -> Result<Vec<Pestana>> {
    unsafe {
        let pedir = pedido(u)?;
        for p in [
            UIA_ControlTypePropertyId,
            UIA_ClassNamePropertyId,
            UIA_NamePropertyId,
            UIA_SelectionItemIsSelectedPropertyId,
        ] {
            pedir.AddProperty(p)?;
        }
        let raiz = u.ElementFromHandle(HWND(hwnd as *mut _))?;
        let mut v = Vec::new();
        bajar(u, &raiz, &pedir, 0, &mut v)?;
        Ok(v)
    }
}

/// Recorre las partes de la ventana hasta las pestanas, sin entrar en las paginas.
fn bajar(
    u: &IUIAutomation,
    e: &IUIAutomationElement,
    pedir: &IUIAutomationCacheRequest,
    nivel: u32,
    v: &mut Vec<Pestana>,
) -> Result<()> {
    if nivel > 16 {
        return Ok(());
    }
    unsafe {
        let hijos = e.FindAllBuildCache(TreeScope_Children, &u.CreateTrueCondition()?, pedir)?;
        for i in 0..hijos.Length()? {
            let h = hijos.GetElement(i)?;
            let tipo = h.CachedControlType()?;
            if tipo == UIA_DocumentControlTypeId {
                continue;
            }
            if tipo == UIA_TabItemControlTypeId {
                // "EdgeTab" en Edge, "Tab" en los demas navegadores de la familia de Chrome
                let clase = h.CachedClassName()?.to_string();
                if clase == "EdgeTab" || clase == "Tab" {
                    let activa = h
                        .GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId)
                        .and_then(|x| bool::try_from(&x))
                        .unwrap_or(false);
                    v.push((limpiar(&h.CachedName()?.to_string()), activa, h));
                }
                continue;
            }
            // Una parte que desaparecio justo ahora no arruina el resto
            let _ = bajar(u, &h, pedir, nivel + 1, v);
        }
    }
    Ok(())
}

fn elegir(e: &IUIAutomationElement) -> Result<()> {
    unsafe {
        e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?
            .Select()
    }
}

/// Aprieta la X de la pestana.
fn cerrar(u: &IUIAutomation, e: &IUIAutomationElement) -> Result<()> {
    unsafe {
        let hijos =
            e.FindAllBuildCache(TreeScope_Children, &u.CreateTrueCondition()?, &pedido(u)?)?;
        for i in 0..hijos.Length()? {
            let h = hijos.GetElement(i)?;
            if h.CurrentClassName()?.to_string().contains("CloseButton") {
                return h
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?
                    .Invoke();
            }
        }
    }
    Ok(())
}

/// El navegador le agrega al titulo el estado y la memoria ("X: en suspension - Uso de memoria - 241 MB").
fn limpiar(nombre: &str) -> String {
    let mut s = nombre.trim();
    if let Some((antes, ultimo)) = s.rsplit_once(" - ") {
        let es_memoria = ultimo.starts_with(|c: char| c.is_ascii_digit())
            && ["KB", "MB", "GB"].iter().any(|u| ultimo.ends_with(u));
        if let (true, Some((titulo, _))) = (es_memoria, antes.rsplit_once(" - ")) {
            s = titulo;
        }
    }
    for estado in [
        "en suspensión",
        "reproducción de audio",
        "audio silenciado",
        "Sleeping",
        "Inactive tab",
        "Audio playing",
        "Audio muted",
    ] {
        if let Some(t) = s.strip_suffix(estado) {
            if let Some(t) = t.strip_suffix(": ").or_else(|| t.strip_suffix(" - ")) {
                s = t;
            }
        }
    }
    s.to_string()
}

#[cfg(test)]
mod pruebas {
    use super::limpiar;

    #[test]
    fn saca_el_estado_y_la_memoria() {
        assert_eq!(
            limpiar("sticker - Google Search: en suspensión - Uso de memoria - 241 MB"),
            "sticker - Google Search"
        );
        assert_eq!(
            limpiar("GTA - YouTube: reproducción de audio - Uso de memoria - 1,2 GB"),
            "GTA - YouTube"
        );
        assert_eq!(limpiar("Notas: plan - Docs"), "Notas: plan - Docs");
    }
}
