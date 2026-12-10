# Ferraria en otra PC: instalar y actualizar (CAE-85)

Esto es para el agente de AI (Claude u otro) de una PC que **usa** Ferraria pero no lo desarrolla, por
ejemplo la de la esposa de Rodrigo: Windows 11, la misma build que la de Rodrigo y menos recursos. El
trabajo del agente es instalarlo, compilar las actualizaciones cuando se lo pidan y volver atrás si algo
anda mal. **No programa ni cambia el código.**

## Lo que no se hace en esta PC

- **No se cambia el código ni se commitea ni se pushea.** Si algo falla o falta, se le cuenta a Rodrigo
  qué se vio y cómo reproducirlo. Él lo carga en Jira (proyecto CAE) y lo arregla en su PC.
- **No se toca `ferraria-estado.toml`.** Ahí quedan los ajustes que ella elige con Win+Alt+S; git no lo
  sigue, así que actualizar no los pisa.
- **No se borra `%LOCALAPPDATA%\Ferraria\archivos`.** Es el índice del buscador de archivos (CAE-81). Si se
  borra, se rehace solo, pero tarda.
- **No se cierra Ferraria a mitad de algo que ella esté haciendo:** primero se le pregunta.

## Instalar (una sola vez)

Pedile el OK a ella antes de instalar programas. Son tres, desde PowerShell:

```powershell
winget install --id Git.Git -e
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

El tercero es el compilador de C++ de Microsoft, que Rust necesita en Windows; tarda un rato. Después,
abrí una terminal nueva para que tome las rutas y dejá Rust al día con `rustup update stable`.

**El código** está en GitHub, en `RSebgarcia/ferraria`, que es privado. Para clonarlo, Rodrigo tiene que
sumar como colaboradora a la cuenta de GitHub de ella. La primera vez que git pida iniciar sesión se abre el
navegador: eso lo hace ella, no el agente.

```powershell
git clone https://github.com/RSebgarcia/ferraria.git C:\Ferraria
cd C:\Ferraria
.\scripts\actualizar.ps1 -SinTraer
```

La primera compilación tarda bastante: en una PC con pocos recursos, unos 15 minutos o más. Cuando
termina, Ferraria se abre solo.

**El programa queda en `target\release\ferraria.exe`.** Tiene que correr desde adentro de la carpeta del
repo, porque busca su `ferraria.toml` en las carpetas de arriba.

### Que arranque con Windows

Todavía no lo hace solo (CAE-39). Si ella lo quiere, un acceso directo en la carpeta de Inicio:

```powershell
$s = (New-Object -ComObject WScript.Shell).CreateShortcut("$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup\Ferraria.lnk")
$s.TargetPath = 'C:\Ferraria\target\release\ferraria.exe'
$s.WorkingDirectory = 'C:\Ferraria'
$s.Save()
```

### GlazeWM

Ferraria puede abrir [GlazeWM](https://github.com/glzr-io/glazewm), que acomoda las ventanas solo, con su
propia configuración. **No hace falta.** Sin GlazeWM, Ferraria usa los escritorios de Windows. Si no está
instalado, apagá la opción "GlazeWM" en los ajustes (Win+Alt+S).

## Actualizar (cuando ella lo pida)

```powershell
cd C:\Ferraria
.\scripts\actualizar.ps1
```

El script hace esto:
1. Trae `main` de GitHub. Si hay cambios locales, se frena, porque en esta PC no tendría que haberlos.
2. Compila aparte, en `target\nuevo`. Mientras tanto, Ferraria sigue andando.
3. Cierra Ferraria, guarda la versión de antes como `ferraria.anterior.exe`, pone la nueva y la abre.
4. Si la nueva no arranca en 10 segundos, vuelve a abrir la anterior y avisa.

Ferraria queda cerrado unos 10 segundos: avisale a ella antes.

**Para volver a la versión anterior**, si la nueva anda mal:

```powershell
.\scripts\actualizar.ps1 -Volver
```

## Si algo sale mal

- **Desapareció la barra de Windows y Ferraria no está:** en el menú Inicio está el acceso directo "Ferraria -
  Restore the taskbar". Igual, al cerrarse Ferraria, la barra vuelve sola enseguida.
- **No compila:** casi siempre falta algo de la instalación (el compilador de C++) o Rust quedó viejo
  (`rustup update stable`). Si no es eso, pasale a Rodrigo el error completo.
- **Ferraria hace algo raro:** contale a Rodrigo qué se vio, dónde y cómo repetirlo. No lo arregles acá.

## En una PC con menos recursos

- **La memoria:** unos 60 MB, con todo andando.
- **El buscador de archivos** (escribir parte de un nombre en el lanzador, con Win) recorre los discos una
  vez al día con prioridad baja. La primera vez, un disco mecánico grande tarda varios minutos y el lanzador
  muestra "Indexing…". Mientras tanto, la PC anda normal.
- **Si las animaciones van a los saltos**, se apagan en los ajustes (Win+Alt+S, "Animations").
