# Installed Studio entry point. Windows PowerShell 5.1 / PowerShell 7.
[CmdletBinding()]
param(
 [ValidateSet('Desktop','Doctor','CheckJournal','Session')][string]$Mode='Desktop',
 [string]$Journal,
 [string]$ProxyRoot,
 [switch]$D3D11
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
function Regular([string]$p) {
 $i=Get-Item -LiteralPath $p -ErrorAction Stop
 if($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw "Expected regular file: $p"}
 return $i.FullName
}
function DirectoryPath([string]$p) {
 if([string]::IsNullOrWhiteSpace($p)){throw 'Explicit journal or proxy directory required'}
 $i=Get-Item -LiteralPath $p -ErrorAction Stop
 if(!$i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw "Expected ordinary directory: $p"}
 return $i.FullName
}
function ProviderVersion([string]$p) {
 $info=New-Object System.Diagnostics.ProcessStartInfo
 $info.FileName=$p
 $info.Arguments='-version'
 $info.UseShellExecute=$false
 $info.RedirectStandardOutput=$true
 $info.RedirectStandardError=$true
 $info.CreateNoWindow=$true
 $proc=New-Object System.Diagnostics.Process
 $proc.StartInfo=$info
 try{
  if(!$proc.Start()){throw 'Provider did not start'}
  $stdout=$proc.StandardOutput.ReadToEndAsync()
  $stderr=$proc.StandardError.ReadToEndAsync()
  if(!$proc.WaitForExit(10000)){$proc.Kill();throw 'Provider version probe timed out'}
  if($proc.ExitCode -ne 0){throw "Provider version probe failed: $($proc.ExitCode)"}
  $line=($stdout.GetAwaiter().GetResult() -split '\r?\n')[0]
  if([string]::IsNullOrWhiteSpace($line)){throw 'Provider returned no version'}
  return $line
 }finally{$proc.Dispose()}
}
if($Mode -notin @('Session','CheckJournal') -and ($Journal -or $ProxyRoot -or $D3D11)){throw 'Journal/proxy options require Session or CheckJournal'}
if($Mode -ne 'Session' -and ($ProxyRoot -or $D3D11)){throw 'Proxy options require Session'}
if($D3D11 -and !$ProxyRoot){throw 'D3D11 requires an explicitly verified proxy root'}
$config=Get-Content -LiteralPath (Regular (Join-Path $PSScriptRoot 'INSTALL-CONFIG.json')) -Raw | ConvertFrom-Json
$receipt=Get-Content -LiteralPath (Regular (Join-Path $PSScriptRoot 'BUILD-RECEIPT.json')) -Raw | ConvertFrom-Json
$exe=Regular (Join-Path $PSScriptRoot 'douno-studio.exe')
if($config.source_commit -notmatch '^[a-fA-F0-9]{40}$' -or $config.executable_sha256 -notmatch '^[a-fA-F0-9]{64}$' -or $receipt.source_commit -ne $config.source_commit -or $receipt.executable_sha256 -ne $config.executable_sha256){throw 'Installed identity mismatch'}
if((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $config.executable_sha256 -or (Get-Item -LiteralPath $exe).Length -ne [long]$receipt.executable_bytes){throw 'Installed executable hash or size mismatch'}
$ff=Regular $config.ffmpeg
$fp=Regular $config.ffprobe
if([IO.Path]::GetFileName($ff) -ne 'ffmpeg.exe' -or [IO.Path]::GetFileName($fp) -ne 'ffprobe.exe'){throw 'Configured media provider names invalid'}
if($Mode -eq 'Doctor'){
 $lock=Regular (Join-Path $PSScriptRoot 'Cargo.lock')
 if((Get-FileHash -LiteralPath $lock -Algorithm SHA256).Hash -ne $receipt.lock_sha256){throw 'Installed lockfile mismatch'}
 $inventory=Get-Content -LiteralPath (Regular (Join-Path $PSScriptRoot 'LICENSE-INVENTORY.json')) -Raw | ConvertFrom-Json
 if($inventory.source_commit -ne $config.source_commit){throw 'Installed license inventory identity mismatch'}
 $ffv=ProviderVersion $ff
 $fpv=ProviderVersion $fp
 if($ffv -notmatch '^ffmpeg version ' -or $fpv -notmatch '^ffprobe version '){throw 'Unexpected provider version output'}
 [ordered]@{schema=1;status='PASS';source_commit=$config.source_commit;executable_sha256=$config.executable_sha256;ffmpeg_version=$ffv;ffprobe_version=$fpv;scope='installed identity and provider process startup only';gui_tested=$false;hardware_tested=$false;publisher_authenticated=$false} | ConvertTo-Json -Depth 4
 return
}
$oldFfmpeg=$env:DOUNO_FFMPEG
$oldFfprobe=$env:DOUNO_FFPROBE
$oldToken=$env:DOUNO_LUMA_TOKEN
try{
 $env:DOUNO_FFMPEG=$ff
 $env:DOUNO_FFPROBE=$fp
 if($Mode -eq 'Desktop'){& $exe gui}
 elseif($Mode -eq 'CheckJournal'){
  $j=DirectoryPath $Journal
  & $exe edit-status $j
 }else{
  $j=DirectoryPath $Journal
  $bytes=New-Object byte[] 32
  $rng=[Security.Cryptography.RandomNumberGenerator]::Create()
  try{$rng.GetBytes($bytes)}finally{$rng.Dispose()}
  $env:DOUNO_LUMA_TOKEN=([BitConverter]::ToString($bytes)).Replace('-','').ToLowerInvariant()
  if($ProxyRoot){
   $root=DirectoryPath $ProxyRoot
   if($D3D11){& $exe luma-session-proxy-d3d11 $j $root}
   else{& $exe luma-session-proxy $j $root}
  }else{& $exe luma-session $j}
 }
 if($LASTEXITCODE -ne 0){throw "Studio exit code $LASTEXITCODE ($Mode)"}
}finally{
 $env:DOUNO_FFMPEG=$oldFfmpeg
 $env:DOUNO_FFPROBE=$oldFfprobe
 $env:DOUNO_LUMA_TOKEN=$oldToken
}
