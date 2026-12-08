# Optional preview conversion for unsupported browser formats. Never replaces source.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$InputFile,[Parameter(Mandatory)][string]$OutputFile,[string]$Ffmpeg='ffmpeg')
$ErrorActionPreference='Stop'
$source=(Resolve-Path -LiteralPath $InputFile).Path
$dest=[IO.Path]::GetFullPath($OutputFile)
if ([IO.Path]::GetExtension($dest) -ne '.mp4' -or (Test-Path -LiteralPath $dest)) {throw 'Choose a new MP4 output.'}
if ($source -eq $dest) {throw 'Input and output must differ.'}
$parent=[IO.Path]::GetDirectoryName($dest)
if (!(Test-Path -LiteralPath $parent -PathType Container)) {throw 'Output directory must exist.'}
$stage=Join-Path $parent ('.luma-preview-'+[Guid]::NewGuid().ToString('N')+'.mp4')
try {
  & $Ffmpeg -hide_banner -nostdin -n -i $source -map '0:v:0' -map '0:a:0?' -vf 'scale=w=1280:h=720:force_original_aspect_ratio=decrease:force_divisible_by=2,fps=30' -c:v libx264 -preset fast -crf 22 -pix_fmt yuv420p -c:a aac -b:a 128k -movflags +faststart $stage
  if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $stage)) {throw 'Preview conversion failed. Check codecs and FFmpeg build.'}
  [IO.File]::Move($stage,$dest)
  Write-Output $dest
} finally {if (Test-Path -LiteralPath $stage) {Remove-Item -LiteralPath $stage -Force}}
