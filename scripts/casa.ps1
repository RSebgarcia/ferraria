# Muestra los cambios hechos en la otra PC (rama CAE-90-casa) y trae los elegidos (CAE-90). Se usa en la PC de Rodrigo.
#
#   .\scripts\casa.ps1                          lista lo que todavia no esta en main
#   .\scripts\casa.ps1 -Traer a1b2c3d,e4f5a6b   trae esos a la rama CAE-<n> en la que estas parado
param([string[]]$Traer)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$env:Path += ";$env:USERPROFILE\.cargo\bin"
$casa = 'origin/CAE-90-casa'

# git escribe su avance por stderr: PowerShell 5.1 lo toma como error si se redirige. Via cmd, no.
function Invoke-Nativo([string]$linea) { cmd /c "$linea 2>&1" | Out-Host; $LASTEXITCODE }

if (Invoke-Nativo 'git fetch origin') { throw "No se pudo hablar con GitHub." }
if (-not (git branch -r --list $casa)) { Write-Host "Todavia no hay cambios de la otra PC."; return }

if (-not $Traer) {
    # git cherry compara el contenido: lo que ya se trajo con otro mensaje sale con '-' y no se lista
    $faltan = @(git cherry main $casa | Where-Object { $_ -like '+ *' } | ForEach-Object { $_.Substring(2) })
    if (-not $faltan) { Write-Host "No hay nada nuevo: todo lo de la otra PC ya esta en main."; return }
    Write-Host "Cambios de la otra PC que no estan en main:"
    foreach ($c in $faltan) { Invoke-Nativo "git log -1 --stat --date=short --format=`"%h  %ad  %s`" $c" | Out-Null }
    return
}

# Con powershell -File, la lista llega como un solo texto con comas
$Traer = @($Traer | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$actual = git branch --show-current
if ($actual -notmatch '^(CAE-\d+)-' -or $actual -eq 'CAE-90-casa') { throw "Primero arranca la historia: .\scripts\nueva-historia.ps1 CAE-<n> <nombre>." }
$clave = $Matches[1]
if (git status --porcelain) { throw "Hay cambios sin guardar en esta rama. Guardalos antes de traer otros." }
foreach ($c in $Traer) {
    if ($c -notmatch '^[0-9a-f]{7,40}$') { throw "'$c' no es un cambio de la lista." }
    if (Invoke-Nativo "git merge-base --is-ancestor $c $casa") { throw "El cambio $c no es de la otra PC." }
}

foreach ($c in $Traer) {
    if (Invoke-Nativo "git cherry-pick --no-commit $c") {
        Invoke-Nativo 'git restore --source=HEAD --staged --worktree .' | Out-Null
        throw "El cambio $c choca con lo que hay aca: no se trajo. Los anteriores de la lista, si habia, ya quedaron."
    }
    # El mismo texto, con la clave de esta historia y con quien lo hizo como autor
    $mensaje = Join-Path ([IO.Path]::GetTempPath()) "ferraria-casa-$PID.txt"
    if (Invoke-Nativo "git log -1 --format=%B $c > `"$mensaje`"") { throw "No se pudo leer el cambio $c." }
    $texto = [IO.File]::ReadAllText($mensaje) -replace '^CAE-90 ', "$clave "
    [IO.File]::WriteAllText($mensaje, $texto.TrimEnd() + "`n`nHecho en la otra PC ($c).`n")
    # %an sale en UTF-8 y PowerShell 5.1 lo lee en la pagina de la consola: se lee en UTF-8
    $antes = [Console]::OutputEncoding
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $env:GIT_AUTHOR_NAME, $env:GIT_AUTHOR_EMAIL, $env:GIT_AUTHOR_DATE = git log -1 --format="%an%n%ae%n%aI" $c
    [Console]::OutputEncoding = $antes
    try { $falla = Invoke-Nativo "git commit -F `"$mensaje`"" }
    finally { Remove-Item $mensaje; Remove-Item Env:GIT_AUTHOR_NAME, Env:GIT_AUTHOR_EMAIL, Env:GIT_AUTHOR_DATE }
    if ($falla) { throw "El cambio $c no paso los candados: quedo en la carpeta, sin commitear." }
}
Write-Host "Listo: en $actual. Falta compilarlo, probarlo y mergearlo como siempre."
