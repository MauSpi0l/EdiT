# Release engineering only. Studio never downloads a model at runtime.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Destination)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Destination) { throw 'Use a new speech directory' }
$work = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$src = Join-Path $work 'src'
$out = Join-Path $work 'speech'
New-Item -ItemType Directory -Path $out -Force | Out-Null
try {
 git clone --depth 1 --branch v1.7.6 https://github.com/ggml-org/whisper.cpp.git $src
 if ($LASTEXITCODE -ne 0 -or (git -C $src rev-parse HEAD) -ne 'a8d002cfd879315632a579e73f0148d06959de36') { throw 'Unexpected whisper.cpp revision' }
 $build = Join-Path $work 'build'
 cmake -S $src -B $build -G 'Visual Studio 17 2022' -A x64 -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF -DGGML_NATIVE=OFF -DBUILD_SHARED_LIBS=OFF
 if ($LASTEXITCODE -ne 0) { throw 'CMake configuration failed' }
 cmake --build $build --config Release --target whisper-cli
 if ($LASTEXITCODE -ne 0) { throw 'Speech build failed' }
 Copy-Item -LiteralPath (Join-Path $build 'bin\Release\whisper-cli.exe') -Destination $out
 Copy-Item -LiteralPath (Join-Path $src 'LICENSE') -Destination (Join-Path $out 'LICENSE-ggml')
 Invoke-WebRequest -UseBasicParsing -Uri 'https://raw.githubusercontent.com/openai/whisper/v20250625/LICENSE' -OutFile (Join-Path $out 'LICENSE-Whisper')
 foreach ($name in @('ggml-base.bin','ggml-tiny.bin')) {
  Invoke-WebRequest -UseBasicParsing -Uri "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$name" -OutFile (Join-Path $out $name)
 }
 $hash = (Get-FileHash -LiteralPath (Join-Path $out 'whisper-cli.exe') -Algorithm SHA256).Hash
 Move-Item -LiteralPath $out -Destination $Destination
 Write-Output $hash
} finally {
 Remove-Item -LiteralPath $work -Recurse -Force
}
