# Launch an explicitly selected journal on a private loopback session.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$StudioExe,[Parameter(Mandatory)][string]$Journal,[string]$ProxyRoot,[switch]$D3D11)
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $StudioExe).Path
$j=(Resolve-Path -LiteralPath $Journal).Path
$bytes=New-Object byte[] 32
$rng=[Security.Cryptography.RandomNumberGenerator]::Create()
try{$rng.GetBytes($bytes)}finally{$rng.Dispose()}
$old=$env:DOUNO_LUMA_TOKEN
try{
 $env:DOUNO_LUMA_TOKEN=([BitConverter]::ToString($bytes)).Replace('-','').ToLowerInvariant()
 if($D3D11 -and !$ProxyRoot){throw "-D3D11 requires verified -ProxyRoot"}
 if($ProxyRoot){$root=(Resolve-Path -LiteralPath $ProxyRoot).Path;if($D3D11){& $exe luma-session-proxy-d3d11 $j $root}else{& $exe luma-session-proxy $j $root}}else{& $exe luma-session $j}
 if($LASTEXITCODE -ne 0){throw 'Native session failed'}
}finally{$env:DOUNO_LUMA_TOKEN=$old}
