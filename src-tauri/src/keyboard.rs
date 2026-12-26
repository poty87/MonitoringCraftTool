//! Illuminazione della tastiera: configurazione su file e comandi per l'interfaccia.
//! Il lavoro vero (HID, colori rimandati a intervalli) e' in `mct_core::keyboard`.

use mct_core::keyboard::{parse_hex, run, Cmd, KbConfig, KbStatus};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static WORKER: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

pub fn file() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("MonitoringCraftTool").join("tastiera.json")
}

pub fn load() -> KbConfig {
    std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Avvia il thread della tastiera: se l'app la gestisce, i colori tornano subito.
pub fn start() {
    let (tx, rx) = channel();
    if WORKER.set(Mutex::new(tx)).is_ok() {
        std::thread::spawn(move || run(rx, load()));
    }
}

pub fn send(cmd: Cmd) -> Result<(), String> {
    let tx = WORKER.get().ok_or("Gestione della tastiera non avviata")?;
    tx.lock().map_err(|e| e.to_string())?.send(cmd).map_err(|_| "Gestione della tastiera interrotta".to_string())
}

/// Invia un comando e aspetta la risposta senza bloccare l'interfaccia.
async fn request<T: Send + 'static>(make: impl FnOnce(Sender<T>) -> Cmd) -> Result<T, String> {
    let (tx, rx) = channel();
    send(make(tx))?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(10)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "La tastiera non risponde".to_string())
}

#[tauri::command]
pub fn keyboard_get() -> KbConfig {
    load()
}

/// Salva la configurazione e la applica subito.
#[tauri::command]
pub fn keyboard_save(config: KbConfig) -> Result<(), String> {
    let f = file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    crate::settings::atomic_write(&f, &text)?;
    send(Cmd::Config(config))
}

#[tauri::command]
pub async fn keyboard_status() -> Result<KbStatus, String> {
    let conflitto = tauri::async_runtime::spawn_blocking(mct_core::aura::service_running).await.unwrap_or(false);
    Ok(KbStatus { conflitto, ..request(Cmd::Status).await? })
}

/// Colori dell'ultimo effetto di Aura Creator / Armoury Crate (codice del LED -> colore).
#[tauri::command]
pub fn keyboard_import() -> Result<std::collections::BTreeMap<u8, String>, String> {
    mct_core::aura::import()
}

#[tauri::command]
pub async fn keyboard_boot_color(colore: String) -> Result<(), String> {
    let rgb = parse_hex(&colore).ok_or("Colore non valido")?;
    request(|tx| Cmd::BootColor(rgb, tx)).await?
}
