@echo off
setlocal EnableExtensions
chcp 65001 >nul
REM ===================================================================
REM  MonitoringCraftTool - copia in P:, compila l'installer, pubblica su GitHub
REM  Doppio clic su questo file. Tutto l'output va anche in prepara-progetto.log
REM ===================================================================
if /i not "%~1"=="--run" (
  call "%~f0" --run 2>&1 | powershell -NoProfile -Command "$input | Tee-Object -FilePath '%~dp0prepara-progetto.log'"
  echo.
  pause
  exit /b
)

set "SRC=%~dp0"
if "%SRC:~-1%"=="\" set "SRC=%SRC:~0,-1%"
set "DEST=P:\MonitoringCraftTool"
echo Avvio: %DATE% %TIME%   Cartella sorgente: %SRC%

REM Programmi appena installati con winget possono non essere ancora nel PATH
set "PATH=%PATH%;%ProgramFiles%\GitHub CLI;%ProgramFiles%\Git\cmd;%LOCALAPPDATA%\Programs\GitHub CLI;%USERPROFILE%\.cargo\bin"

echo.
echo [1/4] Copio i file in %DEST% ...
if not exist "P:\" (
  echo   ATTENZIONE: l'unita' P: non e' raggiungibile, salto la copia.
) else (
  robocopy "%SRC%" "%DEST%" /E /XD target .git /XF prepara-progetto.log /NFL /NDL /NJH /NJS /NP
  if errorlevel 8 ( echo   ERRORE durante la copia. & goto :eof )
  echo   OK
)

echo.
echo [2/4] Controllo Rust e Tauri ...
where cargo >nul 2>nul || ( echo   ERRORE: Rust non trovato. Installalo da https://rustup.rs & goto :eof )
where cargo-tauri >nul 2>nul || cargo install tauri-cli --version "^2" --locked || goto :errore

echo.
echo [3/4] Test e compilazione dell'installer ...
set "CARGO_TARGET_DIR=%USERPROFILE%\source\MonitoringCraftTool-target"
cd /d "%SRC%"
cargo test -p mct-core || goto :errore
pushd src-tauri
cargo tauri build || ( popd & goto :errore )
popd
for /f "delims=" %%v in ('powershell -NoProfile -Command "(Get-Content src-tauri\tauri.conf.json -Raw | ConvertFrom-Json).version"') do set "VER=%%v"
set "SETUP=%CARGO_TARGET_DIR%\release\bundle\nsis\MonitoringCraftTool_%VER%_x64-setup.exe"
echo   Versione %VER%
if exist "P:\" (
  if not exist "%DEST%\installer" mkdir "%DEST%\installer"
  copy /Y "%SETUP%" "%DEST%\installer\" >nul && echo   Installer copiato in %DEST%\installer
)

echo.
echo [4/4] Repository GitHub pubblico ...
REM Il repository git sta nella cartella locale: git non lavora bene sulle unita' di rete.
cd /d "%SRC%"
where git >nul 2>nul || ( echo   ERRORE: git non trovato. Installalo con:  winget install Git.Git & goto :eof )
where gh >nul 2>nul || ( echo   ERRORE: GitHub CLI non trovato. Installalo con:  winget install GitHub.cli & goto :eof )
gh auth status || ( echo   ERRORE: GitHub CLI non e' collegato. Esegui:  gh auth login & goto :eof )
git config user.name >nul 2>nul || ( echo   ERRORE: configura git con:  git config --global user.name "Nome"  e  git config --global user.email "email" & goto :eof )
if not exist ".git" ( git init -b main || goto :errore )
git add -A || goto :errore
git diff --cached --quiet || git commit -m "MonitoringCraftTool %VER%" || goto :errore
git remote get-url origin >nul 2>nul || (
  gh repo create MonitoringCraftTool --public --source . --remote origin --description "Monitoraggio completo dei parametri del PC: tensioni, frequenze, temperature, dashboard personalizzabile, registrazione su file e LLM" || goto :errore
)
git push -u origin main || goto :errore
gh release view v%VER% >nul 2>nul || gh release create v%VER% "%SETUP%" --title "MonitoringCraftTool %VER%" --notes "Scarica MonitoringCraftTool_%VER%_x64-setup.exe e avvialo. L'installer scarica e configura anche LibreHardwareMonitor." || goto :errore
for /f "delims=" %%u in ('gh repo view --json url -q .url') do set "URL=%%u"
echo.
echo FATTO. Repository: %URL%
goto :eof

:errore
echo.
echo ERRORE (codice %ERRORLEVEL%). Il registro e' in %SRC%\prepara-progetto.log
