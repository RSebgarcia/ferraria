# Pasa la "Mesa de trabajo" (la app web de la otra PC) a la agenda de Ferraria (CAE-90).
#
# Toma lo que Claude exporto de la base de la Mesa: un archivo por coleccion, un documento JSON por linea
# ({"id": ..., "data": {...}}). Escribe ferraria-agenda.json en Documentos\Ferraria (donde la busca Ferraria). Si ya
# habia una, la deja como ferraria-agenda.antes.json.
#
#   .\scripts\agenda-desde-mesa.ps1 -Proyectos p.txt -Tareas t.txt -Notas n.txt -Entreno e.txt
param(
    [Parameter(Mandatory)][string]$Proyectos,
    [Parameter(Mandatory)][string]$Tareas,
    [string]$Notas,
    [string]$Entreno
)
$ErrorActionPreference = 'Stop'
$repo = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Ferraria'
New-Item -ItemType Directory -Force $repo | Out-Null
$destino = Join-Path $repo 'ferraria-agenda.json'

function Read-Documentos([string]$archivo) {
    if (-not $archivo) { return @() }
    $docs = foreach ($l in [IO.File]::ReadAllLines($archivo, [Text.Encoding]::UTF8)) {
        $i = $l.IndexOf('{')
        if ($i -lt 0) { continue }
        $o = $l.Substring($i) | ConvertFrom-Json
        if ($o.id -and $o.data) { $o }
    }
    @($docs)
}
function Get-Valor($o, [string]$k, $porDefecto) {
    $p = $o.PSObject.Properties[$k]
    if ($p -and $null -ne $p.Value) { $p.Value } else { $porDefecto }
}

# Los colores viejos de la Mesa, con su par nuevo
$colores = @{ '#1F6F5C' = '#3F8A4A'; '#C2562B' = '#E4572E'; '#5A52B8' = '#6A4FB3'; '#B8860B' = '#E7B53C'; '#2F7FB3' = '#2C5FB7'
    '#B0457A' = '#B5466F'; '#6B8E23' = '#7FA23A'; '#7A5C3E' = '#9A4E2A'; '#3E8E8E' = '#1F8A85' }
# El orden que tenian antes de poder arrastrarlos
$rango = @{ foco = 0; activo = 1; esperando = 2; pedido = 3; mantenimiento = 4; listo = 5; pausa = 6 }

$ps = foreach ($d in (Read-Documentos $Proyectos)) {
    $x = $d.data
    $modo = Get-Valor $x 'mode' 'activo'
    $estado = switch ($modo) { 'listo' { 'terminado' } 'pausa' { 'pausa' } 'esperando' { 'esperando' } default { 'activo' } }
    $color = Get-Valor $x 'color' '#888888'
    if ($colores.ContainsKey($color)) { $color = $colores[$color] }
    $r = if ($rango.ContainsKey($modo)) { $rango[$modo] } else { 1 }
    $pos = Get-Valor $x 'pos' ($r * 1000 + [double](Get-Valor $x 'order' 0))
    $creado = Get-Valor $x 'createdAt' ''
    [ordered]@{
        id = $d.id; nombre = Get-Valor $x 'name' $d.id; nota = Get-Valor $x 'note' ''; color = $color; estado = $estado
        pos = [double]$pos; creado = $creado; tocado = Get-Valor $x 'lastTouched' $creado
        dias = @(Get-Valor $x 'dias' @())
    }
}

$ts = foreach ($d in (Read-Documentos $Tareas)) {
    $x = $d.data
    $jira = $null
    $ref = Get-Valor $x 'ref' $null
    if ($ref) { $jira = [ordered]@{ clave = $ref; url = Get-Valor $x 'url' ''; categoria = Get-Valor $x 'jiraCat' '' } }
    [ordered]@{
        id = $d.id; titulo = Get-Valor $x 'title' ''; proyecto = Get-Valor $x 'projectId' ''
        fecha = Get-Valor $x 'due' $null; hora = Get-Valor $x 'time' $null
        esperando = [bool](Get-Valor $x 'waiting' $false); hecha = [bool](Get-Valor $x 'done' $false)
        creada = Get-Valor $x 'createdAt' ''; hecha_el = Get-Valor $x 'doneAt' $null
        repetir = [int](Get-Valor $x 'repeatDays' 0); orden = Get-Valor $x 'order' $null
        en_curso = [bool](Get-Valor $x 'inProgress' $false); jira = $jira
    }
}

$ns = foreach ($d in (Read-Documentos $Notas)) {
    [ordered]@{ id = $d.id; texto = Get-Valor $d.data 'text' ''; en = [int64](Get-Valor $d.data 'at' 0) }
}

$semanas = [ordered]@{}
foreach ($d in (Read-Documentos $Entreno)) {
    if ($d.id -match '^w-(\d{4}-\d{2}-\d{2})$') {
        $semanas[$Matches[1]] = [ordered]@{
            lun = [bool](Get-Valor $d.data 'lun' $false); mie = [bool](Get-Valor $d.data 'mie' $false)
            vie = [bool](Get-Valor $d.data 'vie' $false)
        }
    }
}

$agenda = [ordered]@{ proyectos = @($ps); tareas = @($ts); notas = @($ns); entreno = $semanas }
$json = ConvertTo-Json -InputObject $agenda -Depth 8
if (Test-Path $destino) { Copy-Item $destino (Join-Path $repo 'ferraria-agenda.antes.json') -Force }
[IO.File]::WriteAllText($destino, $json, (New-Object Text.UTF8Encoding $false))
Write-Host "Listo: $(@($ps).Count) proyectos, $(@($ts).Count) tareas, $(@($ns).Count) notas y $($semanas.Count) semanas de entreno en $destino"
