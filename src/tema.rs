//! Colores Material You (CAE-49), como en Stellaria: la paleta Material 3 sale del fondo de pantalla
//! (con Material Color Utilities, el mismo calculo que usa Google) o de uno de los esquemas fijos.
//!
//! Con Wallpaper Engine el fondo de Windows no es lo que se ve: se usa la vista previa del fondo
//! que Wallpaper Engine tiene abierto (lo mismo que hacia la version web).

use material_colors::color::Rgb;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::hct::Hct;
use material_colors::image::extract_color;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::SystemTime;

/// Los esquemas fijos de Stellaria (GPL-3.0): familia -> sabor -> "dark"/"light" -> rol -> "#rrggbb".
const ESQUEMAS: &str = include_str!("../ui/esquemas.json");

/// Color de origen cuando no hay fondo que leer (el de Stellaria).
const ORIGEN_POR_DEFECTO: Rgb = Rgb::new(0x7e, 0x57, 0xc2);

type Rol = (&'static str, fn(&DynamicScheme) -> Rgb);

/// Los roles de Material 3 que usa Stellaria, con el nombre que tienen en sus esquemas.
const ROLES: [Rol; 33] = [
    ("primary", DynamicScheme::primary),
    ("onPrimary", DynamicScheme::on_primary),
    ("primaryContainer", DynamicScheme::primary_container),
    ("onPrimaryContainer", DynamicScheme::on_primary_container),
    ("secondary", DynamicScheme::secondary),
    ("onSecondary", DynamicScheme::on_secondary),
    ("secondaryContainer", DynamicScheme::secondary_container),
    (
        "onSecondaryContainer",
        DynamicScheme::on_secondary_container,
    ),
    ("tertiary", DynamicScheme::tertiary),
    ("onTertiary", DynamicScheme::on_tertiary),
    ("tertiaryContainer", DynamicScheme::tertiary_container),
    ("onTertiaryContainer", DynamicScheme::on_tertiary_container),
    ("error", DynamicScheme::error),
    ("onError", DynamicScheme::on_error),
    ("errorContainer", DynamicScheme::error_container),
    ("onErrorContainer", DynamicScheme::on_error_container),
    ("surface", DynamicScheme::surface),
    ("surfaceDim", DynamicScheme::surface_dim),
    ("surfaceBright", DynamicScheme::surface_bright),
    (
        "surfaceContainerLowest",
        DynamicScheme::surface_container_lowest,
    ),
    ("surfaceContainerLow", DynamicScheme::surface_container_low),
    ("surfaceContainer", DynamicScheme::surface_container),
    (
        "surfaceContainerHigh",
        DynamicScheme::surface_container_high,
    ),
    (
        "surfaceContainerHighest",
        DynamicScheme::surface_container_highest,
    ),
    ("onSurface", DynamicScheme::on_surface),
    ("onSurfaceVariant", DynamicScheme::on_surface_variant),
    ("outline", DynamicScheme::outline),
    ("outlineVariant", DynamicScheme::outline_variant),
    ("inverseSurface", DynamicScheme::inverse_surface),
    ("inverseOnSurface", DynamicScheme::inverse_on_surface),
    ("inversePrimary", DynamicScheme::inverse_primary),
    ("shadow", DynamicScheme::shadow),
    ("scrim", DynamicScheme::scrim),
];

/// Una paleta completa: rol de Material 3 -> color.
#[derive(Clone, PartialEq)]
pub struct Paleta(HashMap<&'static str, slint::Color>);

impl Paleta {
    /// El color de un rol (`"surface"`, `"onSurface"`, ...). Un rol que falta queda gris, a la vista.
    pub fn de(&self, rol: &str) -> slint::Color {
        self.0
            .get(rol)
            .copied()
            .unwrap_or(slint::Color::from_rgb_u8(128, 128, 128))
    }
}

fn a_slint(c: Rgb) -> slint::Color {
    slint::Color::from_rgb_u8(c.red, c.green, c.blue)
}

fn variante(nombre: &str) -> Variant {
    match nombre {
        "vibrant" => Variant::Vibrant,
        "expressive" => Variant::Expressive,
        "fidelity" => Variant::Fidelity,
        "content" => Variant::Content,
        "fruitsalad" => Variant::FruitSalad,
        "rainbow" => Variant::Rainbow,
        "neutral" => Variant::Neutral,
        "monochrome" => Variant::Monochrome,
        _ => Variant::TonalSpot,
    }
}

/// Paleta dinamica a partir de un color de origen.
fn dinamica(origen: Rgb, v: Variant, oscuro: bool) -> Paleta {
    let s = DynamicScheme::by_variant(origen, &v, oscuro, None);
    Paleta(ROLES.iter().map(|(n, f)| (*n, a_slint(f(&s)))).collect())
}

/// Un esquema fijo, `"familia/sabor"` (o solo `"familia"`, el primer sabor). Si el sabor no tiene
/// el modo pedido, usa el que tenga (como Stellaria).
fn fija(esquema: &str, oscuro: bool) -> Option<Paleta> {
    let todos: serde_json::Value = serde_json::from_str(ESQUEMAS).ok()?;
    let (familia, sabor) = esquema.split_once('/').unwrap_or((esquema, ""));
    let familia = todos.get(familia)?.as_object()?;
    let sabor = familia
        .get(sabor)
        .or_else(|| familia.values().next())?
        .as_object()?;
    let modo = sabor
        .get(if oscuro { "dark" } else { "light" })
        .or_else(|| sabor.values().next())?
        .as_object()?;
    Some(Paleta(
        ROLES
            .iter()
            .filter_map(|(n, _)| {
                let hex = modo.get(*n)?.as_str()?;
                Some((*n, crate::config::color(hex)))
            })
            .collect(),
    ))
}

/// Lo que eligio el usuario en `[tema]` de ferraria.toml.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Ajustes {
    /// "oscuro", "claro" o "auto" (sigue el modo de las apps de Windows).
    pub modo: String,
    /// La variante dinamica de Material You (tonalspot, vibrant, ...).
    pub variante: String,
    /// Vacio: colores del fondo. Si no, un esquema fijo, p. ej. "catppuccin/mocha".
    pub esquema: String,
    /// Un fondo en blanco y negro da una paleta monocroma, como en Stellaria.
    pub inteligente: bool,
    /// Barra, marco y paneles semitransparentes, con el tono del fondo (CAE-87).
    pub vidrio: bool,
    /// Cuanto tapa la superficie en el tema vidrio, en % (100 = opaca).
    pub opacidad: f32,
}

impl Default for Ajustes {
    fn default() -> Self {
        Ajustes {
            modo: "oscuro".into(),
            variante: "tonalspot".into(),
            esquema: String::new(),
            inteligente: true,
            vidrio: true,
            opacidad: 72.0,
        }
    }
}

impl Ajustes {
    pub fn oscuro(&self) -> bool {
        match self.modo.as_str() {
            "claro" => false,
            "auto" => !windows_en_claro(),
            _ => true,
        }
    }
}

/// Lo elegido desde el lanzador (CAE-58) y lo que decia ferraria.toml en ese momento: si el archivo cambia
/// despues, vuelve a mandar el archivo.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Elegido {
    del_archivo: Ajustes,
    ahora: Ajustes,
}

static ELEGIDO: Mutex<Option<Elegido>> = Mutex::new(None);
/// Para no esperar los 3 s cuando algo cambio.
static DESPERTADOR: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

pub fn arrancar(del_archivo: &Ajustes) {
    let e = crate::estado::leer()
        .tema
        .filter(|e| e.del_archivo == *del_archivo)
        .unwrap_or_else(|| Elegido {
            del_archivo: del_archivo.clone(),
            ahora: del_archivo.clone(),
        });
    if let Ok(mut g) = ELEGIDO.lock() {
        *g = Some(e);
    }
}

/// Los que valen ahora.
pub fn ajustes() -> Ajustes {
    let g = ELEGIDO.lock();
    g.ok()
        .and_then(|g| g.as_ref().map(|e| e.ahora.clone()))
        .unwrap_or_default()
}

/// Los cambia, los guarda y los aplica enseguida.
pub fn elegir(f: impl FnOnce(&mut Ajustes)) {
    let nuevo = ELEGIDO.lock().ok().and_then(|mut g| {
        f(&mut g.as_mut()?.ahora);
        g.clone()
    });
    crate::estado::cambiar(|e| e.tema = nuevo);
    despertar();
}

pub fn despertar() {
    if let Ok(mut d) = DESPERTADOR.0.lock() {
        *d = true;
    }
    DESPERTADOR.1.notify_all();
}

/// Espera hasta la proxima mirada: 3 s, o menos si algo cambio.
pub fn esperar() {
    if let Ok(d) = DESPERTADOR.0.lock() {
        let espera = std::time::Duration::from_secs(3);
        if let Ok((mut d, _)) = DESPERTADOR.1.wait_timeout_while(d, espera, |d| !*d) {
            *d = false;
        }
    }
}

/// Un esquema fijo, para elegirlo.
pub struct Esquema {
    pub id: String,
    pub nombre: String,
    /// En que modos viene
    pub modos: &'static str,
    /// primary, secondary, tertiary y surface
    pub colores: [slint::Color; 4],
}

/// Todos los esquemas fijos, por orden alfabetico.
pub fn esquemas() -> &'static [Esquema] {
    static TODOS: OnceLock<Vec<Esquema>> = OnceLock::new();
    TODOS.get_or_init(|| {
        let todos: serde_json::Value = serde_json::from_str(ESQUEMAS).unwrap_or_default();
        let mut v = Vec::new();
        for (familia, sabores) in todos.as_object().into_iter().flatten() {
            for (sabor, modos) in sabores.as_object().into_iter().flatten() {
                let (oscuro, claro) = (modos.get("dark"), modos.get("light"));
                let Some(roles) = oscuro.or(claro) else {
                    continue;
                };
                let color = |r: &str| crate::config::color(roles[r].as_str().unwrap_or(""));
                v.push(Esquema {
                    id: format!("{familia}/{sabor}"),
                    nombre: nombre(familia, sabor),
                    modos: match (oscuro, claro) {
                        (Some(_), Some(_)) => "Dark and light",
                        (Some(_), None) => "Dark",
                        _ => "Light",
                    },
                    colores: ["primary", "secondary", "tertiary", "surface"].map(color),
                });
            }
        }
        v
    })
}

fn nombre(familia: &str, sabor: &str) -> String {
    let mayuscula = |t: &str| {
        let mut c = t.chars();
        let primera = c.next().map(|c| c.to_ascii_uppercase());
        primera.into_iter().chain(c).collect::<String>()
    };
    let familia = match familia {
        "darkgreen" => "Dark Green".into(),
        "onedark" => "One Dark".into(),
        "rosepine" => "Rosé Pine".into(),
        "tokyonight" => "Tokyo Night".into(),
        f => mayuscula(f),
    };
    match sabor {
        "default" | "medium" => familia,
        s => format!("{familia} {}", mayuscula(s)),
    }
}

/// Lo que define la paleta: si no cambio, no hace falta volver a calcularla.
#[derive(Clone, PartialEq)]
pub struct Firma {
    ajustes: Ajustes,
    oscuro: bool,
    imagen: Option<(PathBuf, Option<SystemTime>)>,
}

/// Mira el fondo y los ajustes de ahora (rapido: no abre la imagen).
pub fn firma(ajustes: &Ajustes) -> Firma {
    let imagen = if ajustes.esquema.is_empty() {
        imagen_del_fondo().map(|p| {
            let cambio = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, cambio)
        })
    } else {
        None
    };
    Firma {
        ajustes: ajustes.clone(),
        oscuro: ajustes.oscuro(),
        imagen,
    }
}

/// Calcula la paleta de una firma (abre la imagen si hace falta).
pub fn paleta(f: &Firma) -> Paleta {
    if !f.ajustes.esquema.is_empty() {
        if let Some(p) = fija(&f.ajustes.esquema, f.oscuro) {
            return p;
        }
    }
    let (origen, sin_color) = f
        .imagen
        .as_ref()
        .and_then(|(p, _)| analizar(p))
        .unwrap_or((ORIGEN_POR_DEFECTO, false));
    // Esquema inteligente de Stellaria: un fondo en blanco y negro da una paleta monocroma
    let v = if sin_color && f.ajustes.inteligente {
        Variant::Monochrome
    } else {
        variante(&f.ajustes.variante)
    };
    dinamica(origen, v, f.oscuro)
}

/// El color de origen de una imagen y si es practicamente sin color (menos del 1 % de pixeles con
/// croma mayor a 16, como en Stellaria).
fn analizar(ruta: &Path) -> Option<(Rgb, bool)> {
    let img = image::open(ruta).ok()?.thumbnail(128, 128).into_rgb8();
    let pixeles: Vec<Rgb> = img
        .pixels()
        .map(|p| Rgb::new(p.0[0], p.0[1], p.0[2]))
        .collect();
    if pixeles.is_empty() {
        return None;
    }
    let con_color = pixeles
        .iter()
        .filter(|&&c| Hct::new(c).get_chroma() > 16.0)
        .count();
    Some((extract_color(&pixeles), con_color * 100 < pixeles.len()))
}

/// La imagen que mejor representa el fondo de ahora: la vista previa de Wallpaper Engine si esta
/// corriendo, si no el fondo de Windows.
pub fn imagen_del_fondo() -> Option<PathBuf> {
    wallpaper_engine().or_else(fondo_de_windows)
}

/// El Wallpaper Engine que esta corriendo.
pub fn programa_de_fondos() -> Option<PathBuf> {
    ruta_de_proceso(&["wallpaper64.exe", "wallpaper32.exe"])
}

fn wallpaper_engine() -> Option<PathBuf> {
    let exe = programa_de_fondos()?;
    let texto = std::fs::read_to_string(exe.parent()?.join("config.json")).ok()?;
    let cfg: serde_json::Value = serde_json::from_str(&texto).ok()?;
    let elegidos = cfg
        .as_object()?
        .values()
        .find_map(|u| u.pointer("/general/wallpaperconfig/selectedwallpapers"))?
        .as_object()?;
    // El campo "file" no siempre es lo que se ve (listas de reproduccion, un fondo para los dos
    // monitores): lo que se ve es el archivo que Wallpaper Engine tiene abierto.
    let candidatos: Vec<PathBuf> = elegidos
        .values()
        .flat_map(|m| {
            let archivo = m.get("file").and_then(|f| f.as_str()).map(str::to_string);
            let lista = m
                .pointer("/playlist/items")
                .and_then(|i| i.as_array())
                .map(|i| {
                    i.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            archivo.into_iter().chain(lista)
        })
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect();
    let archivo = candidatos
        .iter()
        .find(|p| en_uso(p))
        .or(candidatos.first())?;
    let carpeta = archivo.parent()?;
    ["preview.jpg", "preview.jpeg", "preview.png", "preview.gif"]
        .iter()
        .map(|n| carpeta.join(n))
        .find(|p| p.is_file())
        .or_else(|| es_imagen(archivo).then(|| archivo.clone()))
}

pub fn es_imagen(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("jpg" | "jpeg" | "png" | "gif")
    )
}

/// Si otro programa tiene el archivo abierto sin dejar compartirlo.
fn en_uso(p: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(p)
        .is_err()
}

fn fondo_de_windows() -> Option<PathBuf> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETDESKWALLPAPER,
    };
    let mut buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            buf.as_mut_ptr().cast(),
            0,
        )
    };
    let largo = buf.iter().position(|&c| c == 0).unwrap_or(0);
    let ruta = PathBuf::from(String::from_utf16_lossy(&buf[..largo]));
    (ok != 0 && largo > 0 && ruta.is_file()).then_some(ruta)
}

/// La ruta completa del primer proceso que se llame como alguno de `nombres`.
pub fn ruta_de_proceso(nombres: &[&str]) -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let foto = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if foto == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut pid = None;
        let mut hay = Process32FirstW(foto, &mut e) != 0;
        while hay {
            let largo = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let nombre = String::from_utf16_lossy(&e.szExeFile[..largo]).to_ascii_lowercase();
            if nombres.contains(&nombre.as_str()) {
                pid = Some(e.th32ProcessID);
                break;
            }
            hay = Process32NextW(foto, &mut e) != 0;
        }
        CloseHandle(foto);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid?);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut largo = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut largo);
        CloseHandle(h);
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..largo as usize])))
    }
}

/// Si Windows tiene las apps en modo claro.
fn windows_en_claro() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let clave: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let valor: Vec<u16> = "AppsUseLightTheme".encode_utf16().chain(Some(0)).collect();
    let mut dato = 0u32;
    let mut largo = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            clave.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut dato as *mut u32).cast(),
            &mut largo,
        )
    };
    ok == 0 && dato == 1
}
