# Portable deployment: no admin, download, global PATH change or policy bypass.
[CmdletBinding()]
param(
 [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{40}$')][string]$ExpectedCommit,
 [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedExecutableSha256,
 [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedPresenterSha256,
 [string]$BundleRoot = (Split-Path $PSScriptRoot -Parent),
 [string]$InstallRoot = (Join-Path $env:LOCALAPPDATA 'BY-MAUCHRYS\Studio'),
 [Parameter(Mandatory)][string]$Ffmpeg,
 [Parameter(Mandatory)][string]$Ffprobe
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function Regular([string]$p) {
 $i = Get-Item -LiteralPath $p -ErrorAction Stop
 if ($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Expected regular file: $p" }
 return $i.FullName
}
$bundle = (Resolve-Path -LiteralPath $BundleRoot).Path
$exe = Regular (Join-Path $bundle 'target\release\douno-studio.exe')
$presenter = Regular (Join-Path $bundle 'target\release\edit-hdr-presenter.exe')
$receiptPath = Regular (Join-Path $bundle 'BUILD-RECEIPT.json')
$receipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json
$actual = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($receipt.source_commit -ne $ExpectedCommit -or $receipt.executable_sha256 -ne $ExpectedExecutableSha256 -or $actual -ne $ExpectedExecutableSha256) { throw 'Build identity or executable hash mismatch' }
if ((Get-Item -LiteralPath $exe).Length -ne [long]$receipt.executable_bytes) { throw 'Executable size mismatch' }
if ($receipt.presenter_sha256 -ne $ExpectedPresenterSha256 -or (Get-FileHash -LiteralPath $presenter -Algorithm SHA256).Hash -ne $ExpectedPresenterSha256 -or (Get-Item -LiteralPath $presenter).Length -ne [long]$receipt.presenter_bytes) { throw 'HDR presenter identity or hash mismatch' }
$lock = Regular (Join-Path $bundle 'Cargo.lock')
if ((Get-FileHash -LiteralPath $lock -Algorithm SHA256).Hash -ne $receipt.lock_sha256) { throw 'Cargo.lock hash mismatch' }
$ff = Regular $Ffmpeg
$fp = Regular $Ffprobe
if ([IO.Path]::GetFileName($ff) -ne 'ffmpeg.exe' -or [IO.Path]::GetFileName($fp) -ne 'ffprobe.exe') { throw 'Explicit FFmpeg and FFprobe executable paths required' }
$files = @('BUILD-RECEIPT.json','LICENSE-INVENTORY.json','Cargo.lock','LICENSE-MIT','LICENSE-APACHE','THIRD_PARTY.md','docs\INSTALL-WINDOWS.md','scripts\Launch-Studio.ps1')
foreach ($relative in $files) { $null = Regular (Join-Path $bundle $relative) }
$inventory = Get-Content -LiteralPath (Join-Path $bundle 'LICENSE-INVENTORY.json') -Raw | ConvertFrom-Json
if ($inventory.source_commit -ne $ExpectedCommit) { throw 'License inventory identity mismatch' }
$root = [IO.Path]::GetFullPath($InstallRoot)
[IO.Directory]::CreateDirectory($root) | Out-Null
if ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Installation root is a reparse point' }
$dest = Join-Path $root $ExpectedCommit.ToLowerInvariant()
if (Test-Path -LiteralPath $dest) { throw 'This version already exists; refusing overwrite' }
$stage = Join-Path $root ('.stage-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null
try {
 Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'douno-studio.exe')
 Copy-Item -LiteralPath $presenter -Destination (Join-Path $stage 'edit-hdr-presenter.exe')
 foreach ($relative in $files) {
  Copy-Item -LiteralPath (Regular (Join-Path $bundle $relative)) -Destination (Join-Path $stage ([IO.Path]::GetFileName($relative)))
 }
 if ((Get-FileHash -LiteralPath (Join-Path $stage 'douno-studio.exe') -Algorithm SHA256).Hash -ne $ExpectedExecutableSha256) { throw 'Copied executable hash mismatch' }
 if ((Get-FileHash -LiteralPath (Join-Path $stage 'edit-hdr-presenter.exe') -Algorithm SHA256).Hash -ne $ExpectedPresenterSha256) { throw 'Copied presenter hash mismatch' }
 [ordered]@{presenter_sha256=$ExpectedPresenterSha256.ToUpperInvariant();source_commit=$ExpectedCommit.ToLowerInvariant();executable_sha256=$ExpectedExecutableSha256.ToUpperInvariant();ffmpeg=$ff;ffprobe=$fp} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'INSTALL-CONFIG.json') -Encoding UTF8
 [IO.Directory]::Move($stage,$dest)
} finally {
 if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
Write-Output $dest
)][string]$ExpectedPresenterSha256,
 [string]$BundleRoot = (Split-Path $PSScriptRoot -Parent),
 [string]$InstallRoot = (Join-Path $env:LOCALAPPDATA 'BY-MAUCHRYS\Studio'),
 [Parameter(Mandatory)][string]$Ffmpeg,
 [Parameter(Mandatory)][string]$Ffprobe
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function Regular([string]$p) {
 $i = Get-Item -LiteralPath $p -ErrorAction Stop
 if ($i.PSIsContainer -or ($i.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Expected regular file: $p" }
 return $i.FullName
}
$bundle = (Resolve-Path -LiteralPath $BundleRoot).Path
$exe = Regular (Join-Path $bundle 'target\release\douno-studio.exe')
$receiptPath = Regular (Join-Path $bundle 'BUILD-RECEIPT.json')
$receipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json
$actual = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($receipt.source_commit -ne $ExpectedCommit -or $receipt.executable_sha256 -ne $ExpectedExecutableSha256 -or $actual -ne $ExpectedExecutableSha256) { throw 'Build identity or executable hash mismatch' }
if ((Get-Item -LiteralPath $exe).Length -ne [long]$receipt.executable_bytes) { throw 'Executable size mismatch' }
$lock = Regular (Join-Path $bundle 'Cargo.lock')
if ((Get-FileHash -LiteralPath $lock -Algorithm SHA256).Hash -ne $receipt.lock_sha256) { throw 'Cargo.lock hash mismatch' }
$ff = Regular $Ffmpeg
$fp = Regular $Ffprobe
if ([IO.Path]::GetFileName($ff) -ne 'ffmpeg.exe' -or [IO.Path]::GetFileName($fp) -ne 'ffprobe.exe') { throw 'Explicit FFmpeg and FFprobe executable paths required' }
$files = @('BUILD-RECEIPT.json','LICENSE-INVENTORY.json','Cargo.lock','LICENSE-MIT','LICENSE-APACHE','THIRD_PARTY.md','docs\INSTALL-WINDOWS.md','scripts\Launch-Studio.ps1')
foreach ($relative in $files) { $null = Regular (Join-Path $bundle $relative) }
$inventory = Get-Content -LiteralPath (Join-Path $bundle 'LICENSE-INVENTORY.json') -Raw | ConvertFrom-Json
if ($inventory.source_commit -ne $ExpectedCommit) { throw 'License inventory identity mismatch' }
$root = [IO.Path]::GetFullPath($InstallRoot)
[IO.Directory]::CreateDirectory($root) | Out-Null
if ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Installation root is a reparse point' }
$dest = Join-Path $root $ExpectedCommit.ToLowerInvariant()
if (Test-Path -LiteralPath $dest) { throw 'This version already exists; refusing overwrite' }
$stage = Join-Path $root ('.stage-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null
try {
 Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'douno-studio.exe')
 foreach ($relative in $files) {
  Copy-Item -LiteralPath (Regular (Join-Path $bundle $relative)) -Destination (Join-Path $stage ([IO.Path]::GetFileName($relative)))
 }
 if ((Get-FileHash -LiteralPath (Join-Path $stage 'douno-studio.exe') -Algorithm SHA256).Hash -ne $ExpectedExecutableSha256) { throw 'Copied executable hash mismatch' }
 [ordered]@{source_commit=$ExpectedCommit.ToLowerInvariant();executable_sha256=$ExpectedExecutableSha256.ToUpperInvariant();ffmpeg=$ff;ffprobe=$fp} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'INSTALL-CONFIG.json') -Encoding UTF8
 [IO.Directory]::Move($stage,$dest)
} finally {
 if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
Write-Output $dest
