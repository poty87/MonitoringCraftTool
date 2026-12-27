//! Luci di mouse e scheda madre: configurazione su file e comandi per l'interfaccia.

use mct_core::luci::{run, Cmd, LuciConfig, LuciStatus};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::Emitter;

static WORKER: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();
/// Tutte le luci spente con il pulsante unico. Colori ed effetti salvati non cambiano.
static OFF: AtomicBool = AtomicBool::new(false);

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

/// Legge la scelta salvata: va chiamata prima di avviare tastiera, luci e RAM.
pub fn load_off() {
    let off = std::fs::read_to_string(off_file()).is_ok_and(|t| t.trim() == "true");
    OFF.store(off, Ordering::Relaxed);
}

pub fn off() -> bool {
    OFF.load(Ordering::Relaxed)
}

/// Quello che i dispositivi devono mostrare.
pub fn visible(c: LuciConfig) -> LuciConfig {
    if off() { c.dark() } else { c }
}

/// Applica la configurazione senza salvarla.
pub fn apply(config: LuciConfig) -> Result<(), String> {
    let c = visible(config);
    let ram = c.ram.clone();
    send(Cmd::Config(c))?;
    crate::ram::update(ram)
}

#[derive(Serialize, Clone)]
pub struct OffState {
    spente: bool,
    /// L'app gestisce almeno una luce.
    gestite: bool,
}

#[tauri::command]
pub fn luci_off_get() -> OffState {
    let c = load();
    let gestite = crate::keyboard::load().gestita || c.mouse.gestito || c.scheda.gestita || c.ram.gestita;
    OffState { spente: off(), gestite }
}

/// Spegne o riaccende insieme tutte le luci gestite dall'app. Vale anche dopo un riavvio.
#[tauri::command]
pub fn luci_off_set(spente: bool, app: tauri::AppHandle) -> Result<OffState, String> {
    let f = off_file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    crate::settings::atomic_write(&f, if spente { "true" } else { "false" })?;
    OFF.store(spente, Ordering::Relaxed);
    // Un gruppo che non risponde non deve fermare gli altri.
    let (keyboard, others) = (crate::keyboard::apply(crate::keyboard::load()), apply(load()));
    let state = luci_off_get();
    let _ = app.emit("luci-spente", &state);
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
