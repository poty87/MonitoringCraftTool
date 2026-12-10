// Nasconde la console su Windows nella build di release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod lhm;

use mct_core::history::{History, HistoryOut};
use mct_core::logger::{LogColumn, LogStatus, Logger};
use mct_core::{Catalog, Monitor, Sample, SystemInfo};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::path::BaseDirectory;
use tauri::{Emitter, Manager};

/// Campioni tenuti in memoria per i grafici (1 ora a 1 campione/s).
const HISTORY_LEN: usize = 3600;

struct Engine {
    monitor: Monitor,
    history: History,
    logger: Option<Logger>,
    log_every: u32,
    log_counter: u32,
    log_error: Option<String>,
}

struct AppState {
    engine: Arc<Mutex<Engine>>,
    interval_ms: Arc<AtomicU64>,
    info: SystemInfo,
    log_dir: PathBuf,
}

#[derive(Serialize, Clone)]
struct SamplePayload<'a> {
    #[serde(flatten)]
    sample: &'a Sample,
    log: LogStatus,
    log_error: Option<String>,
}

#[tauri::command]
fn system_info(state: tauri::State<'_, AppState>) -> SystemInfo {
    state.info.clone()
}

#[tauri::command]
fn catalog(state: tauri::State<'_, AppState>) -> Catalog {
    state.engine.lock().unwrap().monitor.catalog().clone()
}

#[tauri::command]
fn history(ids: Vec<String>, last: Option<usize>, state: tauri::State<'_, AppState>) -> HistoryOut {
    state.engine.lock().unwrap().history.get(&ids, last)
}

#[tauri::command]
fn set_interval(ms: u64, state: tauri::State<'_, AppState>) {
    state.interval_ms.store(ms.clamp(250, 60_000), Ordering::Relaxed);
}

#[tauri::command]
fn reset_minmax(state: tauri::State<'_, AppState>) {
    state.engine.lock().unwrap().monitor.reset_minmax();
}

#[tauri::command]
fn start_log(ids: Vec<String>, every: u32, state: tauri::State<'_, AppState>) -> Result<LogStatus, String> {
    let mut e = state.engine.lock().unwrap();
    if let Some(old) = e.logger.take() {
        let _ = old.stop();
    }
    let cat = e.monitor.catalog();
    let columns: Vec<LogColumn> = ids
        .iter()
        .filter_map(|id| {
            let s = cat.sensors.iter().find(|s| &s.id == id)?;
            let hw = cat.hardware.iter().find(|h| h.id == s.hw).map(|h| h.name.as_str()).unwrap_or("");
            let unit = if s.unit.is_empty() { String::new() } else { format!(" [{}]", s.unit) };
            Some(LogColumn { id: id.clone(), label: format!("{hw} - {}{unit}", s.name) })
        })
        .collect();
    if columns.is_empty() {
        return Err("Nessun sensore selezionato".into());
    }
    let logger = Logger::start(&state.log_dir, columns).map_err(|err| format!("Impossibile creare il file: {err}"))?;
    let st = logger.status();
    e.logger = Some(logger);
    e.log_every = every.max(1);
    e.log_counter = 0;
    e.log_error = None;
    Ok(st)
}

#[tauri::command]
fn stop_log(state: tauri::State<'_, AppState>) -> Option<String> {
    let mut e = state.engine.lock().unwrap();
    e.logger.take().and_then(|l| l.stop().ok()).map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
fn log_folder(state: tauri::State<'_, AppState>) -> String {
    state.log_dir.to_string_lossy().into_owned()
}

#[tauri::command]
fn open_log_folder(state: tauri::State<'_, AppState>) -> Result<(), String> {
    std::fs::create_dir_all(&state.log_dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(not(target_os = "windows"))]
    let cmd = "xdg-open";
    std::process::Command::new(cmd).arg(&state.log_dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn lhm_script(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().resolve("scripts/setup-lhm.ps1", BaseDirectory::Resource).map_err(|e| e.to_string())
}

#[tauri::command]
fn lhm_info() -> lhm::LhmInfo {
    lhm::info()
}

#[tauri::command]
fn lhm_install(app: tauri::AppHandle) -> Result<(), String> {
    lhm::install(&lhm_script(&app)?)
}

#[tauri::command]
fn lhm_start(app: tauri::AppHandle) -> Result<(), String> {
    lhm::start(&lhm_script(&app)?)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let monitor = Monitor::new();
            let info = monitor.system_info();
            let engine = Arc::new(Mutex::new(Engine {
                monitor,
                history: History::new(HISTORY_LEN),
                logger: None,
                log_every: 1,
                log_counter: 0,
                log_error: None,
            }));
            let interval_ms = Arc::new(AtomicU64::new(1000));
            let log_dir = app
                .path()
                .document_dir()
                .unwrap_or_else(|_| std::env::temp_dir())
                .join("MonitoringCraftTool")
                .join("Registrazioni");
            app.manage(AppState { engine: engine.clone(), interval_ms: interval_ms.clone(), info, log_dir });

            let handle = app.handle().clone();
            let mut checked_lhm = false;
            std::thread::spawn(move || loop {
                let started = Instant::now();
                {
                    let mut guard = engine.lock().unwrap();
                    let e = &mut *guard;
                    let sample = e.monitor.sample();
                    let cat = e.monitor.catalog();
                    e.history.push(sample.t, cat.sensors.iter().map(|s| s.id.as_str()).zip(sample.values.iter().copied()));

                    if let Some(logger) = e.logger.as_mut() {
                        e.log_counter += 1;
                        if e.log_counter >= e.log_every {
                            e.log_counter = 0;
                            let res = logger.write_row(sample.t, |id| {
                                cat.sensors.iter().position(|s| s.id == id).map(|i| sample.values[i])
                            });
                            if let Err(err) = res {
                                e.log_error = Some(format!("Registrazione interrotta: {err}"));
                                if let Some(l) = e.logger.take() {
                                    let _ = l.stop();
                                }
                            }
                        }
                    }
                    if !checked_lhm {
                        checked_lhm = true;
                        let lhm_ok = sample.sources.iter().any(|s| s.name == "LibreHardwareMonitor" && s.ok);
                        if !lhm_ok && lhm::info().installed {
                            if let Ok(script) = lhm_script(&handle) {
                                let _ = lhm::start(&script);
                            }
                        }
                    }
                    let log = e.logger.as_ref().map(|l| l.status()).unwrap_or_else(Logger::inactive);
                    let _ = handle.emit("sample", SamplePayload { sample: &sample, log, log_error: e.log_error.clone() });
                }
                let wait = Duration::from_millis(interval_ms.load(Ordering::Relaxed));
                std::thread::sleep(wait.saturating_sub(started.elapsed()));
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            system_info,
            catalog,
            history,
            set_interval,
            reset_minmax,
            start_log,
            stop_log,
            log_folder,
            open_log_folder,
            lhm_info,
            lhm_install,
            lhm_start
        ])
        .run(tauri::generate_context!())
        .expect("errore all'avvio di MonitoringCraftTool");
}
