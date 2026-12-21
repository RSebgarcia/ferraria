//! La configuracion y las herramientas de Windows, para el lanzador (CAE-129): las paginas de Configuracion, lo que
//! el menu Inicio no trae y el Panel de control de siempre.

use crate::inicio;
use crate::lanzador::{normal, puntaje};
use std::path::PathBuf;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

/// El Panel de control, con todos sus iconos.
const PANEL: &str = "shell:::{21EC2020-3AEA-1069-A2DD-08002B30309D}";
/// Lo que suma una palabra parecida: se ve, pero no le gana a una app ni a una ventana.
const PARECIDA: f32 = 550.0;

pub struct Ajuste {
    /// En el idioma de Windows
    pub nombre: String,
    /// En el otro idioma
    otro: &'static str,
    palabras: &'static str,
    pub detalle: &'static str,
    pub icono: &'static str,
    pub abre: String,
    pub args: &'static str,
    /// Si tiene un icono suyo para mostrar, de donde sacarlo
    pub icono_de: Option<String>,
}

impl Ajuste {
    /// Cuanto coincide con lo buscado (ya normalizado). 0 = nada: las letras sueltas no cuentan, son demasiados.
    pub fn puntaje(&self, t: &str) -> f32 {
        let nombre = puntaje(&self.nombre, t);
        // En el otro idioma vale apenas menos
        let nombre = nombre.max(puntaje(self.otro, t) - 10.0);
        if nombre >= 400.0 || t.is_empty() {
            return nombre;
        }
        let parecida = t.len() > 1
            && (self.palabras.split(',')).any(|p| p.starts_with(t) || p.contains(&format!(" {t}")));
        if parecida {
            PARECIDA
        } else {
            0.0
        }
    }
}

/// Todos. Lee carpetas: va en un hilo aparte, con COM iniciado.
pub fn lista() -> Vec<Ajuste> {
    // 0x0a es castellano, de cualquier pais
    let castellano = unsafe { GetUserDefaultUILanguage() } & 0x3ff == 0x0a;
    let nombres = |es: &'static str, en: &'static str| {
        if castellano {
            (es.to_string(), en)
        } else {
            (en.to_string(), es)
        }
    };
    let paginas = PAGINAS.iter().map(|&(icono, uri, es, en, palabras)| {
        let (nombre, otro) = nombres(es, en);
        Ajuste {
            nombre,
            otro,
            palabras,
            detalle: "Windows settings",
            icono,
            abre: format!("ms-settings:{uri}"),
            args: "",
            icono_de: None,
        }
    });
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let sistema = PathBuf::from(windows).join("System32");
    let herramientas = HERRAMIENTAS
        .iter()
        // Las ediciones Home no las traen todas
        .filter(|h| h.1.starts_with("shell:") || sistema.join(h.1).is_file())
        .map(|&(icono, abre, args, es, en, palabras)| {
            let (nombre, otro) = nombres(es, en);
            Ajuste {
                nombre,
                otro,
                palabras,
                detalle: "Windows tool",
                icono,
                abre: abre.into(),
                args,
                icono_de: None,
            }
        });
    let mut v: Vec<_> = paginas.chain(herramientas).collect();
    // Las herramientas que tambien estan en el Panel van una sola vez
    let ya: Vec<String> = (v.iter().filter(|a| a.detalle == "Windows tool"))
        .map(|a| normal(&a.nombre))
        .collect();
    let panel = inicio::de_carpeta(PANEL).unwrap_or_default();
    v.extend(
        panel
            .into_iter()
            // Windows deja alguno sin nombre: sale con su clave
            .filter(|(n, _)| !n.starts_with("::") && !ya.contains(&normal(n)))
            .map(|(nombre, id)| {
                let ruta = format!(r"{PANEL}\{id}");
                Ajuste {
                    nombre,
                    otro: "",
                    palabras: "panel de control,control panel",
                    detalle: "Control Panel",
                    icono: "\u{e8b8}",
                    abre: ruta.clone(),
                    args: "",
                    icono_de: Some(ruta),
                }
            }),
    );
    v
}

/// (icono, pagina de ms-settings, en castellano, en ingles, otras palabras sin acentos)
type Pagina = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

#[rustfmt::skip]
const PAGINAS: [Pagina; 72] = [
    // Sistema
    ("\u{ef5b}", "display", "Pantalla", "Display", "monitor,resolucion,resolution,escala,scale,hdr,brillo,brightness,hz,frecuencia"),
    ("\u{e3ab}", "nightlight", "Luz nocturna", "Night light", "azul,blue light,calida"),
    ("\u{ef5b}", "display-advanced", "Pantalla avanzada", "Advanced display", "hz,frecuencia,refresh rate"),
    ("\u{e322}", "display-advancedgraphics", "Gráficos", "Graphics", "gpu,placa de video,hags"),
    ("\u{e050}", "sound", "Sonido", "Sound", "audio,volumen,volume,parlantes,speakers,auriculares,headphones,microfono"),
    ("\u{e050}", "apps-volume", "Mezclador de volumen", "Volume mixer", "audio,sonido,sound"),
    ("\u{e7f4}", "notifications", "Notificaciones", "Notifications", "avisos,no molestar,do not disturb"),
    ("\u{e15c}", "quiethours", "Concentración", "Focus", "no molestar,do not disturb,foco"),
    ("\u{e1a4}", "powersleep", "Inicio/apagado, batería y suspensión", "Power, sleep and battery", "energia,suspender,hibernar,hibernate"),
    ("\u{f80e}", "storagesense", "Almacenamiento", "Storage", "espacio,space,disco,disk,limpiar,temporales"),
    ("\u{f80e}", "disksandvolumes", "Discos y volúmenes", "Disks and volumes", "particiones,partitions"),
    ("\u{f06d}", "multitasking", "Multitarea", "Multitasking", "snap,acoplar,alt tab,escritorios,desktops"),
    ("\u{e868}", "developers", "Para desarrolladores", "For developers", "developer mode,modo desarrollador,sudo"),
    ("\u{e898}", "activation", "Activación", "Activation", "licencia,license,clave,product key"),
    ("\u{ef48}", "troubleshoot", "Solucionar problemas", "Troubleshoot", "reparar,fix,diagnostico"),
    ("\u{f053}", "recovery", "Recuperación", "Recovery", "restablecer,reset,formatear,restaurar"),
    ("\u{e30c}", "project", "Proyectar en este equipo", "Projecting to this PC", "miracast,cast"),
    ("\u{e30c}", "remotedesktop", "Escritorio remoto", "Remote Desktop", "rdp"),
    ("\u{e14f}", "clipboard", "Portapapeles", "Clipboard", "copiar,copy,pegar,paste"),
    ("\u{e88e}", "about", "Información del equipo", "About this PC", "acerca de,especificaciones,specs,version,ram,procesador,nombre del equipo,rename"),
    // Bluetooth y dispositivos
    ("\u{e1a7}", "bluetooth", "Bluetooth", "Bluetooth", "emparejar,pair,inalambrico"),
    ("\u{e1b1}", "connecteddevices", "Dispositivos conectados", "Connected devices", "bluetooth"),
    ("\u{e555}", "printers", "Impresoras y escáneres", "Printers and scanners", "imprimir,print,scanner"),
    ("\u{e323}", "mousetouchpad", "Mouse", "Mouse", "puntero,cursor,raton,scroll,rueda"),
    ("\u{e913}", "devices-touchpad", "Panel táctil", "Touchpad", "gestos,gestures"),
    ("\u{f604}", "pen", "Lápiz y Windows Ink", "Pen and Windows Ink", "stylus"),
    ("\u{e038}", "autoplay", "Reproducción automática", "AutoPlay", "usb,pendrive"),
    ("\u{e1e0}", "usb", "USB", "USB", "pendrive"),
    ("\u{e3b0}", "camera", "Cámaras", "Cameras", "webcam"),
    ("\u{e1b1}", "mobile-devices", "Dispositivos móviles", "Mobile devices", "celular,telefono,phone link,enlace movil,android,iphone"),
    // Red
    ("\u{e894}", "network-status", "Red e Internet", "Network and internet", "conexion,connection,ip"),
    ("\u{e63e}", "network-wifi", "Wi-Fi", "Wi-Fi", "wifi,inalambrico,wireless"),
    ("\u{eb2f}", "network-ethernet", "Ethernet", "Ethernet", "cable,red,lan,ip,dns"),
    ("\u{e0da}", "network-vpn", "VPN", "VPN", "red privada"),
    ("\u{e328}", "network-proxy", "Proxy", "Proxy", "red,network"),
    ("\u{e1e2}", "network-mobilehotspot", "Zona con cobertura inalámbrica móvil", "Mobile hotspot", "compartir internet,wifi"),
    ("\u{e195}", "network-airplanemode", "Modo avión", "Airplane mode", "avion"),
    ("\u{eb2f}", "network-advancedsettings", "Configuración de red avanzada", "Advanced network settings", "adaptadores,adapters,restablecer red"),
    // Personalizacion
    ("\u{e3b7}", "personalization", "Personalización", "Personalization", "temas,apariencia"),
    ("\u{e1bc}", "personalization-background", "Fondo de escritorio", "Desktop background", "wallpaper"),
    ("\u{e3b7}", "personalization-colors", "Colores", "Colors", "modo oscuro,dark mode,claro,acento,accent,transparencia"),
    ("\u{e3b7}", "themes", "Temas de Windows", "Windows themes", "iconos del escritorio,desktop icons,cursor"),
    ("\u{e88d}", "lockscreen", "Pantalla de bloqueo", "Lock screen", "protector de pantalla,screen saver"),
    ("\u{e5c3}", "personalization-start", "Menú Inicio", "Start menu", "start"),
    ("\u{e069}", "taskbar", "Barra de tareas", "Taskbar", "bandeja,tray"),
    ("\u{e167}", "fonts", "Fuentes de texto", "Fonts", "tipografias,letras"),
    // Aplicaciones
    ("\u{e896}", "appsfeatures", "Aplicaciones instaladas", "Installed apps", "desinstalar,uninstall,programas,quitar"),
    ("\u{e8b8}", "defaultapps", "Aplicaciones predeterminadas", "Default apps", "abrir con,navegador,browser,predeterminado"),
    ("\u{e87b}", "optionalfeatures", "Características opcionales", "Optional features", "agregar,add"),
    ("\u{eb9b}", "startupapps", "Aplicaciones de inicio", "Startup apps", "arranque,autostart,arrancan solas"),
    // Cuentas
    ("\u{e853}", "yourinfo", "Tu cuenta", "Your account", "usuario,user,foto,perfil,profile"),
    ("\u{e0be}", "emailandaccounts", "Correo electrónico y cuentas", "Email and accounts", "mail"),
    ("\u{e73c}", "signinoptions", "Opciones de inicio de sesión", "Sign-in options", "contrasena,password,pin,huella,windows hello,clave"),
    ("\u{e7ef}", "otherusers", "Otros usuarios", "Other users", "familia,cuentas,accounts"),
    ("\u{e864}", "backup", "Copia de seguridad de Windows", "Windows backup", "onedrive,respaldo"),
    // Hora e idioma
    ("\u{e192}", "dateandtime", "Fecha y hora", "Date and time", "reloj,clock,zona horaria,time zone"),
    ("\u{e8e2}", "regionlanguage", "Idioma y región", "Language and region", "language,teclado,keyboard,formato,pais"),
    ("\u{e312}", "typing", "Escritura", "Typing", "teclado,keyboard,autocorreccion,autocorrect"),
    ("\u{e029}", "speech", "Voz", "Speech", "dictado"),
    // Juegos
    ("\u{e6ec}", "gaming-gamebar", "Game Bar", "Game Bar", "xbox,control,mando"),
    ("\u{e04b}", "gaming-gamedvr", "Capturas de juegos", "Game captures", "grabar,record,xbox"),
    ("\u{e6ec}", "gaming-gamemode", "Modo de juego", "Game Mode", "rendimiento"),
    // Accesibilidad
    ("\u{e92c}", "easeofaccess", "Accesibilidad", "Accessibility", "ease of access"),
    ("\u{e262}", "easeofaccess-display", "Tamaño del texto", "Text size", "letra grande,accesibilidad"),
    ("\u{e323}", "easeofaccess-mousepointer", "Puntero del mouse", "Mouse pointer", "cursor,tamano,color"),
    ("\u{eb37}", "easeofaccess-highcontrast", "Temas de contraste", "Contrast themes", "alto contraste,high contrast"),
    ("\u{e312}", "easeofaccess-keyboard", "Teclado (accesibilidad)", "Keyboard (accessibility)", "teclas especiales,sticky keys,imprimir pantalla"),
    // Privacidad y actualizaciones
    ("\u{e75b}", "privacy", "Privacidad y seguridad", "Privacy and security", "permisos,permissions"),
    ("\u{e3b0}", "privacy-webcam", "Permisos de la cámara", "Camera privacy", "webcam,privacidad"),
    ("\u{e029}", "privacy-microphone", "Permisos del micrófono", "Microphone privacy", "mic,privacidad"),
    ("\u{e923}", "windowsupdate", "Windows Update", "Windows Update", "actualizar,actualizaciones,updates"),
    ("\u{e28e}", "windowsupdate-history", "Historial de actualizaciones", "Update history", "desinstalar actualizaciones"),
];

/// (icono, programa de System32 o carpeta, parametros, en castellano, en ingles, otras palabras sin acentos)
type Herramienta = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// Lo que no esta en el menu Inicio: lo demas (Servicios, Visor de eventos, Registro...) ya sale como app.
#[rustfmt::skip]
const HERRAMIENTAS: [Herramienta; 19] = [
    ("\u{e30d}", "devmgmt.msc", "", "Administrador de dispositivos", "Device Manager", "drivers,controladores,hardware,devmgmt"),
    ("\u{f80e}", "diskmgmt.msc", "", "Administración de discos", "Disk Management", "particiones,partitions,formatear,diskmgmt"),
    ("\u{ead3}", "rundll32.exe", "sysdm.cpl,EditEnvironmentVariables", "Variables de entorno", "Environment variables", "path,env"),
    ("\u{e429}", "SystemPropertiesAdvanced.exe", "", "Opciones avanzadas del sistema", "Advanced system settings", "propiedades del sistema,system properties,sysdm"),
    ("\u{e9e4}", "SystemPropertiesPerformance.exe", "", "Opciones de rendimiento", "Performance options", "efectos visuales,visual effects,memoria virtual,virtual memory"),
    ("\u{e28e}", "SystemPropertiesProtection.exe", "", "Protección del sistema", "System Protection", "punto de restauracion,restore point"),
    ("\u{e28e}", "rstrui.exe", "", "Restaurar sistema", "System Restore", "punto de restauracion,restore point"),
    ("\u{efe6}", "control.exe", "ncpa.cpl", "Conexiones de red", "Network connections", "adaptadores,adapters,ncpa,ip,dns"),
    ("\u{e050}", "control.exe", "mmsys.cpl", "Dispositivos de sonido", "Sound devices", "grabacion,recording,reproduccion,playback,mmsys,audio"),
    ("\u{e9f6}", "OptionalFeatures.exe", "", "Activar o desactivar las características de Windows", "Turn Windows features on or off", "hyper-v,wsl,net framework"),
    ("\u{ea17}", "gpedit.msc", "", "Editor de directivas de grupo", "Group Policy Editor", "gpedit,politicas,policies"),
    ("\u{e7ef}", "lusrmgr.msc", "", "Usuarios y grupos locales", "Local Users and Groups", "lusrmgr"),
    ("\u{e853}", "netplwiz.exe", "", "Cuentas de usuario avanzadas", "Advanced user accounts", "netplwiz,inicio automatico"),
    ("\u{e2c9}", "fsmgmt.msc", "", "Carpetas compartidas", "Shared folders", "fsmgmt,red"),
    ("\u{ea67}", "certmgr.msc", "", "Administrador de certificados", "Certificate Manager", "certmgr,certificates"),
    ("\u{e868}", "dxdiag.exe", "", "Diagnóstico de DirectX", "DirectX Diagnostic Tool", "dxdiag,placa de video"),
    ("\u{e32a}", "mrt.exe", "", "Eliminación de software malintencionado", "Malicious Software Removal Tool", "mrt,virus"),
    ("\u{e88e}", "winver.exe", "", "Versión de Windows", "Windows version", "winver,build"),
    ("\u{e8ef}", "shell:::{ED7BA470-8E54-465E-825C-99712043E01C}", "", "Todas las tareas de Windows", "All Windows tasks", "god mode,modo dios"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn uno(nombre: &str, otro: &'static str, palabras: &'static str) -> Ajuste {
        Ajuste {
            nombre: nombre.into(),
            otro,
            palabras,
            detalle: "",
            icono: "",
            abre: String::new(),
            args: "",
            icono_de: None,
        }
    }

    #[test]
    fn se_encuentra_en_los_dos_idiomas_y_por_parecidas() {
        let a = uno("Pantalla", "Display", "monitor,placa de video");
        assert!(a.puntaje("pant") > a.puntaje("disp"));
        assert!(a.puntaje("disp") > 900.0);
        assert_eq!(a.puntaje("moni"), PARECIDA);
        assert_eq!(a.puntaje("video"), PARECIDA);
        // Ni letras sueltas ni el medio de una palabra parecida
        assert_eq!(a.puntaje("pla nt"), 0.0);
        assert_eq!(a.puntaje("onitor"), 0.0);
        assert!(a.puntaje("") > 0.0);
    }

    #[test]
    fn las_palabras_van_normalizadas() {
        let todas = PAGINAS
            .iter()
            .map(|p| p.4)
            .chain(HERRAMIENTAS.iter().map(|h| h.5));
        for p in todas {
            assert_eq!(normal(p), p);
        }
    }

    /// Muestra lo que hay en esta PC: cargo test lista_de_esta_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn lista_de_esta_pc() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        for a in lista() {
            println!("{} | {} | {} {}", a.nombre, a.detalle, a.abre, a.args);
        }
    }
}
