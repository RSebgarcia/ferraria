# Ferraria en otra PC: instalar, actualizar y hacer cambios chicos (CAE-85, CAE-90)

Esto es para el agente de AI (Claude u otro) de la otra PC de la casa: Windows 11, la misma build que
la de Rodrigo y menos recursos. El trabajo del agente es instalar Ferraria, compilar las actualizaciones
cuando se lo pidan, hacer los cambios chicos que ella quiera para su PC y volver atrás si algo anda mal.

**En esta PC no se usa Jira.** Donde `AGENTS.md` pide una historia y una rama por historia, acá vale esta guía:
todo va a una sola rama, `CAE-90-casa`, y la maneja el script. El resto de `AGENTS.md` vale igual.

## Lo que no se hace en esta PC

- **Nada se sube a `main`.** Los cambios de esta PC van a su rama, con `guardar.ps1`. Rodrigo elige cuáles
  pasan a `main` y los trae él.
- **No se tocan los candados** (`.githooks`, `.claude/settings.json`) ni se los saltea. Si uno frena algo,
  se le avisa a Rodrigo.
- **Nada grande.** Un cambio que toca muchas partes o cómo arranca Ferraria se le cuenta a Rodrigo antes.
- **No se toca `ferraria-estado.toml`.** Ahí quedan los ajustes que ella elige con Win+Alt+S; git no lo
  sigue, así que actualizar no los pisa.
- **No se borra `%LOCALAPPDATA%\Ferraria\archivos`.** Es el índice del buscador de archivos (CAE-81). Si se
  borra, se rehace solo, pero tarda.
- **No se cierra Ferraria a mitad de algo que ella esté haciendo:** primero se le pregunta.

## Si PowerShell no deja correr los scripts

Si sale "la ejecución de scripts está deshabilitada en este sistema", se corren así, que vale sólo para esa
vez y no cambia nada de Windows:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\actualizar.ps1
```

## Instalar (una sola vez)

Pedile el OK a ella antes de instalar programas. Son tres, desde PowerShell:

```powershell
winget install --id Git.Git -e
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

El tercero es el compilador de C++ de Microsoft, que Rust necesita en Windows; tarda un rato. Después,
abrí una terminal nueva para que tome las rutas y dejá Rust al día con `rustup update stable`.

**El código** está en GitHub, en `RSebgarcia/ferraria`, que es público. Para **subir** cambios, Rodrigo tiene que
sumar como colaboradora a la cuenta de GitHub de ella, con permiso de escritura. La primera vez que git pida iniciar sesión se abre el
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

## Con el instalador (CAE-131)

Desde la 0.2.0 hay un instalador en https://github.com/RSebgarcia/ferraria/releases/latest: pasa los ajustes de esta
Ferraria, la saca del inicio de Windows y desde ahí se actualiza sola. **Una vez instalada, `actualizar.ps1` ya no hace
falta**, y lo que sigue vale sólo si se vuelve a compilar desde la carpeta para probar un cambio propio.

## Actualizar (cuando ella lo pida)

```powershell
cd C:\Ferraria
.\scripts\actualizar.ps1
```

El script hace esto:
1. Trae lo nuevo de `main`. Si esta PC tiene cambios propios, lo suma a su rama y quedan las dos cosas. Si hay
   algo sin guardar, se frena: primero se guarda (ver abajo).
2. Compila aparte, en `target\nuevo`. Mientras tanto, Ferraria sigue andando.
3. Cierra Ferraria, guarda la versión de antes como `ferraria.anterior.exe`, pone la nueva y la abre.
4. Si la nueva no arranca en 10 segundos, vuelve a abrir la anterior y avisa.

Ferraria queda cerrado unos 10 segundos: avisale a ella antes.

**Para volver a la versión anterior**, si la nueva anda mal:

```powershell
.\scripts\actualizar.ps1 -Volver
```

## Hacer un cambio para esta PC

1. **Antes de empezar**, actualizá, así se trabaja sobre lo último.
2. **Hacé el cambio, de a uno.** Los colores, las medidas y los textos están en `ui\*.slint`;
   `.\scripts\editar.ps1` los muestra mientras se editan, sin recompilar.
3. **Probalo:** `.\scripts\actualizar.ps1 -SinTraer` lo compila y lo abre. Que ella lo vea y diga si le gusta.
   Si no, `-Volver` deja la versión de antes.
4. **Guardalo**, con una frase que diga qué hace:

```powershell
.\scripts\guardar.ps1 "Agranda el reloj del escritorio"
```

Eso lo guarda en `CAE-90-casa` y lo sube a GitHub. La clave `CAE-90` la pone el script. La primera vez crea
la rama.

**Un cambio = un guardado.** Si se juntan dos en uno, Rodrigo no puede llevarse uno sin el otro.

Si git dice que no sabe quién sos, se le pregunta a ella qué nombre y mail quiere que figuren, y se cargan en
esta carpeta con `git config user.name "..."` y `git config user.email "..."`.

### Si algo choca

Si al actualizar dice que lo nuevo choca con un cambio de esta PC, el script ya dejó todo como estaba. Para
resolverlo: `git merge origin/main`, arreglar los archivos marcados para que queden las dos cosas, `git add` de
esos archivos y `git commit --no-edit`. Después, `.\scripts\actualizar.ps1 -SinTraer` para probarlo. Si no está
claro cuál tiene que quedar, `git merge --abort` y se le pregunta a ella o a Rodrigo. Nunca se descarta el
cambio de ella sin decírselo.

## Las notitas entre las dos PC (CAE-97)

Las dos Ferraria se hablan directo por la red de la casa, sin servidor ni cuentas, y todo va cifrado. Se
emparejan una sola vez:

1. En la PC de Rodrigo: Win+Alt+S, "Panels", "Notes between two PCs", **Show a code**. Windows pide permiso de
   administrador para dejar entrar a la otra PC por el firewall (sólo a Ferraria y sólo desde la red de la casa).
   Eso lo acepta la persona, nunca el agente.
2. En esta PC, en el mismo lugar, se escribe ese código y se toca **Save**.

- **Las notitas están en el tablero** (clic en el reloj de la barra), en la tarjeta de usuario. Si la otra PC está
  apagada, la notita espera y sale sola cuando se prende.
- **En una reunión o libre (CAE-99).** Cada PC ve en la barra y en la tarjeta si la otra persona está reunida.
  Cambia solo cuando algún programa abre o cierra el micrófono, y a mano con un clic en el dibujito sobre la foto.
  Sólo viaja "reunida" o "libre": ni el programa ni con quién.
- **La foto (CAE-110).** Cada persona ve la de la otra. Es la de la cuenta de Windows, o la que se elija en los
  ajustes, en el mismo lugar donde se emparejan ("Your picture").
- **"Are you there?" (CAE-110).** El telefonito de la tarjeta y de la charla hace sonar la otra PC, que contesta con
  Yes o No. Con No molestar no suena ni aparece, y en una reunión aparece sin sonar. Los mensajes también suenan al
  llegar; se apaga en "Sounds". **Las dos PC tienen que estar actualizadas:** a una vieja le llega como una notita
  común, sin foto.
- **El sonido de la llamada se puede cambiar** ("Call sound"): es el que se escucha en esa PC cuando llaman. Queda una
  copia al lado de las notitas, `ferraria-notas.llamada.<nombre>`, que no se sube.
- **No se borra `ferraria-notas.dat`.** Ahí están las notitas y la clave, cifradas con la cuenta de Windows: si se
  borra, hay que emparejar de nuevo. Git no lo sigue.
- **Si dice "Looking for the other PC" y no aparece:** las dos tienen que estar prendidas y en la misma red, y la
  otra tiene que seguir mostrando el código.

## La agenda (CAE-90)

La agenda personal de ella: proyectos, tareas, recordatorios, notas y entreno. Es la "Mesa de trabajo", la app web
que usaba antes, pasada a Ferraria. Se hace por etapas; ya están los datos, el conector de Claude, el panel, el
Inicio del segundo monitor y la agenda entera.

- **Se crea y se maneja desde Ferraria (CAE-162).** `/agenda` en el lanzador la abre, la crea si no hay, y anota: `/agenda
  llamar al banco mañana 15:00`. En los ajustes, la página Agenda la prende o apaga (no borra nada) y elige el Inicio, los
  avisos, el cierre del día y el entreno. Donde ya había agenda, la primera vez queda todo prendido, y Ferraria pasa a
  castellano si nadie eligió idioma (CAE-161). El conector contesta siempre en castellano.
- **Los datos** están en `Documentos\Ferraria\ferraria-agenda.json` (afuera del repo y de la instalación, así
  los encuentran igual la Ferraria instalada, la del repo y el conector). No viaja a la otra PC. **No se borra ni se edita a mano:** se cambia con el conector (o, más adelante, desde Ferraria). Una vez por
  día queda una copia de cómo estaba en `ferraria-agenda.respaldo`.
- **Con la Ferraria del instalador**, el conector está en `%LOCALAPPDATA%\Programs\Ferraria\ferraria-agenda.exe` desde
  la 0.2.5 (CAE-149) y se pone al día solo: si no estaba, aparece un minuto después de abrir Ferraria. Para que Claude use
  ese: `claude mcp remove --scope user ferraria-agenda` y después
  `claude mcp add --scope user ferraria-agenda -- "$env:LOCALAPPDATA\Programs\Ferraria\ferraria-agenda.exe"`.
- **El conector de Claude** de la carpeta del repo es `target\release\ferraria-agenda.exe`, un servidor MCP. Está registrado en Claude Code
  (alcance de usuario) con `claude mcp add --scope user ferraria-agenda -- C:\Ferraria\target\release\ferraria-agenda.exe`
  (sin `--carpeta` usa Documentos\Ferraria).
  `actualizar.ps1` lo pone al día junto con Ferraria.
- **El panel express** sale con **Win+Alt+H** o llevando el mouse a su lugar: la punta de arriba a la
  derecha o el que se elija en los ajustes, en Positions. Muestra hoy, los próximos 7 días, lo que hay para hacer y lo que
  espera a alguien. Ahí se anota (con proyecto y fecha), se tilda, se cambia (clic en la tarea) y se borra (la X
  y otro clic para confirmar). Si Claude la cambia con el panel abierto, se ve enseguida. Abierto con el mouse,
  se cierra solo al irse, salvo que en los ajustes se elija "Que quede abierto" (CAE-173); con el atajo, con Esc.
- **El Inicio** queda siempre sobre el escritorio del segundo monitor, a la derecha: hoy, el mes, las notas
  rápidas y el entreno con el bloque de foco (el pomodoro de Ferraria). **Abrir agenda** abre la agenda entera en
  ese monitor: Tablero (lo que viene, cómo vengo y los proyectos), Calendario, Recordatorios y Terminadas.
- **Las notas del Inicio** se ven de cuatro formas, que se eligen en los ajustes, página Agenda, "Notas del Inicio" (CAE-190):
  papelitos sueltos sobre el fondo, un taco con una nota a la vista, papelitos en su tarjeta o una lista, que es la de fábrica.
- **Los avisos.** A la hora de cada recordatorio suena una campanita y sale un cartel con Hecho, En una hora y Cerrar. Desde
  las 20, si quedó algo de hoy, otro ofrece pasarlo a mañana. Lo ya atendido queda en `ferraria-agenda-avisos.json`.
- **En el Inicio** también están el ojo, que muestra u oculta los iconos del escritorio, y los botones de YouTube (en una
  ventana de Edge) y Spotify.
- **Jira (CAE-164).** Se conecta desde la agenda entera, en la sección Jira: la dirección, el mail y el token, y después se
  eligen los proyectos. Cada uno va a un proyecto de la agenda con su nombre. Puede haber varios sitios. Queda en
  `ferraria-agenda-jira.json`, al lado de la agenda; el que se escribió a mano antes (con `sitio`, `jql` y `proyecto`)
  sigue andando igual. El token lo pega la persona, nunca el agente, y queda cifrado en `ferraria-agenda-jira.dat`. Trae
  cada 5 minutos. En Jira no cambia nada, salvo que en ese sitio se elija terminar allá lo que se tilda acá (CAE-174); con
  la búsqueda escrita a mano esa opción no existe. Ninguno de los dos archivos va al repo.
- **Dónde está la agenda, para el conector (CAE-165).** Ferraria lo deja anotado en `ferraria-agenda.ruta`, al lado del
  programa, y el conector lo mira primero: la app de Claude puede ver otra carpeta Documentos.
- **Solo en esta PC:** Ferraria arma todo esto y toma Win+Alt+H solo si existe ese archivo. En la PC
  de Rodrigo no hay archivo, así que no aparece nada.
- **Pasar la Mesa de nuevo:** Claude exporta las colecciones de la Mesa (projects, tasks, notes, training) y
  `.\scripts\agenda-desde-mesa.ps1` las convierte. La agenda que había queda como `ferraria-agenda.antes.json`.

## Si algo sale mal

- **Ferraria se cerró sola:** vuelve a abrirse en unos segundos. Si no vuelve, en el menú Inicio está "Ferraria". Por
  qué se cerró queda anotado en `target\release\ferraria.log`.
- **Desapareció la barra de Windows y Ferraria no está:** en el menú Inicio está el acceso directo "Ferraria -
  Restore the taskbar". Igual, al cerrarse Ferraria, la barra vuelve sola enseguida.
- **No compila:** casi siempre falta algo de la instalación (el compilador de C++) o Rust quedó viejo
  (`rustup update stable`). Si no es eso, pasale a Rodrigo el error completo.
- **Ferraria hace algo raro:** contale a Rodrigo qué se vio, dónde y cómo repetirlo. Si es chico y
  ella lo quiere ya, se puede arreglar acá y guardarlo como cualquier cambio.

## En una PC con menos recursos

- **La memoria:** unos 60 MB, con todo andando.
- **El buscador de archivos** (escribir parte de un nombre en el lanzador, con Win) recorre los discos una
  vez al día con prioridad baja. La primera vez, un disco mecánico grande tarda varios minutos y el lanzador
  muestra "Indexing…". Mientras tanto, la PC anda normal.
- **Si las animaciones van a los saltos**, se apagan en los ajustes (Win+Alt+S, "Animations").
