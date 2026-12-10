; Hook dell'installer NSIS generato da Tauri.
; Dopo l'installazione scarica e configura LibreHardwareMonitor; alla disinstallazione lo rimuove.

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Scarico e configuro LibreHardwareMonitor (sensori di tensioni, temperature e ventole)..."
  nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\scripts\setup-lhm.ps1" -Mode Install'
  Pop $0
  ${If} $0 != 0
    DetailPrint "LibreHardwareMonitor non installato (codice $0). Potrai installarlo dall'app."
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Rimuovo LibreHardwareMonitor installato da MonitoringCraftTool..."
  nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\scripts\setup-lhm.ps1" -Mode Uninstall'
  Pop $0
!macroend
