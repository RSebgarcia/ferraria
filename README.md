# Ferraria

A desktop for Windows 11: a bar, a launcher and panels that take their colors from your wallpaper. One native program,
written in Rust with [Slint](https://slint.dev), in English and Spanish.

![A desktop with Ferraria](sitio/img/escritorio.webp)

**[See what it does](https://rsebgarcia.github.io/ferraria/)** ·
**[Download](https://github.com/RSebgarcia/ferraria/releases/latest)** ·
[Changelog](https://rsebgarcia.github.io/ferraria/changelog.html) ·
[What it touches on your PC](https://rsebgarcia.github.io/ferraria/what-it-touches.html) ·
[Privacy](https://rsebgarcia.github.io/ferraria/privacy.html)

## Not a product

Ferraria is a homemade answer to a technical whim. Nobody is selling it. It is public to honor the people who made the
tools it grew from.

It may not be for you, and that is fine. Don't like Ferraria? Build your own. I can't wait to see it <3

## Install

Download `Ferraria-Setup.exe` from [Releases](https://github.com/RSebgarcia/ferraria/releases/latest). It needs Windows 11,
64-bit, and no administrator rights. The installer is not signed, so Windows warns you the first time: choose More info and
then Run anyway.

After that it updates itself. If a new version does not start, the previous one comes back.

## Claude and your agenda

Ferraria includes an optional connector (an MCP server) that lets Claude read and change its agenda when you ask.
[What it can do and how to connect it](https://rsebgarcia.github.io/ferraria/claude.html).

## Build it

You need [Rust](https://rustup.rs) and the Microsoft C++ build tools.

```powershell
git clone https://github.com/RSebgarcia/ferraria
cd ferraria
cargo run --release
```

The interface lives in `ui/*.slint`. With `.\scripts\editar.ps1` you change a color or a text, save, and see it without
building again. The code comments and the notes in [docs/desarrollo.md](docs/desarrollo.md) are in Spanish.

The mail and the calendar need Ferraria's registration with Google, which is not in this repository. If you build it
yourself, use your own.

## License and credits

Ferraria is free software under the [GPL-3.0](LICENSE). The name comes from *ferrum*, iron: the oxide that Rust is named
after.

It follows the design of [Stellaria](https://github.com/SMIDR76/stellaria-windows) (GPL-3.0), by SMIDR76, which brought
[Caelestia](https://github.com/caelestia-dots/shell) (GPL-3.0) from Linux to Windows. Ferraria is a separate project: they
do not make it or answer for it.

It also uses:

- [systray-util](https://github.com/glzr-io/systray-util) by glzr (MIT) for the system tray, with a fix of our own in
  `vendor/systray-util`.
- Google Sans Flex, © 2015 Google LLC, and Rubik, © 2015 The Rubik Project Authors. Both under the SIL Open Font License
  1.1 (`ui/fuentes/OFL.txt`), as fixed instances of the variable fonts that Stellaria includes.
- Material Symbols Rounded, © Google LLC, Apache License 2.0 (`ui/fuentes/LICENSE-Apache-2.0.txt`).
- Lyrics from [LRCLIB](https://lrclib.net) and weather from [Open-Meteo](https://open-meteo.com).
- Lightning from [NOAA's GOES-19 satellite](https://registry.opendata.aws/noaa-goes/).
- In Argentina, weather alerts from the [Servicio Meteorológico Nacional](https://www.smn.gob.ar) and river levels from
  [Prefectura Naval Argentina](https://contenidosweb.prefecturanaval.gob.ar/alturas/).
