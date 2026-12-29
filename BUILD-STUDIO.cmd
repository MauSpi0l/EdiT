@echo off
cd /d "%~dp0"
where cargo >nul 2>&1 || (echo Instala Rust MSVC y Visual Studio Build Tools. & exit /b 1)
cargo build --release --locked -p douno-studio --features desktop,native-audio,gpu
if errorlevel 1 exit /b %errorlevel%
echo Build complete. Start with START-STUDIO.cmd.
