# Borra lo que deja la compilacion, que no se limpia solo y llego a 74 GB (CAE-148). Va despues de cada push:
#   .\scripts\limpiar.ps1
# Solo las carpetas de cargo: en target tambien viven el respaldo del instalador, las maquetas y los scripts.
$ErrorActionPreference = 'Stop'
$target = Join-Path (Split-Path $PSScriptRoot) 'target'
$carpetas = 'debug', 'release', 'aparte', 'nuevo', 'clippy' |
    ForEach-Object { Join-Path $target $_ } |
    Where-Object { Test-Path $_ }

# Compilando, o con una Ferraria de prueba abierta desde ahi, se cortaria a la mitad
if (Get-Process cargo, rustc -ErrorAction SilentlyContinue) { throw 'Se esta compilando: proba cuando termine.' }
$abiertos = Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$target\", 'OrdinalIgnoreCase') }
if ($abiertos) { throw "Esta abierto: $($abiertos.Path -join ', ')" }

$disco = (Get-Item $target).PSDrive
$antes = $disco.Free
foreach ($c in $carpetas) { Remove-Item -LiteralPath $c -Recurse -Force }
$disco = Get-PSDrive $disco.Name
'Se liberaron {0:N1} GB. Quedan {1:N1} GB en {2}:' -f (($disco.Free - $antes) / 1GB), ($disco.Free / 1GB), $disco.Name
