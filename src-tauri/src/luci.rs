//! Luci di mouse e scheda madre: configurazione su file e comandi per l'interfaccia.

use mct_core::luci::{run, Cmd, LuciConfig, LuciStatus};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static WORKER: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

pub fn file() -> PathBuf {
    crate::keyboard::file().with_file_name("luci.json")
}

pub fn load() -> LuciConfig {
    std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn start() {
    let (tx, rx) = channel();
    if WORKER.set(Mutex::new(tx)).is_ok() {
        std::thread::spawn(move || run(rx, load(), file().with_extension("log")));
    }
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
    let ram = config.ram.clone();
    send(Cmd::Config(config))?;
    crate::ram::update(ram)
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
