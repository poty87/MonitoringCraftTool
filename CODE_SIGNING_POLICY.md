# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## Cosa viene firmato

Solo i programmi di questo progetto, compilati dal codice di questo repository dal flusso
[Release](.github/workflows/release.yml) di GitHub Actions: l'installer `MonitoringCraftTool_<versione>_x64-setup.exe`
e il programma `monitoring-craft-tool.exe` che contiene. I componenti di altri progetti che l'installer scarica
(LibreHardwareMonitor, PawnIO, .NET) non vengono firmati da noi e mantengono la firma dei loro autori.

## Ruoli

- Autori e revisori: [poty87](https://github.com/poty87)
- Approvatori delle firme: [poty87](https://github.com/poty87)

Ogni richiesta di firma di una release viene approvata a mano. Tutti i membri usano l'autenticazione a più fattori
su GitHub e su SignPath.

## Privacy

Vedi [PRIVACY.md](PRIVACY.md).
