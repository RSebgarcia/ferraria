# Modo edicion (CAE-10): abre Caelestia leyendo la interfaz de ui/*.slint.
# Cambia un color, una medida o un texto en ui\barra.slint, guarda, y se ve al instante, sin recompilar.
# Ctrl+C (o cerrar esta ventana) para salir.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$env:SLINT_LIVE_PREVIEW = '1'
cargo run --features vivo