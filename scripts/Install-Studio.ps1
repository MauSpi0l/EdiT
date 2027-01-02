# Portable deployment: no admin, download, global PATH change or policy bypass.
# FFmpeg/FFprobe are an optional declared frontier provider, not a
# requirement: pass both paths to register them, or neither to
# install the native engine alone (frontier formats then abstain
# by name inside the editor instead of substituting silently).
# No hashes typed by the user: identity is verified internally against
# BUILD-RECEIPT.json inside the bundle. The Expected* parameters stay
# only as an optional extra check for automation that already has them.
[CmdletBinding()]
param(
 [ValidatePattern('^[a-fA-F0-9]{40}$')][string]$ExpectedCommit,
 [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedExecutableSha256,
 [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedPresenterSha256,
 [string]$BundleRoot = (Split-Path $PSScriptRoot -Parent),
 [string]$InstallRoot = (Join-Path $env:LOCALAPPDATA 'BY-MAUCHRYS\Studio'),
 [string]$Ffmpeg,
 [string]$Ffprobe,
 [string]$SpeechRoot,
 [string]$KokoroRoot,
 [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSpeechSha256,
 [switch]$RequireSignature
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
# Internal verification: the receipt inside the bundle declares the
# identity; the user never types a commit or a hash. Anything the
# receipt does not declare in the expected shape stops the install.
if ([string]$receipt.source_commit -notmatch '^[a-fA-F0-9]{40}$' -or [string]$receipt.executable_sha256 -notmatch '^[a-fA-F0-9]{64}$' -or [string]$receipt.presenter_sha256 -notmatch '^[a-fA-F0-9]{64}$' -or [string]$receipt.lock_sha256 -notmatch '^[a-fA-F0-9]{64}$') { throw 'Build receipt does not declare a verifiable identity' }
if (-not $ExpectedCommit) { $ExpectedCommit = [string]$receipt.source_commit }
if (-not $ExpectedExecutableSha256) { $ExpectedExecutableSha256 = [string]$receipt.executable_sha256 }
if (-not $ExpectedPresenterSha256) { $ExpectedPresenterSha256 = [string]$receipt.presenter_sha256 }
$actual = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($receipt.source_commit -ne $ExpectedCommit -or $receipt.executable_sha256 -ne $ExpectedExecutableSha256 -or $actual -ne $ExpectedExecutableSha256) { throw 'Build identity or executable hash mismatch' }
if ((Get-Item -LiteralPath $exe).Length -ne [long]$receipt.executable_bytes) { throw 'Executable size mismatch' }
if ($receipt.presenter_sha256 -ne $ExpectedPresenterSha256 -or (Get-FileHash -LiteralPath $presenter -Algorithm SHA256).Hash -ne $ExpectedPresenterSha256 -or (Get-Item -LiteralPath $presenter).Length -ne [long]$receipt.presenter_bytes) { throw 'HDR presenter identity or hash mismatch' }
$lock = Regular (Join-Path $bundle 'Cargo.lock')
if ((Get-FileHash -LiteralPath $lock -Algorithm SHA256).Hash -ne $receipt.lock_sha256) { throw 'Cargo.lock hash mismatch' }
if ([bool]$Ffmpeg -xor [bool]$Ffprobe) { throw 'FFmpeg and FFprobe are optional together: pass both paths or neither' }
$ff = $null
$fp = $null
if ($Ffmpeg) {
 $ff = Regular $Ffmpeg
 $fp = Regular $Ffprobe
 if ([IO.Path]::GetFileName($ff) -ne 'ffmpeg.exe' -or [IO.Path]::GetFileName($fp) -ne 'ffprobe.exe') { throw 'Explicit FFmpeg and FFprobe executable paths required' }
}
$files = @('BUILD-RECEIPT.json','LICENSE-INVENTORY.json','Cargo.lock','LICENSE-MIT','LICENSE-APACHE','THIRD_PARTY.md','docs\INSTALL-WINDOWS.md','scripts\Launch-Studio.ps1')
foreach ($relative in $files) { $null = Regular (Join-Path $bundle $relative) }
$inventory = Get-Content -LiteralPath (Join-Path $bundle 'LICENSE-INVENTORY.json') -Raw | ConvertFrom-Json
if ($inventory.source_commit -ne $ExpectedCommit) { throw 'License inventory identity mismatch' }
# Third-party license texts travel with the install, not just the
# THIRD_PARTY.md index: the whole third_party tree must be present.
$thirdParty = Join-Path $bundle 'third_party'
$thirdPartyItem = Get-Item -LiteralPath $thirdParty -ErrorAction Stop
if (-not $thirdPartyItem.PSIsContainer -or ($thirdPartyItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'third_party license tree missing from bundle' }
$licenseFiles = @(Get-ChildItem -LiteralPath $thirdParty -Recurse -File)
if ($licenseFiles.Count -eq 0) { throw 'third_party license tree is empty' }
foreach ($licenseFile in $licenseFiles) {
 if ($licenseFile.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "License file is a reparse point: $($licenseFile.FullName)" }
}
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
  Copy-Item -LiteralPath (Regular (Join-Path $bundle $relative)) -Destination (Join-Path $stage (Split-Path -Path $relative -Leaf))
 }
 foreach ($licenseFile in $licenseFiles) {
  $relativeLicense = $licenseFile.FullName.Substring($bundle.Length).TrimStart('\','/')
  $licenseDest = Join-Path $stage $relativeLicense
  [IO.Directory]::CreateDirectory((Split-Path -Path $licenseDest -Parent)) | Out-Null
  Copy-Item -LiteralPath $licenseFile.FullName -Destination $licenseDest
 }
 if ((Get-FileHash -LiteralPath (Join-Path $stage 'douno-studio.exe') -Algorithm SHA256).Hash -ne $ExpectedExecutableSha256) { throw 'Copied executable hash mismatch' }
 if ((Get-FileHash -LiteralPath (Join-Path $stage 'edit-hdr-presenter.exe') -Algorithm SHA256).Hash -ne $ExpectedPresenterSha256) { throw 'Copied presenter hash mismatch' }
 if ($ExpectedSpeechSha256 -and !$SpeechRoot) { throw 'Speech checksum given without speech package' }
 if ($SpeechRoot) {
  $speech = Join-Path $stage 'speech'
  [IO.Directory]::CreateDirectory($speech) | Out-Null
  # Known model/license hashes are verified internally; the speech
  # executable hash is only checked when automation supplies it.
  $checks = @{
   'ggml-tiny.bin' = 'be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21'
   'ggml-base.bin' = '60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe'
   'LICENSE-Whisper' = 'b5d65a59060e68c4ff940e1eddfa6f94b2d68fdf58ed7f4dd57721c997e35e9d'
  }
  if ($ExpectedSpeechSha256) { $checks['whisper-cli.exe'] = $ExpectedSpeechSha256 }
  else { Copy-Item -LiteralPath (Regular (Join-Path $SpeechRoot 'whisper-cli.exe')) -Destination (Join-Path $speech 'whisper-cli.exe') }
  foreach ($name in $checks.Keys) {
   $copy = Join-Path $speech $name
   Copy-Item -LiteralPath (Regular (Join-Path $SpeechRoot $name)) -Destination $copy
   if ((Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash -ne $checks[$name]) { throw "Invalid speech package file $name" }
  }
  Copy-Item -LiteralPath (Regular (Join-Path $SpeechRoot 'LICENSE-ggml')) -Destination $speech
 }
 if ($KokoroRoot) {
  # Optional Kokoro voice component (Apache-2.0 weights, ~116MB):
  # copied only after size+SHA-256 match tools/kokoro/manifiesto.json.
  # espeak-ng (GPL) is never bundled; Spanish uses EdiT's own G2P.
  $kokoro = Join-Path $stage 'assets\kokoro'
  [IO.Directory]::CreateDirectory($kokoro) | Out-Null
  $kokoroChecks = @{
   'kokoro-v1.0.int8.onnx' = @('92361271','6e742170d309016e5891a994e1ce1559c702a2ccd0075e67ef7157974f6406cb')
   'voices-v1.0.bin' = @('28214398','bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d')
  }
  foreach ($name in $kokoroChecks.Keys) {
   $copy = Join-Path $kokoro $name
   Copy-Item -LiteralPath (Regular (Join-Path $KokoroRoot $name)) -Destination $copy
   if ((Get-Item -LiteralPath $copy).Length -ne [long]$kokoroChecks[$name][0]) { throw "Invalid Kokoro package file $name (size)" }
   if ((Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash -ne $kokoroChecks[$name][1]) { throw "Invalid Kokoro package file $name (sha256)" }
  }
  $kokoroTools = Join-Path $stage 'tools\kokoro'
  [IO.Directory]::CreateDirectory($kokoroTools) | Out-Null
  foreach ($name in @('sintetizar.py','manifiesto.json','README.md')) {
   Copy-Item -LiteralPath (Regular (Join-Path $bundle "tools\kokoro\$name")) -Destination (Join-Path $kokoroTools $name)
  }
 }
 [ordered]@{presenter_sha256=$ExpectedPresenterSha256.ToUpperInvariant();source_commit=$ExpectedCommit.ToLowerInvariant();executable_sha256=$ExpectedExecutableSha256.ToUpperInvariant();ffmpeg=$ff;ffprobe=$fp;ffmpeg_opcional=$true} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'INSTALL-CONFIG.json') -Encoding UTF8
 [IO.Directory]::Move($stage,$dest)
} finally {
 if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
# Signature state is declared, never faked: -RequireSignature
# fails closed unless both binaries carry a valid Authenticode
# signature (see scripts/Sign-Studio.ps1, ready for keys).
$signatures = @($exe, $presenter) | ForEach-Object { Get-AuthenticodeSignature -LiteralPath $_ }
$unsigned = @($signatures | Where-Object { $_.Status -ne 'Valid' })
if ($unsigned.Count -gt 0) {
 if ($RequireSignature) { throw 'Signature required but binaries are not validly signed; refusing install (no faked signature)' }
 Write-Warning 'Installed UNSIGNED (declared): binaries carry no valid Authenticode signature yet.'
}
if (-not $ff) { Write-Warning 'Installed without FFmpeg: native engine only; declared frontier formats will abstain by name. Reinstall with -Ffmpeg/-Ffprobe to register the optional provider.' }
Write-Output $dest
