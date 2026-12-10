@echo off
REM Prepara la firma degli aggiornamenti automatici (da eseguire una volta sola).
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0configura-aggiornamenti.ps1"
echo.
pause
