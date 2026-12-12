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
foreach ($p in @($config.ffmpeg,$config.ffprobe)) {
 $i = Get-Item -LiteralPath $p
 if ($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Media provider path invalid' }
}
$oldFfmpeg=$env:DOUNO_FFMPEG
$oldFfprobe=$env:DOUNO_FFPROBE
$oldHdr=$env:EDIT_HDR_SURFACE
$oldTrace=$env:EDIT_HDR_TRACE_DIR
if ($TraceDirectory -and !$Journal) { throw 'HDR trace requires an explicit journal' }
try {
 $env:DOUNO_FFMPEG = $config.ffmpeg
 $env:DOUNO_FFPROBE = $config.ffprobe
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
