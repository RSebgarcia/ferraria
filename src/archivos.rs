//! Los archivos y carpetas de los discos fijos, para buscarlos desde el lanzador (CAE-81).
//!
//! Windows Search solo tiene C:, y sin ser administrador no se puede leer la tabla de NTFS como hace Everything.
//! Asi que cada disco se recorre en un hilo con prioridad baja (E: es mecanico y tarda mas de 10 minutos) y el
//! indice se guarda en %LOCALAPPDATA%\Ferraria\archivos. Lo que cambia con Ferraria abierta llega por
//! ReadDirectoryChangesW; lo que cambio con Ferraria cerrada, en el recorrido de cada dia.
//!
//! Cada entrada es su carpeta, donde empieza su nombre, su largo y sus marcas: 11 bytes mas el nombre. Con E: son
//! casi 100 MB, asi que no se cargan: el archivo se mapea y Windows lo trae de disco cuando se busca. La memoria
//! propia de Ferraria no crece, y Windows puede soltar esas paginas cuando le hacen falta. El recorrido tambien
//! escribe directo al archivo.

use crate::lanzador::{normal, Filtro};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetDriveTypeW, GetFileAttributesW, GetLogicalDrives, ReadDirectoryChangesW,
    FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING,
    WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS,
    PAGE_READONLY,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
};

/// Cada cuanto se vuelve a recorrer un disco, por lo que cambio con Ferraria cerrada.
const DIA: Duration = Duration::from_secs(24 * 3600);
const RAIZ: u32 = u32::MAX;
const CARPETA: u8 = 1;
/// Va al final de lo encontrado: lo de los programas (AppData, Program Files) y lo oculto.
const RELEGADO: u8 = 2;

#[derive(Clone, Copy)]
struct Entrada {
    padre: u32,
    inicio: u32,
    largo: u16,
    marcas: u8,
}

// --- El archivo: "FIDX1", cuantas entradas, cuantos bytes de nombres, las entradas y los nombres ---

const FIRMA: &[u8; 5] = b"FIDX1";
const CABECERA: usize = 13;
const ENTRADA: usize = 11;

/// Un archivo mapeado en memoria, de solo lectura.
struct Mapa {
    p: *const u8,
    largo: usize,
}

// Solo se lee, y vive mientras haya un Arc<Disco>
unsafe impl Send for Mapa {}
unsafe impl Sync for Mapa {}

impl Mapa {
    fn abrir(archivo: &Path) -> Option<Mapa> {
        let largo = std::fs::metadata(archivo).ok()?.len() as usize;
        if largo < CABECERA {
            return None;
        }
        let w: Vec<u16> = archivo.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            // Con FILE_SHARE_DELETE se le puede cambiar el nombre mientras esta mapeado: asi se reemplaza
            let h = CreateFileW(
                w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return None;
            }
            let m = CreateFileMappingW(h, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
            CloseHandle(h);
            if m.is_null() {
                return None;
            }
            let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
            CloseHandle(m);
            (!v.Value.is_null()).then(|| Mapa {
                p: v.Value as *const u8,
                largo,
            })
        }
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.p, self.largo) }
    }
}

impl Drop for Mapa {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.p as *mut _,
            })
        };
    }
}

struct Disco {
    /// "C:\"
    raiz: String,
    mapa: Mapa,
    cuantas: usize,
    /// Donde empiezan los nombres
    nombres: usize,
}

impl Disco {
    fn abrir(archivo: &Path, raiz: &str) -> Option<Disco> {
        let mapa = Mapa::abrir(archivo)?;
        let b = mapa.bytes();
        let n = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        if &b[..5] != FIRMA {
            return None;
        }
        let (cuantas, bytes) = (n(5), n(9));
        let nombres = CABECERA + cuantas * ENTRADA;
        (b.len() == nombres + bytes).then(|| Disco {
            raiz: raiz.to_string(),
            mapa,
            cuantas,
            nombres,
        })
    }

    fn entrada(&self, i: usize) -> Entrada {
        let c = &self.mapa.bytes()[CABECERA + i * ENTRADA..CABECERA + (i + 1) * ENTRADA];
        Entrada {
            padre: u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
            inicio: u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            largo: u16::from_le_bytes([c[8], c[9]]),
            marcas: c[10],
        }
    }

    fn nombre(&self, e: &Entrada) -> &[u8] {
        let i = self.nombres + e.inicio as usize;
        self.mapa
            .bytes()
            .get(i..i + e.largo as usize)
            .unwrap_or_default()
    }

    /// La carpeta de arriba, si el archivo esta sano.
    fn padre(&self, e: &Entrada) -> Option<usize> {
        (e.padre != RAIZ && (e.padre as usize) < self.cuantas).then_some(e.padre as usize)
    }

    fn profundidad(&self, e: &Entrada) -> u8 {
        let (mut n, mut e) = (0u8, *e);
        while let Some(p) = self.padre(&e) {
            n = n.saturating_add(1);
            e = self.entrada(p);
        }
        n
    }

    fn ruta(&self, i: usize) -> String {
        let mut e = self.entrada(i);
        let mut partes = vec![String::from_utf8_lossy(self.nombre(&e))];
        while let Some(p) = self.padre(&e).filter(|_| partes.len() < 255) {
            e = self.entrada(p);
            partes.push(String::from_utf8_lossy(self.nombre(&e)));
        }
        partes.reverse();
        format!("{}{}", self.raiz, partes.join("\\"))
    }
}

/// Va escribiendo el indice mientras se recorre: las entradas en el archivo y los nombres aparte.
struct Escritor {
    entradas: BufWriter<File>,
    nombres: BufWriter<File>,
    rutas: (PathBuf, PathBuf),
    cuantas: u32,
    bytes: u32,
}

impl Escritor {
    fn nuevo(archivo: &Path) -> std::io::Result<Escritor> {
        if let Some(dir) = archivo.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let rutas = (
            archivo.with_extension("tmp"),
            archivo.with_extension("nombres"),
        );
        let mut entradas = BufWriter::new(File::create(&rutas.0)?);
        entradas.write_all(&[0; CABECERA])?;
        let nombres = BufWriter::new(File::create(&rutas.1)?);
        Ok(Escritor {
            entradas,
            nombres,
            rutas,
            cuantas: 0,
            bytes: 0,
        })
    }

    fn poner(&mut self, padre: u32, nombre: &str, marcas: u8) -> std::io::Result<u32> {
        let largo = nombre.len().min(u16::MAX as usize);
        self.entradas.write_all(&padre.to_le_bytes())?;
        self.entradas.write_all(&self.bytes.to_le_bytes())?;
        self.entradas.write_all(&(largo as u16).to_le_bytes())?;
        self.entradas.write_all(&[marcas])?;
        self.nombres.write_all(&nombre.as_bytes()[..largo])?;
        self.bytes += largo as u32;
        self.cuantas += 1;
        Ok(self.cuantas - 1)
    }

    /// Lo deja en `archivo`. El anterior puede seguir mapeado: se le cambia el nombre, no se pisa.
    fn cerrar(self, archivo: &Path) -> std::io::Result<()> {
        let mut e = self.entradas.into_inner().map_err(|e| e.into_error())?;
        drop(self.nombres.into_inner().map_err(|e| e.into_error())?);
        std::io::copy(&mut File::open(&self.rutas.1)?, &mut e)?;
        e.seek(SeekFrom::Start(0))?;
        e.write_all(FIRMA)?;
        e.write_all(&self.cuantas.to_le_bytes())?;
        e.write_all(&self.bytes.to_le_bytes())?;
        drop(e);
        let _ = std::fs::remove_file(&self.rutas.1);
        let viejo = archivo.with_extension("viejo");
        let _ = std::fs::remove_file(&viejo);
        if archivo.exists() {
            std::fs::rename(archivo, &viejo)?;
        }
        std::fs::rename(&self.rutas.0, archivo)
    }
}

/// Lo que cambio desde el ultimo recorrido de cada disco, con cuando paso.
#[derive(Default)]
struct Cambios {
    /// Ruta -> (es carpeta, cuando)
    nuevos: BTreeMap<String, (bool, Instant)>,
    /// En minusculas
    borrados: BTreeMap<String, Instant>,
}

static DISCOS: RwLock<Vec<Arc<Disco>>> = RwLock::new(Vec::new());
static CAMBIOS: Mutex<Option<Cambios>> = Mutex::new(None);
/// Los discos que se estan recorriendo por primera vez
static INDEXANDO: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Cada busqueda nueva deja atras a la anterior
static BUSQUEDA: AtomicU64 = AtomicU64::new(0);

pub struct Hallado {
    pub ruta: String,
    pub nombre: String,
    pub carpeta: bool,
}

/// Carga los indices guardados y pone a trabajar un hilo por disco.
pub fn arrancar() {
    static PUESTO: AtomicBool = AtomicBool::new(false);
    if PUESTO.swap(true, Ordering::Relaxed) {
        return;
    }
    for raiz in discos_fijos() {
        let r = raiz.clone();
        std::thread::spawn(move || vigilar(&r));
        std::thread::spawn(move || mantener(raiz));
    }
}

/// Los que estan recorriendose por primera vez: todavia no se encuentra nada en ellos.
pub fn indexando() -> Vec<String> {
    INDEXANDO.lock().map(|v| v.clone()).unwrap_or_default()
}

fn discos_fijos() -> Vec<String> {
    let mascara = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| mascara & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i as u8) as char))
        // DRIVE_FIXED: ni pendrives ni unidades de red
        .filter(|r| unsafe { GetDriveTypeW(ancho(r).as_ptr()) } == 3)
        .collect()
}

fn ancho(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn guardado(raiz: &str) -> PathBuf {
    let dir = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    dir.join(r"Ferraria\archivos")
        .join(format!("{}.idx", &raiz[..1]))
}

/// Usa el indice guardado y lo rehace una vez por dia.
fn mantener(raiz: String) {
    let archivo = guardado(&raiz);
    let mut edad = None;
    if let Some(d) = Disco::abrir(&archivo, &raiz) {
        edad = std::fs::metadata(&archivo)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok());
        publicar(d);
    } else if let Ok(mut v) = INDEXANDO.lock() {
        v.push(raiz.clone());
    }
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    loop {
        // Recien prendida la PC el disco tiene trabajo de sobra
        let espera = edad.map_or(Duration::ZERO, |e| DIA.saturating_sub(e));
        std::thread::sleep(espera.max(Duration::from_secs(30)));
        let desde = Instant::now();
        let hecho = recorrer(&raiz, &archivo);
        match hecho.map(|_| Disco::abrir(&archivo, &raiz)) {
            Ok(Some(d)) => {
                publicar(d);
                olvidar_cambios(&raiz, desde);
                // Lo suelta la ultima busqueda que lo usaba
                for _ in 0..50 {
                    if std::fs::remove_file(archivo.with_extension("viejo")).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            Ok(None) => eprintln!("ferraria: el indice de {raiz} quedo mal escrito"),
            Err(e) => eprintln!("ferraria: no se guardo el indice de {raiz}: {e}"),
        }
        if let Ok(mut v) = INDEXANDO.lock() {
            v.retain(|r| *r != raiz);
        }
        edad = Some(Duration::ZERO);
    }
}

fn publicar(d: Disco) {
    if let Ok(mut v) = DISCOS.write() {
        v.retain(|x| x.raiz != d.raiz);
        v.push(Arc::new(d));
        v.sort_by(|a, b| a.raiz.cmp(&b.raiz));
    }
}

/// Lo que ya quedo en el recorrido nuevo.
fn olvidar_cambios(raiz: &str, desde: Instant) {
    if let Ok(mut c) = CAMBIOS.lock() {
        if let Some(c) = c.as_mut() {
            let del_disco = |r: &str| r.len() >= 3 && r[..3].eq_ignore_ascii_case(raiz);
            c.nuevos.retain(|r, (_, t)| !del_disco(r) || *t >= desde);
            c.borrados.retain(|r, t| !del_disco(r) || *t >= desde);
        }
    }
}

/// Las carpetas que no se recorren: la papelera, lo del sistema y las copias de codigo ajeno.
fn salteada(nombre: &str, en_la_raiz: bool) -> bool {
    let n = nombre.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "node_modules" | ".git" | "$recycle.bin" | "system volume information"
    ) || (en_la_raiz && (n.starts_with('$') || n == "windows"))
}

/// Las de los programas, y las que empiezan con punto (.cargo, .vscode): son de las herramientas.
fn relegada(nombre: &str) -> bool {
    nombre.starts_with('.')
        || matches!(
            nombre.to_ascii_lowercase().as_str(),
            "appdata" | "program files" | "program files (x86)" | "programdata"
        )
}

fn recorrer(raiz: &str, archivo: &Path) -> std::io::Result<()> {
    let mut d = Escritor::nuevo(archivo)?;
    let mut pila: Vec<(u32, String, u8)> = vec![(RAIZ, raiz.to_string(), 0)];
    let mut datos: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    while let Some((padre, ruta, marcas_padre)) = pila.pop() {
        let patron = ancho(&format!("{}\\*", ruta.trim_end_matches('\\')));
        let h = unsafe {
            FindFirstFileExW(
                patron.as_ptr(),
                FindExInfoBasic,
                &mut datos as *mut _ as *mut _,
                FindExSearchNameMatch,
                std::ptr::null(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            continue;
        }
        let mut fallo = Ok(());
        loop {
            let largo = datos.cFileName.iter().position(|&c| c == 0).unwrap_or(260);
            let nombre = String::from_utf16_lossy(&datos.cFileName[..largo]);
            let a = datos.dwFileAttributes;
            let oculto = a & FILE_ATTRIBUTE_HIDDEN != 0;
            let sistema = oculto && a & FILE_ATTRIBUTE_SYSTEM != 0;
            let carpeta = a & FILE_ATTRIBUTE_DIRECTORY != 0;
            if nombre != "." && nombre != ".." && !sistema {
                let en_la_raiz = padre == RAIZ;
                if !(carpeta && salteada(&nombre, en_la_raiz)) {
                    let mut marcas = marcas_padre & RELEGADO;
                    if oculto || (carpeta && relegada(&nombre)) {
                        marcas |= RELEGADO;
                    }
                    if carpeta {
                        marcas |= CARPETA;
                    }
                    match d.poner(padre, &nombre, marcas) {
                        // Los enlaces a otras carpetas se listan pero no se siguen: hay vueltas que no terminan
                        Ok(i) if carpeta && a & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
                            let hija = format!("{}\\{}", ruta.trim_end_matches('\\'), nombre);
                            pila.push((i, hija, marcas));
                        }
                        Ok(_) => {}
                        Err(e) => fallo = Err(e),
                    }
                }
            }
            if fallo.is_err() || unsafe { FindNextFileW(h, &mut datos) } == 0 {
                break;
            }
        }
        unsafe { FindClose(h) };
        fallo?;
    }
    d.cerrar(archivo)
}

// --- Lo que cambia mientras Ferraria esta abierta ---

fn vigilar(raiz: &str) {
    let h = unsafe {
        CreateFileW(
            ancho(raiz).as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return;
    }
    // Alineado a 4 bytes, como lo pide Windows
    let mut buf = vec![0u32; 16 * 1024];
    loop {
        let mut leidos = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(
                h,
                buf.as_mut_ptr() as *mut _,
                (buf.len() * 4) as u32,
                1,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                &mut leidos,
                std::ptr::null_mut(),
                None,
            )
        };
        if ok == 0 {
            break;
        }
        // ponytail: si cambian tantos que no entran, se pierden hasta el recorrido de cada dia
        let base = buf.as_ptr() as *const u8;
        let mut desde = 0usize;
        if leidos == 0 {
            continue;
        }
        loop {
            let i = unsafe { &*(base.add(desde) as *const FILE_NOTIFY_INFORMATION) };
            let n = i.FileNameLength as usize / 2;
            let nombre = unsafe { std::slice::from_raw_parts(i.FileName.as_ptr(), n) };
            let ruta = format!("{raiz}{}", OsString::from_wide(nombre).to_string_lossy());
            anotar(&ruta, i.Action);
            if i.NextEntryOffset == 0 {
                break;
            }
            desde += i.NextEntryOffset as usize;
        }
    }
    unsafe { CloseHandle(h) };
}

fn anotar(ruta: &str, accion: u32) {
    // Lo que el recorrido no guarda tampoco se anota
    let partes: Vec<&str> = ruta[3..].split('\\').collect();
    let saltear = partes.iter().enumerate().any(|(i, p)| {
        let ultima = i + 1 == partes.len();
        !ultima && salteada(p, i == 0)
    }) || (partes.len() == 1 && salteada(partes[0], true));
    if saltear {
        return;
    }
    let Ok(mut c) = CAMBIOS.lock() else { return };
    let c = c.get_or_insert_with(Cambios::default);
    let ahora = Instant::now();
    match accion {
        FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME => {
            let w: Vec<u16> = std::ffi::OsStr::new(ruta)
                .encode_wide()
                .chain([0])
                .collect();
            let a = unsafe { GetFileAttributesW(w.as_ptr()) };
            if a == INVALID_FILE_ATTRIBUTES || a & FILE_ATTRIBUTE_SYSTEM != 0 {
                return;
            }
            c.borrados.remove(&ruta.to_lowercase());
            c.nuevos
                .insert(ruta.to_string(), (a & FILE_ATTRIBUTE_DIRECTORY != 0, ahora));
        }
        FILE_ACTION_REMOVED | FILE_ACTION_RENAMED_OLD_NAME => {
            // Lo que nacio y murio con Ferraria abierta (los temporales) no queda anotado
            if c.nuevos.remove(ruta).is_none() {
                c.borrados.insert(ruta.to_lowercase(), ahora);
            }
        }
        _ => {}
    }
}

// --- Buscar ---

/// Lo que mejor coincide con todas las palabras, en el nombre. Corta si empieza otra busqueda.
/// Una palabra como "e:" busca solo en ese disco (pedido de Rodrigo). `filtro`: solo carpetas o esas extensiones
/// (CAE-127).
pub fn buscar(texto: &str, cuantos: usize, filtro: Option<&Filtro>) -> Vec<Hallado> {
    let yo = BUSQUEDA.fetch_add(1, Ordering::Relaxed) + 1;
    let t = normal(texto);
    let (unidades, palabras): (Vec<&str>, Vec<&str>) =
        t.split_whitespace().partition(|p| es_unidad(p));
    let palabras: Vec<&[u8]> = palabras.into_iter().map(str::as_bytes).collect();
    if palabras.iter().map(|p| p.len()).sum::<usize>() < 2 {
        return Vec::new();
    }
    let pasa = |nombre: &[u8], carpeta: bool| match filtro {
        None | Some(Filtro::Apps | Filtro::Juegos | Filtro::Ajustes | Filtro::YouTube) => true,
        Some(Filtro::Carpetas) => carpeta,
        Some(Filtro::Extensiones(e)) => {
            !carpeta
                && nombre.iter().rposition(|&c| c == b'.').is_some_and(|i| {
                    e.iter()
                        .any(|x| x.as_bytes().eq_ignore_ascii_case(&nombre[i + 1..]))
                })
        }
    };
    let en_el_disco = |ruta: &str| {
        unidades.is_empty() || unidades.iter().any(|u| ruta[..2].eq_ignore_ascii_case(u))
    };
    let discos: Vec<Arc<Disco>> = DISCOS.read().map(|v| v.clone()).unwrap_or_default();
    let discos: Vec<Arc<Disco>> = discos
        .into_iter()
        .filter(|d| en_el_disco(&d.raiz))
        .collect();
    // (relegado, nivel, -puntaje, profundidad, largo) -> menor es mejor
    let mut mejores: Vec<(Clave, usize, u32)> = Vec::new();
    let tope = cuantos * 4;
    for (k, d) in discos.iter().enumerate() {
        for i in 0..d.cuantas {
            if i % 65536 == 0 && BUSQUEDA.load(Ordering::Relaxed) != yo {
                return Vec::new();
            }
            let e = d.entrada(i);
            if !pasa(d.nombre(&e), e.marcas & CARPETA != 0) {
                continue;
            }
            let Some(p) = coincide(d.nombre(&e), &palabras) else {
                continue;
            };
            let nombre = d.nombre(&e);
            let clave = (
                e.marcas & RELEGADO,
                nivel(nombre, e.marcas & CARPETA != 0),
                4 - p,
                d.profundidad(&e),
                e.largo,
            );
            mejores.push((clave, k, i as u32));
            if mejores.len() > tope * 8 {
                mejores.sort_unstable_by_key(|m| m.0);
                mejores.truncate(tope);
            }
        }
    }
    mejores.sort_unstable_by_key(|m| m.0);
    let borrados = CAMBIOS.lock().ok().and_then(|c| {
        c.as_ref().map(|c| {
            (
                c.borrados.keys().cloned().collect::<Vec<_>>(),
                c.nuevos.clone(),
            )
        })
    });
    let (borrados, nuevos) = borrados.unwrap_or_default();
    let vivo = |ruta: &str| {
        let r = ruta.to_lowercase();
        !borrados.iter().any(|b| {
            r == *b || (r.starts_with(b.as_str()) && r.as_bytes().get(b.len()) == Some(&b'\\'))
        })
    };
    let mut v: Vec<(Clave, Hallado)> = Vec::new();
    for (clave, k, i) in mejores.into_iter().take(tope) {
        let d = &discos[k];
        let ruta = d.ruta(i as usize);
        if vivo(&ruta) {
            let e = d.entrada(i as usize);
            let nombre = String::from_utf8_lossy(d.nombre(&e)).into_owned();
            let carpeta = e.marcas & CARPETA != 0;
            v.push((
                clave,
                Hallado {
                    ruta,
                    nombre,
                    carpeta,
                },
            ));
        }
    }
    for (ruta, (carpeta, _)) in nuevos {
        if !en_el_disco(&ruta) {
            continue;
        }
        let nombre = ruta.rsplit('\\').next().unwrap_or(&ruta).to_string();
        if !pasa(nombre.as_bytes(), carpeta) {
            continue;
        }
        if let Some(p) = coincide(nombre.as_bytes(), &palabras) {
            let largo = nombre.len().min(u16::MAX as usize) as u16;
            let hondo = ruta.matches('\\').count().min(255) as u8;
            v.retain(|(_, h)| h.ruta != ruta);
            v.push((
                (0, nivel(nombre.as_bytes(), carpeta), 4 - p, hondo, largo),
                Hallado {
                    ruta,
                    nombre,
                    carpeta,
                },
            ));
        }
    }
    v.sort_by_key(|(c, _)| *c);
    v.into_iter().take(cuantos).map(|(_, h)| h).collect()
}

type Clave = (u8, u8, u8, u8, u16);

/// "e:", una letra y dos puntos.
pub fn es_unidad(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Le pide a Windows que vaya trayendo los indices del disco: la primera busqueda despues de un rato tardaba
/// 5 s en leerlos. Si ya estan en memoria no cuesta nada.
pub fn calentar() {
    let discos: Vec<Arc<Disco>> = DISCOS.read().map(|v| v.clone()).unwrap_or_default();
    std::thread::spawn(move || unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        for d in discos {
            let b = d.mapa.bytes();
            let mut suma = 0u8;
            for i in (0..b.len()).step_by(4096) {
                suma = suma.wrapping_add(std::ptr::read_volatile(&b[i]));
            }
            std::hint::black_box(suma);
        }
    });
}

/// Lo que se busca casi siempre: documentos, planillas, tableros, fotos, videos y musica.
const UTILES: [&str; 30] = [
    "xlsx", "xlsm", "xlsb", "xls", "csv", "pbix", "pbit", "pptx", "ppt", "pdf", "docx", "doc",
    "txt", "md", "odt", "ods", "jpg", "jpeg", "png", "gif", "webp", "heic", "mp4", "mkv", "mov",
    "avi", "mp3", "flac", "wav", "zip",
];

/// 0 las carpetas y lo util, 1 el resto (dlls, codigo, datos de programas): sale despues (pedido de Rodrigo).
fn nivel(nombre: &[u8], carpeta: bool) -> u8 {
    let punto = nombre.iter().rposition(|&c| c == b'.');
    let util = punto.is_some_and(|i| {
        let ext = &nombre[i + 1..];
        UTILES
            .iter()
            .any(|u| u.as_bytes().eq_ignore_ascii_case(ext))
    });
    u8::from(!(carpeta || util))
}

/// 4 si el nombre es lo escrito (con o sin la extension), 3 si empieza con la primera palabra, 2 si una palabra del nombre empieza con ella, 1 si esta en el
/// medio. Las demas palabras solo tienen que estar.
fn coincide(nombre: &[u8], palabras: &[&[u8]]) -> Option<u8> {
    if nombre.is_ascii() {
        return puntuar(nombre, palabras, |a, b| a.to_ascii_lowercase() == b);
    }
    let n = normal(&String::from_utf8_lossy(nombre));
    puntuar(n.as_bytes(), palabras, |a, b| a == b)
}

fn puntuar(nombre: &[u8], palabras: &[&[u8]], igual: impl Fn(u8, u8) -> bool) -> Option<u8> {
    let buscar = |p: &[u8]| {
        (p.len() <= nombre.len())
            .then(|| {
                nombre
                    .windows(p.len())
                    .position(|w| w.iter().zip(p).all(|(a, b)| igual(*a, *b)))
            })
            .flatten()
    };
    let lugar = buscar(palabras[0])?;
    if !palabras[1..].iter().all(|p| buscar(p).is_some()) {
        return None;
    }
    let fin = palabras[0].len();
    Some(match lugar {
        0 if palabras.len() == 1 && nombre.get(fin).is_none_or(|&c| c == b'.') => 4,
        0 => 3,
        i if b" -_.()[".contains(&nombre[i - 1]) => 2,
        _ => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puntua_y_ignora_mayusculas_y_acentos() {
        let p = |n: &str, t: &str| {
            let t = normal(t);
            let w: Vec<&[u8]> = t.split_whitespace().map(str::as_bytes).collect();
            coincide(n.as_bytes(), &w)
        };
        assert_eq!(p("Informe Final.xlsx", "infor"), Some(3));
        assert_eq!(p("Informe Final.xlsx", "informe final"), Some(3));
        assert_eq!(p("Cargo.toml", "cargo.toml"), Some(4));
        assert_eq!(p("Cargo.toml", "cargo"), Some(4));
        assert_eq!(p("Informe Final.xlsx", "final"), Some(2));
        assert_eq!(p("Informe Final.xlsx", "orme"), Some(1));
        assert_eq!(p("Informe Final.xlsx", "final infor"), Some(2));
        assert_eq!(p("Informe Final.xlsx", "final zzz"), None);
        assert_eq!(p("Canción de Año.mp3", "cancion ano"), Some(3));
        assert_eq!(p("a", "abc"), None);
    }

    #[test]
    fn se_guarda_y_se_lee_igual() {
        let a = std::env::temp_dir().join("ferraria-prueba-indice.idx");
        let escribir = |nombre: &str| {
            let mut d = Escritor::nuevo(&a).unwrap();
            let fotos = d.poner(RAIZ, "Fotos", CARPETA).unwrap();
            d.poner(fotos, nombre, 0).unwrap();
            d.cerrar(&a).unwrap();
        };
        escribir("año.jpg");
        let l = Disco::abrir(&a, "Z:\\").unwrap();
        assert_eq!(l.ruta(1), "Z:\\Fotos\\año.jpg");
        assert_eq!(l.profundidad(&l.entrada(1)), 1);
        assert_eq!(l.entrada(0).marcas, CARPETA);
        // Se reemplaza mientras el anterior sigue mapeado
        escribir("otro.png");
        let n = Disco::abrir(&a, "Z:\\").unwrap();
        assert_eq!(n.ruta(1), "Z:\\Fotos\\otro.png");
        assert_eq!(l.ruta(1), "Z:\\Fotos\\año.jpg");
        drop((l, n));
        let _ = std::fs::remove_file(a.with_extension("viejo"));
        let _ = std::fs::remove_file(&a);
    }

    /// Con los indices de verdad: cuanto tarda una busqueda.
    #[test]
    #[ignore]
    fn velocidad() {
        for r in discos_fijos() {
            if let Some(d) = Disco::abrir(&guardado(&r), &r) {
                publicar(d);
            }
        }
        for t in ["informe", "cargo.toml", "zz", "foto 2024"] {
            let i = Instant::now();
            let v = buscar(t, 8, None);
            println!("{t}: {} en {:?}", v.len(), i.elapsed());
        }
    }

    #[test]
    fn primero_lo_util() {
        assert_eq!(nivel(b"Ventas 2024.XLSX", false), 0);
        assert_eq!(nivel(b"Tablero.pbix", false), 0);
        assert_eq!(nivel(b"Fotos", true), 0);
        assert_eq!(nivel(b"ventas.dll", false), 1);
        assert_eq!(nivel(b"README", false), 1);
    }

    #[test]
    fn saltea_lo_del_sistema() {
        assert!(es_unidad("e:"));
        assert!(!es_unidad("e:x"));
        assert!(!es_unidad("2:"));
        assert!(salteada("Windows", true));
        assert!(!salteada("Windows", false));
        assert!(salteada("$Recycle.Bin", true));
        assert!(salteada("node_modules", false));
        assert!(!salteada("Fotos", true));
    }
}
