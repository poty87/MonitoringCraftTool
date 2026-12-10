@echo off
REM Avvia MonitoringCraftTool (compila la prima volta, poi parte subito)
cd /d "%~dp0"
cargo run --release -p monitoring-craft-tool
if errorlevel 1 pause
