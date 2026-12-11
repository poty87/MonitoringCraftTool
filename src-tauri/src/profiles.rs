//! Profili d'uso del PC: modalita' gioco e modalita' IA (script dell'utente) e GPU a frequenze fisse.
//!
//! Le modalita' avviano gli script PowerShell scelti dall'utente (per esempio quelli che scaricano
//! o caricano il modello in Unsloth Studio) con i suoi permessi; la modalita' gioco, alla fine,
//! riporta anche la GPU alle frequenze automatiche.
//!
//! Le azioni che richiedono l'amministratore girano in attivita' pianificate registrate
//! dall'installer (scripts/profili.ps1 -Action Install). L'app le avvia senza UAC e legge
//! l'esito da %ProgramData%\MonitoringCraftTool\profili\stato.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const TASK_PREFIX: &str = "MonitoringCraftTool - ";

fn root() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("MonitoringCraftTool").join("profili")
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct RawState {
    gpu_fissa: bool,
    gpu_mhz: u32,
    mem_mhz: u32,
    segui_curva: bool,
    boot: String,
    ultimo: String,
    esito: String,
    ok: bool,
    quando: String,
}

#[derive(Serialize, Clone, Default)]
pub struct ProfileState {
    pub supported: bool,
    pub gpu_locked: bool,
    pub gpu_mhz: u32,
    pub mem_mhz: u32,
    /// Bloccata al massimo della curva attiva (segue il profilo di Afterburner).
    pub follows_curve: bool,
    /// Valori scelti dall'utente ("core,memorie"); vuoto = massimo della scheda.
    pub gpu_target: String,
    pub last_action: String,
    pub last_result: String,
    pub last_ok: bool,
    pub last_when: String,
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Ora di avvio di Windows nello stesso formato scritto dallo script: il blocco della GPU
/// sparisce al riavvio, quindi uno stato salvato prima dell'ultimo avvio non vale piu'.
fn boot_marker() -> Option<String> {
    let out = hidden(Command::new("powershell.exe").args([
        "-NoProfile",
        "-Command",
        "(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToString('o')",
    ]))
    .output()
    .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn read_raw() -> Option<RawState> {
    let txt = std::fs::read_to_string(root().join("stato.json")).ok()?;
    serde_json::from_str(txt.trim_start_matches('\u{feff}')).ok()
}

/// Ultimo stato noto del blocco GPU (evita di rileggerlo a ogni campione).
pub static GPU_LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn state() -> ProfileState {
    let st = state_inner();
    GPU_LOCKED.store(st.gpu_locked, std::sync::atomic::Ordering::Relaxed);
    st
}

fn state_inner() -> ProfileState {
    let raw = read_raw().unwrap_or_default();
    let mut locked = raw.gpu_fissa;
    if locked {
        if let Some(b) = boot_marker() {
            if !b.is_empty() && b != raw.boot {
                locked = false;
            }
        }
    }
    ProfileState {
        supported: cfg!(target_os = "windows"),
        gpu_locked: locked,
        gpu_mhz: if locked { raw.gpu_mhz } else { 0 },
        mem_mhz: if locked { raw.mem_mhz } else { 0 },
        follows_curve: locked && raw.segui_curva,
        gpu_target: std::fs::read_to_string(root().join("gpu-fissa.txt")).unwrap_or_default().trim().to_string(),
        last_action: raw.ultimo,
        last_result: raw.esito,
        last_ok: raw.ok,
        last_when: raw.quando,
    }
}

/// Salva le frequenze da usare per il blocco ("core,memorie" in MHz, vuoto = massimo).
pub fn set_gpu_target(core: Option<u32>, mem: Option<u32>) -> Result<(), String> {
    let txt = match (core, mem) {
        (None, None) => String::new(),
        (c, m) => format!("{},{}", c.unwrap_or(0), m.unwrap_or(0)),
    };
    std::fs::create_dir_all(root()).map_err(|e| e.to_string())?;
    std::fs::write(root().join("gpu-fissa.txt"), txt).map_err(|e| format!("Impossibile salvare le frequenze: {e}"))
}

/// Avvia l'attivita' pianificata dell'azione e aspetta che lo script scriva l'esito.
pub fn run(action: &str) -> Result<ProfileState, String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    if !["GpuFissa", "GpuAuto"].contains(&action) {
        return Err(format!("Azione sconosciuta: {action}"));
    }
    let before = read_raw().map(|r| r.quando).unwrap_or_default();
    let task = format!("{TASK_PREFIX}{action}");
    let out = hidden(Command::new("schtasks.exe").args(["/Run", "/TN", &task]))
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "Attivita' \"{task}\" non trovata o non avviabile. Reinstalla l'ultima versione di MonitoringCraftTool. ({})",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(300));
        if let Some(r) = read_raw() {
            if r.quando != before && r.ultimo == action {
                let s = state();
                return if r.ok { Ok(s) } else { Err(r.esito) };
            }
        }
    }
    Err("Nessuna risposta dallo script dei profili entro 15 secondi.".into())
}

// ----- modalita' gioco e IA

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct ModeConfig {
    /// Script PowerShell della modalita' gioco (vuoto = solo GPU automatica).
    pub gioco: String,
    /// Script PowerShell della modalita' IA.
    pub ia: String,
    /// Ultima modalita' applicata con successo ("gioco" / "ia").
    pub attiva: String,
    /// Blocco automatico: frequenze fisse solo mentre un llama-server sta generando.
    pub gpu_auto: bool,
}

fn config_file() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("MonitoringCraftTool").join("profili.json")
}

pub fn modes() -> ModeConfig {
    std::fs::read_to_string(config_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_modes(c: &ModeConfig) -> Result<(), String> {
    let f = config_file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&f, serde_json::to_string_pretty(c).unwrap_or_default()).map_err(|e| e.to_string())
}

pub fn set_scripts(gioco: String, ia: String) -> Result<ModeConfig, String> {
    let mut c = modes();
    for p in [&gioco, &ia] {
        let p = p.trim();
        if !p.is_empty() && !std::path::Path::new(p).is_file() {
            return Err(format!("Script non trovato: {p}"));
        }
    }
    c.gioco = gioco.trim().to_string();
    c.ia = ia.trim().to_string();
    save_modes(&c)?;
    Ok(c)
}

pub fn set_gpu_auto(enabled: bool) -> Result<ModeConfig, String> {
    let mut c = modes();
    c.gpu_auto = enabled;
    save_modes(&c)?;
    Ok(c)
}

/// Blocco automatico delle frequenze: si blocca appena un LLM lavora e si sblocca dopo
/// IDLE_UNLOCK senza lavoro. Tocca solo il blocco che ha messo lui, mai quello manuale.
pub struct AutoGpu {
    pub enabled: bool,
    locked_by_auto: bool,
    idle_since: Option<Instant>,
    working: std::sync::Arc<std::sync::atomic::AtomicBool>,
    retry_at: Option<Instant>,
}

const IDLE_UNLOCK: Duration = Duration::from_secs(20);

pub enum AutoAction {
    Lock,
    Unlock,
}

impl AutoGpu {
    pub fn new() -> Self {
        Self {
            enabled: modes().gpu_auto,
            locked_by_auto: false,
            idle_since: None,
            working: Default::default(),
            retry_at: None,
        }
    }

    /// Decide se bloccare o sbloccare. L'azione va eseguita con `spawn`.
    pub fn tick(&mut self, busy: bool) -> Option<AutoAction> {
        use std::sync::atomic::Ordering;
        if self.working.load(Ordering::Relaxed) || self.retry_at.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        if busy {
            self.idle_since = None;
        } else if self.idle_since.is_none() {
            self.idle_since = Some(Instant::now());
        }
        if self.locked_by_auto {
            // Sbloccato a mano nel frattempo: non c'e' piu' nulla da togliere.
            if !GPU_LOCKED.load(Ordering::Relaxed) {
                self.locked_by_auto = false;
                return None;
            }
            let idle = self.idle_since.is_some_and(|t| t.elapsed() >= IDLE_UNLOCK);
            if idle || !self.enabled {
                return Some(AutoAction::Unlock);
            }
        } else if self.enabled && busy && !GPU_LOCKED.load(Ordering::Relaxed) {
            return Some(AutoAction::Lock);
        }
        None
    }

    /// Esegue l'azione in un thread; `done` riceve l'esito.
    pub fn spawn(&mut self, a: AutoAction, done: impl FnOnce(Result<ProfileState, String>) + Send + 'static) {
        use std::sync::atomic::Ordering;
        let lock = matches!(a, AutoAction::Lock);
        self.working.store(true, Ordering::Relaxed);
        // Si assume riuscita; in caso di errore si riprova solo fra 5 minuti.
        self.locked_by_auto = lock;
        let working = self.working.clone();
        std::thread::spawn(move || {
            let r = run(if lock { "GpuFissa" } else { "GpuAuto" });
            working.store(false, Ordering::Relaxed);
            done(r);
        });
    }

    pub fn failed(&mut self) {
        self.retry_at = Some(Instant::now() + Duration::from_secs(300));
        self.locked_by_auto = GPU_LOCKED.load(std::sync::atomic::Ordering::Relaxed) && self.locked_by_auto;
    }
}

static RUNNING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn running() -> Option<String> {
    RUNNING.lock().ok().and_then(|g| g.clone())
}

/// Applica una modalita': esegue il suo script (le finestre di conferma dello script restano
/// visibili) e aspetta che finisca. Ritorna un messaggio da mostrare all'utente.
pub fn apply_mode(mode: &str) -> Result<String, String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    let cfg = modes();
    let script = match mode {
        "gioco" => cfg.gioco.clone(),
        "ia" => cfg.ia.clone(),
        _ => return Err(format!("Modalita' sconosciuta: {mode}")),
    };
    if mode == "ia" && script.is_empty() {
        return Err("Scegli prima lo script della modalita' IA nella scheda Profili.".into());
    }
    {
        let mut g = RUNNING.lock().map_err(|e| e.to_string())?;
        if let Some(r) = g.as_ref() {
            return Err(format!("La modalita' {r} e' ancora in corso."));
        }
        *g = Some(mode.to_string());
    }
    let res = (|| {
        let mut msg = Vec::new();
        if !script.is_empty() {
            let status = hidden(
                Command::new("powershell.exe").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script),
            )
            .status()
            .map_err(|e| format!("Impossibile avviare lo script: {e}"))?;
            if !status.success() {
                return Err(format!("Lo script {script} e' terminato con errore ({status})."));
            }
            msg.push("script eseguito".to_string());
        }
        if mode == "gioco" && state().gpu_locked {
            run("GpuAuto")?;
            msg.push("GPU di nuovo automatica".into());
        }
        Ok(msg.join(", "))
    })();
    if let Ok(mut g) = RUNNING.lock() {
        *g = None;
    }
    if res.is_ok() {
        let mut c = modes();
        c.attiva = mode.to_string();
        let _ = save_modes(&c);
    }
    res.map(|m| {
        let name = if mode == "gioco" { "Modalita' gioco" } else { "Modalita' IA" };
        if m.is_empty() { format!("{name} attiva.") } else { format!("{name} attiva: {m}.") }
    })
}
