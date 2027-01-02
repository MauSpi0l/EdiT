@echo off
cd /d "%~dp0"
if not exist "target\release\douno-studio.exe" (
  echo Compile primero: BUILD-STUDIO.cmd
  echo   o: cargo build --release --locked -p douno-studio --features desktop,native-audio,gpu
  pause
  exit /b 1
)
if "%~1"=="" (
  "target\release\douno-studio.exe" gui
) else (
  "target\release\douno-studio.exe" %*
)
exit /b %errorlevel%
