# Caelestia (nativo)

Escritorio estilo caelestia para Windows 11, como un solo programa nativo en Rust + Slint.
Reemplaza a la versión web (Zebar + ayudante en C#, en `%USERPROFILE%\.glzr\zebar\caelestia`).

- **Backlog:** proyecto CAE en https://in-sait.atlassian.net/jira/software/projects/CAE/boards/3
  (una historia = una rama).
- **La interfaz** vive en `ui/*.slint`: se edita como HTML/CSS y se recarga sin recompilar (CAE-10).
- **Colores y medidas** van en `caelestia.toml` (CAE-11).

## Editar la interfaz en vivo (CAE-10)

```powershell
.\scripts\editar.ps1
```

Abre Caelestia leyendo `ui\*.slint`. Cambiás un color, una medida o un texto, guardás, y se ve en
menos de un segundo, sin recompilar. Ese modo usa ~40 MB; la versión normal (`cargo run --release`)
queda compilada y usa ~17 MB.

## Correr

```powershell
cargo run
```

## Meta (CAE-12)

Menos de 100 MB de RAM en total (la versión web usa ~1,5 GB), arranque en menos de 2 s.