# Relevamiento de Stellaria 1.2.0 (CAE-47)

Épica **CAE-46**: hacer una versión nativa en Rust + Slint que se vea casi igual a Stellaria y haga lo mismo,
gastando una fracción de su memoria.

- **Fuente:** Stellaria 1.2.0 instalada el 2026-12-09 (`%USERPROFILE%\.glzr\zebar\stellaria` y
  `%USERPROFILE%\.stellaria`) y el repo https://github.com/SMIDR76/stellaria-windows.
- **Licencia:** Stellaria es GPL-3.0. Como la seguimos de cerca, Caelestia nativa pasa a ser GPL-3.0.
  Rodrigo está de acuerdo.
- **Por qué nativa:** Stellaria sola gasta ≈ 2,3 GB de memoria privada (Zebar + 35 procesos WebView2 +
  helper .NET). La nativa de hoy gasta 57 MB (medido el 2026-12-09, ver CAE-45).

---

## 1. Cómo está armada Stellaria

| Parte | Qué es | En la nativa sería |
|---|---|---|
| 16 widgets | Una página web por pieza (HTML/CSS/JS), hospedada por Zebar en WebView2. Cada una es una ventana aparte, por monitor | Ventanas Slint (como ya hacemos con marco, barra y paneles) |
| `stellaria-helper.exe` | Programa .NET que habla con Windows y le pasa datos a las páginas por WebSocket (127.0.0.1, con token) | Directo en Rust, dentro del mismo programa: no hace falta un segundo proceso ni WebSocket |
| `stellaria-launcher.exe` | App de ajustes, instalación y reparación (Tauri) | La página de ajustes, dentro del mismo programa |
| `StellariaSwitcher.exe` | Alt+Tab propio (C#) | Ventana Slint con gancho de teclado |
| Tareas programadas | Arrancan Zebar, helper y switcher al iniciar sesión | Una sola entrada de inicio |

Los datos que Stellaria guarda (opciones, favoritos, esquema) van en el `localStorage` de cada página
(`stellaria:option:<nombre>`). En la nativa van a `caelestia-estado.toml`, como ya hacemos con la bandeja.

### Ventanas (de `zpack.json`)

| Pieza | Dónde | Tamaño | Capa | Monitores |
|---|---|---|---|---|
| barra | borde izquierdo | 48 px × alto | arriba de todo | todos |
| bordes sensibles (`edge`) | arriba, derecha y abajo | 8 px | arriba de todo | todos |
| marco | pantalla completa | — | arriba de todo (no recibe clics) | todos |
| lanzador | abajo al centro | 740 × 640 | arriba, toma el foco | principal |
| dashboard | arriba al centro | 1100 × 560 | arriba | principal |
| sesión | derecha al centro | 170 × 590 | arriba, toma el foco | principal |
| minipaneles (`popout`) | al lado de la barra | 440 × alto | arriba | principal |
| reloj de escritorio | abajo a la derecha | 720 × 230 | al fondo | todos |
| visualizador de audio | abajo a la izquierda | 48 % × 220 | al fondo | principal |
| OSD (volumen) | derecha al centro | 200 × 560 | arriba | todos |
| utilidades | esquina abajo a la derecha | 480 × 720 | arriba | principal |
| avisos (`toasts`) | abajo a la derecha | 420 × 420 | arriba | todos |
| pantalla de inactividad | pantalla completa | — | arriba | todos |
| ajustes | centro | 1060 × 780 | arriba, toma el foco | principal |
| isla dinámica | arriba al centro | 520 × 230 | arriba | principal |

---

## 2. Diseño visual (lo que hace que "se vea Stellaria")

### Medidas
- Barra **48 px**, borde del marco **10 px**, radio de las esquinas **25 px** (ajustable al píxel).
- Radio chico 12 px, píldora 1000 px.
- Hoy la nativa usa barra 52 px y radio 8 (elegido por Rodrigo para que coincida con Windows 11). Hay que
  decidir cuál queda (ver §5).

### Tipografías (vienen dentro de Stellaria, licencia OFL)
- **Google Sans Flex** para todo el texto (13 px base, `ROND` 25: letras redondeadas).
- **Rubik** para relojes y números (horas, temperatura, calculadora).
- **Material Symbols Rounded** para todos los íconos (5,3 MB; reemplaza a nuestra Nerd Font).
- CaskaydiaCove NF / Cascadia para monoespaciado.

### Colores: Material You
- Paleta completa Material 3 (primary, secondary, tertiary, error, cada uno con on- y container-,
  surface con 5 niveles de container, outline). Fondo de respaldo oscuro: `surface #141218`,
  `primary #d0bcff`.
- **Dinámico:** la paleta se calcula desde el fondo de pantalla, también con Wallpaper Engine, usando
  Material Color Utilities de Google.
- Variantes dinámicas: tonal spot (por defecto), neutral, expresivo, fidelidad, arcoíris, macedonia, etc.
  También hay un esquema inteligente y un modo monocromo para fondos en blanco y negro.
- **25 esquemas fijos** (`schemes.json`), en claro u oscuro, y modo automático.
- Opcional: aplicar el color de énfasis y el modo claro/oscuro a Windows, incluidas las barras de título.
- Opcional: teñir los íconos de las apps con el color principal (`tintIcons`, activo por defecto).
- Superficies: `surface-base` = surface (barra, marco y cajones son una sola pieza opaca);
  `surface-layer` = surface-container (grupos y tarjetas).

### Movimiento (Material 3 Expressive)
- Duraciones: 150/200/300 ms para efectos, 350/500/650 ms para lo que se mueve, 400 ms estándar.
- Curvas con rebote: `spatial` cubic-bezier(0.38, 1.21, 0.22, 1), `spatial-fast` (0.42, 1.67, 0.21, 0.9),
  `emphasized` (0.05, 0.7, 0.1, 1).
- **Cajones:** cada panel sale de un borde de la pantalla, pegado al marco. Las uniones con el marco son
  curvas cóncavas ("flares") del mismo radio, así panel y marco se ven como una sola pieza.
  - Abre con traslación de 500 ms con rebote.
  - Cierra en 350 ms acelerando.
  - El contenido aparece 60 ms después que el panel.
- Al abrir, las tarjetas entran en cascada (55 ms entre una y otra, suben 12 px).
- Botones con "state layer": +8 % de color al pasar el mouse, +14 % al apretar, y onda al hacer clic.
- Formas decorativas que giran lento (60 s por vuelta): cookie, flower, gem, sunny, etc.
- Los botones activos cambian de forma: de píldora a cuadrado redondeado.
- **Modo juego:** apaga todas las animaciones.

---

## 3. Las piezas, una por una

### 3.1 Marco
- 4 franjas y 4 esquinas con curva interna del radio configurado, color `surface-base`, opaco.
- **Nativa: ya está (CAE-14).** Falta pasarlo a los colores Material y al radio configurable.

### 3.2 Barra (48 px, columna, arriba y abajo)

Orden por defecto: logo, escritorios, tareas, ventana activa, *(espacio)*, bandeja, clima, reloj,
estado, apagado. Desde los ajustes cada parte se mueve arriba o abajo, se reordena o se oculta, y lo
mismo vale para cada ícono del grupo de estado.

| Elemento | Cómo se ve | Qué hace |
|---|---|---|
| Logo (Windows) | botón redondo de 36 px, ícono de 20 px | clic: abre el lanzador |
| Escritorios | grupo de 36 px, un punto de 8 px por escritorio; el activo es una píldora de 12 px en `primary` que se estira animada | clic: va a ese escritorio virtual de Windows; rueda: anterior o siguiente |
| Tareas | botones de 30 × 30 (radio 12) con el ícono de la app (20 px); la activa con fondo `secondary-container` y una rayita de 3 × 16 px | clic: activa la ventana; clic del medio: la cierra; pasar el mouse: minipanel de la ventana. Solo ventanas de ese monitor |
| Ventana activa | ícono + título vertical (12,5 px, peso 500) | — |
| Bandeja | ítems de 26 × 22, íconos de 17 px; muestra 4 y el resto se pliega detrás de una flecha (`trayCollapse`) | clic izquierdo, derecho y del medio, pasar el mouse |
| Clima | ícono + temperatura (Rubik 12,5 px) | clic: pestaña Tiempo del dashboard |
| Reloj | ícono de calendario + HH y MM apilados (Rubik 14,5 px peso 600), segundos opcionales | clic: abre el dashboard |
| Estado: teclado | dos letras (10,5 px peso 700) | clic: ajustes de idioma; pasar el mouse: minipanel de distribuciones |
| Estado: Bloq Mayús | ícono, solo mientras está activo | — |
| Estado: micrófono | `mic` / `mic_off` en rojo | clic: silencia; clic derecho: ajustes de sonido |
| Estado: volumen | 4 íconos según el nivel (off, mute, down, up) | clic: silencia; rueda: ±2 %; clic derecho: ajustes de sonido; pasar el mouse: minipanel de audio |
| Estado: Bluetooth | ícono | clic: ajustes de Bluetooth |
| Estado: batería | ícono + % (9,5 px) | clic: ahorro de batería; avisos al 20, 10 y 5 % y al enchufar o desenchufar |
| Estado: red | Ethernet / VPN / Wi-Fi en 5 niveles / sin red | clic: ajustes de red; pasar el mouse: minipanel de red |
| Estado: notificaciones | campana con contador (9+), en pausa con No molestar | pasar el mouse: minipanel de notificaciones |
| Apagado | botón redondo de 36 px en `error` | clic: menú de sesión |

**Nativa hoy:** logo (abre el panel de modo GlazeWM), espacios de GlazeWM, ventana activa vertical,
bandeja (CAE-21: con más funciones que la de Stellaria). Falta todo lo demás.

### 3.3 Minipaneles al pasar el mouse por la barra (`popout`, sale de la izquierda)

Aparecen al lado del ícono (opción `hoverPopouts`). El panel se adapta al tamaño del contenido con animación.

| Minipanel | Contenido |
|---|---|
| Audio | volumen con deslizador; salida y entrada predeterminadas (lista para elegir); volumen por aplicación con su ícono y botón de silencio; ajustes de sonido |
| Red | conexión actual, señal, IPv4, adaptador; tráfico de bajada y subida en vivo; ajustes de red |
| Teclado | distribuciones instaladas para elegir; nota "Win + Espacio también cambia" |
| Ventana | vista previa de la ventana (360 px); ícono y título; acoplar, maximizar, minimizar y cerrar |
| Notificaciones | historial agrupado por app, con hora relativa ("hace 5 min"); descartar una o borrar todo; No molestar |

### 3.4 Bordes sensibles (`edge`)

Franjas invisibles de 8 px que abren cosas al pasar el mouse. Cada una se puede apagar en los ajustes.

- **Centro del borde superior:** dashboard (`hoverDashboard`).
- **Centro del borde derecho:** OSD de volumen (`hoverOsd`).
- **Esquina inferior derecha:** utilidades (`hoverUtilities`).
- **Esquina superior derecha:** Vista de tareas de Windows (`hotCorner`).

No hacen nada mientras hay algo en pantalla completa.

### 3.5 Dashboard (Win+Alt+A, clic en el reloj o borde superior)

Cajón desde arriba, 4 pestañas con indicador animado y deslizamiento entre páginas.

1. **Inicio**, grilla de tarjetas:
   - tiempo actual;
   - usuario: foto, logo, "Windows" y tiempo encendido;
   - reloj grande (Rubik 37 px);
   - calendario del mes con navegación (hoy marcado con una forma);
   - recursos: anillos de CPU, RAM y disco;
   - multimedia: carátula redonda de 144 px con arco de progreso, título, álbum, artista y controles.
2. **Multimedia:**
   - carátula grande con anillo;
   - título, artista y álbum;
   - barra de progreso ondulada;
   - controles: anterior, reproducir/pausa, siguiente, aleatorio y repetir (estos dos según lo que permita Windows);
   - lista de reproductores para elegir;
   - **letra sincronizada** de LRCLIB (opcional, `lyrics`).
3. **Rendimiento:** procesador, tarjeta gráfica, memoria y almacenamiento (con selector de unidad). Uso y
   temperatura cuando hay.
4. **Tiempo** (Open-Meteo, ubicación aproximada por ipinfo.io, opcional):
   - ciudad, amanecer y atardecer;
   - temperatura y estado;
   - humedad, sensación térmica y viento;
   - pronóstico de 7 días.

### 3.6 Lanzador (Win, Alt+Espacio o el logo)

Cajón desde abajo, 640 px de ancho:
- arriba un saludo ("Buenos días");
- botones de modo;
- resultados (380 px de alto);
- buscador en píldora de 52 px abajo.

**Modos y prefijos:**

| Escribir | Modo |
|---|---|
| (nada) | Aplicaciones: búsqueda; la estrella o Ctrl+F fija una app arriba; el ojo tachado o Ctrl+H la oculta |
| `>` | Acciones: tema, sesión y herramientas |
| `>fond` (Alt+E) | Fondos de pantalla: tira de miniaturas de la carpeta elegida; al aplicar uno, el tema toma sus colores |
| `>schéma` | Esquemas de colores fijos |
| `>variante` | Variantes dinámicas |
| `>clip` (Win+Alt+V) | Historial del portapapeles de Windows; Intro pega |
| `:` (Win+Alt+.) | Emojis con búsqueda en el idioma del usuario; Intro copia |
| `2+2` | Calculadora; Intro copia el resultado |
| `>raccourcis` | Chuleta de atajos |

### 3.7 Utilidades (Win+Alt+U o esquina inferior derecha)

Cajón de esquina, 400 px, tarjetas en cascada:
- **Encabezado:** fecha y chips de estado: suspensión permitida o bloqueada, temporizador en marcha.
- **Atajos:** botones de 52 px que cambian de forma al activarse.
  - Wi-Fi, Bluetooth y modo juego.
  - Captura de una zona (Win+Mayús+S).
  - Grabar la pantalla con la Xbox Game Bar.
- **Mantener despierto:** interruptor que impide la suspensión.
- **Pomodoro:** 25 minutos de concentración y pausas, con barra de progreso y botones.
- **Captura de pantalla:** botones de acción.

### 3.8 Menú de sesión (Win+Alt+P o el botón de apagado)

Cajón desde la derecha con 5 botones de 84 × 84 px (radio 25):
- Bloquear.
- Suspender.
- Cerrar sesión.
- Reiniciar (rojo).
- Apagar (rojo).

Se maneja con el teclado. Al tener foco, el botón cambia a una forma con degradado.

### 3.9 OSD (al cambiar el volumen o desde el borde derecho)

Cajón desde la derecha con deslizadores verticales de 34 × 180 px (radio 17): volumen, micrófono y
brillo (por monitor). El volumen silenciado se pinta en `error`. Opción "Volumen en cada cambio".

### 3.10 Isla dinámica (arriba al centro)

Cajón de 380 px que aparece con la canción actual (carátula de 64 px, título, artista y controles; el
botón principal mide 46 px en `primary`) y con cada notificación. No molestar la oculta, pero las
notificaciones siguen guardándose en el historial.

### 3.11 Avisos (`toasts`, abajo a la derecha)

Píldoras de radio 28:
- ícono de 40 px en `primary-container`, o en `error-container` si es una advertencia;
- título y mensaje.

Confirman acciones: "Fondo de pantalla aplicado", cambio de salida de audio, Bloq Mayús, batería.

### 3.12 Reloj de escritorio (sobre el fondo, abajo a la derecha)

HH:MM en Rubik 104 px peso 700, una barra vertical de 4 px en `primary` y la fecha: mes (21 px,
espaciado 4), día (40 px) y día de la semana (18 px). Opción `desktopClock`.

### 3.13 Visualizador de audio (sobre el fondo)

Barras que se mueven con la música, detrás de las ventanas. Apagado por defecto; si está apagado no
captura nada.

### 3.14 Pantalla de inactividad

Después de N minutos sin actividad (por defecto 10) muestra el fondo desenfocado con:
- foto del usuario, hora grande, fecha y saludo;
- tarjetas de tiempo, multimedia y sistema.

Nunca aparece durante un video, música o juego en pantalla completa. No reemplaza al bloqueo de Windows.

### 3.15 Ajustes (Win+Alt+S)

Ventana de 1060 × 780 con un riel a la izquierda y 7 páginas:

1. **Bienvenida:** cuatro pasos para el primer uso.
2. **Apariencia:**
   - modo claro, oscuro o automático;
   - esquema o variante;
   - adaptar los colores de Windows y las barras de título;
   - teñir los íconos;
   - desactivar las animaciones;
   - idioma (12 idiomas).
3. **Fondo de pantalla:** carpeta de fondos, fondo al azar, paleta monocroma.
4. **Escritorio:**
   - isla dinámica y reloj de escritorio;
   - esquina activa;
   - pantalla de inactividad y su demora;
   - visualizador;
   - grosor del borde y radio de las esquinas.
5. **Paneles:**
   - qué se abre al pasar el mouse;
   - la barra con vista previa en vivo: mover, reordenar y ocultar;
   - ocultar la barra de tareas de Windows;
   - avisos;
   - No molestar.
6. **Atajos:** la chuleta.
7. **Acerca de:** versión, créditos y licencia.

### 3.16 Alt+Tab propio

Selector de ventanas que reemplaza al de Windows. Supr cierra la ventana elegida.

### 3.17 Comportamientos generales
- **Oculta la barra de tareas de Windows** (`hideTaskbar`): la barra de Stellaria pasa a listar las
  ventanas. Si algo falla, devuelve la barra de Windows (también hay un acceso directo "Restaurar la
  barra de tareas").
- **Pantalla completa:** todas las piezas se esconden.
- **Modo juego:** sin animaciones.
- **No molestar:** silencia la isla y los avisos.
- Varios monitores: barra, marco, bordes, OSD, avisos y reloj en todos; los cajones grandes solo en el
  principal.

### 3.18 Atajos globales

| Atajo | Abre |
|---|---|
| Win (solo) | Lanzador |
| Alt+Espacio | Lanzador |
| Alt+E | Fondos de pantalla |
| Win+Alt+A | Dashboard |
| Win+Alt+U | Utilidades |
| Win+Alt+V | Portapapeles |
| Win+Alt+. | Emojis |
| Win+Alt+P | Menú de sesión |
| Win+Alt+S | Ajustes |
| Win+Alt+K | Chuleta de atajos |

---

## 4. Qué tiene que hacer la nativa directo con Windows (lo que hoy hace el helper)

Los pedidos que las páginas le hacen al helper. Cada uno es una función de Windows que la nativa tiene
que llamar directamente.

| Grupo | Pedidos | API de Windows probable |
|---|---|---|
| Ventanas y tareas | `tasks` (estado), `tasks.activate`, `tasks.close`, `window.act` (acoplar/max/min), `window.preview`, `focus` | EnumWindows, SetForegroundWindow, WM_CLOSE, DWM thumbnails |
| Escritorios virtuales | `desktops` (estado), `desktops.switch` | IVirtualDesktopManager (interfaz no documentada para cambiar) |
| Apps | `apps.list`, `apps.launch`, `icons` | Menú Inicio (accesos directos) y apps de la Store (AppsFolder) |
| Audio | `audio.sessions`, `audio.setDefault`, volumen y silencio | Core Audio (IAudioEndpointVolume, IAudioSessionManager2, IPolicyConfig) |
| Multimedia | `media.control`, `media.artwork` | Windows.Media.Control (GlobalSystemMediaTransportControlsSessionManager) |
| Brillo | `display.brightness`, `display.setBrightness` | DDC/CI (dxva2) y WMI para pantallas internas |
| Radios | `radios.list`, `radios.set` | Windows.Devices.Radios (Wi-Fi, Bluetooth) |
| Teclado | `keyboard` (estado), `keyboard.setLayout` | GetKeyboardLayoutList, ActivateKeyboardLayout |
| Notificaciones | `notifications` (estado) | UserNotificationListener (necesita permiso del usuario) |
| Portapapeles | `clipboard.history`, `clipboard.paste`, `input.paste` | Windows.ApplicationModel.DataTransfer.Clipboard |
| Sistema | `system.info`, `system.gpu` | sysinfo, DXGI, PDH |
| Energía y sesión | `power.run`, `power.keepAwake` | LockWorkStation, SetSuspendState, ExitWindowsEx, SetThreadExecutionState |
| Fondos y tema | `wallpapers.list`, `wallpapers.apply`, `theme.publish`, `windows.setColors`, `windows.restoreColors` | SystemParametersInfo, registro (Personalize, DWM accent) |
| Capturas | `capture.region`, `capture.record` | Lanzar Win+Mayús+S y Game Bar |
| Shell | `shell.taskView`, `shell.openSettings`, `folders.open` | `ms-settings:` y Vista de tareas |
| Atajos | `hotkeys.escape` y los atajos globales | RegisterHotKey o gancho de teclado (en su propio hilo, regla de CAE-8) |
| Visualizador | `visualiser.listen` | WASAPI loopback + FFT |
| Inactividad y pantalla completa | `idle`, `gameMode` | GetLastInputInfo, SHQueryUserNotificationState |
| Bandeja | proveedor systray de Zebar | **ya resuelto en la nativa** (systray-util, CAE-21) |

Servicios de internet, todos opcionales:
- Open-Meteo para el tiempo;
- ipinfo.io para la ubicación aproximada;
- LRCLIB para las letras.

---

## 5. Decisiones de Rodrigo (2026-12-09)

1. **GlazeWM pasa a ser opcional.** La barra usa los escritorios virtuales de Windows, como Stellaria.
   Si GlazeWM está abierto, los escritorios y el panel de modo (mosaico o flotantes) siguen andando con él.
2. **Barra de 48 px y radio 8** (el de las ventanas de Windows 11). El radio queda configurable, como en
   Stellaria.
3. **Interfaz en inglés.** Todos los textos de la nativa van en inglés.
4. **No se deja nada afuera:** se hacen todas las piezas, incluidos el visualizador, la pantalla de
   inactividad, las letras, el Alt+Tab propio y la bienvenida.

---

## 6. Historias de CAE-46 (en este orden, creadas el 2026-12-09)

Ordenadas para que cada una se apoye en la anterior y algo visible aparezca pronto:

| Clave | Historia | Contenido | Reemplaza o absorbe |
|---|---|---|---|
| CAE-48 | Licencia GPL y tipografías | LICENSE GPL-3.0; Google Sans Flex, Rubik y Material Symbols dentro del programa | — |
| CAE-49 | Tema Material You | Paleta M3 desde el fondo (Material Color Utilities en Rust), 25 esquemas, variantes, claro/oscuro; todas las ventanas toman esos colores | épica CAE-2 (paleta) |
| CAE-50 | Marco y barra a la medida de Stellaria | 48 px, radio 8 configurable, grupos de 36 px, orden y secciones; el tema aplicado | — |
| CAE-51 | Cajones animados | La pieza común de todos los paneles: sale del borde con flares y rebote | — |
| CAE-52 | Barra: escritorios y tareas | Escritorios virtuales de Windows (GlazeWM opcional), lista de ventanas del monitor, clic del medio cierra | parte de CAE-19 |
| CAE-53 | Barra: reloj, estado y apagado | Reloj, teclado, Bloq Mayús, micrófono, volumen (rueda/clic), red, Bluetooth, batería | CAE-22, CAE-23 |
| CAE-54 | Minipaneles de la barra | Audio (con volumen por app), red, teclado, ventana (vista previa y acciones) | — |
| CAE-55 | Notificaciones | Historial, contador, No molestar, isla dinámica y avisos | — |
| CAE-56 | Menú de sesión y OSD | 5 botones de sesión; deslizadores de volumen, micrófono y brillo; bordes sensibles | — |
| CAE-57 | Dashboard | 4 pestañas: inicio, multimedia, rendimiento, tiempo | épica CAE-6 |
| CAE-58 | Lanzador | Apps con favoritos y ocultas, acciones, fondos, esquemas, emojis, portapapeles, calculadora | épica CAE-4 |
| CAE-59 | Utilidades | Wi-Fi, Bluetooth, modo juego, capturas, mantener despierto, pomodoro | — |
| CAE-60 | Ajustes y atajos | Las 7 páginas (con la bienvenida) y los atajos globales | — |
| CAE-61 | Ocultar la barra de Windows y pantalla completa | `hideTaskbar` con recuperación segura; esconderse en pantalla completa; modo juego | CAE-24 |
| CAE-62 | Escritorio | Reloj de escritorio, pantalla de inactividad, visualizador | — |
| CAE-63 | Alt+Tab propio | Selector de ventanas con vista previa; Supr cierra la elegida | — |

Las épicas viejas CAE-2 a CAE-8 y las historias sueltas hay que revisarlas cuando se aprueben estas, para
cerrar o mover lo que quede repetido:
- CAE-22, CAE-23 y CAE-24 quedan absorbidas por CAE-53, CAE-54, CAE-56 y CAE-61 (comentado en cada una).
- CAE-13 ("Absorber el ayudante") pasa a ser la tabla de §4: cada pieza trae lo suyo de Windows.
- CAE-12 ("Meta de recursos") sigue valiendo, con el objetivo de CAE-46: menos de 150 MB.
- CAE-43 sigue igual.
