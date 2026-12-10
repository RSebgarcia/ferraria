# Actualiza Ferraria en una PC que solo lo usa (CAE-85). Ver docs/otra-pc.md.
#
# Trae main de GitHub, compila aparte (Ferraria sigue andando mientras tanto), cambia el programa y lo abre.
# Si la version nueva no arranca, vuelve a abrir la anterior.
#
#   .\scripts\actualizar.ps1            trae lo ultimo y actualiza
#   .\scripts\actualizar.ps1 -SinTraer  compila lo que ya hay, sin ir a GitHub
#   .\scripts\actualizar.ps1 -Volver    vuelve a la version anterior
param([switch]$SinTraer, [switch]$Volver)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo
$env:Path += ";$env:USERPROFILE\.cargo\bin"

$exe = Join-Path $repo 'target\release\ferraria.exe'
$nuevo = Join-Path $repo 'target\nuevo\release\ferraria.exe'
$anterior = Join-Path $repo 'target\release\ferraria.anterior.exe'

# git y cargo escriben su avance por stderr: PowerShell 5.1 lo toma como error si se redirige. Via cmd, no.
function Invoke-Nativo([string]$linea) { cmd /c "$linea 2>&1" | Out-Host; $LASTEXITCODE }

# Solo los procesos de este Ferraria (el principal y el que cuida la barra de Windows)
function Get-Ferraria { Get-Process ferraria -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } }
function Stop-Ferraria { Get-Ferraria | Stop-Process -Force; Start-Sleep 1 }
function Start-Ferraria {
    Start-Process $exe -WorkingDirectory $repo
    Start-Sleep 10
    [bool](Get-Ferraria)
}

if ($Volver) {
    if (-not (Test-Path $anterior)) { throw "No hay version anterior guardada." }
    Stop-Ferraria
    Copy-Item $anterior $exe -Force
    if (Start-Ferraria) { Write-Host "Listo: volvio la version anterior." } else { throw "La version anterior tampoco arranco." }
    return
}

if (-not $SinTraer) {
    if (git status --porcelain) {
        throw "Hay cambios sin guardar en $repo. Esta PC no desarrolla: avisale a Rodrigo antes de tocar nada."
    }
    if ((Invoke-Nativo 'git switch main') -or (Invoke-Nativo 'git pull --ff-only origin main')) { throw "No se pudo traer main de GitHub. Ferraria sigue como estaba." }
}
Invoke-Nativo 'git log --oneline -1' | Out-Null

Write-Host "Compilando. En una PC con pocos recursos la primera vez puede tardar 15 minutos; despues, menos."
if (Invoke-Nativo 'cargo build --release --target-dir target\nuevo') { throw "No compilo. Ferraria sigue como estaba." }

Stop-Ferraria
New-Item -ItemType Directory -Force (Split-Path $exe) | Out-Null
if (Test-Path $exe) { Copy-Item $exe $anterior -Force }
Copy-Item $nuevo $exe -Force
if (Start-Ferraria) {
    Write-Host "Listo: Ferraria actualizado y abierto."
    return
}
if (Test-Path $anterior) {
    Stop-Ferraria
    Copy-Item $anterior $exe -Force
    Start-Ferraria | Out-Null
    throw "La version nueva no arranco; quedo abierta la anterior. Avisale a Rodrigo."
}
throw "Ferraria no arranco. Avisale a Rodrigo."
