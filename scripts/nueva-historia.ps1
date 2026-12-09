# Arranca una historia de Jira: rama propia desde main, con los candados prendidos.
# Uso: .\scripts\nueva-historia.ps1 CAE-9 esqueleto
param(
  [Parameter(Mandatory)][ValidatePattern('^CAE-\d+$')][string]$Clave,
  [Parameter(Mandatory)][ValidatePattern('^[a-z0-9-]+$')][string]$Nombre
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo

git config core.hooksPath .githooks          # los candados de git
if (git status --porcelain) { throw "Hay cambios sin guardar. Commitealos en su rama o descartalos antes de arrancar otra historia." }

$rama = "$Clave-$Nombre"
if (git branch --list $rama) { git switch $rama } else { git switch -c $rama main }
Write-Host "Listo: estas en la rama $rama. Cada commit empieza con '$Clave '." -ForegroundColor Green
