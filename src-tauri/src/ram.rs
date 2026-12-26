//! Luci delle RAM: l'app decide quando applicarle, la scrittura la fa questo stesso programma
//! con `--ram-apply`, avviato come amministratore dall'attivita' "MonitoringCraftTool - Ram".
//! Si scrive solo quando la configurazione cambia e, dopo l'avvio o una sospensione, se i
//! controller hanno perso i colori.

use mct_core::ram::{apply_now, has_copies, RamConfig};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TASK: &str = "MonitoringCraftTool - Ram";
/// Controlli dopo l'avvio e dopo una sospensione: altri programmi all'accesso possono cambiare i colori.
const CHECKS: [u64; 4] = [3, 30, 120, 300];

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct Request {
    id: String,
    config: RamConfig,
    /// Salva le copie dei dati dei moduli e controlla che non cambino (prima attivazione).
    verifica: bool,
    /// Scrive anche se i registri sembrano gia' giusti.
    forza: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct Outcome {
    id: String,
    ok: bool,
    msg: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct RamStatus {
    /// None = non ancora provato dall'avvio dell'app.
    ok: Option<bool>,
    msg: String,
}

enum Cmd {
    Config(RamConfig),
    Activate(RamConfig, Sender<Result<String, String>>),
}

static WORKER: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();
static STATUS: Mutex<RamStatus> = Mutex::new(RamStatus { ok: None, msg: String::new() });

fn shared_dir() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("MonitoringCraftTool")
}

// ----- lato app

pub fn start(config: RamConfig) {
    let (tx, rx) = channel();
    if WORKER.set(Mutex::new(tx)).is_ok() {
        std::thread::spawn(move || worker(rx, config));
    }
}

fn send(cmd: Cmd) -> Result<(), String> {
    let tx = WORKER.get().ok_or("Gestione delle RAM non avviata")?;
    tx.lock().map_err(|e| e.to_string())?.send(cmd).map_err(|_| "Gestione delle RAM interrotta".to_string())
}

pub fn update(config: RamConfig) -> Result<(), String> {
    send(Cmd::Config(config))
}

#[tauri::command]
pub fn ram_status() -> RamStatus {
    STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}

/// Prima attivazione: copia dei dati dei moduli, colore, controllo che i dati non siano cambiati.
/// La configurazione la salva l'interfaccia, solo se e' andata bene.
#[tauri::command]
pub async fn ram_activate(config: RamConfig) -> Result<String, String> {
    let (tx, rx) = channel();
    send(Cmd::Activate(config, tx))?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(60)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "Le RAM non rispondono".to_string())?
}

fn worker(rx: Receiver<Cmd>, mut config: RamConfig) {
    // Controlli ancora da fare e momento da cui si contano.
    let (mut next, mut from) = (0, Instant::now());
    loop {
        let wait = CHECKS.get(next).filter(|_| config.gestita).map_or(Duration::from_secs(60), |s| Duration::from_secs(*s).saturating_sub(from.elapsed()));
        let clock = SystemTime::now();
        match rx.recv_timeout(wait) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // Attesa molto piu' lunga del previsto: il PC era in sospensione.
                if clock.elapsed().map_or(true, |t| t > wait + Duration::from_secs(30)) {
                    (next, from) = (0, Instant::now());
                } else if config.gestita && next < CHECKS.len() {
                    next += 1;
                    let _ = run_task(&config, false, false);
                }
            }
            Ok(Cmd::Activate(c, tx)) => {
                let r = run_task(&c, true, true);
                if r.is_ok() {
                    config = c;
                    next = CHECKS.len();
                }
                let _ = tx.send(r);
            }
            Ok(Cmd::Config(mut c)) => {
                // Trascinando un cursore le configurazioni arrivano a raffica: vale l'ultima.
                let mut activate = None;
                while let Ok(m) = rx.recv_timeout(Duration::from_millis(400)) {
                    match m {
                        Cmd::Config(n) => c = n,
                        Cmd::Activate(n, tx) => {
                            activate = Some((n, tx));
                            break;
                        }
                    }
                }
                if let Some((n, tx)) = activate {
                    let r = run_task(&n, true, true);
                    if r.is_ok() {
                        c = n;
                    }
                    let _ = tx.send(r);
                } else if c.gestita && c != config {
                    let _ = run_task(&c, false, true);
                }
                config = c;
            }
        }
    }
}

/// Scrive la richiesta, avvia l'attivita' con privilegi e aspetta l'esito.
fn run_task(config: &RamConfig, verifica: bool, forza: bool) -> Result<String, String> {
    let r = request(config, verifica, forza);
    if let Ok(mut s) = STATUS.lock() {
        *s = RamStatus { ok: Some(r.is_ok()), msg: r.clone().unwrap_or_else(|e| e) };
    }
    r
}

fn request(config: &RamConfig, verifica: bool, forza: bool) -> Result<String, String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().to_string();
    let req = Request { id: id.clone(), config: config.clone(), verifica, forza };
    let dir = shared_dir().join("profili");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("ram.json"), serde_json::to_string(&req).map_err(|e| e.to_string())?).map_err(|e| format!("Impossibile scrivere la richiesta: {e}"))?;
    let out = crate::gpuprof::hidden(std::process::Command::new("schtasks.exe").args(["/Run", "/TN", TASK])).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("Attivita' \"{TASK}\" non trovata: reinstalla l'ultima versione di MonitoringCraftTool"));
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(150));
        let o = std::fs::read_to_string(dir.join("ram-esito.json")).ok().and_then(|t| serde_json::from_str::<Outcome>(&t).ok());
        if let Some(o) = o.filter(|o| o.id == id) {
            return if o.ok { Ok(o.msg) } else { Err(o.msg) };
        }
    }
    Err("Nessuna risposta dall'attivita' delle RAM".into())
}

// ----- lato amministratore

/// Eseguito dall'attivita' pianificata. La richiesta arriva da un file che ogni utente puo' scrivere:
/// contiene solo effetto e colori, controllati da `mct_core::ram`.
pub fn run_elevated() -> i32 {
    let dir = shared_dir().join("profili");
    let Some(req) = std::fs::read_to_string(dir.join("ram.json")).ok().and_then(|t| serde_json::from_str::<Request>(&t).ok()) else { return 2 };
    let copies = shared_dir().join("copia-ram");
    // Configurazione arrivata da un backup: su questo PC le copie non ci sono ancora.
    let check = req.verifica || !has_copies(&copies);
    let res = apply_now(&req.config, &copies, check, req.forza);
    let ok = res.is_ok();
    let msg = res.unwrap_or_else(|e| e);
    let line = format!("{} [Ram] {}: {msg}\r\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), if check { "attivazione" } else { "luci" });
    let _ = std::fs::write(dir.join("ram-esito.json"), serde_json::to_string(&Outcome { id: req.id, ok, msg }).unwrap_or_default());
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("profili.log")) {
        let _ = f.write_all(line.as_bytes());
    }
    i32::from(!ok)
}
