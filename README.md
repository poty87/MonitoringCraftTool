# MonitoringCraftTool

App desktop per Windows che riunisce in un unico programma, leggero e ordinato,
tutto ciò che oggi richiede Gestione attività, MSI Afterburner e HWiNFO.

[⬇ Download](https://github.com/poty87/MonitoringCraftTool/releases/latest) · [☕ Offrimi un caffè](https://buymeacoffee.com/poty87) · [PayPal](https://paypal.me/poty87)

- **Schede per componente**: CPU, GPU, Memoria, Scheda madre, Alimentatore, Archiviazione, Rete, LLM.
  In ogni scheda i sensori sono divisi per categoria: temperature, tensioni, frequenze,
  carico, consumi, correnti, ventole, dati, velocità…, con valore attuale, minimo e massimo.
- **Dashboard personalizzabile**: premi ☆ accanto a un sensore per aggiungerlo.
  Ogni riquadro può mostrare il grafico (1 min, 5 min, 15 min, 1 ora) e si riordina trascinandolo.
  Senza grafico il riquadro diventa piccolo. I riquadri sono colorati in modo tenue in base al componente
  (CPU blu, GPU verde, memoria viola, scheda madre arancio, alimentatore lime, dischi giallo, rete turchese, LLM rosa);
  il pallino nel riquadro permette di scegliere un altro colore (18 disponibili) o nessuno.
  I riquadri si riordinano trascinandoli per l'intestazione.
- **Allarmi**: la campanella di un riquadro imposta una soglia (sopra o sotto un valore, es. VRAM ≥ 80 °C).
  Quando scatta arrivano una notifica di Windows (ripetuta ogni minuto), un segnale acustico e una barra
  rossa nell'app, da cui si può posticipare di 15 minuti o di un'ora. Funziona anche con l'app nella tray.
- **Rete**: in cima alla scheda le velocità di download e upload di ogni scheda di rete fisica;
  le schede virtuali e di sistema sono raggruppate in fondo.
- **Alimentatore**: con un Corsair HXi o RMi collegato via USB, tensioni, correnti e watt delle linee +12, +5 e +3,3 V,
  potenza totale, carico, temperature, ventola, ore di funzionamento e tipo di protezione (single o multi rail).
  Le letture arrivano da LibreHardwareMonitor: se colleghi il cavo a PC acceso, riavvia l'app.
- **Grafici storici**: l'app tiene in memoria l'ultima ora di tutti i sensori. Il pulsante
  con la linea accanto a un sensore apre il suo grafico direttamente nella scheda.
- **Registrazione su file**: scheda *Registrazione* → *Avvia*. Registra sempre tutti i sensori,
  non solo quelli della dashboard. Vedi sotto come è protetta dai crash.
- **Backup della dashboard**: dashboard e impostazioni sono salvate su file a ogni modifica, con copie di
  backup automatiche (le ultime 5) ripristinabili dalla scheda *Impostazioni*, più esporta/importa su file.
- **Aggiornamenti dall'app**: all'avvio l'app controlla se su GitHub c'è una versione nuova e la installa
  con un clic. I pacchetti sono firmati e l'app rifiuta quelli non firmati con la chiave del progetto.
- **Scheda LLM**: modelli caricati in Ollama, LM Studio, llama.cpp o Strata, con memoria occupata in VRAM e RAM,
  contesto, quantizzazione e consumo del processo. Per llama.cpp l'app trova da sola ogni `llama-server`
  in esecuzione (anche quelli avviati da Unsloth Studio o da agent) e mostra per l'ultima richiesta:
  contesto usato/totale, token del prompt con velocità di lettura, token generati con velocità media.
  Prompt e velocità di lettura richiedono che `llama-server` sia avviato con `--metrics`; senza, l'app stima
  token generati e velocità dall'avanzamento degli slot. Per **Strata** (anche quello che Unsloth Studio avvia
  su una porta a caso) trova il server, ne legge la chiave e mostra gli stessi dati più le bozze MTP accettate.

## Installazione

Scarica `MonitoringCraftTool_x.y.z_x64-setup.exe` dalla pagina **Releases** del repository e avvialo.
L'installer chiede i permessi di amministratore e poi, da solo:

1. installa l'app;
2. scarica l'ultima versione di **LibreHardwareMonitor** (il componente open source che legge tensioni,
   temperature, ventole e consumi tramite driver) in `C:\ProgramData\MonitoringCraftTool\LibreHardwareMonitor`;
3. controlla che ci siano il .NET Desktop Runtime e il driver PawnIO richiesti da LibreHardwareMonitor e,
   se mancano, li installa (winget oppure, per .NET, l'installer ufficiale scaricato da Microsoft);
4. lo configura (web server locale sulla porta 8085, avvio ridotto a icona nella barra di sistema);
5. crea un'attività pianificata con cui l'app lo avvia con i permessi necessari, senza richieste UAC.

LibreHardwareMonitor si avvia insieme all'app e si chiude quando esci. In *Impostazioni → Avvio* puoi
attivare **Avvia con il computer**: l'app parte all'accesso ridotta a icona nella barra di sistema e la X la
nasconde lì invece di chiuderla (per uscire: *Esci* dal menu dell'icona).

Se al momento dell'installazione non c'era connessione, l'app mostra il pulsante
**Scarica e installa LibreHardwareMonitor** nelle schede dei componenti. Il registro dell'operazione è in
`C:\ProgramData\MonitoringCraftTool\setup-lhm.log`. Disinstallando l'app viene rimosso anche LibreHardwareMonitor.

Senza LibreHardwareMonitor l'app mostra comunque carico CPU, RAM, dischi, rete e GPU NVIDIA (dal driver).
In basso a sinistra c'è lo stato di ogni fonte dati (pallino verde = attiva).

## Compilare dai sorgenti

Requisiti: [Rust](https://rustup.rs), Microsoft C++ Build Tools ("Sviluppo di applicazioni desktop con C++"), WebView2 (già in Windows 10/11).

- `avvia.bat`: compila e avvia l'app (la prima volta richiede qualche minuto).
- `crea-installer.bat`: crea l'installer in `target\release\bundle\nsis`.
- Su GitHub: ogni pull request viene compilata e testata su Windows (`ci.yml`). A ogni push su `main`, se la versione in
  `src-tauri/tauri.conf.json` è nuova, GitHub compila l'installer e lo pubblica nelle Releases (`release.yml`).
  Per pubblicare una nuova versione basta quindi aumentare il numero di versione.

## Registrazione resistente ai crash

- Formato CSV con separatore `;` e virgola decimale: si apre direttamente con Excel.
- File in `Documenti\MonitoringCraftTool\Registrazioni\MCT_data_ora.csv` (uno per sessione).
- Ogni riga è scritta sul disco con un'unica operazione appena il campione è pronto; ogni 5 secondi il file
  viene forzato fisicamente sul disco (fsync). In caso di blocco del PC o schermata blu si perdono al massimo
  gli ultimi secondi e, nel caso peggiore, resta a metà solo l'ultima riga: il resto del file è leggibile.
- Si può scrivere una riga a ogni campione oppure ogni 2, 5, 10 o 60 campioni.
- Ogni riga contiene tutti i sensori più i processi che usano più CPU. Se compaiono sensori nuovi
  (per esempio un modello LLM caricato) si continua in `MCT_data_ora_parte2.csv`, che li comprende.
- Accanto al CSV c'è `MCT_data_ora_info.txt`: PC, hardware rilevato e descrizione di ogni colonna.
  Per far analizzare un problema a Claude basta allegare i due file.

## Regolazioni

La scheda si adatta al PC dove è installata: le funzioni che lì non possono funzionare restano visibili ma spente,
con il motivo (le funzioni della GPU servono una scheda NVIDIA; le modalità almeno un programma per modelli locali:
Unsloth Studio, Ollama o LM Studio). Lo stesso vale per il menu dell'icona nella barra di sistema.

I **profili della GPU** si creano e modificano nell'app (Nuovo profilo / Modifica): frequenza massima e tensione a
cui raggiungerla (curva piatta oltre quella tensione, come l'undervolt di Afterburner), scostamento delle memorie e
limite di potenza. Si possono anche importare da Afterburner, che poi non serve più.

La pagina **Regolazioni** ha quattro schede: **Overclock GPU** (profili, curva, frequenze fisse), **Raffreddamento** (ventole), **IA locale** (modalità gioco e IA) e **Luci** (tastiera, mouse e scheda madre). Modalità, GPU e ventole sono anche nel menu dell'icona nella barra di sistema:

- **Modalità IA**: accende, se sono spenti, il server di Unsloth Studio senza finestra
  (`%USERPROFILE%\.unsloth\studio\...\unsloth.exe studio --api-only`) e carica il modello scelto
  nella scheda. L'elenco dei modelli installati arriva da Studio; si può scegliere un modello (con le impostazioni
  salvate nel suo ingranaggio) oppure una configurazione importata da `profiles.json` di local-llm (quantizzazione,
  contesto, cache KV, argomenti di llama.cpp). Se è caricato un altro modello chiede prima di sostituirlo.
  Se nell'ingranaggio di Studio il modello usa il motore **Strata** (o la configurazione ha `"engine": "strata"`),
  viene caricato con Strata: valgono variante e contesto, non le opzioni di llama.cpp.
  Una configurazione con la sezione `external` non si cerca tra i modelli di Studio: l'app esegue
  `python %USERPROFILE%\.claude\local-llm\local_llm.py load --profile <nome>` e poi controlla `/health` di Strata (porta 8080
  se non indicata; registro in `%APPDATA%\MonitoringCraftTool\local-llm.log`).
  Serve la chiave API di Studio nella variabile utente `UNSLOTH_API_KEY`. Si possono scegliere anche i modelli di
  **Ollama** (avviato con `ollama serve` se è spento) e di **LM Studio** (caricati con il suo comando `lms`).
  Mentre il modello si carica parte anche Hindsight, se è installato (`%USERPROFILE%\hindsight\avvia.ps1`, al massimo 130 secondi):
  la modalità è attiva quando sono pronti tutti e due; se Hindsight non parte, un avviso lo dice e il modello resta attivo.
- **Modalità gioco**: ferma Hindsight con `%USERPROFILE%\hindsight\ferma.ps1` (i lavori interrotti riprendono da soli al prossimo avvio), scarica i modelli da Studio, Ollama e LM Studio
  (chiede se non è quello della modalità IA), chiude il server di Studio senza finestra (non l'app
  desktop di Studio), ferma Strata se è rimasto acceso (il suo server parte staccato da Studio)
  e riporta la GPU alle frequenze automatiche; alla fine dice quanta VRAM ha liberato.
- **Aggiornamento di Hindsight**: controlla su pypi.org se è uscita una versione nuova e la installa in `%USERPROFILE%\hindsight\.venv` con `uv`
  (o con `pip` se `uv` non c'è). Chiude Hindsight con `ferma.ps1`, chiedendo prima se ha lavori in corso, copia database e programma, installa,
  avvia e controlla che risponda; se qualcosa non va rimette la versione e il database di prima. L'ultima copia del database resta in
  `%USERPROFILE%\hindsight\copie-aggiornamento`.
- La stella accanto a **Modalità d'uso** mette nella dashboard un riquadro con l'interruttore: acceso è la modalità IA, spento la
  modalità gioco. Ingrandito, ha anche la scelta del modello.
- **GPU a frequenze fisse** blocca core e memorie della GPU NVIDIA con `nvidia-smi` (valori impostabili, ad
  esempio 1965 / 9751 MHz): con llama.cpp la scrittura dei token è circa il 30% più veloce. Il blocco viene tolto
  da solo se l'app si chiude o va in crash, e sparisce al riavvio di Windows.

Il blocco richiede l'amministratore: l'installer registra delle attività pianificate (`MonitoringCraftTool - GpuFissa`,
`- GpuAuto`) che l'app avvia senza la richiesta UAC. Esito e registro in `%ProgramData%\MonitoringCraftTool\profili`.

### Ventole

In Regolazioni > Raffreddamento si creano profili di ventole (es. Silenzioso, Gaming): per ogni ventola che LibreHardwareMonitor sa
comandare (scheda madre e GPU) si sceglie la temperatura che la guida e i punti della curva. I profili si attivano con un
bottone, dal menu della tray o dal riquadro in dashboard (stella accanto al titolo); chiudendo l'app le ventole tornano al BIOS. Va disattivato il controllo ventole di Armoury Crate.

### Luci

In Regolazioni > Luci si colorano i tasti delle **ASUS TUF Gaming K7 e K3** sullo schema della tastiera, uno alla volta o a gruppi,
senza Armoury Crate né Aura Creator. Un **profilo** comprende tastiera, mouse, luci del PC e RAM: si salva da solo in `%APPDATA%\MonitoringCraftTool`
(`tastiera.json` e `luci.json`) ed è compreso nei backup.

**Spegni tutto** spegne insieme tutte le luci gestite dall'app e, premuto di nuovo, le riaccende com'erano. La stella accanto lo mette nella dashboard.
Il riquadro grande (e la stessa scheda) ha anche la **luminosità** di tutte le luci, in percentuale di quella scelta per ognuna, e **Escludi tastiera e mouse**,
che li lascia come sono sia spegnendo sia attenuando. "Ciclo di colori" e "Arcobaleno" delle RAM restano a piena luce: li esegue il loro controller.
Le luci restano spente anche dopo un riavvio, finché non le riaccendi. I tasti a cui non hai dato un colore restano spenti fino al riavvio della tastiera.
Finché l'app è aperta rimanda i colori alla tastiera ogni 5 secondi, quindi tornano da soli dopo un riavvio (con "Avvia con il computer"),
una sospensione o se si scollega la tastiera. I tasti senza un colore scelto non vengono toccati.
La tastiera non permette di leggere i colori: **Importa i colori da ASUS** li prende dall'ultimo effetto salvato da Aura Creator. Se il servizio luci di ASUS
(LightingService) riscrive i colori, la scheda lo segnala e permette di spegnerlo e riaccenderlo. I comandi USB sono quelli documentati dal progetto [OpenRGB](https://openrgb.org).

La tastiera esegue da sola gli effetti (respiro, onda, reattivo...). Nella stessa scheda si gestiscono le luci del mouse **ASUS ROG Pugio**
e quelle delle schede madri ASUS con controller **AURA USB** (luci integrate, connettori RGB a 12 V e strisce indirizzabili).
Per ogni connettore si possono scegliere fino a 8 colori, divisi in gruppi di LED o usati dagli effetti: gradiente, bande, inseguimento, rimbalzo, riempimento,
cielo stellato, fuoco, temperatura della CPU. I colori scelti si salvano come **preset** con un nome, disponibili per tutte le luci. Questi effetti li calcola l'app, che deve restare aperta.
I colori fermi si rimandano ogni 10 secondi. Collegamenti, errori e cambi di effetto finiscono in `%APPDATA%\MonitoringCraftTool\luci.log`.
Gli effetti eseguiti dai dispositivi si rimandano solo quando cambiano o quando il dispositivo si ricollega, e non si scrivono nella sua memoria permanente.

Le luci delle **RAM DDR4 con controller ENE** (per esempio G.Skill Trident Z RGB) si gestiscono sulle schede madri AMD Ryzen, dopo una conferma: il controller
è sullo stesso bus dei dati di configurazione dei moduli (SPD) e un errore può impedire l'avvio del PC. L'app non scrive mai agli indirizzi della SPD, ne salva una copia in
`%ProgramData%\MonitoringCraftTool\copia-ram` e dopo la prima attivazione controlla che sia rimasta identica. La scrittura passa dall'attività pianificata
`MonitoringCraftTool - Ram` (il programma con `--ram-apply`) e dal driver PawnIO, con il modulo in `core/pawnio`.

### Curva tensione/frequenza della GPU

L'app legge la curva attiva dal driver NVIDIA (NVAPI) e i profili salvati da MSI Afterburner, e li mostra a confronto.
I profili 1-5 di Afterburner si importano nell'app e si applicano con un bottone o dalla tray (curva + limite di potenza);
l'app riapplica l'ultimo all'avvio. La scrittura passa dall'attività pianificata `MonitoringCraftTool - GpuProfilo`
(il programma con `--gpu-apply`); dopo ogni scrittura la curva viene riletta e, se non coincide, torna quella di fabbrica.

## Impatto sulle prestazioni

- Backend in Rust, un solo thread di campionamento (1 campione al secondo, modificabile).
- Le parti costose (elenco processi, interrogazione LLM) girano solo ogni 2 secondi.
- L'interfaccia riceve solo i numeri; l'elenco dei sensori viene inviato solo quando cambia.
- Si aggiornano solo la scheda visibile e i grafici visibili.
- Storico di un'ora per tutti i sensori: pochi MB di RAM.

## Struttura

```
core/          libreria Rust che raccoglie i dati
  src/sources/   lhm.rs (LibreHardwareMonitor), sys.rs (Windows), nvml.rs (NVIDIA), llm.rs
  src/history.rs storico in memoria · src/logger.rs registrazione CSV
  examples/snapshot.rs   stampa tutti i sensori: cargo run -p mct-core --example snapshot
src-tauri/     app Tauri: campiona, invia i dati all'interfaccia, gestisce la registrazione
  scripts/setup-lhm.ps1  installa, avvia e rimuove LibreHardwareMonitor
  windows/hooks.nsh      collega lo script all'installer NSIS
ui/            interfaccia (index.html, style.css, app.js)
  demo.js      dati finti: aprendo ui/index.html in un browser si vede l'interfaccia senza compilare
```

Le impostazioni dell'interfaccia (dashboard, scheda aperta, tema) restano salvate tra un avvio e l'altro,
in `%APPDATA%\com.monitoringcrafttool.app\settings.json`, con i backup nella sottocartella `backups`.

## Firma degli aggiornamenti (una volta sola)

`configura-aggiornamenti.bat` crea la chiave che firma gli aggiornamenti, la salva nei secret del repository
(`TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) e scrive la chiave pubblica in
`chiave-pubblica-aggiornamenti.txt`, da copiare in `plugins.updater.pubkey` di `src-tauri/tauri.conf.json`.
La chiave privata resta in `%USERPROFILE%\.tauri`: se va persa, le versioni installate non si aggiornano più da sole.

## Sostieni il progetto

MonitoringCraftTool è gratuita e lo resterà: niente abbonamenti, pubblicità o account. Se ti è utile e vuoi aiutarmi a dedicarci
più tempo, puoi [offrirmi un caffè](https://buymeacoffee.com/poty87) o fare una donazione con [PayPal](https://paypal.me/poty87). Grazie! ☕

## Licenza

MIT. LibreHardwareMonitor è distribuito con la propria licenza (MPL 2.0) e viene scaricato dal suo repository ufficiale.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/)
(richiesta in corso). Dettagli, ruoli e privacy: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md), [PRIVACY.md](PRIVACY.md).
