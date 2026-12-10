[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$config = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'INSTALL-CONFIG.json') -Raw | ConvertFrom-Json
$exe = Join-Path $PSScriptRoot 'douno-studio.exe'
if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $config.executable_sha256) { throw 'Installed executable hash mismatch' }
foreach ($p in @($config.ffmpeg,$config.ffprobe)) {
 $i = Get-Item -LiteralPath $p
 if ($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Media provider path invalid' }
}
$oldFfmpeg=$env:DOUNO_FFMPEG
$oldFfprobe=$env:DOUNO_FFPROBE
try {
 $env:DOUNO_FFMPEG = $config.ffmpeg
 $env:DOUNO_FFPROBE = $config.ffprobe
 & $exe gui
 if ($LASTEXITCODE -ne 0) { throw "Studio exit code $LASTEXITCODE" }
} finally {
 $env:DOUNO_FFMPEG=$oldFfmpeg
 $env:DOUNO_FFPROBE=$oldFfprobe
}
