//! El sonido de Windows (CAE-53, CAE-54): volumen y silencio de la salida y la entrada predeterminadas,
//! cuales hay para elegir y el volumen de cada programa. Lo usa solo el hilo de `sistema`.

use crate::apps;
use crate::idioma::tr;
use crate::sistema::Orden;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::core::{
    implement, interface, IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT, HSTRING, PCWSTR,
};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, eMultimedia, eRender, AudioSessionStateActive, AudioSessionStateExpired, EDataFlow,
    ERole, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

#[implement(IAudioEndpointVolumeCallback)]
struct AvisoVolumen(Sender<Orden>);

impl IAudioEndpointVolumeCallback_Impl for AvisoVolumen_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = self.0.send(Orden::Volumen);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct AvisoAparatos(Sender<Orden>);

impl IMMNotificationClient_Impl for AvisoAparatos_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        rol: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        if rol == eMultimedia {
            let _ = self.0.send(Orden::Aparatos);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Elegir el aparato predeterminado no tiene una forma publica: esta es la que usa el panel de sonido de
/// Windows (y Stellaria). Solo importa el lugar de `elegir`; los otros no se llaman.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn elegir(&self, id: PCWSTR, rol: i32) -> HRESULT;
}
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// La salida o la entrada predeterminada.
struct Aparato {
    id: String,
    nombre: String,
    dispositivo: IMMDevice,
    control: IAudioEndpointVolume,
    aviso: IAudioEndpointVolumeCallback,
}

impl Drop for Aparato {
    fn drop(&mut self) {
        unsafe {
            let _ = self.control.UnregisterControlChangeNotify(&self.aviso);
        }
    }
}

/// Nombre, volumen de 0 a 100 y si esta en silencio.
pub type Nivel = (String, i32, bool);

/// Un aparato para elegir.
#[derive(Clone, PartialEq, Debug)]
pub struct Opcion {
    pub id: String,
    pub nombre: String,
    pub elegida: bool,
}

/// Un programa que suena (o sono hace poco).
#[derive(Clone, PartialEq, Debug)]
pub struct AppSonido {
    /// La ruta de su .exe; vacia = los sonidos de Windows
    pub ruta: String,
    pub nombre: String,
    pub volumen: i32,
    pub mudo: bool,
}

/// Lo que muestra el minipanel.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detalle {
    pub salida: Option<Nivel>,
    pub entrada: Option<Nivel>,
    pub salidas: Vec<Opcion>,
    pub entradas: Vec<Opcion>,
    pub apps: Vec<AppSonido>,
}

pub struct Sonido {
    avisos: Sender<Orden>,
    lista: Option<(IMMDeviceEnumerator, IMMNotificationClient)>,
    salida: Option<Aparato>,
    entrada: Option<Aparato>,
    /// Los volumenes de cada programa de `apps`, en el mismo orden (uno puede tener varios)
    controles: Vec<Vec<ISimpleAudioVolume>>,
    opciones: (Vec<Opcion>, Vec<Opcion>),
    apps: Vec<AppSonido>,
    leido: Option<Instant>,
}

impl Sonido {
    pub fn nuevo(avisos: Sender<Orden>) -> Sonido {
        let lista = unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }
        .ok()
        .map(|l| {
            let aviso: IMMNotificationClient = AvisoAparatos(avisos.clone()).into();
            unsafe {
                let _ = l.RegisterEndpointNotificationCallback(&aviso);
            }
            (l, aviso)
        });
        let mut s = Sonido {
            avisos,
            lista,
            salida: None,
            entrada: None,
            controles: Vec::new(),
            opciones: Default::default(),
            apps: Vec::new(),
            leido: None,
        };
        s.buscar();
        s
    }

    fn buscar(&mut self) {
        self.salida = self.predeterminado(eRender);
        self.entrada = self.predeterminado(eCapture);
        self.leido = None;
    }

    fn predeterminado(&self, flujo: EDataFlow) -> Option<Aparato> {
        unsafe {
            let a = self
                .lista
                .as_ref()?
                .0
                .GetDefaultAudioEndpoint(flujo, eMultimedia)
                .ok()?;
            let control: IAudioEndpointVolume = a.Activate(CLSCTX_ALL, None).ok()?;
            let aviso: IAudioEndpointVolumeCallback = AvisoVolumen(self.avisos.clone()).into();
            let _ = control.RegisterControlChangeNotify(&aviso);
            Some(Aparato {
                id: id(&a)?,
                nombre: nombre(&a),
                dispositivo: a,
                control,
                aviso,
            })
        }
    }

    pub fn leer(&self, salida: bool) -> Option<Nivel> {
        let a = if salida { &self.salida } else { &self.entrada }.as_ref()?;
        unsafe {
            let v = a.control.GetMasterVolumeLevelScalar().ok()?;
            let mudo = a.control.GetMute().ok()?.as_bool();
            Some((a.nombre.clone(), (v * 100.0).round() as i32, mudo))
        }
    }

    /// El id y el nombre de la salida (o la entrada) predeterminada.
    pub fn cual(&self, salida: bool) -> Option<(String, String)> {
        let a = if salida { &self.salida } else { &self.entrada }.as_ref()?;
        Some((a.id.clone(), a.nombre.clone()))
    }

    /// Todo lo del minipanel. Los aparatos y los programas se vuelven a buscar una vez por segundo.
    pub fn detalle(&mut self) -> Detalle {
        if self
            .leido
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.leido = Some(Instant::now());
            self.opciones = (
                self.opciones(eRender, &self.salida),
                self.opciones(eCapture, &self.entrada),
            );
            (self.apps, self.controles) = self.programas().unwrap_or_default();
        }
        Detalle {
            salida: self.leer(true),
            entrada: self.leer(false),
            salidas: self.opciones.0.clone(),
            entradas: self.opciones.1.clone(),
            apps: self.apps.clone(),
        }
    }

    fn opciones(&self, flujo: EDataFlow, elegida: &Option<Aparato>) -> Vec<Opcion> {
        let leer = || unsafe {
            let l = self.lista.as_ref()?;
            let todos = l.0.EnumAudioEndpoints(flujo, DEVICE_STATE_ACTIVE).ok()?;
            let cuantos = todos.GetCount().ok()?;
            Some(
                (0..cuantos)
                    .filter_map(|i| {
                        let a = todos.Item(i).ok()?;
                        let id = id(&a)?;
                        Some(Opcion {
                            elegida: elegida.as_ref().is_some_and(|e| e.id == id),
                            nombre: nombre(&a),
                            id,
                        })
                    })
                    .collect(),
            )
        };
        leer().unwrap_or_default()
    }

    /// Si algun programa tiene abierto un microfono, cualquiera de los prendidos (CAE-99). No se escucha nada.
    pub fn microfono_en_uso(&self) -> Option<bool> {
        unsafe {
            let l = &self.lista.as_ref()?.0;
            let todos = l.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE).ok()?;
            for i in 0..todos.GetCount().ok()? {
                let m = (todos.Item(i)).and_then(|a| a.Activate(CLSCTX_ALL, None));
                let Ok(s) = m.and_then(|m: IAudioSessionManager2| m.GetSessionEnumerator()) else {
                    continue;
                };
                for j in 0..s.GetCount().unwrap_or(0) {
                    if s.GetSession(j).and_then(|s| s.GetState()) == Ok(AudioSessionStateActive) {
                        return Some(true);
                    }
                }
            }
        }
        Some(false)
    }

    /// Los programas con sonido en la salida predeterminada, juntos por .exe; Windows va al final.
    #[allow(clippy::type_complexity)]
    fn programas(&self) -> Option<(Vec<AppSonido>, Vec<Vec<ISimpleAudioVolume>>)> {
        let mut juntos: Vec<(AppSonido, Vec<ISimpleAudioVolume>)> = Vec::new();
        unsafe {
            let m: IAudioSessionManager2 = self
                .salida
                .as_ref()?
                .dispositivo
                .Activate(CLSCTX_ALL, None)
                .ok()?;
            let sesiones = m.GetSessionEnumerator().ok()?;
            for i in 0..sesiones.GetCount().ok()? {
                let Ok(s) = sesiones.GetSession(i) else {
                    continue;
                };
                let (Ok(c), Ok(v)) = (
                    s.cast::<IAudioSessionControl2>(),
                    s.cast::<ISimpleAudioVolume>(),
                ) else {
                    continue;
                };
                if s.GetState() == Ok(AudioSessionStateExpired) {
                    continue;
                }
                let (ruta, nombre) = if c.IsSystemSoundsSession() == S_OK {
                    (String::new(), tr("System sounds").to_string())
                } else {
                    // Un programa que ya se cerro, o con mas permisos: no se sabe quien es
                    let Some(ruta) = c.GetProcessId().ok().and_then(apps::ruta_del_proceso) else {
                        continue;
                    };
                    let Some(a) = apps::de_ruta(&ruta) else {
                        continue;
                    };
                    (ruta, a.nombre)
                };
                match juntos.iter_mut().find(|(a, _)| a.ruta == ruta) {
                    Some((_, todos)) => todos.push(v),
                    None => {
                        let app = AppSonido {
                            ruta,
                            nombre,
                            volumen: (v.GetMasterVolume().unwrap_or(1.0) * 100.0).round() as i32,
                            mudo: v.GetMute().is_ok_and(|m| m.as_bool()),
                        };
                        juntos.push((app, vec![v]));
                    }
                }
            }
        }
        // Windows no los da siempre en el mismo orden
        juntos.sort_by_key(|(a, _)| (a.ruta.is_empty(), a.nombre.to_lowercase()));
        Some(juntos.into_iter().unzip())
    }

    pub fn hacer(&mut self, o: Orden) {
        let nadie = std::ptr::null();
        match o {
            Orden::Aparatos => self.buscar(),
            Orden::SilenciarSalida => self.silenciar(&self.salida, true),
            Orden::SilenciarMicrofono => self.silenciar(&self.entrada, false),
            Orden::Subir(d) => {
                if let Some((_, v, _)) = self.leer(true) {
                    poner(&self.salida, v + d);
                }
            }
            // Moverlo a mano tambien saca el silencio, como en Stellaria
            Orden::Poner(v) => {
                poner(&self.salida, v);
                if v > 0 && self.leer(true).is_some_and(|n| n.2) {
                    self.silenciar(&self.salida, true);
                }
            }
            Orden::PonerMicrofono(v) => {
                poner(&self.entrada, v);
                if v > 0 && self.leer(false).is_some_and(|n| n.2) {
                    self.silenciar(&self.entrada, false);
                }
            }
            Orden::PonerApp(ruta, v) => {
                if let Some(i) = self.apps.iter().position(|a| a.ruta == ruta) {
                    let v = v.clamp(0, 100);
                    self.apps[i].volumen = v;
                    self.apps[i].mudo &= v == 0;
                    for c in &self.controles[i] {
                        unsafe {
                            let _ = c.SetMasterVolume(v as f32 / 100.0, nadie);
                            let _ = c.SetMute(self.apps[i].mudo, nadie);
                        }
                    }
                }
            }
            Orden::SilenciarApp(ruta) => {
                if let Some(i) = self.apps.iter().position(|a| a.ruta == ruta) {
                    self.apps[i].mudo = !self.apps[i].mudo;
                    for c in &self.controles[i] {
                        unsafe {
                            let _ = c.SetMute(self.apps[i].mudo, nadie);
                        }
                    }
                }
            }
            Orden::Elegir(id) => unsafe {
                if let Ok(p) =
                    CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL)
                {
                    let id = HSTRING::from(id);
                    // Para todo: lo general, lo multimedia y las llamadas
                    for rol in 0..3 {
                        let _ = p.elegir(PCWSTR(id.as_ptr()), rol);
                    }
                }
            },
            _ => {}
        }
    }

    fn silenciar(&self, a: &Option<Aparato>, salida: bool) {
        if let (Some(a), Some((_, _, mudo))) = (a, self.leer(salida)) {
            unsafe {
                let _ = a.control.SetMute(!mudo, std::ptr::null());
            }
        }
    }
}

fn poner(a: &Option<Aparato>, v: i32) {
    if let Some(a) = a {
        let v = v.clamp(0, 100) as f32 / 100.0;
        unsafe {
            let _ = a.control.SetMasterVolumeLevelScalar(v, std::ptr::null());
        }
    }
}

fn id(a: &IMMDevice) -> Option<String> {
    unsafe {
        let p = a.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn nombre(a: &IMMDevice) -> String {
    // PKEY_Device_FriendlyName
    const NOMBRE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    unsafe { a.OpenPropertyStore(STGM_READ) }
        .and_then(|p| unsafe { p.GetValue(&NOMBRE) })
        .map(|v| v.to_string())
        .unwrap_or_default()
}
