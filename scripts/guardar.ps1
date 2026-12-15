# Guarda un cambio hecho en la otra PC, en su propia rama, y lo sube a GitHub (CAE-90). Ver docs/otra-pc.md.
#
#   .\scripts\guardar.ps1 "Agranda el reloj del escritorio"
#
# Un cambio por vez: asi Rodrigo puede llevarse uno a main sin los demas. La clave CAE-90 la pone el script.
param([Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$Que)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo
$env:Path += ";$env:USERPROFILE\.cargo\bin"
$rama = 'CAE-90-casa'

# git escribe su avance por stderr: PowerShell 5.1 lo toma como error si se redirige. Via cmd, no.
function Invoke-Nativo([string]$linea) { cmd /c "$linea 2>&1" | Out-Host; $LASTEXITCODE }

git config core.hooksPath .githooks          # los candados de git
$actual = git branch --show-current
if ($actual -ne $rama) {
    if ($actual -ne 'main') { throw "Estas en la rama '$actual'. Los cambios de esta PC van en '$rama'." }
    # La primera vez la rama no existe todavia; si ya esta en GitHub (PC reinstalada), se sigue esa
    if (Invoke-Nativo 'git fetch origin') { throw "No se pudo hablar con GitHub. No se guardo nada." }
    if ((git branch --list $rama) -or (git branch -r --list "origin/$rama")) { $falla = Invoke-Nativo "git switch $rama" }
    else { $falla = Invoke-Nativo "git switch --no-track -c $rama" }
    if ($falla) { throw "No se pudo pasar a la rama '$rama'. No se guardo nada." }
}

if (-not (git status --porcelain)) { throw "No hay ningun cambio para guardar." }
if (Invoke-Nativo 'git add -A') { throw "No se pudo preparar el cambio." }
# Por archivo y sin BOM: con comillas en el texto, PowerShell 5.1 lo parte; con BOM, el candado lo rechaza
$mensaje = Join-Path ([IO.Path]::GetTempPath()) "ferraria-guardar-$PID.txt"
[IO.File]::WriteAllText($mensaje, "CAE-90 $($Que.Trim())`n")
try { $falla = Invoke-Nativo "git commit -F `"$mensaje`"" } finally { Remove-Item $mensaje }
if ($falla) { throw "El cambio no se guardo: arriba dice por que. Los archivos siguen como estaban." }
if (Invoke-Nativo "git push -u origin $rama") { throw "El cambio quedo guardado en esta PC, pero no se pudo subir. Para reintentar: git push -u origin $rama" }
Write-Host "Listo: guardado y subido. Rodrigo ya lo puede ver."
