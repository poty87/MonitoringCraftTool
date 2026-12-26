<#
  MonitoringCraftTool - profili d'uso del PC.

  Le azioni che toccano la GPU (blocco delle frequenze con nvidia-smi) richiedono i privilegi di
  amministratore. L'installer (che gira gia' come amministratore) registra un'attivita' pianificata
  per ogni azione, con "privilegi piu' elevati" e avviabile da qualsiasi utente: l'app la lancia con
  Start-ScheduledTask, cosi' i bottoni funzionano senza la richiesta UAC ogni volta.

  -Action Install    registra le attivita' pianificate e la cartella delle impostazioni (installer)
  -Action Uninstall  le rimuove (disinstallazione)
  -Action GpuFissa   blocca le frequenze di core e memorie (valori in profili\gpu-fissa.txt) e resta
                     a sorvegliare l'app: se MonitoringCraftTool si chiude o va in crash, sblocca la GPU
  -Action GpuAuto    toglie il blocco: la GPU torna a regolarsi da sola

  Perche': durante la generazione dei token il driver NVIDIA tiene la GPU in risparmio (core 800-1400 MHz,
  memorie a meta'); bloccando core e memorie la scrittura con llama.cpp e' circa il 30% piu' veloce.
  A vuoto pero' la scheda consuma molto di piu': il blocco va tolto quando l'LLM non lavora.

  L'esito di ogni azione finisce in %ProgramData%\MonitoringCraftTool\profili\stato.json,
  che l'app legge per mostrare lo stato dei bottoni.
#>
param(
    [ValidateSet('Install', 'Uninstall', 'GpuFissa', 'GpuAuto')][string]$Action = 'GpuAuto'
)

$ErrorActionPreference = 'Stop'
$Root = Join-Path $env:ProgramData 'MonitoringCraftTool\profili'
$StateFile = Join-Path $Root 'stato.json'
$LogFile = Join-Path $Root 'profili.log'
$GpuFile = Join-Path $Root 'gpu-fissa.txt'
$TaskPrefix = 'MonitoringCraftTool - '
$Actions = @('GpuFissa', 'GpuAuto')

function Log([string]$m) {
    try {
        New-Item -ItemType Directory -Force -Path $Root | Out-Null
        if ((Test-Path $LogFile) -and (Get-Item $LogFile).Length -gt 512KB) { Remove-Item $LogFile -Force }
        Add-Content -Path $LogFile -Value ("{0:yyyy-MM-dd HH:mm:ss} [{1}] {2}" -f (Get-Date), $Action, $m) -Encoding UTF8
    } catch {}
}

function Get-BootTime {
    try { return (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToString('o') } catch { return '' }
}

function Read-State {
    $s = [ordered]@{ gpu_fissa = $false; gpu_mhz = 0; mem_mhz = 0; segui_curva = $false; token = ''; boot = ''; ultimo = ''; esito = ''; ok = $true; quando = '' }
    if (Test-Path $StateFile) {
        try {
            $j = Get-Content $StateFile -Raw -Encoding UTF8 | ConvertFrom-Json
            foreach ($p in $j.PSObject.Properties) { $s[$p.Name] = $p.Value }
        } catch {}
    }
    return $s
}

function Write-State($s, [string]$esito, [bool]$ok) {
    $s.ultimo = $Action
    $s.esito = $esito
    $s.ok = $ok
    $s.quando = (Get-Date).ToString('o')
    $s.boot = Get-BootTime
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    ($s | ConvertTo-Json) | Set-Content -Path $StateFile -Encoding UTF8
    Log $esito
}

function Find-NvidiaSmi {
    $c = Get-Command nvidia-smi.exe -ErrorAction SilentlyContinue
    if ($c) { return $c.Source }
    foreach ($p in @("$env:SystemRoot\System32\nvidia-smi.exe", "$env:ProgramFiles\NVIDIA Corporation\NVSMI\nvidia-smi.exe")) {
        if (Test-Path $p) { return $p }
    }
    throw 'nvidia-smi non trovato: serve il driver NVIDIA.'
}

function Invoke-Smi([string[]]$a) {
    $smi = Find-NvidiaSmi
    $out = & $smi @a 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "nvidia-smi $($a -join ' '): $($out.Trim())" }
    return $out.Trim()
}

function Get-MaxGpuClock {
    $v = Invoke-Smi @('--query-gpu=clocks.max.graphics,clocks.max.memory', '--format=csv,noheader,nounits')
    $p = (($v -split "`r?`n")[0]) -split ','
    return @([int]$p[0].Trim(), [int]$p[1].Trim())
}

# gpu-fissa.txt: "core,memorie" in MHz (es. 1965,9751). Valori fuori scala: si usa il massimo della scheda.
function Read-GpuTarget($max) {
    $core = $max[0]; $mem = $max[1]
    if (Test-Path $GpuFile) {
        $p = (Get-Content $GpuFile -Raw).Trim() -split '[,;\s]+'
        $n = 0
        if ($p.Count -ge 1 -and [int]::TryParse($p[0], [ref]$n) -and $n -ge 300 -and $n -le $max[0]) { $core = $n }
        if ($p.Count -ge 2 -and [int]::TryParse($p[1], [ref]$n) -and $n -ge 300 -and $n -le $max[1]) { $mem = $n }
    }
    return @($core, $mem)
}

function Unlock-Gpu {
    Invoke-Smi @('--reset-gpu-clocks') | Out-Null
    try { Invoke-Smi @('--reset-memory-clocks') | Out-Null } catch { Log "Memorie: $($_.Exception.Message)" }
}

function Register-Tasks {
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    # Gli utenti possono scrivere la frequenza scelta; lo script la controlla prima di usarla.
    try {
        $acl = Get-Acl $Root
        $rule = New-Object System.Security.AccessControl.FileSystemAccessRule((New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-545')), 'Modify', 'ContainerInherit,ObjectInherit', 'None', 'Allow')
        $acl.AddAccessRule($rule)
        Set-Acl -Path $Root -AclObject $acl
    } catch { Log "ACL: $($_.Exception.Message)" }

    $principal = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Highest   # gruppo Users
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances Parallel
    $instDir = Split-Path $PSScriptRoot -Parent
    $exe = Get-ChildItem -Path $instDir -Filter *.exe -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -notmatch 'uninstall' } | Select-Object -First 1
    foreach ($a in $Actions) {
        # Le attivita' le avvia il programma stesso (--gpu-task), che lancia lo script senza finestra:
        # powershell.exe avviato da un'attivita' mostrava per un attimo una finestra blu.
        if ($exe) {
            $act = New-ScheduledTaskAction -Execute $exe.FullName -Argument "--gpu-task $a" -WorkingDirectory $instDir
        } else {
            $arg = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$PSCommandPath`" -Action $a"
            $act = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument $arg
        }
        Register-ScheduledTask -TaskName ($TaskPrefix + $a) -Action $act -Principal $principal -Settings $settings -Force | Out-Null
        # Chiunque puo' avviare l'attivita' (lettura + esecuzione), senza poterla modificare.
        try {
            $svc = New-Object -ComObject 'Schedule.Service'
            $svc.Connect()
            $t = $svc.GetFolder('\').GetTask($TaskPrefix + $a)
            $sd = $t.GetSecurityDescriptor(0xF)
            if ($sd -notmatch '\(A;;GRGX;;;AU\)') { $t.SetSecurityDescriptor($sd + '(A;;GRGX;;;AU)', 0) }
        } catch { Log "Permessi attivita' ${a}: $($_.Exception.Message)" }
    }
    # Profili GPU (curva tensione/frequenza) e luci delle RAM: li applica il programma stesso.
    if ($exe) {
        foreach ($p in @(@('GpuProfilo', '--gpu-apply'), @('Ram', '--ram-apply'))) {
            $name = $TaskPrefix + $p[0]
            $act = New-ScheduledTaskAction -Execute $exe.FullName -Argument $p[1] -WorkingDirectory $instDir
            $gs = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Minutes 2) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances Queue
            Register-ScheduledTask -TaskName $name -Action $act -Principal $principal -Settings $gs -Force | Out-Null
            try {
                $svc = New-Object -ComObject 'Schedule.Service'
                $svc.Connect()
                $t = $svc.GetFolder('\').GetTask($name)
                $sd = $t.GetSecurityDescriptor(0xF)
                if ($sd -notmatch '\(A;;GRGX;;;AU\)') { $t.SetSecurityDescriptor($sd + '(A;;GRGX;;;AU)', 0) }
            } catch { Log "Permessi attivita' $($p[0]): $($_.Exception.Message)" }
        }

        # Avvio all'accesso: la voce Run del registro puo' restare minuti in coda dietro agli altri
        # programmi. Il programma esce subito se "Avvia con il computer" e' spento.
        try {
            $act = New-ScheduledTaskAction -Execute $exe.FullName -Argument '--autostart --autostart-task' -WorkingDirectory $instDir
            $trigger = New-ScheduledTaskTrigger -AtLogOn
            $trigger.Delay = 'PT3S'
            $user = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Limited
            $as = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances Parallel -Priority 5
            Register-ScheduledTask -TaskName ($TaskPrefix + 'Avvio') -Action $act -Trigger $trigger -Principal $user -Settings $as -Force | Out-Null
        } catch { Log "Attivita' Avvio: $($_.Exception.Message)" }
    } else { Log "Programma non trovato in ${instDir}: profili GPU non disponibili" }
    Log 'Attivita'' pianificate registrate'
}

try {
    switch ($Action) {
        'Install' { Register-Tasks }
        'Uninstall' {
            foreach ($a in $Actions + @('GpuProfilo', 'Ram', 'Avvio')) { Unregister-ScheduledTask -TaskName ($TaskPrefix + $a) -Confirm:$false -ErrorAction SilentlyContinue }
            try { $s = Read-State; if ($s.gpu_fissa) { Unlock-Gpu } } catch {}
            Remove-Item -Recurse -Force $Root -ErrorAction SilentlyContinue
        }
        'GpuFissa' {
            $s = Read-State
            # Chiedendo il massimo della scheda il driver si ferma al punto piu' alto della curva
            # tensione/frequenza attiva: il blocco segue da solo il profilo di Afterburner applicato.
            $t = Read-GpuTarget (Get-MaxGpuClock)
            Invoke-Smi @("--lock-gpu-clocks=$($t[0]),$($t[0])") | Out-Null
            $memNote = ''
            try { Invoke-Smi @("--lock-memory-clocks=$($t[1]),$($t[1])") | Out-Null } catch { $memNote = ' (memorie non bloccate)'; Log $_.Exception.Message }
            $token = [guid]::NewGuid().ToString()
            $s.gpu_fissa = $true
            $s.gpu_mhz = $t[0]
            $s.mem_mhz = $t[1]
            $s.token = $token
            $max = Get-MaxGpuClock
            $s.segui_curva = ($t[0] -eq $max[0])
            if ($s.segui_curva) {
                Write-State $s "GPU bloccata al massimo della curva attiva (profilo di Afterburner)$memNote" $true
            } else {
                Write-State $s "GPU bloccata: core $($t[0]) MHz, memorie $($t[1]) MHz$memNote" $true
            }

            # Sorveglianza: se l'app non c'e' piu' (chiusa o in crash) la GPU torna automatica.
            # Finisce da sola quando un'altra azione cambia lo stato.
            $gone = 0
            while ($true) {
                Start-Sleep -Seconds 5
                $cur = Read-State
                if (-not $cur.gpu_fissa -or $cur.token -ne $token) { break }
                if (Get-Process -Name 'monitoring-craft-tool', 'MonitoringCraftTool' -ErrorAction SilentlyContinue) { $gone = 0; continue }
                $gone++
                if ($gone -ge 2) {
                    Unlock-Gpu
                    $cur.gpu_fissa = $false
                    $cur.gpu_mhz = 0
                    $Action = 'GpuAuto'
                    Write-State $cur 'App chiusa: GPU di nuovo automatica' $true
                    break
                }
            }
        }
        'GpuAuto' {
            $s = Read-State
            Unlock-Gpu
            $s.gpu_fissa = $false
            $s.gpu_mhz = 0
            Write-State $s 'GPU di nuovo automatica' $true
        }
    }
    exit 0
} catch {
    $msg = $_.Exception.Message
    if ($Action -in $Actions) { Write-State (Read-State) "Errore: $msg" $false } else { Log "Errore: $msg" }
    exit 1
}
