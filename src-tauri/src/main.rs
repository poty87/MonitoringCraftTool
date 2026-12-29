// Nasconde la console su Windows nella build di release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alarms;
mod gpuprof;
mod hindsight;
mod keyboard;
mod lhm;
mod luci;
mod profiles;
mod ram;
mod settings;
mod update;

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
    /// Sessione di registrazione: nome base, parte corrente e revisione del catalogo.
    log_session: String,
    log_part: u32,
    log_rev: u64,
    alarms: alarms::Alarms,
    auto_gpu: profiles::AutoGpu,
    fans: mct_core::fans::FanEngine,
    fan_error: Option<String>,
    lhm_was_ok: bool,
}

struct AppState {
    settings: settings::Settings,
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
    alarms: Vec<alarms::AlarmStatus>,
    fans: Vec<mct_core::fans::FanState>,
    fan_error: Option<String>,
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

/// Apre un file di registrazione con TUTTI i sensori del catalogo attuale e scrive accanto
/// un file `_info.txt` che descrive PC e colonne (utile anche per farlo analizzare a Claude).
fn open_log(e: &mut Engine, dir: &std::path::Path, info: &SystemInfo) -> Result<Logger, String> {
    let cat = e.monitor.catalog();
    let columns: Vec<LogColumn> = cat
        .sensors
        .iter()
        .map(|s| {
            let hw = cat.hardware.iter().find(|h| h.id == s.hw).map(|h| h.name.as_str()).unwrap_or("");
            let unit = if s.unit.is_empty() { String::new() } else { format!(" [{}]", s.unit) };
            LogColumn { id: s.id.clone(), label: format!("{hw} - {}{unit}", s.name) }
        })
        .collect();
    if columns.is_empty() {
        return Err("Nessun sensore disponibile".into());
    }
    let name = if e.log_part <= 1 { e.log_session.clone() } else { format!("{}_parte{}", e.log_session, e.log_part) };
    let logger = Logger::start(dir, &name, columns).map_err(|err| format!("Impossibile creare il file: {err}"))?;
    e.log_rev = cat.rev;

    let mut txt = String::new();
    use std::fmt::Write as _;
    let _ = writeln!(txt, "MonitoringCraftTool {} - registrazione sensori", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(txt, "File dati: {}.csv (parte {})", name, e.log_part.max(1));
    let _ = writeln!(txt, "Avvio: {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S %z"));
    let _ = writeln!(txt, "Intervallo: una riga ogni {} campioni (vedi la colonna Data e ora)", e.log_every);
    let _ = writeln!(txt, "\nPC: {}\nSistema: {}\nCPU: {} ({} core fisici, {} logici)\nRAM: {:.1} GB",
        info.hostname, info.os, info.cpu_model,
        info.cores_physical.map(|c| c.to_string()).unwrap_or_else(|| "?".into()), info.cores_logical,
        info.ram_total as f64 / 1_073_741_824.0);
    let _ = writeln!(txt, "\nHardware rilevato:");
    for h in &cat.hardware {
        let _ = writeln!(txt, "- [{}] {} (fonte: {})", h.kind, h.name, h.source);
    }
    let _ = writeln!(txt, "\nFormato CSV: separatore ';', virgola decimale, UTF-8 con BOM, una riga per campione.");
    let _ = writeln!(txt, "Cella vuota = sensore non disponibile in quel momento. Ultima colonna = processi che usavano piu' CPU.");
    let _ = writeln!(txt, "Se compaiono nuovi sensori (es. un modello LLM caricato) la registrazione continua in un file _parteN.");
    let _ = writeln!(txt, "Unita': B/s = byte al secondo, B = byte, % = percentuale; le altre sono indicate tra [] nell'intestazione.");
    let _ = writeln!(txt, "\nColonne (n. ; hardware ; categoria ; sensore ; unita' ; id):");
    for (i, s) in cat.sensors.iter().enumerate() {
        let hw = cat.hardware.iter().find(|h| h.id == s.hw).map(|h| h.name.as_str()).unwrap_or("");
        let _ = writeln!(txt, "{} ; {} ; {} ; {} ; {} ; {}", i + 2, hw, s.category, s.name, s.unit, s.id);
    }
    let _ = std::fs::write(dir.join(format!("{name}_info.txt")), txt);
    Ok(logger)
}

/// Testo per la colonna "Processi principali": i 5 processi con piu' CPU.
fn top_processes(sample: &Sample) -> String {
    let mut p: Vec<_> = sample.processes.iter().filter(|p| p.cpu >= 0.5).collect();
    p.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    p.iter().take(5).map(|p| format!("{} {:.0}", p.name, p.cpu)).collect::<Vec<_>>().join(", ")
}

#[tauri::command]
fn start_log(every: u32, state: tauri::State<'_, AppState>) -> Result<LogStatus, String> {
    let mut e = state.engine.lock().unwrap();
    if let Some(old) = e.logger.take() {
        let _ = old.stop();
    }
    e.log_every = every.max(1);
    e.log_counter = 0;
    e.log_error = None;
    e.log_session = format!("MCT_{}", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
    e.log_part = 1;
    let logger = open_log(&mut e, &state.log_dir, &state.info)?;
    let st = logger.status();
    e.logger = Some(logger);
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

/// Apre un link di donazione nel browser predefinito (mai nella finestra dell'app).
/// Accetta solo i link noti, cosi' l'interfaccia non puo' aprire indirizzi qualsiasi.
#[tauri::command]
fn open_donation(target: String) -> Result<(), String> {
    let url = match target.as_str() {
        "coffee" => "https://buymeacoffee.com/poty87",
        "paypal" => "https://paypal.me/poty87",
        "hindsight" => "https://github.com/vectorize-io/hindsight/releases",
        _ => return Err("link sconosciuto".into()),
    };
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(not(target_os = "windows"))]
    let cmd = "xdg-open";
    std::process::Command::new(cmd).arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn settings_load(state: tauri::State<'_, AppState>) -> Option<String> {
    state.settings.load()
}

#[tauri::command]
fn settings_save(json: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.settings.save(&json)
}

#[tauri::command]
fn backups_list(state: tauri::State<'_, AppState>) -> Vec<settings::BackupInfo> {
    state.settings.list()
}

#[tauri::command]
fn backup_read(name: String, state: tauri::State<'_, AppState>) -> Result<String, String> {
    state.settings.read_backup(&name)
}

#[tauri::command]
fn backup_now(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.settings.backup_now()
}

/// Ripristina profili GPU, ventole e impostazioni delle modalita' contenuti in un backup
/// e li rende subito attivi nell'app (il profilo GPU si riapplica dalla sua scheda).
#[tauri::command]
fn backup_restore_files(json: String, state: tauri::State<'_, AppState>, app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let done = state.settings.restore_files(&json)?;
    if done.iter().any(|f| f == "ventole.json") {
        let c = fans_load();
        state.engine.lock().map_err(|e| e.to_string())?.fans.set_config(c.clone());
        let _ = app.emit("fans", &c);
    }
    if done.iter().any(|f| f == "tastiera.json") {
        let c = keyboard::load();
        let _ = keyboard::apply(c.clone());
        let _ = app.emit("keyboard", &c);
    }
    if done.iter().any(|f| f == "luci.json") {
        let c = luci::load();
        let _ = luci::apply(c.clone());
        let _ = app.emit("luci", &c);
    }
    if done.iter().any(|f| f == "gpu-profili.json") {
        let _ = app.emit("gpu-profiles", gpuprof::load());
    }
    if !done.is_empty() {
        refresh_tray_menu(&app);
    }
    Ok(done)
}

#[tauri::command]
fn settings_export(json: String, state: tauri::State<'_, AppState>) -> Result<String, String> {
    state.settings.export(&json)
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

// ----- allarmi

#[tauri::command]
fn alarms_set(rules: Vec<alarms::AlarmRule>, state: tauri::State<'_, AppState>) {
    state.engine.lock().unwrap().alarms.set_rules(rules);
}

/// Posticipa un allarme (o tutti, senza id) di `minutes` minuti.
#[tauri::command]
fn alarm_snooze(id: Option<String>, minutes: u64, state: tauri::State<'_, AppState>) {
    let now = chrono::Utc::now().timestamp_millis();
    state.engine.lock().unwrap().alarms.snooze(id.as_deref(), minutes.clamp(1, 24 * 60), now);
}

/// Notifica di Windows (con il suo suono) e richiamo dell'attenzione sulla finestra.
fn notify_alarms(app: &tauri::AppHandle, fire: Vec<alarms::Fire>) {
    use tauri_plugin_notification::NotificationExt;
    for f in fire {
        let _ = app.notification().builder().title(&f.title).body(&f.body).show();
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.request_user_attention(Some(tauri::UserAttentionType::Critical));
    }
}

// ----- schede di rete fisiche (per distinguerle da quelle virtuali nella scheda Rete)

#[derive(Serialize)]
struct NetAdapter {
    name: String,
    description: String,
    status: String,
}

/// Impostazioni di un alimentatore Corsair collegato via USB (None se non c'e').
#[tauri::command]
async fn psu_info() -> Result<Option<mct_core::psu::PsuInfo>, String> {
    tauri::async_runtime::spawn_blocking(mct_core::psu::read).await.map_err(|e| e.to_string())?
}

/// Elenco delle schede di rete fisiche secondo Windows (Get-NetAdapter -Physical).
#[tauri::command]
async fn net_adapters() -> Result<Vec<NetAdapter>, String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    tauri::async_runtime::spawn_blocking(|| {
        let mut cmd = std::process::Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-Command",
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-NetAdapter -Physical | ForEach-Object { $_.Name + \"`t\" + $_.InterfaceDescription + \"`t\" + $_.Status }",
        ]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output().map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut it = l.trim_end().split('\t');
                let name = it.next()?.trim().to_string();
                (!name.is_empty()).then(|| NetAdapter {
                    name,
                    description: it.next().unwrap_or("").trim().to_string(),
                    status: it.next().unwrap_or("").trim().to_string(),
                })
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ----- profili d'uso (GPU a frequenze fisse, modalita' gioco e IA)

#[tauri::command]
async fn profiles_state() -> profiles::ProfileState {
    tauri::async_runtime::spawn_blocking(profiles::state).await.unwrap_or_default()
}

#[tauri::command]
fn profiles_set_gpu(core: Option<u32>, mem: Option<u32>) -> Result<(), String> {
    profiles::set_gpu_target(core, mem)
}

#[tauri::command]
async fn profiles_run(action: String, app: tauri::AppHandle) -> Result<profiles::ProfileState, String> {
    run_profile(app, action).await
}

#[derive(Serialize, Clone)]
struct ModesOut {
    #[serde(flatten)]
    cfg: profiles::ModeConfig,
    /// Modalita' in corso ("gioco"/"ia") e a che punto e'.
    running: Option<String>,
    fase: Option<String>,
    /// Il profiles.json di local_llm.py esiste nella posizione solita.
    preset_file: Option<String>,
}

#[tauri::command]
fn modes_get() -> ModesOut {
    let r = profiles::running();
    let f = profiles::default_presets_file();
    ModesOut {
        cfg: profiles::modes(),
        running: r.as_ref().map(|r| r.0.clone()),
        fase: r.map(|r| r.1),
        preset_file: f.is_file().then(|| f.display().to_string()),
    }
}

#[derive(Serialize)]
struct ModelsOut {
    #[serde(flatten)]
    modes: ModesOut,
    loaded: Vec<String>,
}

// ----- dimentica chat (Hindsight)

#[tauri::command]
async fn memchat_list() -> Result<Vec<mct_core::memchat::Chat>, String> {
    tauri::async_runtime::spawn_blocking(mct_core::memchat::list).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn memchat_forget(ids: Vec<String>) -> Result<mct_core::memchat::Esito, String> {
    tauri::async_runtime::spawn_blocking(move || mct_core::memchat::forget(&ids)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn memchat_search(query: String) -> Result<Vec<mct_core::memchat::Trovato>, String> {
    tauri::async_runtime::spawn_blocking(move || mct_core::memchat::search(&query)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn hindsight_start() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(profiles::start_hindsight).await.map_err(|e| e.to_string())?
}

/// Rilegge dai programmi accesi i modelli installati e quelli caricati.
#[tauri::command]
async fn modes_models(app: tauri::AppHandle) -> Result<ModelsOut, String> {
    let (_, loaded) = tauri::async_runtime::spawn_blocking(profiles::refresh_models).await.map_err(|e| e.to_string())??;
    refresh_tray_menu(&app);
    Ok(ModelsOut { modes: modes_get(), loaded })
}

/// Solo i modelli caricati ora: lettura leggera per il riquadro della dashboard.
#[tauri::command]
async fn modes_loaded() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(profiles::loaded_models).await.unwrap_or_default()
}

#[tauri::command]
fn modes_set_ia(preset: Option<String>, model: Option<String>, engine: Option<String>, app: tauri::AppHandle) -> Result<ModesOut, String> {
    profiles::set_ia_choice(preset, model, engine)?;
    refresh_tray_menu(&app);
    Ok(modes_get())
}

/// Cosa c'e' su questo PC (GPU NVIDIA, Afterburner, programmi per modelli locali).
#[tauri::command]
async fn system_caps() -> profiles::Caps {
    tauri::async_runtime::spawn_blocking(profiles::caps).await.unwrap_or_default()
}

#[tauri::command]
fn modes_import(path: Option<String>, app: tauri::AppHandle) -> Result<ModesOut, String> {
    profiles::import_presets(path)?;
    refresh_tray_menu(&app);
    Ok(modes_get())
}

#[tauri::command]
fn modes_set_gpu_auto(enabled: bool, state: tauri::State<'_, AppState>) -> Result<ModesOut, String> {
    profiles::set_gpu_auto(enabled)?;
    state.engine.lock().map_err(|e| e.to_string())?.auto_gpu.enabled = enabled;
    Ok(modes_get())
}

#[tauri::command]
async fn mode_apply(mode: String, app: tauri::AppHandle) -> Result<String, String> {
    apply_mode(app, mode).await
}

/// Domande e avanzamento delle modalita': finestre di Windows e aggiornamenti all'interfaccia.
struct TauriModeUi(tauri::AppHandle);

impl profiles::ModeUi for TauriModeUi {
    fn ask(&self, title: &str, question: &str) -> bool {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        self.0
            .dialog()
            .message(question)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::YesNo)
            .blocking_show()
    }
    fn progress(&self, _text: &str) {
        let _ = self.0.emit("modes", modes_get());
    }
}

/// Versione di Hindsight installata e aggiornamento in corso.
#[tauri::command]
async fn hindsight_state() -> hindsight::Stato {
    tauri::async_runtime::spawn_blocking(hindsight::stato).await.unwrap_or_default()
}

/// Chiede a pypi.org se c'e' una versione piu' recente di Hindsight.
#[tauri::command]
async fn hindsight_check() -> Result<hindsight::Controllo, String> {
    tauri::async_runtime::spawn_blocking(hindsight::sistema).await.map_err(|e| e.to_string())??;
    hindsight::controlla().await
}

struct HindsightUi(TauriModeUi);

impl profiles::ModeUi for HindsightUi {
    fn ask(&self, title: &str, question: &str) -> bool {
        self.0.ask(title, question)
    }
    fn progress(&self, text: &str) {
        let _ = self.0 .0.emit("hindsight-fase", text);
    }
}

/// Installa una versione di Hindsight; dura qualche minuto, quindi alla fine c'e' anche una notifica.
#[tauri::command]
async fn hindsight_update(version: String, app: tauri::AppHandle) -> Result<String, String> {
    let ui = HindsightUi(TauriModeUi(app.clone()));
    let res = tauri::async_runtime::spawn_blocking(move || hindsight::aggiorna(&version, &ui)).await.map_err(|e| e.to_string())?;
    let _ = app.emit("hindsight-fase", hindsight::fase());
    use tauri_plugin_notification::NotificationExt;
    let body = match &res { Ok(m) => m.clone(), Err(e) => e.clone() };
    let _ = app.notification().builder().title("MonitoringCraftTool").body(body).show();
    res
}

/// Applica la modalita' gioco o IA e avvisa interfaccia e tray.
async fn apply_mode(app: tauri::AppHandle, mode: String) -> Result<String, String> {
    let ui = TauriModeUi(app.clone());
    let res = tauri::async_runtime::spawn_blocking(move || profiles::apply_mode(&mode, &ui)).await.map_err(|e| e.to_string())?;
    let st = tauri::async_runtime::spawn_blocking(profiles::state).await.unwrap_or_default();
    sync_tray(&app, &st);
    let _ = app.emit("profiles", &st);
    let _ = app.emit("modes", modes_get());
    {
        use tauri_plugin_notification::NotificationExt;
        let body = match &res { Ok(m) => m.clone(), Err(e) => e.clone() };
        let _ = app.notification().builder().title("MonitoringCraftTool").body(body).show();
    }
    res
}

/// Esegue un'azione dei profili e avvisa interfaccia e menu della tray del nuovo stato.
async fn run_profile(app: tauri::AppHandle, action: String) -> Result<profiles::ProfileState, String> {
    let res = tauri::async_runtime::spawn_blocking(move || profiles::run(&action)).await.map_err(|e| e.to_string())?;
    let st = match &res {
        Ok(s) => s.clone(),
        Err(_) => tauri::async_runtime::spawn_blocking(profiles::state).await.unwrap_or_default(),
    };
    sync_tray(&app, &st);
    let _ = app.emit("profiles", &st);
    if let Err(e) = &res {
        use tauri_plugin_notification::NotificationExt;
        let _ = app.notification().builder().title("MonitoringCraftTool").body(e.clone()).show();
    }
    res
}

/// Aggiorna la spunta "GPU a frequenze fisse" nel menu della tray.
fn sync_tray(app: &tauri::AppHandle, st: &profiles::ProfileState) {
    let Some(slot) = app.try_state::<TraySlot>() else { return };
    let guard = slot.0.lock().unwrap();
    if let Some(item) = guard.as_ref() {
        let _ = item.gpu.set_checked(st.gpu_locked);
        let label = if st.gpu_locked && st.follows_curve {
            "GPU a frequenze fisse (curva attiva)".to_string()
        } else if st.gpu_locked {
            format!("GPU a frequenze fisse ({} MHz)", st.gpu_mhz)
        } else {
            "GPU a frequenze fisse".to_string()
        };
        let _ = item.gpu.set_text(label);
        let _ = item.gpu_auto.set_checked(profiles::modes().gpu_auto);
    }
}

async fn tokio_sleep(secs: u64) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(Duration::from_secs(secs))).await;
}

// ----- ventole

fn fans_file() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("MonitoringCraftTool").join("ventole.json")
}

fn fans_load() -> mct_core::fans::FanConfig {
    std::fs::read_to_string(fans_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn fans_store(c: &mct_core::fans::FanConfig) -> Result<(), String> {
    let f = fans_file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&f, serde_json::to_string_pretty(c).unwrap_or_default()).map_err(|e| e.to_string())
}

#[tauri::command]
fn fans_get() -> mct_core::fans::FanConfig {
    fans_load()
}

/// Salva i profili delle ventole e applica subito quello attivo.
#[tauri::command]
fn fans_save(config: mct_core::fans::FanConfig, state: tauri::State<'_, AppState>, app: tauri::AppHandle) -> Result<mct_core::fans::FanConfig, String> {
    let mut config = config;
    for p in &mut config.profili {
        p.nome = p.nome.trim().to_string();
        for c in p.ventole.values_mut() {
            c.punti.retain(|(t, v)| t.is_finite() && v.is_finite());
            c.punti.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }
    if !config.attivo.is_empty() && !config.profili.iter().any(|p| p.nome == config.attivo) {
        config.attivo.clear();
    }
    fans_store(&config)?;
    state.engine.lock().map_err(|e| e.to_string())?.fans.set_config(config.clone());
    refresh_tray_menu(&app);
    let _ = app.emit("fans", &config);
    Ok(config)
}

#[tauri::command]
fn fans_activate(name: String, state: tauri::State<'_, AppState>, app: tauri::AppHandle) -> Result<mct_core::fans::FanConfig, String> {
    let mut c = fans_load();
    if !name.is_empty() && !c.profili.iter().any(|p| p.nome == name) {
        return Err(format!("Profilo ventole \"{name}\" non trovato"));
    }
    c.attivo = name;
    fans_save(c, state, app)
}

// ----- curva della GPU (lettura) e profili di Afterburner

#[derive(Serialize)]
struct GpuCurveInfo {
    curve: Option<mct_core::nvapi::VfCurve>,
    curve_error: Option<String>,
    nvml: mct_core::nvapi::NvmlTuning,
    ab_file: Option<String>,
    ab_profiles: Vec<mct_core::nvapi::AbProfile>,
    /// Curva di fabbrica (uV, kHz), base per l'editor dei profili.
    factory: Option<Vec<(u32, u32)>>,
    dump: Option<String>,
}

#[tauri::command]
async fn gpu_curve_info() -> GpuCurveInfo {
    tauri::async_runtime::spawn_blocking(|| {
        let (curve, curve_error) = match mct_core::nvapi::NvApi::new().and_then(|n| n.read_curve(0)) {
            Ok(c) => (Some(c), None),
            Err(e) => (None, Some(e)),
        };
        let (ab_file, ab_profiles) = match mct_core::nvapi::find_ab_profiles() {
            Some((p, txt)) => (Some(p.to_string_lossy().into_owned()), mct_core::nvapi::parse_ab_profiles(&txt)),
            None => (None, vec![]),
        };
        if let Some(c) = &curve {
            gpuprof::save_factory_curve(c);
        }
        let factory = gpuprof::factory_curve();
        let mut info = GpuCurveInfo { curve, curve_error, nvml: mct_core::nvapi::nvml_tuning(), ab_file, ab_profiles, factory, dump: None };
        // Copia su file per l'analisi (curva letta dal driver + profili di Afterburner).
        let dir = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("MonitoringCraftTool");
        let file = dir.join("gpu-diagnostica.json");
        if std::fs::create_dir_all(&dir).is_ok() {
            if let Ok(txt) = serde_json::to_string_pretty(&info) {
                if std::fs::write(&file, txt).is_ok() {
                    info.dump = Some(file.to_string_lossy().into_owned());
                }
            }
        }
        info
    })
    .await
    .unwrap_or(GpuCurveInfo { curve: None, curve_error: Some("errore interno".into()), nvml: Default::default(), ab_file: None, ab_profiles: vec![], factory: None, dump: None })
}

// ----- profili GPU (curva + limite di potenza)

#[tauri::command]
fn gpu_profiles_get() -> gpuprof::GpuProfiles {
    gpuprof::load()
}

#[tauri::command]
fn gpu_profiles_import(app: tauri::AppHandle) -> Result<gpuprof::GpuProfiles, String> {
    let c = gpuprof::import_afterburner()?;
    refresh_tray_menu(&app);
    Ok(c)
}

/// Curva di fabbrica per l'editor (la rileva da sola se non e' ancora salvata).
#[tauri::command]
async fn gpu_factory_curve() -> Result<Vec<(u32, u32)>, String> {
    tauri::async_runtime::spawn_blocking(gpuprof::ensure_factory_curve).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn gpu_profile_save(profilo: gpuprof::GpuProfile, vecchio: Option<String>, app: tauri::AppHandle) -> Result<gpuprof::GpuProfiles, String> {
    let c = gpuprof::save_profile(profilo, vecchio)?;
    refresh_tray_menu(&app);
    Ok(c)
}

#[tauri::command]
fn gpu_profiles_delete(nome: String, app: tauri::AppHandle) -> Result<gpuprof::GpuProfiles, String> {
    let mut c = gpuprof::load();
    c.profili.retain(|p| p.nome != nome);
    gpuprof::save(&c)?;
    refresh_tray_menu(&app);
    Ok(c)
}

#[tauri::command]
async fn gpu_profile_apply(nome: String, app: tauri::AppHandle) -> Result<String, String> {
    apply_gpu_profile(app, nome, true).await
}

async fn apply_gpu_profile(app: tauri::AppHandle, nome: String, notify_ok: bool) -> Result<String, String> {
    let res = tauri::async_runtime::spawn_blocking(move || gpuprof::apply(&nome)).await.map_err(|e| e.to_string())?;
    refresh_tray_menu(&app);
    let _ = app.emit("gpu-profiles", gpuprof::load());
    if notify_ok || res.is_err() {
        use tauri_plugin_notification::NotificationExt;
        let body = match &res { Ok(m) => m.clone(), Err(e) => format!("Profilo GPU: {e}") };
        let _ = app.notification().builder().title("MonitoringCraftTool").body(body).show();
    }
    res
}

// ----- avvio con il computer e icona nella barra di sistema

const TRAY_ID: &str = "mct-tray";

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

struct TrayItems {
    gpu: tauri::menu::CheckMenuItem<tauri::Wry>,
    gpu_auto: tauri::menu::CheckMenuItem<tauri::Wry>,
}

#[derive(Default)]
struct TraySlot(Mutex<Option<TrayItems>>);

/// Menu della tray: profili d'uso, GPU, profili delle ventole, Apri ed Esci.
/// Si ricostruisce quando cambiano i profili delle ventole.
fn build_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
    let open = MenuItem::with_id(app, "open", "Apri MonitoringCraftTool", true, None::<&str>)?;
    let gioco = MenuItem::with_id(app, "mode-gioco", "Modalità gioco", true, None::<&str>)?;
    let mcfg = profiles::modes();
    let ia_label = if mcfg.ia_modello.is_empty() {
        "Modalità IA (scegli il modello in Regolazioni > IA locale)".to_string()
    } else if mcfg.ia_preset.is_empty() {
        format!("Modalità IA ({})", mcfg.ia_name())
    } else {
        format!("Modalità IA ({})", mcfg.ia_preset)
    };
    let ia = MenuItem::with_id(app, "mode-ia", ia_label, true, None::<&str>)?;
    let gpu = CheckMenuItem::with_id(app, "gpu-fissa", "GPU a frequenze fisse", true, profiles::GPU_LOCKED.load(Ordering::Relaxed), None::<&str>)?;
    let gpu_auto = CheckMenuItem::with_id(app, "gpu-auto", "Frequenze fisse solo mentre l'LLM lavora", true, profiles::modes().gpu_auto, None::<&str>)?;
    let gcfg = gpuprof::load();
    let gpu_menu = Submenu::with_id(app, "gpuprof", "Profilo GPU", true)?;
    gpu_menu.append(&CheckMenuItem::with_id(app, "gpu:", "Curva di fabbrica", true, gcfg.attivo.is_empty(), None::<&str>)?)?;
    for p in &gcfg.profili {
        let label = format!("{} ({:.0} MHz a {:.0} mV)", p.nome, p.max_mhz, p.max_mv);
        gpu_menu.append(&CheckMenuItem::with_id(app, format!("gpu:{}", p.nome), label, true, gcfg.attivo == p.nome, None::<&str>)?)?;
    }
    let fcfg = fans_load();
    let fans = Submenu::with_id(app, "fans", "Ventole", true)?;
    fans.append(&CheckMenuItem::with_id(app, "fan:", "Automatiche (BIOS)", true, fcfg.attivo.is_empty(), None::<&str>)?)?;
    for p in &fcfg.profili {
        fans.append(&CheckMenuItem::with_id(app, format!("fan:{}", p.nome), &p.nome, true, fcfg.attivo == p.nome, None::<&str>)?)?;
    }
    let quit = MenuItem::with_id(app, "quit", "Esci", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    // Le voci che su questo PC non possono funzionare restano visibili ma spente, con il motivo.
    let caps = profiles::caps_cached();
    let ai = caps.studio || caps.ollama || caps.lmstudio;
    if !ai {
        gioco.set_enabled(false)?;
        ia.set_enabled(false)?;
        ia.set_text("Modalità IA (serve Unsloth Studio, Ollama o LM Studio)")?;
    }
    if !caps.nvidia {
        for i in [&gpu, &gpu_auto] {
            i.set_enabled(false)?;
        }
        gpu.set_text("GPU a frequenze fisse (solo schede NVIDIA)")?;
        gpu_menu.set_enabled(false)?;
    }
    let items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = vec![&open, &sep1, &gioco, &ia, &gpu, &gpu_auto, &sep2, &gpu_menu, &fans, &sep3, &quit];
    let menu = Menu::with_items(app, &items)?;
    if let Some(slot) = app.try_state::<TraySlot>() {
        *slot.0.lock().unwrap() = Some(TrayItems { gpu, gpu_auto });
    }
    Ok(menu)
}

fn refresh_tray_menu(app: &tauri::AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id(TRAY_ID), build_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

/// Icona nella barra di sistema, sempre presente: clic per aprire; menu con i profili.
fn create_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    app.manage(TraySlot::default());
    let menu = build_menu(app)?;
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let st = tauri::async_runtime::spawn_blocking(profiles::state).await.unwrap_or_default();
            sync_tray(&app, &st);
        });
    }
    let mut b = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("MonitoringCraftTool")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            "mode-gioco" | "mode-ia" => {
                let mode = ev.id().as_ref().trim_start_matches("mode-").to_string();
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = apply_mode(app, mode).await;
                });
            }
            "gpu-auto" => {
                let enabled = !profiles::modes().gpu_auto;
                if let Some(st) = app.try_state::<AppState>() {
                    let _ = modes_set_gpu_auto(enabled, st);
                }
                if let Some(t) = app.try_state::<TraySlot>() {
                    if let Some(i) = t.0.lock().unwrap().as_ref() {
                        let _ = i.gpu_auto.set_checked(enabled);
                    }
                }
                let _ = app.emit("modes", modes_get());
            }
            "gpu-fissa" => {
                // La spunta la decide lo stato reale, non il clic.
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let locked = tauri::async_runtime::spawn_blocking(profiles::state).await.map(|s| s.gpu_locked).unwrap_or(false);
                    let _ = run_profile(app, if locked { "GpuAuto" } else { "GpuFissa" }.into()).await;
                });
            }
            id if id.starts_with("gpu:") => {
                let nome = id.trim_start_matches("gpu:").to_string();
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = apply_gpu_profile(app, nome, true).await;
                });
            }
            id if id.starts_with("fan:") => {
                let name = id.trim_start_matches("fan:").to_string();
                if let Some(st) = app.try_state::<AppState>() {
                    let _ = fans_activate(name, st, app.clone());
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

fn autostart_enabled(app: &tauri::AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

fn autostart_file() -> PathBuf {
    keyboard::file().with_file_name("avvio.json")
}

fn exe_date() -> u64 {
    let date = std::env::current_exe().and_then(std::fs::metadata).and_then(|m| m.modified()).ok();
    date.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// La voce Run esiste, anche se spenta da Gestione attivita'. Nel dubbio si risponde di si'.
fn autostart_entry_present(app: &tauri::AppHandle) -> bool {
    let mut cmd = std::process::Command::new("reg.exe");
    cmd.args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", &app.package_info().name]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.output().map_or(true, |o| o.status.code() != Some(1))
}

/// Tiene una copia della scelta "Avvia con il computer" e la rimette se una reinstallazione l'ha tolta.
fn autostart_sync(app: &tauri::AppHandle) {
    use tauri_plugin_autostart::ManagerExt;
    let saved: mct_core::avvio::Saved =
        std::fs::read_to_string(autostart_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if saved.attivo && !autostart_enabled(app) && saved.lost(exe_date(), autostart_entry_present(app)) {
        if let Err(e) = app.autolaunch().enable() {
            eprintln!("Avvio con il computer non ripristinato: {e}");
            return; // si riprova al prossimo avvio
        }
    }
    autostart_remember(app);
}

fn autostart_remember(app: &tauri::AppHandle) {
    let now = mct_core::avvio::Saved { attivo: autostart_enabled(app), programma: exe_date() };
    let file = autostart_file();
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = settings::atomic_write(&file, &serde_json::to_string(&now).unwrap_or_default());
}

#[tauri::command]
fn autostart_get(app: tauri::AppHandle) -> bool {
    autostart_enabled(&app)
}

/// Attiva/disattiva l'avvio con Windows; con l'avvio attivo l'app vive nella barra di sistema.
#[tauri::command]
fn autostart_set(enabled: bool, app: tauri::AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(|e| e.to_string())?;
    autostart_remember(&app);
    Ok(autostart_enabled(&app))
}

fn run_gpu_task(action: String) -> i32 {
    if !matches!(action.as_str(), "GpuFissa" | "GpuAuto") {
        return 2;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) else { return 1 };
    let script = dir.join("scripts").join("profili.ps1");
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]).arg(&script).args(["-Action", &action]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    if cmd.spawn().is_ok() { 0 } else { 1 }
}

fn main() {
    // Modalita' con privilegi, avviata dall'attivita' pianificata: applica il profilo GPU ed esce.
    if std::env::args().any(|a| a == "--gpu-apply") {
        std::process::exit(gpuprof::run_elevated());
    }
    if std::env::args().any(|a| a == "--ram-apply") {
        std::process::exit(ram::run_elevated());
    }
    // Attivita' pianificate GpuFissa/GpuAuto: lancia profili.ps1 senza finestra ed esce subito
    // (la sorveglianza di GpuFissa resta nello script e non deve vedere questo processo).
    if let Some(i) = std::env::args().position(|a| a == "--gpu-task") {
        std::process::exit(run_gpu_task(std::env::args().nth(i + 1).unwrap_or_default()));
    }
    let app = tauri::Builder::default()
        // Una sola istanza: riaprendo il programma si mostra la finestra gia' aperta.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // All'accesso arrivano due avvii, dall'attivita' pianificata e dalla voce Run: il secondo non apre nulla.
            if !args.iter().any(|a| a == "--autostart") {
                show_main(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            // Con l'avvio automatico attivo la X nasconde la finestra nella barra di sistema.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && autostart_enabled(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let from_autostart = std::env::args().any(|a| a == "--autostart");
            autostart_sync(app.handle());
            // L'attivita' pianificata c'e' sempre; decide la scelta "Avvia con il computer".
            if std::env::args().any(|a| a == "--autostart-task") && !autostart_enabled(app.handle()) {
                std::process::exit(0);
            }
            // Le modalita' gioco/IA non ripartono mai da sole: le avvia l'utente.
            profiles::clear_active_mode();
            create_tray(app.handle())?;
            // Come faceva Afterburner: all'avvio si riapplica l'ultimo profilo GPU
            // (la curva si perde a ogni riavvio di Windows o del driver).
            if !gpuprof::load().attivo.is_empty() {
                let h = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio_sleep(8).await;
                    let nome = gpuprof::load().attivo;
                    let _ = apply_gpu_profile(h, nome, false).await;
                });
            }
            if !from_autostart {
                show_main(app.handle());
            }

            keyboard::start();
            luci::start();
            ram::start(luci::visible(luci::load()).ram);
            let monitor = Monitor::new();
            let info = monitor.system_info();
            let engine = Arc::new(Mutex::new(Engine {
                monitor,
                history: History::new(HISTORY_LEN),
                logger: None,
                log_every: 1,
                log_counter: 0,
                log_error: None,
                log_session: String::new(),
                log_part: 0,
                log_rev: 0,
                alarms: Default::default(),
                auto_gpu: profiles::AutoGpu::new(),
                fans: mct_core::fans::FanEngine::new(fans_load()),
                fan_error: None,
                lhm_was_ok: false,
            }));
            let interval_ms = Arc::new(AtomicU64::new(1000));
            let log_dir = app
                .path()
                .document_dir()
                .unwrap_or_else(|_| std::env::temp_dir())
                .join("MonitoringCraftTool")
                .join("Registrazioni");
            let settings = settings::Settings {
                dir: app.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir().join("MonitoringCraftTool")),
                export_dir: app
                    .path()
                    .document_dir()
                    .unwrap_or_else(|_| std::env::temp_dir())
                    .join("MonitoringCraftTool")
                    .join("Backup"),
                extra: vec![
                    ("gpu-profili.json", gpuprof::config_file()),
                    ("ventole.json", fans_file()),
                    ("tastiera.json", keyboard::file()),
                    ("luci.json", luci::file()),
                    ("profili.json", profiles::config_file()),
                ],
            };
            let log_dir_thread = log_dir.clone();
            let info_thread = info.clone();
            app.manage(AppState { settings, engine: engine.clone(), interval_ms: interval_ms.clone(), info, log_dir });

            let backup_handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(settings::BACKUP_EVERY);
                if let Err(e) = backup_handle.state::<AppState>().settings.backup_if_changed() {
                    eprintln!("Backup periodico: {e}");
                }
            });

            let handle = app.handle().clone();
            // LHM all'avvio: se non risponde si prova ad accenderlo, fino a 3 volte a 20 s di distanza
            // (dopo un riavvio del PC il sistema puo' essere ancora lento).
            let mut lhm_tries = 0u32;
            let mut lhm_next = Instant::now();
            std::thread::spawn(move || loop {
                let started = Instant::now();
                {
                    let mut guard = engine.lock().unwrap();
                    let e = &mut *guard;
                    let sample = e.monitor.sample();
                    let cat = e.monitor.catalog();
                    e.history.push(sample.t, cat.sensors.iter().map(|s| s.id.as_str()).zip(sample.values.iter().copied()));

                    // Nuovi sensori comparsi durante la registrazione: si continua in un nuovo file
                    // (parte N) che li comprende tutti, cosi' nulla resta fuori dal log.
                    let mut rotate = false;
                    if e.logger.is_some() && cat.rev != e.log_rev {
                        let known: std::collections::HashSet<&str> =
                            e.logger.as_ref().map(|l| l.column_ids().collect()).unwrap_or_default();
                        let new_sensors = cat.sensors.iter().any(|s| !known.contains(s.id.as_str()));
                        e.log_rev = cat.rev;
                        rotate = new_sensors;
                    }
                    if rotate {
                        {
                            if let Some(old) = e.logger.take() {
                                let _ = old.stop();
                            }
                            e.log_part += 1;
                            match open_log(e, &log_dir_thread, &info_thread) {
                                Ok(l) => e.logger = Some(l),
                                Err(err) => e.log_error = Some(format!("Registrazione interrotta: {err}")),
                            }
                        }
                    }
                    let cat = e.monitor.catalog();
                    if let Some(logger) = e.logger.as_mut() {
                        e.log_counter += 1;
                        if e.log_counter >= e.log_every {
                            e.log_counter = 0;
                            let note = top_processes(&sample);
                            let res = logger.write_row(
                                sample.t,
                                |id| cat.sensors.iter().position(|s| s.id == id).map(|i| sample.values[i]),
                                &note,
                            );
                            if let Err(err) = res {
                                e.log_error = Some(format!("Registrazione interrotta: {err}"));
                                if let Some(l) = e.logger.take() {
                                    let _ = l.stop();
                                }
                            }
                        }
                    }
                    if lhm_tries < 3 && Instant::now() >= lhm_next {
                        let lhm_ok = sample.sources.iter().any(|s| s.name == "LibreHardwareMonitor" && s.ok);
                        if lhm_ok || !lhm::info().installed {
                            lhm_tries = 3;
                        } else {
                            lhm_tries += 1;
                            lhm_next = Instant::now() + Duration::from_secs(20);
                            if let Ok(script) = lhm_script(&handle) {
                                let _ = lhm::start(&script);
                            }
                        }
                    }
                    let cat = e.monitor.catalog();
                    let (alarm_status, fire) = e.alarms.check(sample.t, |id| {
                        cat.sensors.iter().position(|s| s.id == id).map(|i| sample.values[i])
                    });
                    // Luci che seguono la temperatura della CPU.
                    let cpu_temp = |any: bool| {
                        cat.sensors.iter().position(|s| {
                            let name = s.name.to_lowercase();
                            s.category == "Temperature"
                                && cat.hardware.iter().any(|h| h.id == s.hw && h.kind == mct_core::kind::CPU)
                                && (any || name.contains("package") || name.contains("tctl"))
                        })
                    };
                    let value = cpu_temp(false).or_else(|| cpu_temp(true)).map(|i| sample.values[i]).filter(|v| v.is_finite());
                    mct_core::effetti::set_cpu_temp(value);
                    // Ventole: curva del profilo attivo, inviata a LibreHardwareMonitor.
                    let lhm_ok = sample.sources.iter().any(|s| s.name == "LibreHardwareMonitor" && s.ok);
                    if lhm_ok && !e.lhm_was_ok {
                        e.fans.resend(); // LHM (ri)partito: riapplica tutto
                    }
                    e.lhm_was_ok = lhm_ok;
                    let (fan_set, fan_states) = e.fans.tick(|id| {
                        cat.sensors.iter().position(|s| s.id == id).map(|i| sample.values[i])
                    });
                    if lhm_ok {
                        for (id, v) in fan_set {
                            match e.monitor.set_fan(&id, v) {
                                Ok(()) => e.fan_error = None,
                                Err(err) => {
                                    e.fan_error = Some(format!("Ventola {id}: {err}"));
                                    e.fans.resend();
                                }
                            }
                        }
                    } else if e.fans.active().is_some() {
                        e.fan_error = Some("LibreHardwareMonitor non attivo: ventole al BIOS".into());
                    }
                    let log = e.logger.as_ref().map(|l| l.status()).unwrap_or_else(Logger::inactive);
                    let _ = handle.emit(
                        "sample",
                        SamplePayload {
                            sample: &sample,
                            log,
                            log_error: e.log_error.clone(),
                            alarms: alarm_status,
                            fans: fan_states,
                            fan_error: e.fan_error.clone(),
                        },
                    );
                    if let Some(action) = e.auto_gpu.tick(sample.llm_busy) {
                        let (app, eng) = (handle.clone(), engine.clone());
                        e.auto_gpu.spawn(action, move |res| {
                            let st = match &res {
                                Ok(s) => s.clone(),
                                Err(err) => {
                                    if let Ok(mut g) = eng.lock() {
                                        g.auto_gpu.failed();
                                    }
                                    use tauri_plugin_notification::NotificationExt;
                                    let _ = app
                                        .notification()
                                        .builder()
                                        .title("MonitoringCraftTool")
                                        .body(format!("Blocco automatico della GPU: {err}"))
                                        .show();
                                    profiles::state()
                                }
                            };
                            sync_tray(&app, &st);
                            let _ = app.emit("profiles", &st);
                        });
                    }
                    drop(guard);
                    if !fire.is_empty() {
                        notify_alarms(&handle, fire);
                    }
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
            open_donation,
            lhm_info,
            lhm_install,
            lhm_start,
            settings_load,
            settings_save,
            backups_list,
            backup_read,
            backup_now,
            backup_restore_files,
            memchat_list,
            memchat_forget,
            memchat_search,
            hindsight_start,
            hindsight_state,
            hindsight_check,
            hindsight_update,
            settings_export,
            update::check_update,
            update::install_update,
            update::app_version,
            autostart_get,
            autostart_set,
            net_adapters,
            psu_info,
            alarms_set,
            alarm_snooze,
            profiles_state,
            profiles_set_gpu,
            profiles_run,
            modes_get,
            modes_set_ia,
            modes_import,
            system_caps,
            modes_models,
            modes_loaded,
            modes_set_gpu_auto,
            fans_get,
            fans_save,
            fans_activate,
            gpu_curve_info,
            gpu_profiles_get,
            gpu_profiles_import,
            gpu_profiles_delete,
            gpu_profile_save,
            gpu_factory_curve,
            gpu_profile_apply,
            mode_apply,
            keyboard::keyboard_get,
            keyboard::keyboard_save,
            keyboard::keyboard_status,
            keyboard::keyboard_import,
            keyboard::keyboard_asus_service,
            keyboard::keyboard_boot_color,
            luci::luci_get,
            luci::luci_save,
            luci::luci_status,
            luci::luci_master_get,
            luci::luci_master_set,
            ram::ram_status,
            ram::ram_activate
        ])
        .build(tauri::generate_context!())
        .expect("errore all'avvio di MonitoringCraftTool");
    app.run(|handle, event| {
        // LibreHardwareMonitor vive insieme all'app: quando l'app esce lo chiudiamo.
        if let tauri::RunEvent::Exit = event {
            // Ventole restituite al BIOS prima di chiudere LHM.
            if let Some(st) = handle.try_state::<AppState>() {
                if let Ok(mut e) = st.engine.lock() {
                    for id in e.fans.release_all() {
                        let _ = e.monitor.set_fan(&id, None);
                    }
                }
            }
            if let Ok(script) = lhm_script(handle) {
                lhm::stop(&script);
            }
        }
    });
}
