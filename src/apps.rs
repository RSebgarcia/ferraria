//! El programa de una ventana (CAE-20): su icono y su nombre, sacados del propio .exe, y una clave para
//! agrupar sus ventanas (CAE-71).

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::Mutex;
use windows::core::{Interface, HSTRING};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY,
    SIIGBF_ICONONLY,
};
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDIBits, GetObjectW,
    SelectObject, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, GetIconInfo, GetWindowThreadProcessId, SendMessageTimeoutW, DI_NORMAL,
    HICON, ICONINFO, ICON_BIG, SMTO_ABORTIFHUNG, WM_GETICON,
};

/// De que lado se le piden los iconos a Windows (CAE-114). Los da mal achicados si se le pide justo el que se va a ver:
/// se guardan grandes y cada lugar los achica con `achicar`. El mas grande que se muestra es de 48 px logicos.
const LADO: u32 = 96;

/// Los navegadores de los que se sabe leer las pestanas (los de la familia de Chrome).
pub const NAVEGADORES: [&str; 5] = ["msedge", "chrome", "brave", "vivaldi", "chromium"];

#[derive(Clone)]
pub struct App {
    /// Igual en todas las ventanas del mismo programa.
    pub clave: String,
    /// Vacio en las apps web y en las que no estan en el menu Inicio: su nombre es el titulo de la ventana.
    pub nombre: String,
    pub icono: Option<SharedPixelBuffer<Rgba8Pixel>>,
    /// Un navegador con pestanas (no una app web abierta con el).
    pub navegador: bool,
}

/// Los programas ya leidos, por clave: leer el icono cuesta, y se repiten mucho.
static CACHE: Mutex<Option<HashMap<String, App>>> = Mutex::new(None);

/// El programa dueno de la ventana. None si no se puede saber (por ejemplo, uno con mas permisos).
pub fn de_ventana(hwnd: isize) -> Option<App> {
    let ruta = ruta_del_exe(hwnd as HWND)?;
    let exe = std::path::Path::new(&ruta)
        .file_stem()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let navegador = NAVEGADORES.contains(&exe.as_str());
    // Las apps web (WhatsApp Web), las de la Tienda y las que otro programa abre con identidad propia
    // (una app de artifact de Claude, CAE-100) comparten el .exe: se distinguen por esa identidad
    let compartido = navegador || exe == "applicationframehost";
    let mut propia =
        identidad(hwnd).filter(|id| !navegador || id.contains('!') || id.contains("_crx_"));
    let sabida = |clave: &str| CACHE.lock().ok()?.as_ref()?.get(clave).cloned();
    if let Some(a) = propia.as_deref().and_then(sabida) {
        return Some(a);
    }
    let de_la_ventana = propia.as_ref().and_then(|_| icono_de_ventana(hwnd as HWND));
    // En un programa comun, una identidad sin icono propio no dice nada: la ventana sigue siendo de el
    if !compartido && de_la_ventana.is_none() {
        propia = None;
    }
    let clave = propia.clone().unwrap_or_else(|| ruta.clone());
    if let Some(a) = sabida(&clave) {
        return Some(a);
    }
    // Una app web recien abierta puede no tener su icono todavia: se vuelve a buscar la proxima
    let definitiva = propia.is_none() || de_la_ventana.is_some();
    let app = App {
        clave: clave.clone(),
        nombre: match &propia {
            Some(_) if compartido => String::new(),
            Some(id) => de_identidad(id).nombre,
            None => descripcion(&ruta).unwrap_or(exe),
        },
        // El de la ventana viene de 32 pixeles: antes, el del menu Inicio, que es el mismo en grande
        icono: (propia.as_deref())
            .and_then(|id| de_identidad(id).icono)
            .or(de_la_ventana)
            .or_else(|| icono(&ruta)),
        navegador: navegador && clave == ruta,
    };
    if definitiva {
        if let Ok(mut c) = CACHE.lock() {
            c.get_or_insert_with(HashMap::new)
                .insert(clave, app.clone());
        }
    }
    Some(app)
}

/// El programa de un .exe, sin mirar ninguna ventana (CAE-54).
pub fn de_ruta(ruta: &str) -> Option<App> {
    if ruta.is_empty() {
        return None;
    }
    let mut cache = CACHE.lock().ok()?;
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(a) = cache.get(ruta) {
        return Some(a.clone());
    }
    let exe = std::path::Path::new(ruta)
        .file_stem()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let app = App {
        clave: ruta.to_string(),
        navegador: NAVEGADORES.contains(&exe.to_lowercase().as_str()),
        nombre: descripcion(ruta).unwrap_or(exe),
        icono: icono(ruta),
    };
    cache.insert(ruta.to_string(), app.clone());
    Some(app)
}

/// Una app por su identidad, como la conoce el menu Inicio (CAE-55). Si no esta ahi, queda sin nombre.
pub fn de_identidad(id: &str) -> App {
    let clave = format!("inicio:{id}");
    let sabida = || CACHE.lock().ok()?.as_ref()?.get(&clave).cloned();
    if let Some(a) = sabida() {
        return a;
    }
    let mut app = App {
        clave: id.to_string(),
        nombre: String::new(),
        icono: None,
        navegador: false,
    };
    let ruta = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    if let Ok(i) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&ruta, None) } {
        unsafe {
            if let Ok(n) = i.GetDisplayName(SIGDN_NORMALDISPLAY) {
                app.nombre = n.to_string().unwrap_or_default();
                CoTaskMemFree(Some(n.0 as *const _));
            }
        }
        app.icono = imagen(&i, LADO);
    }
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new)
            .insert(clave, app.clone());
    }
    app
}

/// La imagen que el Explorador muestra para eso, de `lado` pixeles.
pub fn imagen(i: &IShellItem, lado: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let mut img = pedir(i, LADO)?;
    // Los que no tienen uno grande vienen chicos en el medio de lo transparente (los de las herramientas de Windows)
    if ocupa(&img) < 0.85 {
        img = pedir(i, 48).unwrap_or(img);
    }
    Some(achicar(&img, lado))
}

/// Que parte del lado llena el dibujo.
fn ocupa(img: &SharedPixelBuffer<Rgba8Pixel>) -> f32 {
    let w = img.width() as usize;
    let (mut x, mut y) = ((w, 0), (w, 0));
    for (i, _) in (img.as_slice().iter().enumerate()).filter(|(_, p)| p.a > 40) {
        x = (x.0.min(i % w), x.1.max(i % w + 1));
        y = (y.0.min(i / w), y.1.max(i / w + 1));
    }
    let largo = |(a, b): (usize, usize)| b.saturating_sub(a);
    largo(x).max(largo(y)) as f32 / w as f32
}

fn pedir(i: &IShellItem, medida: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    unsafe {
        let lado = medida as i32;
        let f: IShellItemImageFactory = i.cast().ok()?;
        let t = windows::Win32::Foundation::SIZE { cx: lado, cy: lado };
        let bmp = f.GetImage(t, SIIGBF_ICONONLY).ok()?;
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = lado;
        info.bmiHeader.biHeight = -lado; // de arriba hacia abajo
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut px = vec![0u8; (medida * medida * 4) as usize];
        let dc = CreateCompatibleDC(null_mut());
        let filas = GetDIBits(
            dc,
            bmp.0 as _,
            0,
            medida,
            px.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteDC(dc);
        DeleteObject(bmp.0 as _);
        (filas == lado).then(|| a_rgba(&px, medida))
    }
}

/// La identidad de la app (AppUserModelID) que la ventana declara, si declara una.
fn identidad(hwnd: isize) -> Option<String> {
    unsafe {
        let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
        let p: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let id = p.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string();
        (!id.is_empty()).then_some(id)
    }
}

/// El nombre del programa para mostrar ("Microsoft Edge"), que el .exe trae en su descripcion.
fn descripcion(ruta: &str) -> Option<String> {
    let r = anchos(ruta);
    unsafe {
        let largo = GetFileVersionInfoSizeW(r.as_ptr(), null_mut());
        if largo == 0 {
            return None;
        }
        let mut datos = vec![0u8; largo as usize];
        if GetFileVersionInfoW(r.as_ptr(), 0, largo, datos.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let valor = |clave: &str| {
            let (mut p, mut n, clave) = (null_mut(), 0u32, anchos(clave));
            let ok = VerQueryValueW(datos.as_ptr().cast(), clave.as_ptr(), &mut p, &mut n);
            (ok != 0 && !p.is_null() && n > 0).then_some((p, n as usize))
        };
        // El idioma en que estan escritos los datos
        let (p, n) = valor(r"\VarFileInfo\Translation")?;
        if n < 4 {
            return None;
        }
        let idioma = std::slice::from_raw_parts(p as *const u16, 2);
        let (p, n) = valor(&format!(
            r"\StringFileInfo\{:04x}{:04x}\FileDescription",
            idioma[0], idioma[1]
        ))?;
        let texto = String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, n));
        let texto = texto.trim_end_matches('\0').trim();
        (!texto.is_empty()).then(|| texto.to_string())
    }
}

/// El icono que la ventana muestra (el de una app web es distinto del de su navegador).
fn icono_de_ventana(hwnd: HWND) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let mut h = 0usize;
    // Con limite de tiempo: una ventana colgada no frena la barra
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            ICON_BIG as usize,
            0,
            SMTO_ABORTIFHUNG,
            200,
            &mut h,
        );
    }
    // Ese icono es de la otra ventana: no hay que destruirlo
    if h == 0 {
        return None;
    }
    dibujar(h as HICON)
}

/// La ruta del .exe del programa dueno de la ventana.
pub fn ruta_del_exe(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        ruta_del_proceso(pid)
    }
}

pub fn ruta_del_proceso(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut largo = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut largo);
        CloseHandle(proc);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..largo as usize]))
    }
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// El icono del .exe: el grande que muestra el Explorador o, si no se puede, el de 32 pixeles que trae adentro.
fn icono(ruta: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let archivo = unsafe { SHCreateItemFromParsingName(&HSTRING::from(ruta), None) };
    if let Some(i) = archivo.ok().and_then(|i: IShellItem| imagen(&i, LADO)) {
        return Some(i);
    }
    unsafe {
        let r = anchos(ruta);
        let mut grande: HICON = null_mut();
        if ExtractIconExW(r.as_ptr(), 0, &mut grande, null_mut(), 1) == 0 || grande.is_null() {
            return None;
        }
        let res = dibujar(grande);
        DestroyIcon(grande);
        res
    }
}

/// De cuantos pixeles es (casi siempre, 32).
unsafe fn medida(icono: HICON) -> u32 {
    let mut i: ICONINFO = zeroed();
    let mut b: BITMAP = zeroed();
    if GetIconInfo(icono, &mut i) == 0 {
        return 32;
    }
    let largo = size_of::<BITMAP>() as i32;
    GetObjectW(i.hbmColor, largo, (&raw mut b).cast());
    DeleteObject(i.hbmColor);
    DeleteObject(i.hbmMask);
    match b.bmWidth {
        n @ 16..=256 => n as u32,
        _ => 32,
    }
}

/// Un icono de Windows, como pixeles RGBA de su propio tamano.
fn dibujar(icono: HICON) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let lado = medida(icono);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = lado as i32;
        info.bmiHeader.biHeight = -(lado as i32); // de arriba hacia abajo
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut res = None;
        if !bmp.is_null() && !bits.is_null() {
            let viejo = SelectObject(dc, bmp);
            DrawIconEx(
                dc,
                0,
                0,
                icono,
                lado as i32,
                lado as i32,
                0,
                null_mut(),
                DI_NORMAL,
            );
            SelectObject(dc, viejo);
            let px = std::slice::from_raw_parts(bits as *const u8, (lado * lado * 4) as usize);
            res = Some(a_rgba(px, lado));
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        res
    }
}

/// Achica un icono para que su lado mayor mida `lado`, con un filtro que conserva los bordes nitidos (Lanczos) y la
/// transparencia bien pesada (CAE-86, CAE-114). El dibujo por software de Slint achica salteando pixeles, sin suavizar:
/// por eso cada icono tiene que llegarle del tamano exacto en que se ve.
/// ponytail: agrandar no se hace; uno chico se ve chico, pero nitido.
pub fn achicar(img: &SharedPixelBuffer<Rgba8Pixel>, lado: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    let (w, h) = (img.width(), img.height());
    let mayor = w.max(h);
    if lado == 0 || lado >= mayor {
        return img.clone();
    }
    let paso = mayor as f32 / lado as f32;
    let nuevo = |n: u32| ((n as f32 / paso).round() as u32).max(1);
    let (nw, nh) = (nuevo(w), nuevo(h));
    // Para cada pixel nuevo, desde cual de los viejos y cuanto de cada uno
    let pesos = |n: u32, d: u32| -> Vec<(usize, Vec<f32>)> {
        let paso = n as f32 / d as f32;
        (0..d)
            .map(|i| {
                let centro = (i as f32 + 0.5) * paso;
                let desde = (centro - 3.0 * paso).max(0.0) as u32;
                let hasta = ((centro + 3.0 * paso).ceil() as u32).min(n);
                let mut v: Vec<f32> = (desde..hasta)
                    .map(|s| lanczos((s as f32 + 0.5 - centro) / paso))
                    .collect();
                let suma: f32 = v.iter().sum();
                v.iter_mut().for_each(|p| *p /= suma);
                (desde as usize, v)
            })
            .collect()
    };
    let (px, py) = (pesos(w, nw), pesos(h, nh));
    // Primero de costado y despues de arriba abajo, con el color multiplicado por la transparencia
    let mut medio = Vec::with_capacity((nw * h) as usize);
    for fila in img.as_slice().chunks_exact(w as usize) {
        for (desde, v) in &px {
            let mut s = [0f32; 4];
            for (p, q) in fila[*desde..].iter().zip(v) {
                let a = p.a as f32 * q;
                s[0] += p.r as f32 * a;
                s[1] += p.g as f32 * a;
                s[2] += p.b as f32 * a;
                s[3] += a;
            }
            medio.push(s);
        }
    }
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(nw, nh);
    let filas = buf.make_mut_slice().chunks_exact_mut(nw as usize);
    for (fila, (desde, v)) in filas.zip(&py) {
        for (x, d) in fila.iter_mut().enumerate() {
            let mut s = [0f32; 4];
            for (i, q) in v.iter().enumerate() {
                let m = &medio[(desde + i) * nw as usize + x];
                (0..4).for_each(|c| s[c] += m[c] * q);
            }
            // Lo que no llega a verse queda limpio. `as u8` corta lo que se pasa de 0 a 255
            if s[3] >= 0.5 {
                *d = Rgba8Pixel {
                    r: (s[0] / s[3]).round() as u8,
                    g: (s[1] / s[3]).round() as u8,
                    b: (s[2] / s[3]).round() as u8,
                    a: s[3].round() as u8,
                };
            }
        }
    }
    buf
}

fn lanczos(x: f32) -> f32 {
    if x.abs() < 1e-4 {
        return 1.0;
    }
    if x.abs() >= 3.0 {
        return 0.0;
    }
    let p = std::f32::consts::PI * x;
    3.0 * p.sin() * (p / 3.0).sin() / (p * p)
}

/// Para dibujarlo en esa ventana a `px` logicos (ui/icono.slint).
pub fn para(i: Option<SharedPixelBuffer<Rgba8Pixel>>, px: f32, w: &slint::Window) -> Image {
    let lado = (px * w.scale_factor()).round() as u32;
    i.map(|i| Image::from_rgba8(achicar(&i, lado)))
        .unwrap_or_default()
}

/// Windows guarda BGRA premultiplicado; Slint quiere RGBA comun.
pub fn a_rgba(px: &[u8], lado: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    // Los iconos viejos no traen transparencia: lo dibujado pasa a opaco
    let sin_alfa = px.chunks(4).all(|c| c[3] == 0);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(lado, lado);
    for (d, c) in buf.make_mut_slice().iter_mut().zip(px.chunks(4)) {
        let a = match sin_alfa {
            false => c[3],
            true if c[0] | c[1] | c[2] != 0 => 255,
            true => 0,
        };
        let des = |v: u8| {
            if a == 0 || sin_alfa {
                v
            } else {
                ((v as u32 * 255) / a as u32).min(255) as u8
            }
        };
        *d = Rgba8Pixel {
            r: des(c[2]),
            g: des(c[1]),
            b: des(c[0]),
            a,
        };
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn achicar_no_oscurece_los_bordes() {
        // 32 x 32: la mitad izquierda roja opaca, la derecha transparente (negra)
        let mut img = SharedPixelBuffer::<Rgba8Pixel>::new(32, 32);
        for (i, p) in img.make_mut_slice().iter_mut().enumerate() {
            if i % 32 < 16 {
                *p = Rgba8Pixel {
                    r: 255,
                    g: 0,
                    b: 0,
                    a: 255,
                };
            }
        }
        let c = achicar(&img, 21);
        assert_eq!((c.width(), c.height()), (21, 21));
        let fila = &c.as_slice()[..21];
        assert_eq!(
            fila[0],
            Rgba8Pixel {
                r: 255,
                g: 0,
                b: 0,
                a: 255
            }
        );
        assert_eq!(fila[20].a, 0);
        // El pixel del borde queda a medias, pero rojo puro: lo transparente no lo ensucia de negro
        assert!(fila[10].a > 0 && fila[10].a < 255, "{:?}", fila[10]);
        assert_eq!((fila[10].r, fila[10].g), (255, 0));
        // Agrandar no se hace
        assert_eq!(achicar(&img, 40).width(), 32);
    }
}
