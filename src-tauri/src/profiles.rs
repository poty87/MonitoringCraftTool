//! Profili d'uso del PC: modalita' gioco e modalita' IA e GPU a frequenze fisse.
//!
//! Modalita' IA: accende Unsloth Studio (senza finestra) se e' spento, poi carica il modello scelto
//! mentre Hindsight si avvia in parallelo. Modalita' gioco: ferma Hindsight, scarica il modello, chiude il server di
//! Studio senza finestra e riporta la GPU in automatico.
//!
//! Le azioni che richiedono l'amministratore girano in attivita' pianificate registrate
//! dall'installer (scripts/profili.ps1 -Action Install). L'app le avvia senza UAC e legge
//! l'esito da %ProgramData%\MonitoringCraftTool\profili\stato.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use mct_core::localai;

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

pub(crate) fn hidden(cmd: &mut Command) -> &mut Command {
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
    /// Modello di Unsloth Studio che la modalita' IA carica (percorso o id di Studio).
    pub ia_modello: String,
    /// Programma che serve il modello: "studio" (o vuoto), "ollama", "lmstudio".
    pub ia_motore: String,
    /// Opzioni di caricamento in piu' rispetto a quelle salvate in Studio (chiavi di /v1/load).
    pub ia_opzioni: serde_json::Map<String, serde_json::Value>,
    /// Ultimo elenco dei modelli installati letto da Studio (per mostrarlo anche a Studio spento).
    pub modelli: Vec<localai::StudioModel>,
    /// Configurazione scelta per la modalita' IA (nome di un preset; vuoto = impostazioni di Studio).
    pub ia_preset: String,
    /// Configurazioni di caricamento con nome (importate da profiles.json di local_llm.py).
    pub preset: Vec<IaPreset>,
    /// Ultima modalita' applicata con successo ("gioco" / "ia").
    pub attiva: String,
    /// Blocco automatico: frequenze fisse solo mentre un llama-server sta generando.
    pub gpu_auto: bool,
    /// Motori diversi da llama.cpp scelti negli ingranaggi di Studio ("repo:variante" -> "strata"),
    /// letti all'ultimo aggiornamento dell'elenco: servono a mostrare con cosa verra' caricato.
    pub studio_motori: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct IaPreset {
    pub nome: String,
    /// Modello di Studio (repository, es. unsloth/Qwen4-35B-A3B-GGUF).
    pub modello: String,
    pub nota: String,
    /// Opzioni di /v1/load (quantizzazione, contesto, cache KV, argomenti di llama.cpp...).
    pub opzioni: serde_json::Map<String, serde_json::Value>,
    /// Sezione "external" del profilo: il modello lo avvia local_llm.py fuori da Studio (es. Strata
    /// sulla porta 8080). Si conserva cosi' com'e'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external: Option<serde_json::Value>,
    /// Modello visto in /health dopo l'ultimo avvio riuscito di un profilo "external".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub servito: String,
}

impl IaPreset {
    /// Il modello servito da Strata e' quello di questo profilo "external".
    fn serves(&self, served: &str) -> bool {
        self.external.as_ref().is_some_and(|e| self.servito == served || localai::strata::external_serves(e, &[&self.nome, &self.modello], served))
    }
}

impl ModeConfig {
    /// Configurazione scelta, se e' di quelle avviate fuori da Studio.
    pub fn ia_external(&self) -> Option<&IaPreset> {
        self.preset.iter().find(|p| !self.ia_preset.is_empty() && p.nome == self.ia_preset && p.external.is_some())
    }
    /// Nome da mostrare per il modello caricato dalla modalita' IA.
    pub fn ia_label(&self, m: &localai::StudioModel) -> String {
        if self.ia_preset.is_empty() { m.nome.clone() } else { format!("{} ({})", m.nome, self.ia_preset) }
    }
    pub fn ia_model(&self) -> Option<&localai::StudioModel> {
        let same = |m: &&localai::StudioModel| motore(&m.motore) == motore(&self.ia_motore);
        self.modelli.iter().filter(same).find(|m| m.path == self.ia_modello).or_else(|| self.modelli.iter().filter(same).find(|m| m.matches(&self.ia_modello)))
    }
    pub fn ia_name(&self) -> String {
        self.ia_model().map(|m| m.nome.clone()).unwrap_or_else(|| self.ia_modello.clone())
    }
}

pub fn config_file() -> PathBuf {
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

/// Rilegge da Studio i modelli installati e li salva; ritorna anche quelli caricati ora.
pub fn refresh_models() -> Result<(ModeConfig, Vec<String>), String> {
    let mut list = Vec::new();
    let mut errors = Vec::new();
    let mut reached = false;
    let mut motori = None;
    if localai::port_open(localai::STUDIO_PORT) {
        match localai::Studio::new().and_then(|st| st.models().map_err(localai::clean_err).map(|m| (m, st.saved_engines()))) {
            Ok((m, e)) => {
                reached = true;
                list.extend(m);
                motori = Some(e);
            }
            Err(e) => errors.push(e),
        }
    }
    if localai::ollama::running() {
        match localai::ollama::models() {
            Ok(m) => {
                reached = true;
                list.extend(m);
            }
            Err(e) => errors.push(format!("Ollama: {e}")),
        }
    }
    if localai::lmstudio::running() {
        match localai::lmstudio::models() {
            Ok(m) => {
                reached = true;
                list.extend(m);
            }
            Err(e) => errors.push(format!("LM Studio: {e}")),
        }
    }
    let loaded = loaded_models();
    // Strata avviato fuori da Studio non ha un elenco di modelli, ma quello caricato conta.
    if !reached && loaded.is_empty() {
        return Err(if errors.is_empty() {
            "Nessun programma per modelli locali acceso (Unsloth Studio, Ollama, LM Studio): aprine uno e riprova.".into()
        } else {
            errors.join(" ")
        });
    }
    let mut c = modes();
    // Si tengono i modelli dei programmi spenti in questo momento.
    let engines: Vec<String> = list.iter().map(|m| motore(&m.motore).to_string()).collect();
    c.modelli.retain(|m| !engines.contains(&motore(&m.motore).to_string()));
    c.modelli.extend(list);
    if let Some(m) = motori {
        c.studio_motori = m;
    }
    save_modes(&c)?;
    Ok((c, loaded))
}

/// Nome normalizzato del programma ("" = Unsloth Studio, per le configurazioni salvate prima).
fn motore(m: &str) -> &str {
    if m.is_empty() { "studio" } else { m }
}

fn motore_label(m: &str) -> &'static str {
    match motore(m) {
        "ollama" => "Ollama",
        "lmstudio" => "LM Studio",
        "strata" => "Strata",
        _ => "Unsloth Studio",
    }
}

/// Modelli caricati in tutti i programmi accesi: (programma, id).
fn all_loaded() -> Vec<(String, String)> {
    let mut v = Vec::new();
    if localai::port_open(localai::STUDIO_PORT) {
        if let Ok(st) = localai::Studio::new() {
            v.extend(st.loaded().unwrap_or_default().into_iter().map(|i| ("studio".to_string(), i)));
        }
    }
    if localai::ollama::running() {
        v.extend(localai::ollama::loaded().into_iter().map(|i| ("ollama".to_string(), i)));
    }
    if localai::lmstudio::running() {
        v.extend(localai::lmstudio::loaded().into_iter().map(|i| ("lmstudio".to_string(), i)));
    }
    // Strata avviato da solo (strata launch) o rimasto acceso dopo la chiusura di Studio: quello
    // caricato da Studio acceso compare gia' sopra come modello di Studio.
    let studio_up = localai::port_open(localai::STUDIO_PORT);
    for (_, port, by_studio) in localai::strata::servers() {
        if by_studio && studio_up {
            continue;
        }
        let name = localai::strata::model(port).unwrap_or_else(|| format!("server sulla porta {port}"));
        v.push(("strata".to_string(), name));
    }
    v
}

/// Nomi dei modelli caricati ora, senza aggiornare l'elenco di quelli installati.
pub fn loaded_models() -> Vec<String> {
    all_loaded().into_iter().map(|(_, id)| id).collect()
}

fn unload_engine(engine: &str) -> Result<Vec<String>, String> {
    match engine {
        "ollama" => Ok(localai::ollama::unload_all()),
        "lmstudio" => Ok(localai::lmstudio::unload_all()),
        "strata" => {
            let studio_up = localai::port_open(localai::STUDIO_PORT);
            let mut out = Vec::new();
            for (pid, port, by_studio) in localai::strata::servers() {
                if by_studio && studio_up {
                    continue;
                }
                out.push(localai::strata::model(port).unwrap_or_else(|| format!("Strata :{port}")));
                localai::kill_tree(pid);
            }
            Ok(out)
        }
        _ => localai::Studio::new()?.unload_all().map_err(localai::clean_err),
    }
}

/// Programmi e componenti presenti su questo PC: decidono cosa mostrare nella pagina Regolazioni.
#[derive(Serialize, Clone, Default)]
pub struct Caps {
    pub windows: bool,
    pub nvidia: bool,
    pub afterburner: bool,
    pub studio: bool,
    pub ollama: bool,
    pub lmstudio: bool,
    pub strata: bool,
    pub hindsight: bool,
}

pub fn caps() -> Caps {
    let nvidia = localai::nvidia_present();
    Caps {
        windows: cfg!(target_os = "windows"),
        nvidia,
        afterburner: mct_core::nvapi::find_ab_profiles().is_some(),
        studio: localai::studio_installed(),
        ollama: localai::ollama::installed(),
        lmstudio: localai::lmstudio::installed(),
        strata: localai::strata::installed(),
        hindsight: localai::hindsight_installed(),
    }
}

/// Copia calcolata una volta (serve al menu della tray, che si ricostruisce spesso).
pub fn caps_cached() -> Caps {
    static C: std::sync::OnceLock<Caps> = std::sync::OnceLock::new();
    C.get_or_init(caps).clone()
}

/// Sceglie cosa carica la modalita' IA: un preset per nome, oppure un modello di Studio con le
/// impostazioni salvate nel suo ingranaggio.
pub fn set_ia_choice(preset: Option<String>, model: Option<String>, engine: Option<String>) -> Result<ModeConfig, String> {
    let mut c = modes();
    if let Some(name) = preset.filter(|n| !n.is_empty()) {
        let p = c.preset.iter().find(|p| p.nome == name).cloned().ok_or(format!("Configurazione non trovata: {name}"))?;
        c.ia_motore = if p.external.is_some() { "strata" } else { "studio" }.into();
        c.ia_preset = p.nome;
        c.ia_modello = p.modello;
        c.ia_opzioni = p.opzioni;
    } else {
        c.ia_preset.clear();
        c.ia_modello = model.unwrap_or_default().trim().to_string();
        c.ia_opzioni.clear();
        c.ia_motore = motore(engine.as_deref().unwrap_or("")).to_string();
    }
    save_modes(&c)?;
    Ok(c)
}

/// Dove local_llm.py tiene le sue configurazioni.
pub fn default_presets_file() -> PathBuf {
    user_home().join(".claude").join("local-llm").join("profiles.json")
}

/// Importa (o aggiorna) le configurazioni da un profiles.json di local_llm.py.
pub fn import_presets(path: Option<String>) -> Result<ModeConfig, String> {
    let f = path.filter(|p| !p.trim().is_empty()).map(|p| PathBuf::from(p.trim())).unwrap_or_else(default_presets_file);
    let txt = std::fs::read_to_string(&f).map_err(|e| format!("Impossibile leggere {}: {e}", f.display()))?;
    let v: serde_json::Value = serde_json::from_str(txt.trim_start_matches('\u{feff}')).map_err(|e| format!("{} non e' un JSON valido: {e}", f.display()))?;
    let obj = v.as_object().ok_or("Formato di profiles.json non riconosciuto.")?;
    let mut c = modes();
    let mut n = 0;
    for (nome, p) in obj {
        let external = p.get("external").filter(|e| e.is_object()).cloned();
        let model = p.get("model").or_else(|| external.as_ref()?.get("model")).and_then(|m| m.as_str());
        // Un profilo "external" puo' non avere un modello di Studio: si usa il suo nome.
        let Some(modello) = model.or(external.is_some().then_some(nome.as_str())) else { continue };
        let servito = c.preset.iter().find(|x| x.nome == *nome && x.external == external).map(|x| x.servito.clone()).unwrap_or_default();
        let preset = IaPreset {
            nome: nome.clone(),
            modello: modello.to_string(),
            nota: p.get("note").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            opzioni: p.get("load").and_then(|l| l.as_object()).cloned().unwrap_or_default(),
            external,
            servito,
        };
        if let Some(old) = c.preset.iter_mut().find(|x| x.nome == *nome) {
            *old = preset;
        } else {
            c.preset.push(preset);
        }
        n += 1;
    }
    if n == 0 {
        return Err("Nel file non ci sono configurazioni con un modello.".into());
    }
    // Se la scelta attuale e' un preset aggiornato, si prendono le opzioni nuove.
    if let Some(p) = c.preset.iter().find(|p| p.nome == c.ia_preset).cloned() {
        c.ia_motore = if p.external.is_some() { "strata" } else { "studio" }.into();
        c.ia_modello = p.modello;
        c.ia_opzioni = p.opzioni;
    }
    save_modes(&c)?;
    Ok(c)
}

/// All'avvio dell'app nessuna modalita' e' attiva: la modalita' gioco o IA la avvia sempre
/// l'utente, quindi si toglie quella rimasta segnata dalla sessione precedente.
pub fn clear_active_mode() {
    let mut c = modes();
    if !c.attiva.is_empty() {
        c.attiva.clear();
        let _ = save_modes(&c);
    }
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

static RUNNING: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// Modalita' in corso e a che punto e' ("gioco"/"ia", fase).
pub fn running() -> Option<(String, String)> {
    RUNNING.lock().ok().and_then(|g| g.clone())
}

/// Esegue `f` solo se non c'e' un cambio di modalita' in corso, e nessuno puo' cominciare finche' non ha finito.
pub(crate) fn if_idle<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    let g = RUNNING.lock().map_err(|e| e.to_string())?;
    match g.as_ref() {
        Some((r, _)) => Err(format!("La modalità {r} è ancora in corso: riprova quando ha finito.")),
        None => Ok(f()),
    }
}

/// Come l'utente vede e risponde durante una modalita': domande si'/no e avanzamento.
pub trait ModeUi {
    fn ask(&self, title: &str, question: &str) -> bool;
    fn progress(&self, text: &str);
}

fn set_phase(mode: &str, ui: &dyn ModeUi, text: &str) {
    if let Ok(mut g) = RUNNING.lock() {
        *g = Some((mode.to_string(), text.to_string()));
    }
    ui.progress(text);
}

/// Applica una modalita' e ritorna il messaggio finale da mostrare all'utente.
pub fn apply_mode(mode: &str, ui: &dyn ModeUi) -> Result<String, String> {
    if !["gioco", "ia"].contains(&mode) {
        return Err(format!("Modalita' sconosciuta: {mode}"));
    }
    {
        let mut g = RUNNING.lock().map_err(|e| e.to_string())?;
        if let Some((r, _)) = g.as_ref() {
            return Err(format!("La modalita' {r} e' ancora in corso."));
        }
        if crate::hindsight::fase().is_some() {
            return Err("Sto aggiornando Hindsight: cambia modalità quando ha finito.".into());
        }
        *g = Some((mode.to_string(), "Avvio...".into()));
    }
    let res = if mode == "gioco" { mode_game(ui) } else { mode_ai(ui) };
    if let Ok(mut g) = RUNNING.lock() {
        *g = None;
    }
    if res.as_ref().is_ok_and(|(_, done)| *done) {
        let mut c = modes();
        c.attiva = mode.to_string();
        let _ = save_modes(&c);
    }
    res.map(|(m, _)| m)
}

const T_AI: &str = "Modalità IA";
const T_GAME: &str = "Modalità gioco";

/// Modalita' IA: Studio acceso e modello scelto caricato. Ritorna (messaggio, completata).
fn mode_ai(ui: &dyn ModeUi) -> Result<(String, bool), String> {
    let p = |t: &str| set_phase("ia", ui, t);
    let mut avvisi: Vec<String> = Vec::new();
    let cfg = modes();
    if cfg.ia_modello.is_empty() {
        return Err("Scegli prima il modello della modalità IA in Regolazioni > IA locale.".into());
    }
    if let Some(preset) = cfg.ia_external() {
        return mode_ai_external(ui, preset);
    }
    let engine = motore(&cfg.ia_motore).to_string();
    let label = motore_label(&engine);
    // 1) il programma che serve il modello
    match engine.as_str() {
        "ollama" => {
            if !localai::ollama::running() {
                p("Avvio Ollama...");
                localai::ollama::start()?;
            }
        }
        "lmstudio" => {
            if !localai::lmstudio::running() {
                p("Avvio il server di LM Studio...");
                localai::lmstudio::start()?;
            }
        }
        _ => {
            let studio = localai::Studio::new()?;
            if !studio.reachable() {
                p("Avvio Unsloth Studio...");
                start_ai_servers(&p)?;
            }
        }
    }
    // 2) il modello e' ancora installato?
    p(&format!("Leggo i modelli di {label}..."));
    let models = match engine.as_str() {
        "ollama" => localai::ollama::models().map_err(localai::clean_err)?,
        "lmstudio" => localai::lmstudio::models()?,
        _ => localai::Studio::new()?.models().map_err(localai::clean_err)?,
    };
    {
        let mut c = modes();
        c.modelli.retain(|m| motore(&m.motore) != engine);
        c.modelli.extend(models.clone());
        let _ = save_modes(&c);
    }
    let Some(model) = models.iter().find(|m| m.path == cfg.ia_modello || m.matches(&cfg.ia_modello)).cloned() else {
        return Err(format!("Il modello {} non e' piu' installato in {label}: scegline un altro in Regolazioni > IA locale.", cfg.ia_name()));
    };
    // Motore di Studio con cui caricarlo (llama.cpp o Strata, dall'ingranaggio o dalla configurazione).
    let (studio_engine, con) = if engine == "studio" {
        let st = localai::Studio::new()?;
        let e = st.engine_for(&model, &cfg.ia_opzioni);
        let mut c = modes();
        c.studio_motori = st.saved_engines();
        let _ = save_modes(&c);
        let con = if e == "auto" { String::new() } else { format!(" con {}", localai::engine_label(&e)) };
        (e, con)
    } else {
        ("auto".to_string(), String::new())
    };
    // 3) gia' caricato (con lo stesso motore), oppure altri modelli da togliere prima
    let loaded = all_loaded();
    if loaded.iter().any(|(e, i)| *e == engine && (model.matches(i) || *i == model.path)) {
        let same_engine = engine != "studio" || localai::Studio::new().ok().and_then(|s| s.active_engine()).is_none_or(|a| a == studio_engine);
        if same_engine {
            return Ok((ai_ready(&p, hindsight_in_background(), &format!("{}{con} era già caricato", cfg.ia_label(&model)), avvisi), true));
        }
    }
    if !replace_loaded(ui, &p, &loaded, &model.nome, engine == "studio", &mut avvisi) {
        return Ok((T_AI_ANNULLATA.into(), false));
    }
    // 4) caricamento, con Hindsight che parte nel frattempo
    let hindsight = hindsight_in_background();
    match engine.as_str() {
        "ollama" => {
            p(&format!("Carico {} in Ollama...", model.nome));
            localai::ollama::load(&model.path).map_err(localai::clean_err)?
        }
        "lmstudio" => {
            p(&format!("Carico {} in LM Studio...", model.nome));
            localai::lmstudio::load(&model.path)?
        }
        _ => {
            localai::Studio::new()?.load(&model, &cfg.ia_opzioni, &p).map_err(localai::clean_err)?;
            if studio_engine == "strata" && localai::strata::servers().is_empty() {
                avvisi.push("Studio dice che il modello è caricato ma non trovo il server di Strata".into());
            }
        }
    }
    Ok((ai_ready(&p, hindsight, &format!("{}{con} caricato", cfg.ia_label(&model)), avvisi), true))
}

const T_AI_ANNULLATA: &str = "Modalità IA annullata: il modello caricato resta quello di prima.";

type AvvioHindsight = Option<std::thread::JoinHandle<Result<(), String>>>;

/// Hindsight (se c'e' su questo PC) lavora insieme al modello: si accende in parallelo, senza far
/// aspettare il caricamento.
fn hindsight_in_background() -> AvvioHindsight {
    localai::hindsight_installed().then(|| std::thread::spawn(start_hindsight))
}

/// Il modello e' pronto: la modalita' IA e' attiva quando lo e' anche Hindsight. Se Hindsight non
/// parte il modello resta attivo e il messaggio lo dice.
fn ai_ready(p: &dyn Fn(&str), hindsight: AvvioHindsight, modello: &str, mut avvisi: Vec<String>) -> String {
    let Some(h) = hindsight else {
        return with_notes(format!("Modalità IA attiva: {modello}."), &avvisi);
    };
    if !h.is_finished() {
        p("Modello pronto, aspetto Hindsight...");
    }
    match h.join().unwrap_or_else(|_| Err("Avvio di Hindsight interrotto da un errore".into())) {
        Ok(()) => with_notes(format!("Modalità IA attiva: {modello}, Hindsight pronto."), &avvisi),
        Err(e) => {
            avvisi.push(e);
            with_notes(format!("Il modello è attivo ma Hindsight no: {modello}."), &avvisi)
        }
    }
}

/// Se ci sono modelli caricati chiede se sostituirli e li scarica; false = l'utente ha detto no.
/// Con `skip_studio` quelli di Studio restano: li toglie chi carica il modello nuovo.
fn replace_loaded(ui: &dyn ModeUi, p: &dyn Fn(&str), loaded: &[(String, String)], nuovo: &str, skip_studio: bool, avvisi: &mut Vec<String>) -> bool {
    if loaded.is_empty() {
        return true;
    }
    let names: Vec<String> = loaded.iter().map(|(e, i)| format!("{i} ({})", motore_label(e))).collect();
    let q = format!(
        "È già caricato {}.\n\nSostituirlo con {nuovo}? (Se qualcuno lo sta usando, per esempio una traduzione in corso, il lavoro si interrompe.)",
        names.join(", ")
    );
    if !ui.ask(T_AI, &q) {
        return false;
    }
    let mut engines: Vec<&str> = loaded.iter().map(|(e, _)| e.as_str()).collect();
    engines.dedup();
    for e in engines {
        if e == "studio" && skip_studio {
            continue;
        }
        p(&format!("Scarico i modelli di {}...", motore_label(e)));
        if let Err(err) = unload_engine(e) {
            avvisi.push(err);
        }
    }
    true
}

/// Modalita' IA con un profilo "external" (es. nemochonk-strata): il modello non e' tra quelli di
/// Studio. Lo avvia local_llm.py, che libera Studio e accende Strata; poi si controlla /health.
fn mode_ai_external(ui: &dyn ModeUi, preset: &IaPreset) -> Result<(String, bool), String> {
    let p = |t: &str| set_phase("ia", ui, t);
    let mut avvisi: Vec<String> = Vec::new();
    let port = localai::strata::external_port(preset.external.as_ref().unwrap_or(&serde_json::Value::Null));
    p("Controllo i modelli caricati...");
    if localai::strata::model(port).is_some_and(|m| preset.serves(&m)) {
        return Ok((ai_ready(&p, hindsight_in_background(), &format!("{} con Strata era già caricato", preset.nome), avvisi), true));
    }
    if !replace_loaded(ui, &p, &all_loaded(), &preset.nome, true, &mut avvisi) {
        return Ok((T_AI_ANNULLATA.into(), false));
    }
    let hindsight = hindsight_in_background();
    let log = run_local_llm(&preset.nome, &p)?;
    p("Controllo che Strata risponda...");
    let t = Instant::now();
    let served = loop {
        if let Some(m) = localai::strata::model(port) {
            break m;
        }
        if t.elapsed() > Duration::from_secs(300) {
            return Err(format!("local_llm.py ha finito ma Strata non risponde sulla porta {port}. Registro: {}", log.display()));
        }
        std::thread::sleep(Duration::from_secs(2));
    };
    // La prossima volta si riconosce anche se il profilo non dice con che nome Strata lo serve.
    let mut c = modes();
    if let Some(x) = c.preset.iter_mut().find(|x| x.nome == preset.nome) {
        x.servito = served.clone();
        let _ = save_modes(&c);
    }
    Ok((ai_ready(&p, hindsight, &format!("{} caricato con Strata ({served}, porta {port})", preset.nome), avvisi), true))
}

/// Esegue `python local_llm.py load --profile <nome>` senza finestra e aspetta che finisca; ritorna il
/// registro. L'uscita va su file e non in una pipe: Strata la eredita e la terrebbe aperta per sempre.
fn run_local_llm(profile: &str, p: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let dir = user_home().join(".claude").join("local-llm");
    let script = dir.join("local_llm.py");
    if !script.is_file() {
        return Err(format!("Non trovo {}: serve per avviare la configurazione {profile}.", script.display()));
    }
    let _ = std::fs::create_dir_all(app_dir());
    let log = app_dir().join("local-llm.log");
    let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    p(&format!("Avvio {profile} con local_llm.py..."));
    let mut child = hidden(Command::new("python").arg(&script).args(["load", "--profile", profile]))
        .current_dir(&dir)
        .env("PYTHONUTF8", "1")
        .env("PYTHONUNBUFFERED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("Impossibile avviare python (serve per local_llm.py): {e}"))?;
    let last = || {
        let b = std::fs::read(&log).unwrap_or_default();
        let t = String::from_utf8_lossy(&b).into_owned();
        t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(200).collect::<String>()).unwrap_or_default()
    };
    let t = Instant::now();
    let mut shown = String::new();
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            if st.success() {
                return Ok(log);
            }
            return Err(format!("local_llm.py non è riuscito ad avviare {profile}: {} Registro: {}", last(), log.display()));
        }
        // La prima volta Strata puo' dover scaricare il modello.
        if t.elapsed() > Duration::from_secs(3600) {
            localai::kill_tree(child.id());
            return Err(format!("local_llm.py non ha finito entro 1 ora. Registro: {}", log.display()));
        }
        let l = last();
        if !l.is_empty() && l != shown {
            p(&format!("{profile}: {l}"));
            shown = l;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn with_notes(mut msg: String, notes: &[String]) -> String {
    if !notes.is_empty() {
        msg.push_str(&format!(" Attenzione: {}.", notes.join("; ")));
    }
    msg
}

/// Modalita' gioco: ferma Hindsight, scarica il modello, chiude il server di Studio senza
/// finestra, GPU in automatico. Ritorna (messaggio, completata).
fn mode_game(ui: &dyn ModeUi) -> Result<(String, bool), String> {
    let p = |t: &str| set_phase("gioco", ui, t);
    let mut fatto: Vec<String> = Vec::new();
    let mut avvisi: Vec<String> = Vec::new();
    let vram_before = localai::vram_used_mb();

    // 1) modelli caricati in Unsloth Studio, Ollama, LM Studio
    p("Controllo i modelli caricati...");
    let loaded = all_loaded();
    if !loaded.is_empty() {
        let cfg = modes();
        // Strata rimasto acceso senza Studio conta come il modello della modalita' IA se Studio
        // carica con Strata (e' lo stesso modello, solo staccato da Studio): niente domanda.
        let ai_strata = motore(&cfg.ia_motore) == "studio" && cfg.studio_motori.values().any(|e| e == "strata");
        let is_ai = |(e, id): &(String, String)| {
            (e == "strata" && (ai_strata || cfg.ia_external().is_some_and(|p| p.serves(id))))
                || (*e == motore(&cfg.ia_motore) && (cfg.ia_model().is_some_and(|m| m.matches(id)) || (!cfg.ia_modello.is_empty() && *id == cfg.ia_modello)))
        };
        if !loaded.iter().all(is_ai) {
            let names: Vec<String> = loaded.iter().map(|(e, i)| format!("{i} ({})", motore_label(e))).collect();
            let q = format!(
                "È caricato {}.\n\nScaricarlo? (Se qualcuno lo sta usando, per esempio una traduzione in corso, il lavoro si interrompe.)",
                names.join(", ")
            );
            if !ui.ask(T_GAME, &q) {
                return Ok(("Modalità gioco annullata: il modello resta caricato.".into(), false));
            }
        }
    }

    // 2) Hindsight si ferma prima del modello, solo con il suo script (dietro c'e' un database).
    //    Le estrazioni interrotte riprendono da sole al prossimo avvio.
    //    Se la modalita' IA lo stava ancora avviando si aspetta che abbia finito.
    if HINDSIGHT_SCRIPT.try_lock().is_err() {
        p("Aspetto che finisca l'avvio di Hindsight...");
    }
    let script = hindsight_lock();
    if localai::port_open(localai::HINDSIGHT_PORT) || !localai::find_processes(Some("hindsight-api"), &[]).is_empty() {
        let n = localai::hindsight_busy().unwrap_or(0);
        p("Chiudo Hindsight...");
        match stop_hindsight() {
            Ok(()) if n > 0 => fatto.push(format!("Hindsight chiuso (lavori in sospeso: {n}, riprendono al prossimo avvio)")),
            Ok(()) => fatto.push("Hindsight chiuso".into()),
            Err(e) => avvisi.push(e),
        }
    }
    drop(script);

    // 3) si scaricano i modelli
    if !loaded.is_empty() {
        let mut engines: Vec<&str> = loaded.iter().map(|(e, _)| e.as_str()).collect();
        engines.dedup();
        for e in engines {
            p(&format!("Scarico i modelli di {}...", motore_label(e)));
            unload_engine(e)?;
        }
        std::thread::sleep(Duration::from_secs(2));
        fatto.push(if loaded.len() == 1 { "modello scaricato".into() } else { format!("{} modelli scaricati", loaded.len()) });
    }

    // 4) server di Studio senza finestra (non l'app desktop di Studio).
    let headless = localai::find_processes(None, &["studio", "--api-only"]);
    if !headless.is_empty() {
        p("Chiudo il server di Unsloth Studio...");
        for (pid, _) in &headless {
            localai::kill_tree(*pid);
        }
        fatto.push("server di Studio chiuso".into());
    }

    // 4b) Strata: il server parte staccato da Studio, quindi chiudendo Studio puo' restare acceso
    //     con il modello in VRAM. Tutto quello che e' rimasto si ferma qui.
    if localai::strata::running() {
        p("Fermo Strata...");
        if localai::strata::stop_all() > 0 {
            fatto.push("Strata fermato".into());
        }
    }

    // 5) GPU di nuovo automatica.
    if state().gpu_locked {
        p("Riporto la GPU alle frequenze automatiche...");
        run("GpuAuto")?;
        fatto.push("GPU di nuovo automatica".into());
    }

    std::thread::sleep(Duration::from_secs(2));
    let msg = if fatto.is_empty() {
        "L'IA locale era già spenta: niente da fare.".to_string()
    } else {
        let mut m = format!("Modalità gioco attiva: {}.", fatto.join(", "));
        if let (Some(a), Some(b)) = (vram_before, localai::vram_used_mb()) {
            m.push_str(&format!(" VRAM liberata {:.1} GB (ora in uso {:.1} GB).", (a - b).max(0.0) / 1024.0, b / 1024.0));
        }
        m
    };
    Ok((with_notes(msg, &avvisi), true))
}

pub(crate) fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

pub(crate) fn app_dir() -> PathBuf {
    config_file().parent().map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn wait_port(port: u16, secs: u64) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if localai::port_open(port) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    localai::port_open(port)
}

/// Avvia il server di Unsloth Studio senza finestra e senza modello (come avvio-locale.ps1) e
/// aspetta che risponda. Se l'app desktop di Studio e' aperta usa gia' la porta e non serve.
fn start_ai_servers(p: &dyn Fn(&str)) -> Result<(), String> {
    let exe = localai::studio_exe();
    if !exe.is_file() {
        return Err(format!("Unsloth Studio non e' acceso e non trovo il suo programma ({}). Aprilo a mano e riprova.", exe.display()));
    }
    let dir = app_dir();
    let _ = std::fs::create_dir_all(&dir);
    let out = std::fs::File::create(dir.join("studio-headless.log")).map_err(|e| e.to_string())?;
    let err = std::fs::File::create(dir.join("studio-headless.err.log")).map_err(|e| e.to_string())?;
    let port = localai::STUDIO_PORT.to_string();
    hidden(Command::new(&exe).args(["studio", "--api-only", "-H", "127.0.0.1", "-p", &port]))
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("Impossibile avviare Unsloth Studio: {e}"))?;
    p("Aspetto che Unsloth Studio sia pronto...");
    if !wait_port(localai::STUDIO_PORT, 180) {
        return Err(format!("Unsloth Studio non e' partito entro 3 minuti. Registro: {}", dir.join("studio-headless.err.log").display()));
    }
    Ok(())
}

/// Uno script di Hindsight alla volta: avvio e chiusura non si devono sovrapporre.
static HINDSIGHT_SCRIPT: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn hindsight_lock() -> std::sync::MutexGuard<'static, ()> {
    HINDSIGHT_SCRIPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Avvia Hindsight con il suo script (%USERPROFILE%\hindsight\avvia.ps1), che esce con 0 quando e'
/// pronto o gia' acceso e con 1 se non parte. Puo' impiegare fino a 2 minuti.
pub fn start_hindsight() -> Result<(), String> {
    if crate::hindsight::fase().is_some() {
        return Err("Sto aggiornando Hindsight: si riaccende da solo quando ha finito".into());
    }
    let _script = hindsight_lock();
    if localai::hindsight_up() {
        return Ok(());
    }
    crate::hindsight::recupera()?;
    match run_hindsight_script("avvia.ps1", 130)? {
        0 => Ok(()),
        1 => Err("Hindsight non è partito".into()),
        c => Err(format!("Hindsight non è partito: avvia.ps1 è uscito con codice {c}")),
    }
}

/// Ferma Hindsight (con `hindsight_lock` preso) solo con ferma.ps1: i suoi processi non si terminano mai da qui (c'e' un database).
pub(crate) fn stop_hindsight() -> Result<(), String> {
    match run_hindsight_script("ferma.ps1", 180)? {
        0 => Ok(()),
        c => Err(format!("Hindsight potrebbe essere ancora acceso: ferma.ps1 è uscito con codice {c}")),
    }
}

/// Esegue uno script di Hindsight senza finestra e ritorna il suo codice di uscita.
pub(crate) fn run_hindsight_script(name: &str, max_secs: u64) -> Result<i32, String> {
    let script = localai::hindsight_dir().join(name);
    if !script.is_file() {
        return Err(format!("Non trovo lo script di Hindsight {}", script.display()));
    }
    let mut child = hidden(Command::new("powershell.exe").args(["-NoProfile", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Impossibile eseguire {}: {e}", script.display()))?;
    let t = Instant::now();
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(st.code().unwrap_or(-1));
        }
        // Lo script non si interrompe: potrebbe essere a meta' dell'avvio o della chiusura del database.
        if t.elapsed() > Duration::from_secs(max_secs) {
            return Err(format!("{name} di Hindsight non ha finito entro {max_secs} secondi"));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// I profili salvati quando c'era Supermemory restano validi.
    #[test]
    fn profili_con_la_voce_supermemory() {
        let c: ModeConfig = serde_json::from_str(r#"{"ia_modello":"m","ia_preset":"p","supermemory":true,"preset":[{"nome":"p","modello":"m","supermemory":true}]}"#).unwrap();
        assert_eq!((c.ia_modello.as_str(), c.ia_preset.as_str(), c.preset.len()), ("m", "p", 1));
    }
}
