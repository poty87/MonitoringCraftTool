# Privacy

MonitoringCraftTool funziona sul tuo PC e non invia dati personali a nessuno.

- **Sensori e registri**: restano sul PC (cartelle `%APPDATA%\MonitoringCraftTool`, `%ProgramData%\MonitoringCraftTool`
  e quella scelta per i registri).
- **Aggiornamenti**: l'app chiede a GitHub (`github.com/poty87/MonitoringCraftTool/releases`) se c'è una versione nuova,
  solo quando lo chiedi da Impostazioni. GitHub vede l'indirizzo IP, come per qualsiasi download.
- **Hindsight**: se premi il pulsante per controllarne la versione, l'app chiede a `pypi.org` l'elenco delle versioni pubblicate;
  se la installi, i pacchetti si scaricano da lì. Ricordi e chat non escono dal PC.
- **Installazione**: l'installer scarica da Microsoft (.NET) e da GitHub (LibreHardwareMonitor) i componenti che mancano.
- **Modelli locali**: le modalità IA e gioco parlano solo con programmi sul tuo PC (`127.0.0.1`: Unsloth Studio, Ollama,
  LM Studio, Hindsight, llama.cpp). Le chiavi API che leggono restano sul PC.

Nessuna statistica d'uso, nessun tracciamento.
