# Reglas del repo Ferraria

Ferraria es la versión nativa (Rust + Slint) de un escritorio al estilo de Stellaria para Windows 11.
Hasta CAE-64 se llamó "Caelestia"; el proyecto de Jira sigue siendo CAE.

Lo lee toda sesión (Claude, Codex o quien sea) antes de tocar algo. `CLAUDE.md` apunta acá.

## Cómo se trabaja

1. **Una historia de Jira = una rama.** El backlog es el proyecto CAE en
   https://in-sait.atlassian.net/jira/software/projects/CAE/boards/3. Para arrancar:
   `.\scripts\nueva-historia.ps1 CAE-<n> <nombre-corto>` (crea la rama `CAE-<n>-<nombre>` y prende los candados).
   **La única excepción es la otra PC de la casa** (CAE-90): no usa Jira, trabaja siempre en la rama
   `CAE-90-casa` con `.\scripts\guardar.ps1` y sigue `docs/otra-pc.md`. Esa rama nunca se mergea entera en
   `main`: Rodrigo elige qué cambios pasan y se traen de a uno con `.\scripts\casa.ps1`, en una rama de historia.
2. **Nadie commitea en `main`.** `main` sólo recibe ramas terminadas, con merge.
3. **Cada commit empieza con su clave:** `CAE-12 Mide la RAM al arrancar`.
4. **Antes de cada commit** tiene que pasar `cargo fmt --check` y `cargo clippy -- -D warnings`
   (lo hace el candado solo).
5. **Una historia está lista** cuando se cumple su "Lista cuando:" de Jira, comprobado en pantalla, no sólo compilado.
6. Lo que aparece y no es de la historia en curso se carga en Jira (proyecto CAE) en el momento, no se arregla de paso.
7. **Después de cada push** (a `main` o a la rama que sea) se borra lo compilado con `.\scripts\limpiar.ps1`, y los
   temporales que se hayan generado. Cargo no borra nada solo y llegó a ocupar 74 GB (CAE-148).

## Lo que no se toca

- **La versión web** (`%USERPROFILE%\.glzr\zebar\caelestia`) es la que usa Rodrigo todos los días. No se
  modifica desde este repo; se reemplaza recién cuando la nativa hace todo lo de las épicas CAE-2 a CAE-8.
- **Lo aprendido con la versión web vale acá también** (ver las historias de CAE-8):
  - el gancho de teclado corre en su propio hilo y no hace nada lento;
  - nunca `AttachThreadInput` a una ventana colgada;
  - Wallpaper Engine se arranca solo por su servicio, nunca se lo lanza de nuevo;
  - reservar el borde de la pantalla (appbar) antes de mostrar las ventanas.

## Candados

- **Git** (`.githooks/`, se prenden con `git config core.hooksPath .githooks`, lo hace el script):
  bloquea commits en `main`, commits sin clave CAE, código sin formato o con avisos de clippy.
- **Claude Code** (`.claude/settings.json`, valen en una sesión que arranca en esta carpeta):
  prohíbe `push --force`, `--no-verify` y apagar los hooks.
- **Si un candado frena algo, no se esquiva: se le avisa a Rodrigo.** Saltear un candado es decisión suya,
  nunca de una sesión.
