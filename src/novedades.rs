//! Los programas que tienen algo que todavia no se vio (CAE-111), para marcarlos en la barra.
//!
//! Se sabe por dos lados: las notificaciones de Windows que siguen pendientes, y las ventanas que piden
//! atencion (lo que hace parpadear su boton en la barra de tareas de Windows). Las dos se dan por vistas
//! al pasar a una ventana de ese programa.

use crate::apps::{self, App};
use crate::avisos::{self, Aviso};
use crate::{sistema, ventanas};
use std::sync::Mutex;

/// Las ventanas que pidieron atencion, y cuando.
static PIDIERON: Mutex<Vec<(isize, i64)>> = Mutex::new(Vec::new());
/// Los que avisaron y no tienen ninguna ventana abierta: si estan, se marcan en la bandeja.
static SIN_VENTANA: Mutex<Vec<App>> = Mutex::new(Vec::new());

/// Una ventana pide atencion. La que esta al frente ya se esta viendo. Windows lo repite con cada parpadeo.
pub fn pide_atencion(hwnd: isize) {
    if hwnd == 0 || hwnd == ventanas::activa() {
        return;
    }
    let Ok(mut p) = PIDIERON.lock() else { return };
    if !p.iter().any(|(h, _)| *h == hwnd) {
        p.push((hwnd, avisos::ahora()));
        ventanas::avisar();
    }
}

/// Que se vio y que no. Lo lleva el hilo que redibuja la barra.
pub struct Novedades {
    /// Cuando se miro por ultima vez cada programa
    vistos: Vec<(App, i64)>,
    al_frente: Option<App>,
    /// Lo de antes de arrancar no cuenta
    desde: i64,
    avisos: Vec<Aviso>,
    pidieron: Vec<(App, i64)>,
    /// Lo mas nuevo por lo que ya se llamo la atencion
    ultima: i64,
}

impl Novedades {
    pub fn nuevas() -> Novedades {
        Novedades {
            vistos: Vec::new(),
            al_frente: None,
            desde: avisos::ahora(),
            avisos: Vec::new(),
            pidieron: Vec::new(),
            ultima: 0,
        }
    }

    /// Vuelve a mirar que hay pendiente, con `frente` como la ventana en uso.
    pub fn releer(&mut self, frente: isize) {
        let ahora = avisos::ahora();
        // El que estaba al frente se vio hasta recien, aunque ahora haya otro
        let nuevo = apps::de_ventana(frente);
        let viejo = std::mem::replace(&mut self.al_frente, nuevo.clone());
        for app in viejo.into_iter().chain(nuevo) {
            match self.vistos.iter_mut().find(|(a, _)| a.clave == app.clave) {
                Some((_, h)) => *h = ahora,
                None => self.vistos.push((app, ahora)),
            }
        }
        self.pidieron.clear();
        if let Ok(mut p) = PIDIERON.lock() {
            p.retain(|&(h, hora)| {
                let app = apps::de_ventana(h).filter(|a| {
                    let visto = |(v, t): &(App, i64)| v.clave == a.clave && *t >= hora;
                    !self.vistos.iter().any(visto)
                });
                let sigue = app.is_some();
                self.pidieron.extend(app.map(|a| (a, hora)));
                sigue
            });
        }
        self.avisos = avisos::lista();
        self.avisos.retain(|a| {
            let visto = |(v, t): &(App, i64)| *t >= a.hora && es_de(&a.app, v);
            a.hora > self.desde && !self.vistos.iter().any(visto)
        });
    }

    pub fn hay(&self) -> bool {
        !self.avisos.is_empty() || !self.pidieron.is_empty()
    }

    /// Si ese programa tiene algo sin ver, cuando llego lo ultimo.
    pub fn de(&self, app: &App) -> Option<i64> {
        let avisos = self.avisos.iter().filter(|a| es_de(&a.app, app));
        let pidieron = self.pidieron.iter().filter(|(a, _)| a.clave == app.clave);
        avisos
            .map(|a| a.hora)
            .chain(pidieron.map(|(_, h)| *h))
            .max()
    }

    /// Si es mas nuevo que lo ultimo que se mostro: ahi late.
    pub fn es_nueva(&mut self, hora: i64) -> bool {
        let si = hora > self.ultima;
        self.ultima = self.ultima.max(hora);
        si
    }

    /// Anota los que avisaron y no son de ninguna de esas ventanas. true = cambiaron.
    pub fn guardar_sin_ventana(&self, con_ventana: &[App]) -> bool {
        let mut v: Vec<App> = Vec::new();
        for a in &self.avisos {
            let repetido = v.iter().any(|x| x.clave == a.app.clave);
            if !repetido && !con_ventana.iter().any(|c| es_de(&a.app, c)) {
                v.push(a.app.clone());
            }
        }
        let Ok(mut s) = SIN_VENTANA.lock() else {
            return false;
        };
        let claves = |l: &[App]| l.iter().map(|a| a.clave.clone()).collect::<Vec<_>>();
        let cambio = claves(&s) != claves(&v);
        *s = v;
        cambio
    }
}

/// Si el programa del icono de la bandeja aviso algo y no tiene ventana donde marcarlo.
pub fn en_bandeja(ruta: impl FnOnce() -> Option<String>) -> bool {
    let Ok(s) = SIN_VENTANA.lock() else {
        return false;
    };
    // Casi siempre no hay ninguno, y entonces no hace falta buscar de quien es el icono
    !s.is_empty()
        && ruta()
            .and_then(|r| apps::de_ruta(&r))
            .is_some_and(|app| s.iter().any(|a| es_de(a, &app)))
}

/// Va al programa que aviso: a su ventana si tiene una a la vista, y si no lo abre como desde Inicio (el que ya
/// esta corriendo muestra la suya). A que chat, no se sabe: casi ninguno lo dice en la notificacion.
pub fn abrir(aviso: &App) {
    let aviso = aviso.clone();
    std::thread::spawn(move || {
        let suya = |h: &isize| apps::de_ventana(*h).is_some_and(|a| es_de(&aviso, &a));
        match ventanas::tareas().iter().map(|t| t.hwnd).find(suya) {
            Some(h) => ventanas::activar(h),
            None => sistema::abrir(&format!(r"shell:AppsFolder\{}", aviso.clave)),
        }
    });
}

/// Si la notificacion de `aviso` (su clave es la identidad con la que avisa) es del programa `app` (su
/// clave es la ruta del .exe, o su identidad si tiene una propia).
fn es_de(aviso: &App, app: &App) -> bool {
    let (id, clave) = (aviso.clave.to_lowercase(), app.clave.to_lowercase());
    if id.is_empty() || clave.is_empty() {
        return false;
    }
    if id == clave {
        return true;
    }
    // Las de la Tienda: "MSTeams_8wek!MSTeams" vive en "...\WindowsApps\MSTeams_26304.1_x64__8wek\"
    if let Some((nombre, firma)) = id.split_once('!').and_then(|(f, _)| f.rsplit_once('_')) {
        return clave.contains(&format!(r"\{nombre}_")) && clave.contains(&format!(r"__{firma}\"));
    }
    if !aviso.nombre.is_empty() && aviso.nombre.eq_ignore_ascii_case(&app.nombre) {
        return true;
    }
    // "me.paolino.zapfast" es zapfast.exe, y "...\v1.0\powershell.exe", powershell.exe
    let Some(exe) = clave
        .rsplit('\\')
        .next()
        .and_then(|e| e.strip_suffix(".exe"))
    else {
        return false;
    };
    let id = id.strip_suffix(".exe").unwrap_or(&id);
    id.rsplit(['.', '\\']).next() == Some(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(clave: &str, nombre: &str) -> App {
        App {
            clave: clave.into(),
            nombre: nombre.into(),
            icono: None,
            navegador: false,
        }
    }

    #[test]
    fn de_quien_es_la_notificacion() {
        let teams = app(
            r"C:\Program Files\WindowsApps\MSTeams_26304.1215.5447.8183_x64__8wekyb3d8bbwe\ms-teams.exe",
            "Microsoft Teams",
        );
        let edge = app(r"C:\Edge\msedge.exe", "Microsoft Edge");
        let zap = app(r"C:\ZapFast\zapfast.exe", "");
        let id_teams = app("MSTeams_8wekyb3d8bbwe!MSTeams", "Teams");
        assert!(es_de(&id_teams, &teams));
        assert!(!es_de(&id_teams, &edge));
        // Otra de la Tienda con el mismo fabricante
        assert!(!es_de(&app("Fotos_8wekyb3d8bbwe!App", "Teams"), &teams));
        assert!(es_de(&app("MSEdge", "Microsoft Edge"), &edge));
        assert!(es_de(&app("me.paolino.zapfast", ""), &zap));
        let consola = app(r"C:\Windows\v1.0\powershell.exe", "Windows PowerShell 5.1");
        let id_consola = app(r"{1AC1}\v1.0\powershell.exe", "Windows PowerShell");
        assert!(es_de(&id_consola, &consola));
        // Una app web lleva la misma identidad en la ventana y en el aviso
        let web = app("MSEdge._crx_abc", "");
        assert!(es_de(&app("MSEdge._crx_abc", "WhatsApp"), &web));
        assert!(!es_de(&app("", ""), &web));
    }

    #[test]
    fn late_una_vez_por_novedad() {
        let mut n = Novedades::nuevas();
        assert!(!n.hay());
        assert!(n.es_nueva(10));
        assert!(!n.es_nueva(10));
        assert!(n.es_nueva(11));
    }
}
