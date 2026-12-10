param([switch]$External,[switch]$Gpu,[switch]$NativeAudio)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
function Check { if ($LASTEXITCODE -ne 0) { throw "Command failed: $LASTEXITCODE" } }
if (!(Test-Path Cargo.lock)) { cargo generate-lockfile; Check }
cargo test --workspace --locked; Check
cargo build --release --locked; Check
$root = Join-Path $PWD ("fixtures/native-" + [Guid]::NewGuid().ToString("N"))
$exe = Join-Path $PWD 'target/release/douno.exe'
& $exe fixture --out $root; Check
& $exe autocut --music (Join-Path $root 'music.wav') --clips (Join-Path $root 'media') --tone hype --seed 42 --size test --out (Join-Path $root 'out.y4m'); Check
& $exe verify --project (Join-Path $root 'out.project.json') --out (Join-Path $root 'out.y4m'); Check
Write-Host "Native validation completed: $root"

# Build a manual timeline from the same assets: gap, base video and upper video.
& $exe init --music (Join-Path $root 'music.wav') --clips (Join-Path $root 'media') --size test --out (Join-Path $root 'manual.y4m'); Check
$project = Get-Content (Join-Path $root 'manual.project.json') -Raw | ConvertFrom-Json
$commands = @(
  @{op='insert';track=1;clip=@{id=1;asset_id=$project.assets[0].id;start_frame=30;frames=90;source_start=0;locked=$false}},
  @{op='add_track';id=2;kind='video'},
  @{op='insert';track=2;clip=@{id=2;asset_id=$project.assets[1].id;start_frame=60;frames=30;source_start=0;locked=$false}}
)
$commandPath = Join-Path $root 'manual-commands.json'
# UTF-8 without BOM for serde_json, including Windows PowerShell 5.1.
[IO.File]::WriteAllText($commandPath, (ConvertTo-Json -InputObject $commands -Depth 10), (New-Object System.Text.UTF8Encoding($false)))
& $exe edit --project (Join-Path $root 'manual.project.json') --command $commandPath --out (Join-Path $root 'manual-edited.json'); Check
& $exe render --project (Join-Path $root 'manual-edited.json') --out (Join-Path $root 'manual.y4m'); Check
& $exe verify --project (Join-Path $root 'manual-edited.json') --out (Join-Path $root 'manual.y4m'); Check
# Persist a manual edit across separate processes and verify undo/redo.
$session = Join-Path $root 'manual.session'
& $exe session-create --project (Join-Path $root 'manual.project.json') --session $session; Check
& $exe session-edit --session $session --command $commandPath; Check
& $exe session-undo --session $session; Check
& $exe session-redo --session $session; Check
& $exe session-export --session $session --out (Join-Path $root 'session-export.json'); Check
& $exe preview --project (Join-Path $root 'session-export.json') --frames 0,31,61,31,119 --out (Join-Path $root 'preview-native'); Check
$report = Get-Content (Join-Path $root 'preview-native/report.json') -Raw | ConvertFrom-Json
if ($report.hits -ne 1 -or $report.misses -ne 3) { throw 'Preview cache or timeline gap mismatch' }
if ($External) {
  & $exe render --project (Join-Path $root 'out.project.json') --backend external --out (Join-Path $root 'out.mp4'); Check
  & $exe verify --project (Join-Path $root 'out.project.json') --out (Join-Path $root 'out.mp4'); Check
  & $exe render --project (Join-Path $root 'manual-edited.json') --out (Join-Path $root 'manual.mp4'); Check
  & $exe verify --project (Join-Path $root 'manual-edited.json') --out (Join-Path $root 'manual.mp4'); Check
  $cache = Join-Path $root 'proxies'
  & $exe proxy --project (Join-Path $root 'manual-edited.json') --cache $cache --max-side 160; Check
  & $exe preview --project (Join-Path $root 'manual-edited.json') --proxy-dir $cache --max-side 160 --frames 0,31,61,31,119 --out (Join-Path $root 'preview-proxy'); Check
  Write-Host "Hybrid validation completed: $root"
}
& $exe music-compare --music (Join-Path $root 'music.wav') --out (Join-Path $root 'music-comparison.json'); Check
& $exe autocut --music (Join-Path $root 'music.wav') --clips (Join-Path $root 'media') --tone hype --planner adaptive --size test --plan-only true --out (Join-Path $root 'adaptive.y4m'); Check
& $exe editorial-sfx --project (Join-Path $root 'adaptive.project.json') --editorial (Join-Path $root 'adaptive.editorial.json') --out (Join-Path $root 'cues.wav'); Check
& $exe managed-preview --project (Join-Path $root 'adaptive.project.json') --frame 0 --grade (Join-Path $PWD 'examples/grade.json') --assume-sdr true --out (Join-Path $root 'grade.ppm'); Check
if ($External) {
  & $exe playback --project (Join-Path $root 'adaptive.project.json') --editorial (Join-Path $root 'adaptive.editorial.json') --sfx (Join-Path $root 'cues.wav') --out (Join-Path $root 'playback.mp4'); Check
  & $exe verify --project (Join-Path $root 'adaptive.project.json') --out (Join-Path $root 'playback.mp4'); Check
}
& $exe music-recognition --music (Join-Path $root 'music.wav') --out (Join-Path $root 'recognition-detail.json'); Check
& $exe sfx-library --out (Join-Path $root 'sfx-library'); Check
& $exe grade-cube --grade (Join-Path $PWD 'examples/grade.json') --out (Join-Path $root 'grade.cube'); Check
if ($External) {
  & $exe hardware; Check
  & $exe studio-render --project (Join-Path $root 'manual-edited.json') --style (Join-Path $PWD 'examples/studio-style.json') --assume-sdr true --gpu cpu --out (Join-Path $root 'studio.mp4'); Check
  & $exe verify --project (Join-Path $root 'manual-edited.json') --out (Join-Path $root 'studio.mp4'); Check
}
if ($External) {
  # Python is used by the independent regression harness only, never by the editor.
  if (Get-Command python -ErrorAction SilentlyContinue) {
    python scripts/probe_07.py; Check
    python scripts/validate_07.py $exe; Check
  } else {
    Write-Warning 'Python not installed: independent 0.7 integration harness skipped.'
  }
}

if ($External -and (Get-Command python -ErrorAction SilentlyContinue)) {
  python scripts/validate_08.py $exe; Check
}

if ($External -and (Get-Command python -ErrorAction SilentlyContinue)) {
  python scripts/validate_081.py $exe; Check
}
if ($Gpu) {
  cargo check --workspace --all-features --locked; Check
  cargo build --release --locked -p douno --features gpu; Check
  & $exe gpu-check --gpu gpu; Check
  if ($External -and (Get-Command python -ErrorAction SilentlyContinue)) {
    $env:BYM_TEST_GPU = '1'
    try { python scripts/validate_081.py $exe; Check } finally { Remove-Item Env:BYM_TEST_GPU -ErrorAction SilentlyContinue }
  }
}

if ($External -and (Get-Command python -ErrorAction SilentlyContinue)) {
  python scripts/probe_083.py; Check
  python scripts/validate_083.py $exe; Check
}

if ($External -and (Get-Command python -ErrorAction SilentlyContinue)) {
  if ($Gpu) { $env:BYM_TEST_GPU = '1' }
  try { python scripts/validate_084.py $exe; Check; python scripts/validate_085.py $exe; Check } finally { if ($Gpu) { Remove-Item Env:BYM_TEST_GPU -ErrorAction SilentlyContinue } }
}
if ($NativeAudio) {
  cargo build --release --locked -p douno --features native-audio; Check
  Write-Host 'Native audio built; run native-transport with a real 48 kHz stereo output device.'
}

if ($External -and (Get-Command python -ErrorAction SilentlyContinue)) {
  python scripts/validate_086.py $exe; Check
  python scripts/validate_087.py $exe; Check
}
