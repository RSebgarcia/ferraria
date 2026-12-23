//! El panel de utilidades (CAE-59), el "utilities" de Stellaria: sale de la esquina de abajo a la derecha (o de donde se elija, CAE-142) al
//! llevar el mouse ahi o con Win+Alt+U. Wi-Fi, Bluetooth, microfono, modo juego, mantener despierta la PC,
//! pomodoro y capturas. Si la PC no tiene Wi-Fi, en su lugar va el selector de color; si no tiene Bluetooth,
//! No molestar.

use crate::clima::Clima;
use crate::config::{Config, Medidas};
use crate::idioma::{frase, tr};
use crate::lugares::Panel;
use crate::monitores::{self, Monitor};
use crate::pomodoro::{self, Pomodoro};
use crate::sistema::{self, Niveles, Orden};
use crate::ui_avisos::{avisar, Tipo};
use crate::{
    ajustes, avisos, estado, medios, radios, sharex, ui_ajustes, ui_color, ui_copiado,
    ui_inactividad, ui_pendientes, ui_tablero, ui_texto, ventanas, widgets, DatoCabecera,
    PanelUtilidades, TintaMini,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FOLDERID_Screenshots, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

pub const TITULO: &str = "ferraria-utilidades";
/// El ancho del panel en px logicos, con una columna. El alto depende de las tarjetas.
pub const ANCHO: f32 = 400.0;

type Animar = Box<dyn Fn(bool)>;

struct Utilidades {
    panel: PanelUtilidades,
    mons: Vec<Monitor>,
    med: Medidas,
    /// Lo que mide el panel
    ancho: Cell<f32>,
    alto: Cell<f32>,
    donde: Cell<usize>,
    /// Lo abrio el mouse desde el borde: se va apenas sale
    con_mouse: Cell<bool>,
    adentro: Cell<Instant>,
    /// La ventana que tenia el teclado, para devolverselo
    antes: Cell<isize>,
    tuvo: Cell<bool>,
    /// Lo tiene solo un momento, para el portapapeles (CAE-103)
    prestado: Cell<bool>,
    pomodoro: Cell<Pomodoro>,
    /// El icono y los grados, para el encabezado (CAE-145)
    clima: RefCell<Option<(String, String)>>,
    /// Pone o saca las animaciones de todos los paneles
    animar: RefCell<Option<Animar>>,
    vigia: slint::Timer,
    cierre: slint::Timer,
    /// Solo mientras anda el pomodoro
    segundero: slint::Timer,
}

thread_local! {
    static ELLAS: RefCell<Option<Rc<Utilidades>>> = const { RefCell::new(None) };
}

fn utilidades() -> Option<Rc<Utilidades>> {
    ELLAS.with_borrow(|u| u.clone())
}

fn ahora() -> i64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH);
    t.map_or(0, |t| t.as_millis() as i64)
}

/// Lo abre en ese monitor, o lo cierra si estaba abierto. None = donde esta el mouse.
pub fn alternar(i: Option<usize>) {
    let Some(u) = utilidades() else { return };
    if u.panel.get_abierto() {
        return u.cerrar();
    }
    let i = i.or_else(|| monitores::cual(&u.mons, monitores::mouse()));
    u.abrir(i.unwrap_or(0), false);
}

/// Lo pidio el mouse desde su borde.
pub fn asomar(i: usize) {
    if let Some(u) = utilidades() {
        if !u.panel.get_abierto() {
            u.abrir(i, true);
        }
    }
}

/// Hace esa pregunta como si Ferraria no mantuviera despierta la PC: Windows no distingue quien lo pidio. Va en el
/// hilo de las ventanas, que es el que lo pidio.
pub fn sin_mantener<T>(f: impl FnOnce() -> T) -> T {
    let Some(u) = utilidades().filter(|u| u.panel.get_despierta()) else {
        return f();
    };
    u.despertar(false);
    let r = f();
    u.despertar(true);
    r
}

pub fn abierto() -> bool {
    utilidades().is_some_and(|u| u.panel.get_abierto())
}

pub fn irse() {
    if let Some(u) = utilidades() {
        u.cerrar();
    }
}

pub fn boton_apretado() -> bool {
    [VK_LBUTTON, VK_RBUTTON]
        .into_iter()
        .any(|b| unsafe { GetAsyncKeyState(b.into()) } < 0)
}

/// Arranca o frena el pomodoro desde otro lado (el Inicio de la agenda, CAE-90).
pub fn alternar_pomodoro() {
    let Some(u) = utilidades() else { return };
    let mut p = u.pomodoro.get();
    p.alternar(ahora());
    u.cambiar_pomodoro(p);
}

/// Como va el pomodoro: si anda, si es la pausa y cuanto le queda ("24:13").
pub fn como_va_pomodoro() -> (bool, bool, String) {
    let Some(u) = utilidades() else {
        return (false, false, String::new());
    };
    let p = u.pomodoro.get();
    (p.anda(), p.pausa, pomodoro::reloj(p.resta(ahora())))
}

/// El portapapeles de Windows le contesta solo a quien tiene el teclado (CAE-103). Hay que devolverlo enseguida.
pub fn pedir_teclado() {
    let Some(u) = utilidades() else { return };
    if u.panel.get_abierto() {
        u.recordar_ventana();
        u.prestado.set(u.con_mouse.get());
        unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
    }
}

pub fn devolver_teclado() {
    let Some(u) = utilidades() else { return };
    let mia = monitores::ventana(TITULO);
    unsafe {
        if u.prestado.replace(false) && GetForegroundWindow() as isize == mia {
            SetForegroundWindow(u.antes.get() as HWND);
        }
    }
}

/// Llegaron los niveles de sonido.
pub fn niveles(n: &Niveles) {
    if let Some(u) = utilidades() {
        u.panel.set_hay_mic(n.entrada.is_some());
        u.panel.set_mic(n.entrada.is_some_and(|e| !e.1));
    }
}

/// Llego el tiempo; None = apagado.
pub fn clima(c: Option<&Clima>) {
    if let Some(u) = utilidades() {
        *u.clima.borrow_mut() = c.map(|c| (c.icono.to_string(), c.temperatura.clone()));
        u.pintar_cabecera();
    }
}

/// Cambio la lista de pendientes.
pub fn repasar_cabecera() {
    if let Some(u) = utilidades() {
        u.pintar_cabecera();
    }
}

/// La luna de noche, el sol asomando a la manana y a la tarde, y el sol.
fn cielo(hora: u16) -> &'static str {
    match hora {
        6..=8 | 18..=19 => "\u{e1c6}",
        9..=17 => "\u{e518}",
        _ => "\u{f159}",
    }
}

/// Lo que falta hacer, abajo de la fecha. `ya`: el que sigue se ve al lado.
fn quedan(faltan: i32, proximo: Option<&str>, ya: bool) -> String {
    match (faltan, proximo) {
        (1, Some(p)) if !ya => frase("1 thing to do: {}", &[&p]),
        (1, _) => tr("1 thing to do").into(),
        (n, Some(p)) if !ya => frase("{} things to do, the next one is {}", &[&n, &p]),
        (0, _) => tr("Nothing left to do").into(),
        (n, _) => frase("{} things to do", &[&n]),
    }
}

/// El modo juego: los paneles aparecen y se van de una, sin animarse.
pub fn juego() -> bool {
    utilidades().is_some_and(|u| u.panel.get_juego())
}

pub fn alternar_juego() {
    let Some(u) = utilidades() else { return };
    let v = !u.panel.get_juego();
    u.poner_juego(v);
    estado::cambiar(|e| e.juego = v);
}

/// Se prendieron o apagaron las animaciones en los ajustes (CAE-60).
pub fn repasar_animaciones() {
    if let Some(u) = utilidades() {
        u.poner_juego(u.panel.get_juego());
    }
}

/// Lo mas alto que puede ser el panel, para dibujarlo en chico como va a quedar.
pub fn tope() -> f32 {
    utilidades().map_or(f32::MAX, |u| u.tope(0))
}

/// Cambio que tarjetas se ven, o su orden (CAE-96).
pub fn repasar_tarjetas() {
    let Some(u) = utilidades() else { return };
    // Lo que se saca no puede seguir andando sin donde frenarlo
    if !ajustes::en_utiles("despierta") && u.panel.get_despierta() {
        u.despertar(false);
    }
    let mut p = u.pomodoro.get();
    if !ajustes::en_utiles("timer") && p.anda() {
        p.alternar(ahora());
        u.cambiar_pomodoro(p);
    }
    u.acomodar(u.donde.get());
    // Si estaba abierto, que tome la medida nueva la proxima vez
    if u.panel.get_abierto() {
        u.cerrar();
    }
}

/// Como se apagan las animaciones. Se llama cuando ya estan todos los paneles.
pub fn al_cambiar_juego(f: impl Fn(bool) + 'static) {
    if let Some(u) = utilidades() {
        u.animar.replace(Some(Box::new(f)));
        u.poner_juego(estado::leer().juego);
    }
}

impl Utilidades {
    /// Lo mas alto que puede ser el panel en ese monitor.
    fn tope(&self, i: usize) -> f32 {
        let m = self.mons[i];
        let s = ajustes::sitio(Panel::Utilidades);
        let curvas = s.con_curvas((0.0, 0.0), self.med.cajones).1;
        m.alto as f32 / m.escala - self.med.arriba() - self.med.pie() - curvas
    }

    fn acomodar(&self, i: usize) {
        let (lugares, ancho, alto) = {
            let o = ajustes::otros();
            widgets::utiles(&o.utiles, self.tope(i), &o.encabezados)
        };
        self.ancho.set(ancho);
        self.alto.set(alto);
        self.panel.set_ancho(ancho);
        self.panel
            .set_lugares(ModelRc::new(VecModel::from(lugares.to_vec())));
    }

    /// La ventana, con las curvas.
    fn mide(&self) -> (f32, f32) {
        let t = (self.ancho.get(), self.alto.get());
        ajustes::sitio(Panel::Utilidades).con_curvas(t, self.med.cajones)
    }

    fn abrir(self: &Rc<Self>, i: usize, mouse: bool) {
        let (p, m) = (&self.panel, self.mons[i]);
        self.donde.set(i);
        self.con_mouse.set(mouse);
        self.tuvo.set(false);
        self.adentro.set(Instant::now());
        self.cierre.stop();

        self.acomodar(i);
        let s = ajustes::sitio(Panel::Utilidades);
        p.set_lado(s.lado() as i32);
        p.set_esquina(s.esquina());
        let t = self.mide();
        crate::tamano::medir(p.window(), t.0, t.1);
        p.window().set_position(s.donde(&m, &self.med, t));
        p.set_no_molestar(avisos::no_molestar());
        p.set_hay_sharex(sharex::esta());
        p.set_mas_capturas(false);
        self.pintar_pomodoro();
        ui_pendientes::repasar();
        self.pintar_cabecera();
        leer_radios();

        self.recordar_ventana();
        monitores::mostrar(TITULO, true);
        if !mouse {
            unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
            p.invoke_enfocar();
        }
        p.set_abierto(true);
        ui_copiado::repasar();
        let yo = self.clone();
        let ms = Duration::from_millis(50);
        self.vigia
            .start(slint::TimerMode::Repeated, ms, move || yo.vigilar());
    }

    /// Toma el teclado para escribir. Desde ahi ya no se cierra porque el mouse se vaya.
    fn teclado(&self) {
        if self.con_mouse.replace(false) {
            self.tuvo.set(false);
            // Si lo tenia prestado, se lo queda
            self.prestado.set(false);
            self.recordar_ventana();
            unsafe { SetForegroundWindow(monitores::ventana(TITULO) as HWND) };
        }
    }

    /// A quien devolverle el teclado. Un clic en el panel ya se lo saca: ahi vale la que estaba al abrirlo.
    fn recordar_ventana(&self) {
        let h = unsafe { GetForegroundWindow() } as isize;
        if h != monitores::ventana(TITULO) {
            self.antes.set(h);
        }
    }

    fn cerrar(self: &Rc<Self>) {
        self.vigia.stop();
        self.panel.set_abierto(false);
        self.prestado.set(false);
        unsafe {
            // Solo si todavia lo tiene el panel: si no, ya se eligio otra ventana
            if GetForegroundWindow() as isize == monitores::ventana(TITULO) {
                SetForegroundWindow(self.antes.get() as HWND);
            }
        }
        let ms = Duration::from_millis(380);
        self.cierre.start(slint::TimerMode::SingleShot, ms, || {
            monitores::mostrar(TITULO, false)
        });
    }

    /// Cada 50 ms mientras esta abierto.
    fn vigilar(self: &Rc<Self>) {
        let m = self.mons[self.donde.get()];
        if monitores::tapado(&m) {
            return self.cerrar();
        }
        if self.con_mouse.get() {
            let s = ajustes::sitio(Panel::Utilidades);
            let encima = s.encima(&m, &self.med, self.mide(), monitores::mouse());
            if encima {
                self.adentro.set(Instant::now());
            } else if self.adentro.get().elapsed() > Duration::from_millis(150) {
                self.cerrar();
            }
        } else if unsafe { GetForegroundWindow() } as isize == monitores::ventana(TITULO) {
            self.tuvo.set(true);
        } else if self.tuvo.get() {
            self.cerrar();
        }
    }

    fn poner_juego(&self, v: bool) {
        self.panel.set_juego(v);
        if let Some(f) = &*self.animar.borrow() {
            f(!v);
        }
    }

    /// La fecha y lo que se eligio para acompanarla (CAE-145).
    fn pintar_cabecera(&self) {
        let (p, e) = (&self.panel, ajustes::encabezados());
        p.set_cabecera(e.utilidades as i32);
        p.set_titulos(e.titulos);
        p.set_fecha(ui_tablero::fecha().into());
        p.set_fecha_corta(ui_tablero::fecha_corta().into());
        let proximo = ui_pendientes::proximo().map(|p| p.0);
        let en_pastilla = e.tiene("pendiente");
        p.set_detalle(quedan(p.get_pendientes_faltan(), proximo.as_deref(), en_pastilla).into());
        let dato = |id: &str| {
            let (icono, texto) = match id {
                "clima" => self.clima.borrow().clone()?,
                "pendiente" => ("\u{e6b1}".into(), proximo.clone()?),
                "musica" => (
                    "\u{e405}".into(),
                    Some(medios::titulo()).filter(|t| !t.is_empty())?,
                ),
                "despierta" if p.get_despierta() => ("\u{efef}".into(), tr("Awake").into()),
                "despierta" => ("\u{e1f9}".into(), tr("Can sleep").into()),
                _ => return None,
            };
            Some(DatoCabecera {
                icono: icono.into(),
                texto: texto.into(),
            })
        };
        // En el orden de la lista, y los botones al final
        let datos = (widgets::MUESTRA.iter().map(|m| m.0)).filter(|id| e.tiene(id));
        let datos: Vec<_> = datos.filter_map(dato).collect();
        p.set_datos(ModelRc::new(VecModel::from(datos)));
        p.set_rapidos(e.tiene("botones"));
        let t = ui_tablero::ahora_local();
        let minutos = t.wHour as f32 * 60.0 + t.wMinute as f32;
        p.set_dia(if e.linea_del_dia {
            minutos / 1440.0
        } else {
            -1.0
        });
        p.set_cabecera_icono(
            if e.sol_y_luna {
                cielo(t.wHour)
            } else {
                "\u{e1bd}"
            }
            .into(),
        );
    }

    /// Mantener despierta la PC. Vale para este hilo, que vive tanto como Ferraria: al cerrarla, se termina.
    fn despertar(&self, v: bool) {
        let que = if v {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        if unsafe { SetThreadExecutionState(que) } != 0 {
            self.panel.set_despierta(v);
            self.pintar_cabecera();
        }
    }

    // --- Pomodoro ---

    fn pintar_pomodoro(&self) {
        let (p, t, ahora) = (&self.panel, self.pomodoro.get(), ahora());
        let avance = t.avance(ahora);
        let parte = if t.pausa { tr("Break") } else { tr("Focus") };
        let empezado = t.pausa || t.anda() || avance > 0.0;
        p.set_pomodoro_anda(t.anda());
        p.set_pomodoro_pausa(t.pausa);
        p.set_pomodoro_titulo(if empezado { parte } else { tr("Timer") }.into());
        p.set_pomodoro_parte(parte.into());
        p.set_pomodoro_reloj(pomodoro::reloj(t.resta(ahora)).into());
        p.set_pomodoro_avance(avance);
        p.set_pomodoro_foco(t.minutos(false) as i32);
        p.set_pomodoro_descanso(t.minutos(true) as i32);
    }

    fn cambiar_pomodoro(self: &Rc<Self>, p: Pomodoro) {
        self.pomodoro.set(p);
        estado::cambiar(|e| e.pomodoro = Some(p));
        self.contar();
    }

    /// Pinta y, si anda, deja el segundero mirando cuando termina.
    fn contar(self: &Rc<Self>) {
        self.pintar_pomodoro();
        if !self.pomodoro.get().anda() {
            return self.segundero.stop();
        }
        let yo = self.clone();
        let ms = Duration::from_millis(500);
        self.segundero
            .start(slint::TimerMode::Repeated, ms, move || yo.segundo());
    }

    fn segundo(&self) {
        let mut p = self.pomodoro.get();
        if p.seguir(ahora()) {
            self.pomodoro.set(p);
            estado::cambiar(|e| e.pomodoro = Some(p));
            let n = match p.minutos(p.pausa) {
                1 => "1 minute".to_string(),
                n => frase("{} minutes", &[&n]),
            };
            let (titulo, mensaje) = if p.pausa {
                ("Break time!", frase("{} to breathe", &[&n]))
            } else {
                ("Back to it", frase("{} of focus", &[&n]))
            };
            avisar("\u{e425}", titulo, &mensaje, Tipo::Pedido);
        }
        if self.panel.get_abierto() {
            self.pintar_pomodoro();
        }
    }

    // --- Capturas ---

    /// 0 una zona, 1 grabar, 2 la carpeta, 3 el selector de color, 4 el texto de una zona, 5 en adelante los modos de
    /// ShareX.
    fn capturar(self: &Rc<Self>, cual: i32) {
        // Un doble clic no lo pide dos veces
        if !self.panel.get_abierto() {
            return;
        }
        self.cerrar();
        // Cuando el panel ya se fue, para que no salga en la captura
        slint::Timer::single_shot(Duration::from_millis(420), move || match cual {
            0 if sharex::pedir("RectangleRegion") => {}
            0 => ventanas::apretar(&[VK_LWIN, VK_SHIFT, b'S' as u16]),
            1 if sharex::pedir("ScreenRecorder") => {}
            1 => {
                ventanas::apretar(&[VK_LWIN, VK_MENU, b'R' as u16]);
                // Game Bar no contesta si pudo: el aviso no lo da por hecho
                let como = "Win+Alt+R starts and stops it";
                avisar("\u{f679}", "Xbox Game Bar", como, Tipo::Comun);
            }
            3 => ui_color::alternar(),
            4 => copiar_texto(),
            5.. => {
                if let Some(m) = sharex::MODOS.get(cual as usize - 5) {
                    sharex::pedir(m.3);
                }
            }
            _ if sharex::pedir("OpenScreenshotsFolder") => {}
            _ => sistema::abrir(&carpeta_de_capturas()),
        });
    }
}

/// Marcar una zona de la pantalla y copiar lo que dice.
pub fn copiar_texto() {
    if let Some(u) = utilidades() {
        ui_texto::elegir(u.panel.global::<TintaMini>().get_primario());
    }
}

/// Donde las guarda Windows; si todavia no hay ninguna, Imagenes.
fn carpeta_de_capturas() -> String {
    let ruta = |id| unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| std::path::Path::new(s).is_dir())
    };
    ruta(&FOLDERID_Screenshots)
        .or_else(|| ruta(&FOLDERID_Pictures))
        .unwrap_or_else(|| "shell:My Pictures".into())
}

fn leer_radios() {
    if !ajustes::en_utiles("atajos") {
        return;
    }
    std::thread::spawn(|| {
        let [w, b] = radios::leer();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(u) = utilidades() else { return };
            let p = &u.panel;
            p.set_hay_wifi(w.is_some());
            p.set_wifi(w == Some(true));
            p.set_hay_bluetooth(b.is_some());
            p.set_bluetooth(b == Some(true));
        });
    });
}

pub fn armar(
    mons: &[Monitor],
    cfg: &Config,
    tx: Sender<Orden>,
) -> Result<slint::Weak<PanelUtilidades>, slint::PlatformError> {
    let panel = PanelUtilidades::new()?;
    panel.set_radio(cfg.medidas.cajones);
    panel.set_animar(cfg.movimiento.animaciones);
    panel.show()?;
    let debil = panel.as_weak();
    let guardado = estado::leer().pomodoro.unwrap_or_default();
    let u = Rc::new(Utilidades {
        panel,
        mons: mons.to_vec(),
        med: cfg.medidas,
        ancho: Cell::new(ANCHO),
        alto: Cell::new(0.0),
        donde: Cell::new(0),
        con_mouse: Cell::new(false),
        adentro: Cell::new(Instant::now()),
        antes: Cell::new(0),
        tuvo: Cell::new(false),
        prestado: Cell::new(false),
        pomodoro: Cell::new(guardado.retomar(ahora())),
        clima: RefCell::default(),
        animar: RefCell::default(),
        vigia: slint::Timer::default(),
        cierre: slint::Timer::default(),
        segundero: slint::Timer::default(),
    });
    let p = &u.panel;
    let yo = u.clone();
    p.on_cerrar(move || yo.cerrar());
    p.on_radio_clic(|i| {
        std::thread::spawn(move || {
            if !radios::alternar(i as usize).unwrap_or(false) {
                let cual = ["Wi-Fi", "Bluetooth"][i as usize];
                let que = "Windows did not allow the change";
                avisar("\u{e033}", cual, que, Tipo::Alerta);
            }
            leer_radios();
        });
    });
    let yo = u.clone();
    p.on_rapido(move |i| {
        yo.cerrar();
        match i {
            0 => sistema::energia(sistema::Energia::Bloquear),
            1 => ui_inactividad::empezar(),
            _ => ui_ajustes::abrir(None),
        }
    });
    let (yo, t) = (u.clone(), tx.clone());
    p.on_no_molestar_clic(move || {
        let v = !avisos::no_molestar();
        avisos::poner_no_molestar(v);
        yo.panel.set_no_molestar(v);
        // La campana de la barra
        let _ = t.send(Orden::Avisos);
    });
    p.on_mic_clic(move || drop(tx.send(Orden::SilenciarMicrofono)));
    p.on_juego_clic(alternar_juego);
    let yo = u.clone();
    p.on_ajustes_clic(move || {
        yo.cerrar();
        sistema::abrir("ms-settings:");
    });
    let yo = u.clone();
    p.on_despierta_clic(move || yo.despertar(!yo.panel.get_despierta()));
    let yo = u.clone();
    p.on_pomodoro_clic(move || {
        let mut p = yo.pomodoro.get();
        p.alternar(ahora());
        yo.cambiar_pomodoro(p);
    });
    let yo = u.clone();
    p.on_pomodoro_reiniciar(move || yo.cambiar_pomodoro(yo.pomodoro.get().de_cero()));
    let yo = u.clone();
    p.on_pomodoro_pasar(move || {
        let mut p = yo.pomodoro.get();
        p.pasar(ahora());
        yo.cambiar_pomodoro(p);
    });
    let yo = u.clone();
    p.on_pomodoro_minutos(move |pausa, n| {
        let mut p = yo.pomodoro.get();
        p.poner_minutos(pausa, n.into(), ahora());
        yo.cambiar_pomodoro(p);
    });
    let yo = u.clone();
    p.on_captura(move |i| yo.capturar(i));
    u.acomodar(0);
    let yo = u.clone();
    u.panel.on_teclado(move || yo.teclado());
    ui_pendientes::armar(&u.panel);
    ui_copiado::armar(&u.panel);
    u.contar();
    ELLAS.set(Some(u));
    // Desde ya, para que al abrirlo los botones no cambien a la vista
    leer_radios();
    Ok(debil)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Encabezados, Forma};
    use crate::{AppFijada, FilaLanzador, PanelLanzador, PanelTablero};

    #[test]
    fn lo_que_falta_hacer() {
        assert_eq!(quedan(0, None, false), "Nothing left to do");
        assert_eq!(quedan(1, Some("Pay"), false), "1 thing to do: Pay");
        assert_eq!(quedan(1, Some("Pay"), true), "1 thing to do");
        let dice = quedan(3, Some("Pay"), false);
        assert_eq!(dice, "3 things to do, the next one is Pay");
        assert_eq!(quedan(3, Some("Pay"), true), "3 things to do");
    }

    /// Dibuja cada encabezado (CAE-145) en la carpeta FERRARIA_VOLCAR:
    /// `cargo test dibuja_los_encabezados -- --ignored`
    #[test]
    #[ignore]
    fn dibuja_los_encabezados() {
        crate::pruebas::motor_de_dibujo();
        let carpeta = std::env::var("FERRARIA_VOLCAR").expect("falta FERRARIA_VOLCAR");
        type Foto = Box<dyn Fn() -> slint::SharedPixelBuffer<slint::Rgba8Pixel>>;
        let mut fotos: Vec<(String, Foto)> = Vec::new();
        macro_rules! sacar {
            ($nombre:expr, $p:expr, $t:expr) => {{
                let (p, t) = ($p, $t);
                p.set_animar(false);
                p.set_abierto(true);
                let w = p.window();
                w.set_position(slint::PhysicalPosition::new(-30000, -30000));
                w.set_size(slint::LogicalSize::new(t.0, t.1));
                p.show().unwrap();
                let foto = move || p.window().take_snapshot().unwrap();
                fotos.push(($nombre, Box::new(foto)));
            }};
        }
        let dato = |icono: &str, texto: &str| DatoCabecera {
            icono: icono.into(),
            texto: texto.into(),
        };
        let clima = dato("\u{f172}", "24°C");
        let largo = dato("\u{e6b1}", "Call the bank about the card");
        let musica = dato("\u{e405}", "Never Gonna Give You Up");
        let casos = [
            (Forma::Bajo, vec![clima.clone()], true, false, true),
            (Forma::Bajo, vec![largo.clone()], true, true, false),
            (
                Forma::Bajo,
                vec![largo.clone(), musica.clone()],
                false,
                false,
                false,
            ),
            (Forma::Alto, vec![clima], true, false, true),
            (Forma::Alto, vec![largo, musica], false, true, true),
            (Forma::Sin, vec![], false, false, true),
        ];
        let todas = ["atajos", "timer", "capturas"].map(String::from);
        for (n, (forma, datos, rapidos, titulos, sharex)) in casos.into_iter().enumerate() {
            let p = PanelUtilidades::new().unwrap();
            let e = Encabezados {
                utilidades: forma,
                titulos,
                ..Default::default()
            };
            let (sitios, ancho, alto) = widgets::utiles(&todas, 1000.0, &e);
            p.set_lugares(ModelRc::new(VecModel::from(sitios.to_vec())));
            p.set_ancho(ancho);
            p.set_cabecera(forma as i32);
            p.set_titulos(titulos);
            p.set_hay_sharex(sharex);
            p.set_detalle("3 things to do, the next one is Call the bank".into());
            p.set_datos(ModelRc::new(VecModel::from(datos)));
            p.set_rapidos(rapidos);
            p.set_dia(0.6);
            p.set_cabecera_icono(cielo([3, 7, 12][n % 3]).into());
            sacar!(format!("cab-util-{n}"), p, (ancho + 25.0, alto + 25.0));
        }
        for bajas in [false, true] {
            let p = PanelTablero::new().unwrap();
            p.set_pestanas_bajas(bajas);
            p.set_pestana(2);
            sacar!(format!("cab-tablero-{bajas}"), p, (1050.0, 480.0));
        }
        for (lado, cabecera, cuantas) in [
            (3, 0, 8),
            (3, 1, 8),
            (3, 1, 0),
            (3, 2, 8),
            (1, 1, 10),
            (1, 2, 0),
        ] {
            let p = PanelLanzador::new().unwrap();
            p.set_lado(lado);
            p.set_cabecera(cabecera);
            p.set_titulo("Apps".into());
            p.set_detalle("Type to search".into());
            p.set_con_fijadas(true);
            let fijadas = (0..cuantas).map(|_| AppFijada::default());
            p.set_apps_fijadas(ModelRc::new(VecModel::from_iter(fijadas)));
            let filas = (0..5).map(|i| FilaLanzador {
                titulo: format!("App {}", i + 1).into(),
                icono: "\u{e405}".into(),
                alto: 56.0,
                pos: i as f32 * 56.0,
                ..Default::default()
            });
            p.set_filas(ModelRc::new(VecModel::from_iter(filas)));
            p.set_largo(280.0);
            let alto = 574.0 - [0.0, 44.0, 104.0][cabecera as usize];
            sacar!(
                format!("cab-lanzador-{lado}-{cabecera}-{cuantas}"),
                p,
                (960.0, alto)
            );
        }
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            for (nombre, foto) in &fotos {
                let f = foto();
                let ruta = format!("{carpeta}/{nombre}.png");
                let color = image::ColorType::Rgba8;
                image::save_buffer(ruta, f.as_bytes(), f.width(), f.height(), color).unwrap();
            }
            slint::quit_event_loop().unwrap();
        });
        slint::run_event_loop().unwrap();
    }
}
