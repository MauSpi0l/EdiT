$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
cargo test --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test -p douno-studio --test production -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release -p douno-studio --features desktop
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
