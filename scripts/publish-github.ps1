# Prepare a full-source commit on the existing development branch. Requires Git and account access.
# Repository is PUBLIC. No files are uploaded without -Publish.
param([switch]$Publish)
$ErrorActionPreference = 'Stop'
function Check { if ($LASTEXITCODE -ne 0) { throw "Git command failed: $LASTEXITCODE" } }
$src = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$dest = Join-Path ([System.IO.Path]::GetTempPath()) ('bym-086-' + [guid]::NewGuid().ToString('N'))
$repo = 'https://github.com/MauSpi0l/EdiT.git'
$branch = 'development/0.8.6'
git clone --branch $branch --single-branch $repo $dest; Check
# Explicit allowlist. No user project files, media, caches or credentials.
foreach ($item in @('Cargo.toml','LICENSE-APACHE','LICENSE-MIT','README.md','THIRD_PARTY.md','third_party','.gitignore','.github','crates','docs','examples','looks','scripts','studio','tones')) {
  $source = Join-Path $src $item
  if (Test-Path $source) { Copy-Item -Path $source -Destination $dest -Recurse -Force }
}
Push-Location $dest
try {
  git status --short; Check
  git add --all; Check
  git diff --cached --stat; Check
  if (-not $Publish) { Write-Host "Prepared locally: $dest. Review public visibility before using -Publish."; return }
  git diff --cached --quiet
  if ($LASTEXITCODE -eq 1) { git commit -m 'Stage cumulative 0.8.6 workspace'; Check }
  elseif ($LASTEXITCODE -ne 0) { Check }
  git push origin HEAD:refs/heads/$branch; Check
} finally { Pop-Location }
