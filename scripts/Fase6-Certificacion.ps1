# Fase6 - recogida de evidencia de certificacion en Windows fisico.
#
# Enumera entorno, GPU, monitores, firma (plan fail-closed),
# harness GPU v2, Whisper, adaptadores RAW declarados y el
# registro de puertas fase6-cert. Lo que no exista en esta
# maquina se declara NOT_MEASURED con su insumo exacto: nunca
# se certifica desde emulacion (WARP no certifica) ni se
# maquilla un verde.
#
# Uso: scripts\Fase6-Certificacion.ps1 [-Exigir] [-Salida DIR]
#      [-Capturas DIR]  carpeta con capturas por workspace
# Salida: DIR\parte.jsonl + DIR\manifiesto.sha256 (recibo).
# Con -Exigir, exit 2 si queda algun NOT_MEASURED.
[CmdletBinding()]
param(
 [switch]$Exigir,
 [string]$Salida = 'fase6-evidencia',
 [string]$Capturas
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$BundleRoot = Split-Path $PSScriptRoot -Parent
New-Item -ItemType Directory -Force -Path $Salida | Out-Null
$parte = Join-Path $Salida 'parte.jsonl'
Set-Content -LiteralPath $parte -Value '' -Encoding utf8
$script:Faltan = 0

function Fila([string]$Puerta, [string]$Estado, [string]$Detalle) {
 $json = [ordered]@{ puerta = $Puerta; estado = $Estado; detalle = $Detalle } |
   ConvertTo-Json -Compress
 Add-Content -LiteralPath $parte -Value $json -Encoding utf8
 if ($Estado -eq 'NOT_MEASURED') { $script:Faltan++ }
 Write-Output "${Puerta}: $Estado - $Detalle"
}
function Sha256([string]$Ruta) {
 (Get-FileHash -LiteralPath $Ruta -Algorithm SHA256).Hash.ToLowerInvariant()
}

$commit = 'desconocido'
try { $commit = (git -C $BundleRoot rev-parse HEAD 2>$null) } catch {}
$os = Get-CimInstance Win32_OperatingSystem
Fila 'entorno' 'DETECTADO' "windows=$($os.Caption) build=$($os.BuildNumber) commit=$commit host=$env:COMPUTERNAME"

# Registro de puertas fase6 (denominador y estado honesto).
$fase6Bin = Join-Path $BundleRoot 'target\release\fase6-cert.exe'
if (Test-Path -LiteralPath $fase6Bin) {
 & $fase6Bin | Set-Content -LiteralPath (Join-Path $Salida 'fase6-puertas.json') -Encoding utf8
 Fila 'registro_puertas' 'DETECTADO' "fase6-puertas.json sha256=$(Sha256 (Join-Path $Salida 'fase6-puertas.json'))"
} else {
 Fila 'registro_puertas' 'NOT_MEASURED' 'binario no presente (target\release\fase6-cert.exe); compilar: cargo build --release -p douno-estabilidad --bin fase6-cert'
}

# GPU fisica y monitores (WARP/software no certifica).
$gpus = @(Get-CimInstance Win32_VideoController |
  Where-Object { $_.Name -notmatch 'Microsoft Basic|WARP|Remote' })
if ($gpus.Count -gt 0) {
 $desc = ($gpus | ForEach-Object { "$($_.Name) driver=$($_.DriverVersion) vram_bytes=$($_.AdapterRAM)" }) -join '; '
 Fila 'gpu_fisica' 'DETECTADO' $desc
} else {
 Fila 'gpu_fisica' 'NOT_MEASURED' 'sin GPU fisica enumerada (solo adaptador basico/WARP); no certifica hardware'
}
$monitores = @(Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorID -ErrorAction SilentlyContinue)
if ($monitores.Count -ge 2) {
 Fila 'windows_detach_multimonitor' 'DETECTADO' "$($monitores.Count) monitores enumerados; completar checklist detach/reattach y restauracion al reabrir"
} elseif ($monitores.Count -eq 1) {
 Fila 'windows_detach_multimonitor' 'NOT_MEASURED' 'un solo monitor enumerado; detach/multimonitor exige >=2 monitores fisicos'
} else {
 Fila 'windows_detach_multimonitor' 'NOT_MEASURED' 'sin monitores enumerados via WMI en este entorno'
}
Fila 'hdr_fisico' 'NOT_MEASURED' 'HDR fisico se demuestra con monitor HDR + presentador PQ/HLG (y colorimetro si hay); la enumeracion WMI no lo certifica'
Fila 'zero_copy_d3d11_dxgi' 'NOT_MEASURED' 'zero-copy D3D11/DXGI solo se demuestra con contadores de copias en la ruta de ingesta nativa de esta maquina'

# Capturas por workspace (la foto la toma la persona; aqui se
# inventaria y hashea: 8 workspaces x 3 tamanos).
if ($Capturas -and (Test-Path -LiteralPath $Capturas)) {
 $png = @(Get-ChildItem -LiteralPath $Capturas -Filter '*.png' -File)
 $inventario = $png | ForEach-Object { "$(Sha256 $_.FullName)  $($_.Name)" }
 $inventario | Set-Content -LiteralPath (Join-Path $Salida 'capturas.sha256') -Encoding utf8
 if ($png.Count -ge 24) {
  Fila 'windows_foto_workspaces' 'DETECTADO' "$($png.Count) capturas inventariadas con sha256; falta el veredicto visual de Mau registrado"
 } else {
  Fila 'windows_foto_workspaces' 'NOT_MEASURED' "$($png.Count)/24 capturas (8 workspaces x completo/compacto/minimo) en $Capturas"
 }
} else {
 Fila 'windows_foto_workspaces' 'NOT_MEASURED' 'sin carpeta de capturas; foto real de shell y editor egui por workspace en completo/compacto/minimo, etiquetada con commit y resolucion'
}

# Harness GPU v2 (4K60/HDR/paridad/VRAM con recibo).
$gpuCertBin = if ($env:EDIT_GPU_CERT_BIN) { $env:EDIT_GPU_CERT_BIN } else { Join-Path $BundleRoot 'target\release\edit-gpu-cert.exe' }
if (Test-Path -LiteralPath $gpuCertBin) {
 $salidaCert = Join-Path $Salida 'edit-gpu-cert.json'
 & $gpuCertBin | Set-Content -LiteralPath $salidaCert -Encoding utf8
 $rc = $LASTEXITCODE
 $texto = Get-Content -LiteralPath $salidaCert -Raw
 if ($texto -match '"veredicto": "CERTIFICADO"') {
  Fila 'gpu_4k60' 'MEDIDO' "CERTIFICADO rc=$rc sha256=$(Sha256 $salidaCert)"
 } elseif ($texto -match '"veredicto": "NO_CUMPLE"') {
  Fila 'gpu_4k60' 'MEDIDO' "NO_CUMPLE medido rc=$rc; puertas en edit-gpu-cert.json"
 } else {
  Fila 'gpu_4k60' 'NOT_MEASURED' 'harness sin GPU fisica utilizable o parcial; causa y puertas en edit-gpu-cert.json'
 }
} else {
 Fila 'gpu_4k60' 'NOT_MEASURED' 'binario no presente; compilar en esta maquina: cargo build --release -p douno-linear-render --features gpu --bin edit-gpu-cert'
}

# Firma Authenticode (plan fail-closed; firmar es Sign-Studio.ps1).
$planFirma = & (Join-Path $PSScriptRoot 'Sign-Studio.ps1') -Plan | ConvertFrom-Json
if ($planFirma.estado -eq 'listo_para_firmar') {
 Fila 'firma_windows' 'DETECTADO' 'clave y signtool presentes; firmar con scripts\Sign-Studio.ps1 -RequireSignature y verificar Get-AuthenticodeSignature = Valid'
} else {
 Fila 'firma_windows' 'NOT_MEASURED' "sin claves o signtool: falta $($planFirma.falta -join '; '); con -RequireSignature el pipeline falla cerrado"
}
Fila 'firma_macos_notarizacion' 'NOT_MEASURED' 'firma/notarizacion macOS exige Mac fisico con identidad Developer ID (scripts/sign-studio.sh --exigir)'
Fila 'metal_macos' 'NOT_MEASURED' 'Metal exige Mac fisico Apple Silicon; este entorno es Windows'

# Whisper: modelo identificado por hash o nada.
if ($env:EDIT_WHISPER_DIR -and (Test-Path -LiteralPath $env:EDIT_WHISPER_DIR)) {
 $modelo = Get-ChildItem -LiteralPath $env:EDIT_WHISPER_DIR -Filter '*.bin' -File -ErrorAction SilentlyContinue |
   Select-Object -First 1
 $exe = Join-Path $env:EDIT_WHISPER_DIR 'whisper-cli.exe'
 if ($modelo -and (Test-Path -LiteralPath $exe)) {
  Fila 'whisper_espanol' 'DETECTADO' "modelo=$($modelo.Name) sha256=$(Sha256 $modelo.FullName); medir WER/RTF con pares de referencia (medir_whisper)"
 } else {
  Fila 'whisper_espanol' 'NOT_MEASURED' "paquete de voz incompleto en $env:EDIT_WHISPER_DIR (falta whisper-cli.exe o modelo .bin)"
 }
} else {
 Fila 'whisper_espanol' 'NOT_MEASURED' 'sin paquete de voz local; declara EDIT_WHISPER_DIR con whisper-cli.exe + modelo multilingue verificado por sha256'
}

# Adaptadores RAW de cine declarados (SDK del fabricante).
foreach ($par in @(
  @('raw_cine_braw', 'EDIT_RAW_RUNTIME_BRAW'),
  @('raw_cine_r3d', 'EDIT_RAW_RUNTIME_R3D'),
  @('raw_cine_canon', 'EDIT_RAW_RUNTIME_CRM'))) {
 $valor = [Environment]::GetEnvironmentVariable($par[1])
 if ($valor -and (Test-Path -LiteralPath $valor)) {
  Fila $par[0] 'DETECTADO' "helper declarado en $($par[1]) ($valor); certificar capabilities ABI + cuadro de material real"
 } else {
  Fila $par[0] 'NOT_MEASURED' "sin helper declarado en $($par[1]); instala el SDK del fabricante bajo su licencia y construye edit-raw contra el (EdiT no copia el SDK)"
 }
}

# Puertas que solo cierra una persona con su insumo.
Fila 'material_real_mau' 'NOT_MEASURED' 'exige material real de Mau + su veredicto de ritmo/escenas (checklist en docs/FASE6-PREPARACION.md); su material no se sube al repo'
Fila 'voz_oido_ab' 'NOT_MEASURED' 'exige el oido de Mau sobre muestras A/B del catalogo; ninguna metrica lo sustituye'
Fila 'voz_mos' 'NOT_MEASURED' 'exige >=5 oyentes distintos calificando 1-5 por muestra (agregar_mos)'
Fila 'instalacion_limpia_windows' 'NOT_MEASURED' 'exige perfil/maquina sin instalacion previa y el checklist de instalacion limpia completado (scripts\Install-Studio.ps1)'

# Manifiesto de evidencia (recibo sha256 del parte).
$manifiesto = Get-ChildItem -LiteralPath $Salida -File |
 Where-Object { $_.Name -ne 'manifiesto.sha256' } |
 ForEach-Object { "$(Sha256 $_.FullName)  $($_.Name)" }
$manifiesto | Set-Content -LiteralPath (Join-Path $Salida 'manifiesto.sha256') -Encoding utf8
Write-Output "evidencia en $Salida\ (parte.jsonl + manifiesto.sha256); NOT_MEASURED=$script:Faltan"
if ($Exigir -and $script:Faltan -gt 0) {
 Write-Error "FALLO CERRADO: certificacion fase6 incompleta en este entorno ($script:Faltan NOT_MEASURED)"
 exit 2
}
exit 0
