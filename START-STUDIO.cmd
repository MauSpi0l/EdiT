@echo off
cd /d "%~dp0"
if not exist "target\release\douno-studio.exe" (
  echo Compile primero: cargo build --release --locked -p douno-studio --features desktop,native-audio
  pause
  exit /b 1
)
"target\release\douno-studio.exe" gui
