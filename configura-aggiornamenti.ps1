# Crea (una sola volta) la chiave che firma gli aggiornamenti di MonitoringCraftTool,
# la salva come secret del repository GitHub e scrive la chiave PUBBLICA in
# chiave-pubblica-aggiornamenti.txt (va messa in tauri.conf.json; non e' segreta).
# La chiave privata resta solo su questo PC (%USERPROFILE%\.tauri) e nei secret di GitHub.
$ErrorActionPreference = 'Stop'
$repo = 'poty87/MonitoringCraftTool'
$dir  = Join-Path $env:USERPROFILE '.tauri'
$key  = Join-Path $dir 'MonitoringCraftTool.key'
$pwf  = Join-Path $dir 'MonitoringCraftTool.password.txt'
$env:Path += ";$env:ProgramFiles\GitHub CLI;$env:ProgramFiles\Git\cmd;$env:USERPROFILE\.cargo\bin"

if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
    Write-Host 'Installo tauri-cli (qualche minuto)...'
    cargo install tauri-cli --version '^2' --locked
}
New-Item -ItemType Directory -Force -Path $dir | Out-Null

if (Test-Path $key) {
    Write-Host "La chiave esiste gia': $key (la riuso)."
    $pw = (Get-Content $pwf -Raw).Trim()
} else {
    $bytes = New-Object byte[] 24
    (New-Object Security.Cryptography.RNGCryptoServiceProvider).GetBytes($bytes)
    $pw = -join ($bytes | ForEach-Object { $_.ToString('x2') })
    Set-Content -Path $pwf -Value $pw -NoNewline
    cargo tauri signer generate -w $key -p $pw --ci
    if ($LASTEXITCODE -ne 0) { throw 'Generazione della chiave non riuscita.' }
}

Write-Host 'Salvo i secret su GitHub...'
gh secret set TAURI_SIGNING_PRIVATE_KEY --repo $repo --body ((Get-Content $key -Raw).Trim())
if ($LASTEXITCODE -ne 0) { throw 'gh secret set non riuscito (sei collegato con gh auth login?).' }
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo $repo --body $pw
if ($LASTEXITCODE -ne 0) { throw 'gh secret set non riuscito.' }

$pub = (Get-Content "$key.pub" -Raw).Trim()
Set-Content -Path (Join-Path $PSScriptRoot 'chiave-pubblica-aggiornamenti.txt') -Value $pub -NoNewline
Write-Host ''
Write-Host 'Fatto. Secret salvati su GitHub.'
Write-Host "Chiave privata e password: $dir (fanne una copia di sicurezza)."
Write-Host 'Chiave pubblica scritta in chiave-pubblica-aggiornamenti.txt'
