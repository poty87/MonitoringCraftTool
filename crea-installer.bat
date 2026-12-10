@echo off
REM Crea l'installer Windows (setup .exe) in target\release\bundle\nsis
cd /d "%~dp0"
where cargo-tauri >nul 2>nul || cargo install tauri-cli --version "^2" --locked
cd src-tauri
cargo tauri build
echo.
echo Installer creato in target\release\bundle\nsis
pause
