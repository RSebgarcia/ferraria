# Ferraria

Escritorio para Windows 11 al estilo de [Stellaria](https://github.com/SMIDR76/stellaria-windows), hecho
como un solo programa nativo en Rust + Slint, para gastar una fracción de su memoria. El nombre viene de
*ferrum*, hierro: el óxido del que sale Rust.

**Ferraria no es Stellaria ni caelestia-dots**: es un proyecto aparte que sigue su diseño, con el crédito
a sus autores (ver "Licencia y créditos"). Hasta CAE-64 se llamó "Caelestia".

Reemplaza a la versión web propia (Zebar + ayudante en C#, en `%USERPROFILE%\.glzr\zebar\caelestia`).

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
menos de un segundo, sin recompilar. Ese modo usa ~40 MB; la versión normal (`cargo run --release`)
queda compilada y usa ~17 MB.

## En otra PC (CAE-85, CAE-90)

`docs/otra-pc.md`: instalar, actualizar con `.\scripts\actualizar.ps1`, guardar cambios chicos propios con
`.\scripts\guardar.ps1` y volver atrás. Está escrito para el agente de AI de esa PC.

Esos cambios quedan en la rama `CAE-90-casa`. Desde la PC de Rodrigo, `.\scripts\casa.ps1` los lista y
`.\scripts\casa.ps1 -Traer <cambio>` trae los elegidos a la rama de la historia en curso.

## Correr

```powershell
cargo run
```

## Meta (CAE-12)

Menos de 100 MB de RAM en total (la versión web usa ~1,5 GB), arranque en menos de 2 s.
## Licencia y créditos (CAE-48)

Ferraria es software libre bajo la **GPL-3.0** (archivo `LICENSE`).

- **Diseño:** sigue de cerca a [Stellaria](https://github.com/SMIDR76/stellaria-windows) (GPL-3.0), que a
  su vez viene de [caelestia-dots](https://github.com/caelestia-dots/shell) (GPL-3.0).
- **Bandeja del sistema:** [systray-util](https://github.com/glzr-io/systray-util) de glzr (MIT),
  con un arreglo propio en `vendor/systray-util` (CAE-68).
- **Tipografías**, incluidas en `ui/fuentes/` como instancias fijas de las fuentes variables que trae
  Stellaria (generadas con fontTools):
  - Google Sans Flex, © 2015 Google LLC, SIL Open Font License 1.1 (`ui/fuentes/OFL.txt`).
  - Rubik, © 2015 The Rubik Project Authors, SIL Open Font License 1.1 (`ui/fuentes/OFL.txt`).
  - Material Symbols Rounded, © Google LLC, Apache License 2.0 (`ui/fuentes/LICENSE-Apache-2.0.txt`).
