# Pipeline de firma Authenticode listo para claves (consol3).
# Sin claves NO finge firma: con -RequireSignature falla cerrado;
# sin él declara "sin_firmar" en la salida. Las claves viven fuera
# del repo: certificado en el almacén de Windows
# (EDIT_SIGN_CERT_THUMBPRINT) o PFX (EDIT_SIGN_PFX_PATH +
# EDIT_SIGN_PFX_PASSWORD por entorno, nunca impreso ni en repo).
# Verifica con Get-AuthenticodeSignature tras firmar.
[CmdletBinding()]
param(
 [string]$BundleRoot = (Split-Path $PSScriptRoot -Parent),
 [switch]$RequireSignature,
 [switch]$Plan,
 [string]$TimestampUrl = 'http://timestamp.digicert.com'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$targets = @(
 (Join-Path $BundleRoot 'target\release\douno-studio.exe'),
 (Join-Path $BundleRoot 'target\release\edit-hdr-presenter.exe')
)
$thumbprint = $env:EDIT_SIGN_CERT_THUMBPRINT
$pfxPath = $env:EDIT_SIGN_PFX_PATH
$hasKey = [bool]$thumbprint -or [bool]$pfxPath

$signtool = (Get-Command signtool.exe -ErrorAction SilentlyContinue).Source
if (-not $signtool) {
 $kits = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory -ErrorAction SilentlyContinue |
   Sort-Object Name -Descending | Select-Object -First 1
 if ($kits) {
  $candidate = Join-Path $kits.FullName 'x64\signtool.exe'
  if (Test-Path -LiteralPath $candidate) { $signtool = $candidate }
 }
}

if ($Plan) {
 [ordered]@{
  estado = if ($hasKey -and $signtool) { 'listo_para_firmar' } else { 'sin_claves_o_signtool' }
  signtool = [bool]$signtool
  clave_declarada = $hasKey
  objetivos = $targets
  falta = @(
   if (-not $signtool) { 'signtool.exe (Windows SDK)' }
   if (-not $hasKey) { 'EDIT_SIGN_CERT_THUMBPRINT o EDIT_SIGN_PFX_PATH (+EDIT_SIGN_PFX_PASSWORD)' }
  )
 } | ConvertTo-Json
 return
}

if (-not $hasKey -or -not $signtool) {
 $falta = @()
 if (-not $signtool) { $falta += 'signtool.exe (Windows SDK)' }
 if (-not $hasKey) { $falta += 'clave de firma (EDIT_SIGN_CERT_THUMBPRINT o EDIT_SIGN_PFX_PATH)' }
 if ($RequireSignature) {
  throw "Firma requerida y no disponible: falta $($falta -join '; '). No se finge una firma."
 }
 Write-Warning "Instalador SIN FIRMAR (declarado): falta $($falta -join '; ')."
 [ordered]@{ estado = 'sin_firmar'; falta = $falta } | ConvertTo-Json
 return
}

foreach ($target in $targets) {
 if (-not (Test-Path -LiteralPath $target)) { throw "Objetivo de firma no existe: $target" }
 $args = @('sign', '/fd', 'SHA256', '/tr', $TimestampUrl, '/td', 'SHA256')
 if ($thumbprint) {
  $args += @('/sha1', $thumbprint)
 } else {
  if (-not $env:EDIT_SIGN_PFX_PASSWORD) { throw 'EDIT_SIGN_PFX_PATH sin EDIT_SIGN_PFX_PASSWORD: fallo cerrado' }
  $args += @('/f', $pfxPath, '/p', $env:EDIT_SIGN_PFX_PASSWORD)
 }
 $args += $target
 & $signtool @args
 if ($LASTEXITCODE -ne 0) { throw "signtool falló firmando $target (exit $LASTEXITCODE)" }
 $signature = Get-AuthenticodeSignature -LiteralPath $target
 if ($signature.Status -ne 'Valid') {
  throw "Firma no válida tras firmar $target : $($signature.Status) $($signature.StatusMessage)"
 }
 Write-Output "firmado_y_verificado: $target ($($signature.SignerCertificate.Subject))"
}
[ordered]@{ estado = 'firmado_y_verificado'; objetivos = $targets } | ConvertTo-Json
