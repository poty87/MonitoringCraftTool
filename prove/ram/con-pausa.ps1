# Ferma per la sola durata della prova i servizi indicati e la finestra di Armoury Crate,
# avvia prova-ram.ps1 e poi riaccende i servizi che erano attivi, anche in caso di errore.
param(
  [Parameter(Mandatory)][ValidateSet('leggi', 'colore', 'ripristina')][string]$Fase,
  [Parameter(Mandatory)][string]$Modulo,
  [Parameter(Mandatory)][string]$Cartella
)
$ErrorActionPreference = 'Stop'
$null = New-Item -ItemType Directory -Force $Cartella
$log = Join-Path $Cartella 'pausa.log'
function Nota($t) { Add-Content $log ((Get-Date -Format 'HH:mm:ss ') + $t) }
$fermati = @()
$esito = 3
Nota "--- fase $Fase"
try {
  foreach ($n in 'ArmouryCrateService', 'SONiXDDRService') {
    $s = Get-Service | Where-Object { $_.Name -eq $n -or $_.DisplayName -eq $n } | Select-Object -First 1
    if (-not $s) { Nota "$n non trovato"; continue }
    if ($s.Status -ne 'Running') { Nota "$n era gia' fermo"; continue }
    $fermati += $s.Name
    Stop-Service -Name $s.Name
    (Get-Service -Name $s.Name).WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
    Nota "$n fermato"
  }
  Get-Process -Name 'ArmouryCrate' -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 8
  if (Get-Process -Name 'ArmouryCrate' -ErrorAction SilentlyContinue) { throw 'Armoury Crate e'' ripartito lo stesso' }
  & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'prova-ram.ps1') -Fase $Fase -Modulo $Modulo -Cartella $Cartella
  $esito = $LASTEXITCODE
} catch {
  Nota "Fermato: $_"
} finally {
  foreach ($n in $fermati) {
    try { Start-Service -Name $n; Nota "$n riacceso: $((Get-Service -Name $n).Status)" }
    catch { Nota "$n NON riacceso: $_" }
  }
}
Nota "codice $esito"
exit $esito
