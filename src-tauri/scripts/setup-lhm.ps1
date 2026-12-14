<#
  MonitoringCraftTool - installazione e avvio di LibreHardwareMonitor (LHM)

  -Mode Install    (se manca, o con -Force) scarica l'ultima versione di LHM, la configura (web server sulla porta 8085,
                   avvio ridotto a icona nella barra), installa se mancano .NET Desktop Runtime e PawnIO
                   e crea un'attivita' pianificata (senza trigger) con cui l'app lo avvia con privilegi
                   elevati senza richieste UAC. Richiede amministratore.
  -Mode Start      avvia LHM se e' installato e non e' gia' attivo.
  -Mode Stop       chiude LHM (lo usa l'app quando esce).
  -Mode Uninstall  ferma LHM, rimuove l'attivita' pianificata e la cartella.

  Registro: %ProgramData%\MonitoringCraftTool\setup-lhm.log
#>
param(
    [ValidateSet('Install', 'Start', 'Stop', 'Uninstall')][string]$Mode = 'Install',
    # Con -Force riscarica LHM anche se e' gia' installato (pulsante "Reinstalla" dell'app)
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Root = Join-Path $env:ProgramData 'MonitoringCraftTool'
$Dir = Join-Path $Root 'LibreHardwareMonitor'
$LogFile = Join-Path $Root 'setup-lhm.log'
$TaskName = 'MonitoringCraftTool LibreHardwareMonitor'
$WebUrl = 'http://127.0.0.1:8085/data.json'

function Log([string]$m) {
    New-Item -ItemType Directory -Force -Path $Root -ErrorAction SilentlyContinue | Out-Null
    $line = "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') $m"
    Write-Host $line
    # Senza privilegi (modalita' Start) il log in ProgramData puo' non essere scrivibile:
    # si scrive nella cartella dell'utente, senza mai interrompere lo script.
    try { Add-Content -Path $LogFile -Value $line -Encoding UTF8 -ErrorAction Stop }
    catch {
        try {
            $u = Join-Path $env:LOCALAPPDATA 'MonitoringCraftTool'
            New-Item -ItemType Directory -Force -Path $u | Out-Null
            Add-Content -Path (Join-Path $u 'setup-lhm.log') -Value $line -Encoding UTF8 -ErrorAction Stop
        } catch { }
    }
}
function Test-Admin {
    ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}
function Test-Web {
    try { Invoke-WebRequest -Uri $WebUrl -UseBasicParsing -TimeoutSec 2 | Out-Null; return $true } catch { return $false }
}
function Get-LhmExe {
    if (-not (Test-Path $Dir)) { return $null }
    Get-ChildItem -Path $Dir -Recurse -Filter 'LibreHardwareMonitor.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
}
function Stop-Lhm {
    $procs = @(Get-Process -Name 'LibreHardwareMonitor' -ErrorAction SilentlyContinue |
        Where-Object { -not $_.Path -or $_.Path.StartsWith($Dir, [StringComparison]::OrdinalIgnoreCase) })
    $procs | Stop-Process -Force -ErrorAction SilentlyContinue
    # Stop-Process non aspetta: finche' il processo non e' chiuso i suoi file restano bloccati.
    $procs | Wait-Process -Timeout 15 -ErrorAction SilentlyContinue
}

# Elimina la cartella di LHM in modo "tutto o niente": prima la rinomina (fallisce se un file
# e' ancora in uso) e solo dopo la cancella. Cosi' non resta mai un'installazione a meta',
# che all'avvio darebbe l'errore 0x80008083 (runtime .NET non trovato).
function Remove-LhmDir {
    if (-not (Test-Path $Dir)) { return $true }
    $trash = "$Dir.old_$([guid]::NewGuid().ToString('N').Substring(0, 8))"
    for ($i = 0; $i -lt 5; $i++) {
        try { Rename-Item -Path $Dir -NewName (Split-Path $trash -Leaf) -ErrorAction Stop; break }
        catch { Start-Sleep -Seconds 2 }
    }
    if (Test-Path $Dir) { Log "Cartella di LHM in uso: non la tocco ($Dir)"; return $false }
    Remove-Item $trash -Recurse -Force -ErrorAction SilentlyContinue
    return $true
}

# Controlla che l'installazione sia completa: elenco dei file scritto dopo l'estrazione
# oppure, per le installazioni vecchie, i file indispensabili della versione .NET.
function Test-LhmIntact($exe) {
    $list = Join-Path $Dir '.mct-files.txt'
    if (Test-Path $list) {
        $missing = @(Get-Content $list | Where-Object { $_ -and -not (Test-Path (Join-Path $Dir $_)) })
        if ($missing.Count) { Log "File mancanti: $($missing[0..([Math]::Min(4, $missing.Count - 1))] -join ', ')"; return $false }
        return $true
    }
    $d = $exe.DirectoryName
    if ((Test-Path (Join-Path $d 'LibreHardwareMonitor.dll')) -and -not (Test-Path (Join-Path $d 'LibreHardwareMonitor.runtimeconfig.json'))) {
        Log 'Manca LibreHardwareMonitor.runtimeconfig.json'
        return $false
    }
    return $true
}

# Imposta le opzioni di LHM nel suo file di configurazione (accanto all'eseguibile).
function Set-LhmConfig([string]$exeDir) {
    $cfg = Join-Path $exeDir 'LibreHardwareMonitor.config'
    if (Test-Path $cfg) {
        [xml]$xml = Get-Content -Path $cfg -Raw
    } else {
        [xml]$xml = '<?xml version="1.0" encoding="utf-8"?><configuration><appSettings></appSettings></configuration>'
    }
    $app = $xml.configuration.SelectSingleNode('appSettings')
    if (-not $app) { $app = $xml.configuration.AppendChild($xml.CreateElement('appSettings')) }
    $wanted = [ordered]@{
        'runWebServerMenuItem' = 'true'   # Remote Web Server attivo
        'listenerPort'         = '8085'
        'startMinMenuItem'     = 'true'   # parte ridotto a icona
        'minTrayMenuItem'      = 'true'   # icona nella barra di sistema
        'minCloseMenuItem'     = 'true'   # la X lo riduce invece di chiuderlo
    }
    foreach ($k in $wanted.Keys) {
        $node = $app.SelectSingleNode("add[@key='$k']")
        if (-not $node) {
            $node = $xml.CreateElement('add')
            $node.SetAttribute('key', $k)
            [void]$app.AppendChild($node)
        }
        $node.SetAttribute('value', $wanted[$k])
    }
    $xml.Save($cfg)
    Log "Configurazione scritta: $cfg"
}

# Le versioni .NET di LHM richiedono il .NET Desktop Runtime della stessa versione principale.
# Non ci si fida di cio' che c'e' sul PC: si controlla la cartella del runtime e, se manca,
# lo si installa (winget se c'e', altrimenti l'installer ufficiale scaricato da Microsoft).
function Test-DesktopRuntime([string]$v) {
    $roots = @("$env:ProgramFiles\dotnet")
    try {
        $reg = Get-ItemProperty 'HKLM:\SOFTWARE\dotnet\Setup\InstalledVersions\x64' -ErrorAction Stop
        if ($reg.InstallLocation) { $roots += $reg.InstallLocation.TrimEnd('\') }
    } catch { }
    foreach ($r in $roots | Select-Object -Unique) {
        $fx = Join-Path $r 'shared\Microsoft.WindowsDesktop.App'
        $hostfxr = Join-Path $r 'host\fxr'
        if ((Test-Path $hostfxr) -and @(Get-ChildItem $fx -Directory -Filter "$v.*" -ErrorAction SilentlyContinue).Count) { return $true }
    }
    return $false
}

# Versione principale di .NET richiesta da LHM, letta dal suo runtimeconfig.json (vuota = .NET Framework).
function Get-LhmDotNetVersion([string]$exeDir) {
    $rc = Join-Path $exeDir 'LibreHardwareMonitor.runtimeconfig.json'
    if (-not (Test-Path $rc)) { return '' }
    $j = Get-Content $rc -Raw | ConvertFrom-Json
    $fw = @($j.runtimeOptions.framework) + @($j.runtimeOptions.frameworks) | Where-Object { $_ } | Select-Object -First 1
    if ($fw.version -match '^(\d+)\.') { return $Matches[1] }
    return ''
}

function Ensure-DotNet([string]$v) {
    if (-not $v) { return }
    if (Test-DesktopRuntime $v) { Log ".NET Desktop Runtime $v presente"; return }
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        Log "Installo .NET Desktop Runtime $v con winget..."
        try {
            & winget install --id "Microsoft.DotNet.DesktopRuntime.$v" -e --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null
            Log "winget terminato con codice $LASTEXITCODE"
        } catch { Log "winget non riuscito: $($_.Exception.Message)" }
        if (Test-DesktopRuntime $v) { Log ".NET Desktop Runtime $v installato"; return }
    }
    Log "Scarico l'installer ufficiale di .NET Desktop Runtime $v da Microsoft..."
    $exe = Join-Path $env:TEMP "windowsdesktop-runtime-$v-win-x64.exe"
    Invoke-WebRequest -Uri "https://aka.ms/dotnet/$v.0/windowsdesktop-runtime-win-x64.exe" -OutFile $exe -UseBasicParsing
    $p = Start-Process -FilePath $exe -ArgumentList '/install', '/quiet', '/norestart' -Wait -PassThru
    Remove-Item $exe -Force -ErrorAction SilentlyContinue
    Log "Installer .NET terminato con codice $($p.ExitCode)"
    if (-not (Test-DesktopRuntime $v)) { throw ".NET Desktop Runtime $v non installato: LibreHardwareMonitor non potra' partire" }
    Log ".NET Desktop Runtime $v installato"
}

# Driver PawnIO usato dalle versioni recenti di LHM per leggere i sensori (se non c'e', LHM lo chiede).
function Ensure-PawnIO {
    if (Get-Service -Name 'PawnIO' -ErrorAction SilentlyContinue) { Log 'Driver PawnIO gia'' presente'; return }
    Log 'Installo il driver PawnIO con winget...'
    try {
        & winget install --id 'namazso.PawnIO' -e --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null
        Log "winget terminato con codice $LASTEXITCODE"
    } catch { Log "PawnIO non installato da qui: LHM lo proporra' al primo avvio." }
}

function Register-LhmTask([string]$exePath) {
    $action = New-ScheduledTaskAction -Execute $exePath -WorkingDirectory (Split-Path $exePath)
    # Nessun avvio automatico all'accesso: LHM lo avvia l'app quando parte (e lo chiude quando
    # esce). L'attivita' serve solo per avviarlo con i privilegi necessari senza chiedere ogni volta l'UAC.
    $principal = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Highest   # gruppo Users
    # Priorita' 3 (sopra il normale): il predefinito delle attivita' e' 7 (sotto il normale) e con
    # un LLM che satura la CPU LHM restava indietro, il suo web server non rispondeva in tempo.
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew -Priority 3
    Register-ScheduledTask -TaskName $TaskName -Action $action -Principal $principal -Settings $settings -Force | Out-Null
    # L'app gira senza privilegi: deve poter avviare l'attivita' (lettura + esecuzione, non modifica).
    # Senza questo, dopo un riavvio del PC l'app non riusciva ad accendere LHM.
    try {
        $svc = New-Object -ComObject 'Schedule.Service'
        $svc.Connect()
        $t = $svc.GetFolder('\').GetTask($TaskName)
        $sd = $t.GetSecurityDescriptor(0xF)
        if ($sd -notmatch '\(A;;GRGX;;;AU\)') { $t.SetSecurityDescriptor($sd + '(A;;GRGX;;;AU)', 0) }
    } catch { Log "Permessi dell'attivita': $($_.Exception.Message)" }
    Log "Attivita' pianificata creata: $TaskName"
}

function Start-Lhm {
    if (Test-Web) { Log 'LHM e'' gia'' attivo'; return $true }
    $exe = Get-LhmExe
    if (-not $exe) { Log 'LHM non e'' installato'; return $false }
    try { Start-ScheduledTask -TaskName $TaskName; Log 'Avviato tramite attivita'' pianificata' }
    catch {
        Log "Attivita' non avviabile ($($_.Exception.Message)), avvio diretto"
        Start-Process -FilePath $exe.FullName -WorkingDirectory $exe.DirectoryName -Verb RunAs
    }
    for ($i = 0; $i -lt 20; $i++) { Start-Sleep -Seconds 1; if (Test-Web) { Log 'Web server di LHM raggiungibile'; return $true } }
    Log 'Web server di LHM non ancora raggiungibile: in LHM controlla Options > Remote Web Server > Run'
    return $false
}

try {
    switch ($Mode) {
        'Install' {
            if (-not (Test-Admin)) { throw 'Servono i privilegi di amministratore' }
            Log '=== Installazione LibreHardwareMonitor ==='
            $existing = Get-LhmExe
            if ($existing -and -not $Force -and -not (Test-LhmIntact $existing)) {
                Log 'Installazione di LHM incompleta: la riscarico'
                $Force = $true
            }
            if ($existing -and -not $Force) {
                # Aggiornamento dell'app: LHM c'e' gia', si controllano solo configurazione e avvio.
                Log "Gia' installato in $($existing.DirectoryName): controllo componenti, configurazione e avvio"
                Ensure-DotNet (Get-LhmDotNetVersion $existing.DirectoryName)
                Ensure-PawnIO
                Set-LhmConfig $existing.DirectoryName
                Register-LhmTask $existing.FullName
                [void](Start-Lhm)
                Log '=== Fine ==='
                exit 0
            }
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            $rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/LibreHardwareMonitor/LibreHardwareMonitor/releases/latest' -Headers @{ 'User-Agent' = 'MonitoringCraftTool' }
            $zips = @($rel.assets | Where-Object { $_.name -like '*.zip' -and $_.name -notmatch 'MonitorLib' })
            # Preferenza: .NET Framework (gia' in Windows), poi la .NET piu' recente.
            $asset = $zips | Where-Object { $_.name -match 'Framework|net4' } | Select-Object -First 1
            if (-not $asset) { $asset = $zips | Sort-Object { if ($_.name -match 'NET\.?(\d+)') { [int]$Matches[1] } else { 0 } } -Descending | Select-Object -First 1 }
            if (-not $asset) { throw "Nessun pacchetto .zip trovato nella release $($rel.tag_name)" }
            Log "Versione $($rel.tag_name), pacchetto $($asset.name)"

            $tmp = Join-Path $env:TEMP "lhm_$([guid]::NewGuid().ToString('N')).zip"
            Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $tmp -UseBasicParsing
            Stop-Lhm
            if (Test-Path $Dir) {
                # conserva la configurazione esistente
                Get-ChildItem $Dir -Recurse -Filter 'LibreHardwareMonitor.config' | Select-Object -First 1 | Copy-Item -Destination (Join-Path $Root 'lhm.config.bak') -Force
                if (-not (Remove-LhmDir)) { throw 'LibreHardwareMonitor e'' ancora in esecuzione: chiudilo e riprova' }
            }
            Expand-Archive -Path $tmp -DestinationPath $Dir -Force
            Remove-Item $tmp -Force
            # elenco dei file installati, per accorgersi in futuro di un'installazione rovinata
            Get-ChildItem $Dir -Recurse -File | ForEach-Object { $_.FullName.Substring($Dir.Length + 1) } |
                Set-Content -Path (Join-Path $Dir '.mct-files.txt') -Encoding UTF8
            $exe = Get-LhmExe
            if (-not $exe) { throw 'LibreHardwareMonitor.exe non trovato nel pacchetto' }
            $bak = Join-Path $Root 'lhm.config.bak'
            if (Test-Path $bak) { Copy-Item $bak (Join-Path $exe.DirectoryName 'LibreHardwareMonitor.config') -Force }
            Get-ChildItem $Dir -Recurse | Unblock-File -ErrorAction SilentlyContinue
            Log "Installato in $($exe.DirectoryName)"

            Ensure-DotNet (Get-LhmDotNetVersion $exe.DirectoryName)
            Ensure-PawnIO
            Set-LhmConfig $exe.DirectoryName
            Register-LhmTask $exe.FullName
            [void](Start-Lhm)
            Log '=== Fine installazione ==='
        }
        'Start' { if (-not (Start-Lhm)) { exit 2 } }
        'Stop' {
            # Chiamato dall'app quando esce: termina l'attivita' (e quindi LHM) senza chiedere l'UAC.
            Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
            Stop-Lhm
        }
        'Uninstall' {
            Log '=== Rimozione LibreHardwareMonitor ==='
            Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false -ErrorAction SilentlyContinue
            Stop-Lhm
            if (Remove-LhmDir) { Log 'Rimosso' }
        }
    }
    exit 0
} catch {
    Log "ERRORE: $($_.Exception.Message)"
    exit 1
}
