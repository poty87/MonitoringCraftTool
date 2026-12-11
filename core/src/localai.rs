//! IA locale: Unsloth Studio (modelli GGUF serviti da llama.cpp) e Supermemory.
//!
//! Sostituisce gli script delle modalita' (local_llm.py, modalita-ai.ps1, modalita-gioco.ps1):
//! elenca i modelli installati in Studio, carica quello scelto con le impostazioni salvate
//! nell'ingranaggio del modello, scarica il modello, controlla se Supermemory sta ancora
//! elaborando documenti e chiude i processi avviati per l'IA.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const STUDIO_PORT: u16 = 8888;
pub const SUPERMEMORY_PORT: u16 = 6767;

/// Una porta locale e' in ascolto.
pub fn port_open(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

#[cfg(windows)]
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

/// Valore di una variabile d'ambiente dell'utente: prima quella del processo, poi quella salvata
/// nel registro (HKCU\Environment), che vale anche se l'app e' partita prima che fosse creata.
pub fn user_env(name: &str) -> Option<String> {
    if let Ok(v) = std::env::var(name) {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    #[cfg(windows)]
    {
        let out = hidden(std::process::Command::new("reg.exe").args(["query", r"HKCU\Environment", "/v", name]))
            .output()
            .ok()?;
        let txt = String::from_utf8_lossy(&out.stdout);
        for line in txt.lines() {
            let mut parts = line.split_whitespace();
            if parts.next().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
                let _ty = parts.next();
                let v = parts.collect::<Vec<_>>().join(" ");
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
    }
    None
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct StudioModel {
    /// Percorso o id con cui Studio carica il modello.
    pub path: String,
    pub nome: String,
    /// Repository di origine (es. unsloth/Qwen4-...), usato per le impostazioni salvate.
    pub model_id: String,
    pub formato: String,
    pub origine: String,
}

impl StudioModel {
    fn names(&self) -> [&str; 4] {
        let base = self.path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("");
        [&self.path, &self.nome, &self.model_id, base]
    }
    /// Lo stesso modello indicato da un id/percorso qualsiasi (come li restituisce Studio).
    pub fn matches(&self, id: &str) -> bool {
        let q = norm(id);
        !q.is_empty() && self.names().iter().any(|n| !n.is_empty() && (norm(n) == q || (n.len() > 6 && (q.ends_with(&norm(n)) || q.contains(&norm(n))))))
    }
}

pub struct Studio {
    base: String,
    key: String,
    short: ureq::Agent,
    long: ureq::Agent,
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(secs)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn is_reset(e: &str) -> bool {
    let e = e.to_lowercase();
    ["reset", "aborted", "closed", "timed out", "timeout", "broken pipe", "eof"].iter().any(|k| e.contains(k))
}

impl Studio {
    /// Client per Studio: indirizzo da UNSLOTH_URL (predefinito 127.0.0.1:8888) e chiave API da
    /// UNSLOTH_API_KEY, come lo script local_llm.py.
    pub fn new() -> Result<Self, String> {
        let key = user_env("UNSLOTH_API_KEY").ok_or(
            "Manca la chiave API di Unsloth Studio: creala in Studio (Settings > API) e salvala nella variabile utente UNSLOTH_API_KEY.",
        )?;
        let base = user_env("UNSLOTH_URL").unwrap_or_else(|| format!("http://127.0.0.1:{STUDIO_PORT}"));
        Ok(Self { base: base.trim_end_matches('/').to_string(), key, short: agent(30), long: agent(1800) })
    }

    pub fn reachable(&self) -> bool {
        let rest = self.base.split("://").nth(1).unwrap_or(&self.base);
        let port = rest.split('/').next().and_then(|h| h.rsplit(':').next()).and_then(|p| p.parse().ok()).unwrap_or(STUDIO_PORT);
        port_open(port)
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>, long: bool) -> Result<Value, String> {
        let url = format!("{}{}", self.base, path);
        let auth = format!("Bearer {}", self.key);
        let agent = if long { &self.long } else { &self.short };
        // Studio a volte chiude la connessione mentre e' occupato: le letture si ritentano.
        let attempts = if method == "GET" { 4 } else { 1 };
        let mut last = String::new();
        for i in 0..attempts {
            let res = match body {
                Some(b) => agent
                    .post(&url)
                    .header("Authorization", &auth)
                    .content_type("application/json")
                    .send(b.to_string()),
                None => agent.get(&url).header("Authorization", &auth).call(),
            };
            match res {
                Ok(mut r) => {
                    let status = r.status().as_u16();
                    let txt = r.body_mut().read_to_string().unwrap_or_default();
                    if status == 401 || status == 403 {
                        return Err("Unsloth Studio ha rifiutato la chiave API (UNSLOTH_API_KEY).".into());
                    }
                    if status >= 400 {
                        let short: String = txt.chars().take(400).collect();
                        return Err(format!("{method} {path}: HTTP {status} {short}"));
                    }
                    return Ok(serde_json::from_str(&txt).unwrap_or(Value::String(txt)));
                }
                Err(e) => {
                    last = e.to_string();
                    if i + 1 < attempts && is_reset(&last) {
                        std::thread::sleep(Duration::from_secs(2 * (i as u64 + 1)));
                        continue;
                    }
                }
            }
        }
        Err(format!("connessione:{last}"))
    }

    /// Modelli scaricati completamente in Studio.
    pub fn models(&self) -> Result<Vec<StudioModel>, String> {
        let res = self.call("GET", "/api/models/local", None, false)?;
        let list = res.get("models").and_then(|m| m.as_array()).cloned().unwrap_or_default();
        let s = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        Ok(list
            .iter()
            .filter(|m| !m.get("partial").and_then(|p| p.as_bool()).unwrap_or(false))
            .map(|m| {
                let path = Some(s(m, "path")).filter(|p| !p.is_empty()).unwrap_or_else(|| s(m, "id"));
                let nome = Some(s(m, "display_name")).filter(|p| !p.is_empty()).unwrap_or_else(|| s(m, "id"));
                StudioModel { path, nome, model_id: s(m, "model_id"), formato: s(m, "model_format"), origine: s(m, "source") }
            })
            .filter(|m| !m.path.is_empty())
            .collect())
    }

    /// Id dei modelli caricati (Studio ne tiene caricato uno alla volta).
    pub fn loaded(&self) -> Result<Vec<String>, String> {
        let res = self.call("GET", "/api/inference/loaded-models", None, false)?;
        let mut items = match &res {
            Value::Array(a) => a.clone(),
            Value::Object(o) => {
                let v = ["models", "loaded", "data"].iter().find_map(|k| o.get(*k).and_then(|x| x.as_array()).filter(|a| !a.is_empty()).cloned());
                v.unwrap_or_else(|| if o.contains_key("model") { vec![res.clone()] } else { vec![] })
            }
            _ => vec![],
        };
        let mut ids: Vec<String> = items
            .drain(..)
            .filter_map(|it| match it {
                Value::String(s) => Some(s),
                Value::Object(o) => ["model_path", "id", "model", "name"].iter().find_map(|k| o.get(*k).and_then(|x| x.as_str()).map(String::from)),
                _ => None,
            })
            .filter(|s| !s.is_empty())
            .collect();
        if ids.is_empty() {
            if let Ok(st) = self.call("GET", "/v1/status", None, false) {
                if st.get("loaded").and_then(|l| l.as_bool()).unwrap_or(false) {
                    if let Some(m) = ["active_model", "model_identifier"].iter().find_map(|k| st.get(*k).and_then(|x| x.as_str())) {
                        ids.push(m.to_string());
                    }
                }
            }
        }
        Ok(ids)
    }

    fn overrides(&self) -> Map<String, Value> {
        self.call("GET", "/api/settings/openai-auto-switch/overrides", None, false)
            .ok()
            .and_then(|r| r.get("overrides").and_then(|o| o.as_object()).cloned())
            .unwrap_or_default()
    }

    /// Carica il modello con le impostazioni salvate nell'ingranaggio di Studio (quantizzazione e
    /// argomenti extra di llama.cpp), piu' le opzioni date (stesse chiavi di /v1/load).
    pub fn load(&self, m: &StudioModel, opzioni: &Map<String, Value>, progress: &dyn Fn(&str)) -> Result<(), String> {
        let mut body = json!({ "model_path": m.path, "force_cancel_active": false, "use_saved_settings": true });
        let b = body.as_object_mut().unwrap();
        for (k, v) in opzioni {
            b.insert(k.clone(), v.clone());
        }
        let ov = self.overrides();
        let want = [norm(&m.path), norm(&m.model_id)];
        let saved = ov.iter().filter(|(k, _)| {
            let repo = norm(k.split(':').next().unwrap_or(""));
            !repo.is_empty() && want.contains(&repo)
        });
        let mut variant = None;
        let mut extra = None;
        for (k, v) in saved {
            if let Some((_, q)) = k.split_once(':') {
                if !q.is_empty() && variant.is_none() {
                    variant = Some(q.to_string());
                }
            }
            if extra.is_none() {
                extra = v.get("llama_extra_args").cloned();
            }
        }
        // Studio riporta gli argomenti extra del caricamento precedente sul successivo: si mandano sempre.
        if !b.contains_key("llama_extra_args") {
            b.insert("llama_extra_args".into(), extra.unwrap_or_else(|| json!([])));
        }
        if !b.contains_key("gguf_variant") {
            if let Some(v) = variant {
                b.insert("gguf_variant".into(), json!(v));
            }
        }
        b.insert("force_reload".into(), json!(true));
        progress(&format!("Carico {}...", m.nome));
        if let Err(e) = self.call("POST", "/v1/load", Some(&body), true) {
            // Durante il caricamento Studio puo' chiudere la connessione: si controlla l'avanzamento.
            if !e.starts_with("connessione:") {
                return Err(e);
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(600) {
            let phase = self
                .call("GET", "/v1/load-progress", None, false)
                .ok()
                .and_then(|p| p.get("phase").and_then(|x| x.as_str()).map(String::from))
                .unwrap_or_default();
            if ["", "idle", "done", "ready", "loaded", "complete"].contains(&phase.as_str()) {
                break;
            }
            progress(&format!("Carico {} ({phase})...", m.nome));
            std::thread::sleep(Duration::from_secs(1));
        }
        let ids = self.loaded()?;
        if ids.is_empty() {
            Err(format!("{} non risulta caricato dopo il caricamento.", m.nome))
        } else {
            Ok(())
        }
    }

    /// Scarica tutti i modelli caricati; ritorna quelli scaricati.
    pub fn unload_all(&self) -> Result<Vec<String>, String> {
        let ids = self.loaded()?;
        for i in &ids {
            if let Err(e) = self.call("POST", "/v1/unload", Some(&json!({ "model_path": i })), true) {
                if !e.starts_with("connessione:") {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_secs(3));
                if self.loaded()?.contains(i) {
                    return Err(format!("Scaricamento di {i} non riuscito."));
                }
            }
        }
        Ok(ids)
    }
}

/// Toglie il prefisso interno degli errori di connessione per mostrarli all'utente.
pub fn clean_err(e: String) -> String {
    match e.strip_prefix("connessione:") {
        Some(r) => format!("Unsloth Studio non risponde ({r})."),
        None => e,
    }
}

// ----- Supermemory

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// Documenti di Supermemory ancora in lavorazione (ne' finiti ne' falliti); None se non risponde.
pub fn supermemory_busy() -> Option<usize> {
    let key = std::fs::read_to_string(home().join(".supermemory").join("api-key")).ok()?;
    let a = agent(30);
    let mut r = a
        .post(&format!("http://127.0.0.1:{SUPERMEMORY_PORT}/v3/documents/list"))
        .header("Authorization", &format!("Bearer {}", key.trim()))
        .content_type("application/json")
        .send(r#"{"limit":500}"#)
        .ok()?;
    if r.status().as_u16() >= 400 {
        return None;
    }
    let v: Value = serde_json::from_str(&r.body_mut().read_to_string().ok()?).ok()?;
    let docs = v.get("memories").filter(|m| m.as_array().is_some_and(|a| !a.is_empty())).or_else(|| v.get("documents"))?;
    Some(
        docs.as_array()?
            .iter()
            .filter(|d| d.get("status").and_then(|s| s.as_str()).is_some_and(|s| !s.is_empty() && s != "done" && s != "failed"))
            .count(),
    )
}

// ----- processi

/// Processi il cui nome o la cui riga di comando contiene tutti i pezzi dati (minuscolo).
pub fn find_processes(name: Option<&str>, cmdline_has: &[&str]) -> Vec<(u32, String)> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut sys) = System::new() else { return Vec::new() };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
    let mut out = Vec::new();
    for (pid, p) in sys.processes() {
        let pname = p.name().to_string_lossy().to_lowercase();
        if let Some(n) = name {
            if pname.trim_end_matches(".exe") != n {
                continue;
            }
        }
        let cmd = p.cmd().iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>().join(" ").to_lowercase();
        if cmdline_has.iter().all(|c| cmd.contains(c)) {
            out.push((pid.as_u32(), cmd));
        }
    }
    out
}

/// Chiude un processo e i suoi figli (per Studio: python e llama-server).
pub fn kill_tree(pid: u32) -> bool {
    #[cfg(windows)]
    {
        hidden(std::process::Command::new("taskkill.exe").args(["/T", "/F", "/PID", &pid.to_string()]))
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill").args(["-9", &pid.to_string()]).status().is_ok_and(|s| s.success())
    }
}

/// VRAM in uso sulla prima GPU NVIDIA, in MB.
pub fn vram_used_mb() -> Option<f64> {
    let nvml = nvml_wrapper::Nvml::init().ok()?;
    let dev = nvml.device_by_index(0).ok()?;
    Some(dev.memory_info().ok()?.used as f64 / 1_048_576.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_names() {
        let m = StudioModel {
            path: "unsloth/Qwen4-30B-A3B-GGUF".into(),
            nome: "Qwen4 30B A3B".into(),
            model_id: "unsloth/Qwen4-30B-A3B-GGUF".into(),
            ..Default::default()
        };
        assert!(m.matches("unsloth/qwen4-30b-a3b-gguf"));
        assert!(m.matches("Qwen4-30B-A3B-GGUF"));
        assert!(!m.matches("unsloth/gemma-4-12b-GGUF"));
        assert!(!m.matches(""));
    }
}
