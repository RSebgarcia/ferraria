# Publica la version que dice Cargo.toml (CAE-131). Compila y arma el instalador GitHub, no esta PC.
#
#   .\scripts\publicar.ps1
#
# Antes: subir el numero de version en Cargo.toml, en una rama de historia ya mergeada en main.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

# git escribe su avance por stderr: PowerShell 5.1 lo toma como error si se redirige. Via cmd, no.
function Invoke-Nativo([string]$linea) { cmd /c "$linea 2>&1" | Out-Host; $LASTEXITCODE }

if ((git branch --show-current) -ne 'main') { throw "Se publica desde main." }
if (git status --porcelain) { throw "Hay cambios sin guardar." }
if (Invoke-Nativo 'git fetch origin --tags') { throw "No se pudo hablar con GitHub." }
if ((git rev-parse HEAD) -ne (git rev-parse origin/main)) { throw "main no es igual a la de GitHub." }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if (git tag --list "v$version") { throw "La version $version ya se publico. Hay que subir el numero en Cargo.toml." }
if (Invoke-Nativo "git tag -a v$version -m `"Ferraria $version`"") { throw "No se pudo crear la etiqueta." }
if (Invoke-Nativo "git push origin v$version") { throw "No se pudo subir la etiqueta." }
Write-Host "Listo: GitHub esta armando la version $version. Tarda unos 20 minutos: https://github.com/RSebgarcia/ferraria/actions"
