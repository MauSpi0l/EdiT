[CmdletBinding()]
param(
 [string]$Journal,
 [ValidateSet('Unified','Resident','Reference')][string]$HdrMode = 'Unified',
 [string]$TraceDirectory
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$config = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'INSTALL-CONFIG.json') -Raw | ConvertFrom-Json
$exe = Join-Path $PSScriptRoot 'douno-studio.exe'
if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $config.executable_sha256) { throw 'Installed executable hash mismatch' }
$presenter = Join-Path $PSScriptRoot 'edit-hdr-presenter.exe'
$i = Get-Item -LiteralPath $presenter
if ($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint) -or (Get-FileHash -LiteralPath $presenter -Algorithm SHA256).Hash -ne $config.presenter_sha256) { throw 'Installed HDR presenter hash mismatch' }
# FFmpeg is optional: a config without it launches the native
# engine alone (frontier formats abstain by name in the editor).
# A half-declared provider is a broken install, not a fallback.
$ffmpegPath = if ($config.PSObject.Properties['ffmpeg']) { $config.ffmpeg } else { $null }
$ffprobePath = if ($config.PSObject.Properties['ffprobe']) { $config.ffprobe } else { $null }
if ([bool]$ffmpegPath -xor [bool]$ffprobePath) { throw 'Media provider half-declared in INSTALL-CONFIG.json' }
foreach ($p in @($ffmpegPath,$ffprobePath)) {
 if (-not $p) { continue }
 $i = Get-Item -LiteralPath $p
 if ($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Media provider path invalid' }
}
$oldFfmpeg=$env:DOUNO_FFMPEG
$oldFfprobe=$env:DOUNO_FFPROBE
$oldHdr=$env:EDIT_HDR_SURFACE
$oldTrace=$env:EDIT_HDR_TRACE_DIR
if ($TraceDirectory -and !$Journal) { throw 'HDR trace requires an explicit journal' }
try {
 if ($ffmpegPath) {
  $env:DOUNO_FFMPEG = $ffmpegPath
  $env:DOUNO_FFPROBE = $ffprobePath
 } else {
  Remove-Item Env:DOUNO_FFMPEG -ErrorAction SilentlyContinue
  Remove-Item Env:DOUNO_FFPROBE -ErrorAction SilentlyContinue
 }
 if ($Journal) {
  $j = (Resolve-Path -LiteralPath $Journal).Path
  $env:EDIT_HDR_SURFACE = $HdrMode.ToLowerInvariant()
  if ($TraceDirectory) {
   $trace = [IO.Path]::GetFullPath($TraceDirectory)
   if (Test-Path -LiteralPath $trace) { throw 'Trace directory must be new' }
   [IO.Directory]::CreateDirectory($trace) | Out-Null
   $env:EDIT_HDR_TRACE_DIR = $trace
  }
  & $exe luma-session $j
 } else {
  & $exe gui
 }
 if ($LASTEXITCODE -ne 0) { throw "Studio exit code $LASTEXITCODE" }
} finally {
 $env:DOUNO_FFMPEG=$oldFfmpeg
 $env:DOUNO_FFPROBE=$oldFfprobe
 $env:EDIT_HDR_SURFACE=$oldHdr
 $env:EDIT_HDR_TRACE_DIR=$oldTrace
}
