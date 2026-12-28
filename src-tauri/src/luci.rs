//! Luci di mouse e scheda madre: configurazione su file e comandi per l'interfaccia.

use mct_core::luci::{run, Cmd, LuciConfig, LuciStatus, Master};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::Emitter;

static WORKER: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();
/// Comando unico: spegnimento, luminosita', esclusione di tastiera e mouse.
static MASTER: Mutex<Option<Master>> = Mutex::new(None);

pub fn file() -> PathBuf {
    crate::keyboard::file().with_file_name("luci.json")
}

pub fn load() -> LuciConfig {
    std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn start() {
    let (tx, rx) = channel();
    if WORKER.set(Mutex::new(tx)).is_ok() {
        std::thread::spawn(move || run(rx, visible(load()), file().with_extension("log")));
    }
}

fn off_file() -> PathBuf {
    file().with_file_name("luci-spente.json")
}

/// La scelta salvata; dal disco si legge solo la prima volta.
pub fn master() -> Master {
    let mut m = MASTER.lock().unwrap_or_else(|e| e.into_inner());
    *m.get_or_insert_with(|| std::fs::read_to_string(off_file()).map(|t| Master::parse(&t)).unwrap_or_default())
}

/// Quello che i dispositivi devono mostrare.
pub fn visible(c: LuciConfig) -> LuciConfig {
    master().lights(c)
}

/// Applica la configurazione senza salvarla.
pub fn apply(config: LuciConfig) -> Result<(), String> {
    let c = visible(config);
    let ram = c.ram.clone();
    send(Cmd::Config(c))?;
    crate::ram::update(ram)
}

#[derive(Serialize, Clone)]
pub struct MasterState {
    #[serde(flatten)]
    master: Master,
    /// Il comando ha effetto su almeno una luce gestita dall'app.
    gestite: bool,
}

#[tauri::command]
pub fn luci_master_get() -> MasterState {
    let (c, master) = (load(), master());
    let desk = c.mouse.gestito || crate::keyboard::load().gestita;
    MasterState { master, gestite: c.scheda.gestita || c.ram.gestita || (desk && !master.escludi) }
}

/// Spegne, riaccende o attenua insieme le luci gestite dall'app. Vale anche dopo un riavvio.
#[tauri::command]
pub fn luci_master_set(stato: Master, app: tauri::AppHandle) -> Result<MasterState, String> {
    let new = Master { luminosita: stato.luminosita.clamp(5, 100), ..stato };
    let f = off_file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    crate::settings::atomic_write(&f, &serde_json::to_string(&new).map_err(|e| e.to_string())?)?;
    let old = master();
    *MASTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(new);
    // Alla tastiera si manda solo se per lei cambia qualcosa: un effetto ripartirebbe da capo.
    let c = crate::keyboard::load();
    let keyboard = if old.keyboard(c.clone()) == new.keyboard(c.clone()) { Ok(()) } else { crate::keyboard::apply(c) };
    // Un gruppo che non risponde non deve fermare gli altri.
    let others = apply(load());
    let state = luci_master_get();
    let _ = app.emit("luci-comando", &state);
    keyboard.and(others).map(|()| state)
}

pub fn send(cmd: Cmd) -> Result<(), String> {
    let tx = WORKER.get().ok_or("Gestione delle luci non avviata")?;
    tx.lock().map_err(|e| e.to_string())?.send(cmd).map_err(|_| "Gestione delle luci interrotta".to_string())
}

#[tauri::command]
pub fn luci_get() -> LuciConfig {
    load()
}

/// Salva la configurazione e la applica subito.
#[tauri::command]
pub fn luci_save(config: LuciConfig) -> Result<(), String> {
    let f = file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    crate::settings::atomic_write(&f, &text)?;
    apply(config)
}

#[tauri::command]
pub async fn luci_status() -> Result<LuciStatus, String> {
    let (tx, rx) = channel();
    send(Cmd::Status(tx))?;
    // La prima apertura della scheda madre puo' richiedere qualche secondo.
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(15)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "I dispositivi non rispondono".to_string())
}
