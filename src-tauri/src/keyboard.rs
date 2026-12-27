//! Illuminazione della tastiera: configurazione su file e comandi per l'interfaccia.
//! Il lavoro vero (HID, colori rimandati a intervalli) e' in `mct_core::keyboard`.

use mct_core::hid::parse_hex;
use mct_core::keyboard::{run, Cmd, KbConfig, KbStatus};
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
        std::thread::spawn(move || run(rx, visible(load())));
    }
}

/// Quello che la tastiera deve mostrare: niente, se le luci sono spente dal pulsante unico.
fn visible(c: KbConfig) -> KbConfig {
    if crate::luci::off() { c.dark() } else { c }
}

/// Applica la configurazione senza salvarla.
pub fn apply(config: KbConfig) -> Result<(), String> {
    send(Cmd::Config(visible(config)))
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
    apply(config)
}

#[tauri::command]
pub async fn keyboard_status() -> Result<KbStatus, String> {
    let conflitto = tauri::async_runtime::spawn_blocking(mct_core::aura::service_running).await.unwrap_or(false);
    Ok(KbStatus { conflitto, ..request(Cmd::Status).await? })
}

/// Spegne (anche ai prossimi avvii) o riaccende il servizio luci di ASUS. Windows chiede la conferma
/// da amministratore.
#[tauri::command]
pub async fn keyboard_asus_service(acceso: bool) -> Result<(), String> {
    let action = if acceso {
        "Set-Service LightingService -StartupType Automatic; Start-Service LightingService"
    } else {
        "Set-Service LightingService -StartupType Disabled; Stop-Service LightingService -Force"
    };
    let script = format!(
        "$ErrorActionPreference='Stop'; $p = Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru \
         -ArgumentList '-NoProfile -Command \"$ErrorActionPreference=''Stop''; {action}\"'; exit $p.ExitCode"
    );
    let ok = tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-Command", &script]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd.status().map(|s| s.success())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    if ok {
        Ok(())
    } else {
        Err("Servizio luci di ASUS non modificato: conferma di Windows rifiutata o servizio non trovato".into())
    }
}

/// Colori dell'ultimo effetto di Aura Creator / Armoury Crate (codice del LED -> colore).
#[tauri::command]
pub fn keyboard_import() -> Result<std::collections::BTreeMap<u8, String>, String> {
    mct_core::aura::import(&file().with_file_name("LastScript-copia.xml"))
}

#[tauri::command]
pub async fn keyboard_boot_color(colore: String) -> Result<(), String> {
    let rgb = parse_hex(&colore).ok_or("Colore non valido")?;
    request(|tx| Cmd::BootColor(rgb, tx)).await?
}
