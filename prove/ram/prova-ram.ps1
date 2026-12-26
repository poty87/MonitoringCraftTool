# Prova controllata delle luci RAM. Da avviare come amministratore con Windows PowerShell 5.1.
param(
  [Parameter(Mandatory)][ValidateSet('leggi', 'colore', 'ripristina')][string]$Fase,
  [Parameter(Mandatory)][string]$Modulo,
  [Parameter(Mandatory)][string]$Cartella,
  [ValidateRange(0, 255)][int]$Rosso = 128,
  [ValidateRange(0, 255)][int]$Verde = 0,
  [ValidateRange(0, 255)][int]$Blu = 255
)
$ErrorActionPreference = 'Stop'
$null = New-Item -ItemType Directory -Force $Cartella
$log = Join-Path $Cartella 'prova-ram.log'
try {
  $atteso = '91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5'
  if ((Get-FileHash $Modulo -Algorithm SHA256).Hash -ne $atteso) { throw 'Modulo SMBus diverso da quello previsto' }
  $aperti = Get-Process | Where-Object { $_.ProcessName -match '^(ArmouryCrate$|ArmouryCrate\.exe|Core ?Temp|aquasuite|LightingService|OpenRGB|cpuz|HWiNFO|Thaiphoon)' }
  if ($aperti) { throw ('Da chiudere prima: ' + (($aperti.ProcessName | Sort-Object -Unique) -join ', ')) }
  Add-Type -TypeDefinition (Get-Content -Raw -Encoding UTF8 (Join-Path $PSScriptRoot 'ProvaRam.cs'))
  if ([ProvaRam.Avvio]::Esegui($Modulo, $Cartella, $Fase, $Rosso, $Verde, $Blu)) { exit 0 }
  exit 1
} catch {
  Add-Content $log ('ESITO: non avviato. ' + $_)
  exit 2
}
