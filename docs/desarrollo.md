# Notas de desarrollo

Lo que hace falta para trabajar en Ferraria. Las reglas del repo están en `AGENTS.md`; lo que ve quien llega de afuera, en
`README.md` y en la página (`sitio/`).

Ferraria reemplaza a la versión web propia (Zebar + ayudante en C#, en `%USERPROFILE%\.glzr\zebar\caelestia`). Hasta CAE-64
se llamó "Caelestia".

- **Backlog:** proyecto CAE en https://in-sait.atlassian.net/jira/software/projects/CAE/boards/3
  (una historia = una rama).
- **La interfaz** vive en `ui/*.slint`: se edita como HTML/CSS y se recarga sin recompilar (CAE-10).
- **Ajustes:** Win+Alt+S abre la ventana (CAE-60). Lo que se elige ahí queda en `ferraria-estado.toml` y vale
  más que `ferraria.toml`, que trae los valores de fábrica y lo avanzado (nombres de los espacios, rutas de GlazeWM).

## Instalar y actualizar (CAE-131)

El instalador, `Ferraria-Setup.exe`, está en [Releases](https://github.com/RSebgarcia/ferraria/releases/latest). Va en la
carpeta del usuario, sin permisos de administrador. No está firmado: la primera vez Windows avisa, y se sigue por
"Más información", "Ejecutar de todas formas".

Si ya había una Ferraria compilada abierta desde otra carpeta, ofrece pasar sus ajustes, notas y pendientes.

Cada unas horas Ferraria mira si hay una versión nueva, la baja y comprueba su huella. Empieza a usarse la próxima vez
que se abre (o desde Win+Alt+S, About). Los ajustes no se tocan, y si la nueva no arranca vuelve la anterior.

**Aeri con la cara de Ferraria (CAE-138):** Ferraria escribe en la carpeta de datos de Aeri un tema (`aeri/tema.json`) y un
`theme.conf` con sus colores, que Aeri sigue en vivo. Se elige una vez en Aeri: Settings, Themes, tema Ferraria, Accent color
"From file" y, para la transparencia, Window material "Acrylic". Un `theme.conf` escrito por la persona no se toca.

**Extras (CAE-137):** desde Win+Alt+S, Extras (y en la bienvenida) se instalan GlazeWM, ShareX, Aeri, Spotifast y ZapFast. Son
opcionales. Cada uno se baja de la última versión del GitHub de sus autores y se comprueba su huella antes de abrir su
instalador. La lista está en `src/extras.rs`.

Para publicar una versión: subir el número en `Cargo.toml` (en una historia, con merge a `main`) y correr
`.\scripts\publicar.ps1`. GitHub compila, arma el instalador y lo publica.

## Editar la interfaz en vivo (CAE-10)

```powershell
.\scripts\editar.ps1
```

Abre Ferraria leyendo `ui\*.slint`. Cambiás un color, una medida o un texto, guardás, y se ve en
menos de un segundo, sin recompilar.

## Correr

```powershell
cargo run
```

## La página

`sitio/` se publica sola cuando cambia en `main`. Si Ferraria empieza a tocar algo nuevo de Windows o a hablar con otro
servicio, en la misma historia se actualizan `what-it-touches.html` y `privacy.html`.
