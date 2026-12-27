//! IA locale: Unsloth Studio (modelli GGUF serviti da llama.cpp o da Strata) e Hindsight.
//!
//! Sostituisce gli script delle modalita' (local_llm.py, modalita-ai.ps1, modalita-gioco.ps1):
//! elenca i modelli installati in Studio, carica quello scelto con le impostazioni salvate
//! nell'ingranaggio del modello, scarica il modello, controlla se Hindsight sta ancora
//! elaborando documenti e chiude i processi avviati per l'IA.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const STUDIO_PORT: u16 = 8888;
pub const HINDSIGHT_PORT: u16 = 9077;
/// Banca dei ricordi di Davide nell'API di Hindsight.
pub const HINDSIGHT_BANK: &str = "/v1/default/banks/davide";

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
    /// Programma che serve il modello: "" o "studio" (Unsloth Studio), "ollama", "lmstudio".
    pub motore: String,
    /// Percorso o id con cui il programma carica il modello.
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
                StudioModel { motore: "studio".into(), path, nome, model_id: s(m, "model_id"), formato: s(m, "model_format"), origine: s(m, "source") }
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
        let asked = b.get("gguf_variant").and_then(|v| v.as_str()).map(String::from);
        let saved = saved_settings(&ov, m, asked.as_deref());
        let variant = saved.as_ref().and_then(|(k, _)| k.split_once(':').map(|(_, q)| q.to_string())).filter(|q| !q.is_empty());
        let saved = saved.map(|(_, v)| v).unwrap_or_default();
        // Motore: quello scritto nella configurazione, altrimenti quello salvato nell'ingranaggio di Studio.
        let engine = engine_of(b, &saved);
        if engine != "auto" {
            // Strata (o un altro motore gestito da Studio): le opzioni di llama.cpp non valgono e
            // Studio le rifiuterebbe o le ignorerebbe. Restano modello, variante, contesto e visione.
            b.retain(|k, _| MANAGED_KEEP.contains(&k.as_str()));
            b.insert("engine".into(), json!(engine));
        } else if saved.get("engine").and_then(|e| e.as_str()).is_some_and(|e| !e.is_empty() && e != "auto") {
            // La configurazione vuole llama.cpp ma in Studio e' salvato un altro motore: lo si dice esplicitamente.
            b.insert("engine".into(), json!("auto"));
        }
        if engine == "auto" && !b.contains_key("llama_extra_args") {
            // Studio riporta gli argomenti extra del caricamento precedente sul successivo: si mandano sempre.
            b.insert("llama_extra_args".into(), saved.get("llama_extra_args").cloned().unwrap_or_else(|| json!([])));
        }
        if !b.contains_key("gguf_variant") {
            if let Some(v) = variant {
                b.insert("gguf_variant".into(), json!(v));
            }
        }
        b.insert("force_reload".into(), json!(true));
        let con = if engine == "auto" { String::new() } else { format!(" con {}", engine_label(&engine)) };
        progress(&format!("Carico {}{con}...", m.nome));
        if let Err(e) = self.call("POST", "/v1/load", Some(&body), true) {
            // Durante il caricamento Studio puo' chiudere la connessione: si controlla l'avanzamento.
            if !e.starts_with("connessione:") {
                return Err(e);
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let t = Instant::now();
        // Strata la prima volta scarica motore e modello (decine di GB): si aspetta di piu'.
        let limit = Duration::from_secs(if engine == "auto" { 600 } else { 3600 });
        while t.elapsed() < limit {
            let phase = self
                .call("GET", "/v1/load-progress", None, false)
                .ok()
                .and_then(|p| p.get("phase").and_then(|x| x.as_str()).map(String::from))
                .unwrap_or_default();
            if ["", "idle", "done", "ready", "loaded", "complete"].contains(&phase.as_str()) {
                break;
            }
            progress(&format!("Carico {}{con} ({phase})...", m.nome));
            std::thread::sleep(Duration::from_secs(1));
        }
        let ids = self.loaded()?;
        if ids.is_empty() {
            Err(format!("{} non risulta caricato dopo il caricamento.", m.nome))
        } else {
            Ok(())
        }
    }

    /// Motori diversi da llama.cpp salvati negli ingranaggi di Studio: "repo:variante" -> motore.
    pub fn saved_engines(&self) -> std::collections::BTreeMap<String, String> {
        self.overrides()
            .into_iter()
            .filter_map(|(k, v)| {
                let e = v.get("engine")?.as_str()?.trim().to_lowercase();
                (!e.is_empty() && e != "auto").then_some((k, e))
            })
            .collect()
    }

    /// Motore del modello caricato ora ("auto" = llama.cpp di Studio, "strata", "vllm"...).
    pub fn active_engine(&self) -> Option<String> {
        let st = self.call("GET", "/v1/status", None, false).ok()?;
        st.get("engine").and_then(|e| e.as_str()).map(|e| if e.is_empty() { "auto".to_string() } else { e.to_lowercase() })
    }

    /// Motore con cui la modalita' IA carichera' il modello (per mostrarlo e per i controlli).
    pub fn engine_for(&self, m: &StudioModel, opzioni: &Map<String, Value>) -> String {
        let ov = self.overrides();
        let asked = opzioni.get("gguf_variant").and_then(|v| v.as_str());
        let saved = saved_settings(&ov, m, asked).map(|(_, v)| v).unwrap_or_default();
        engine_of(opzioni, &saved)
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

/// Opzioni di /v1/load che valgono anche per i motori gestiti da Studio (Strata, vLLM, SGLang).
const MANAGED_KEEP: [&str; 7] = ["model_path", "force_cancel_active", "use_saved_settings", "gguf_variant", "max_seq_length", "disable_vision", "gpu_ids"];

/// Impostazioni salvate nell'ingranaggio di Studio per questo modello: la riga della variante
/// chiesta (chiave "repo:variante"), altrimenti la prima del modello.
fn saved_settings(ov: &Map<String, Value>, m: &StudioModel, variant: Option<&str>) -> Option<(String, Map<String, Value>)> {
    let want = [norm(&m.path), norm(&m.model_id)];
    let rows: Vec<(&String, &Value)> = ov
        .iter()
        .filter(|(k, _)| {
            let repo = norm(k.split(':').next().unwrap_or(""));
            !repo.is_empty() && want.contains(&repo)
        })
        .collect();
    let pick = variant
        .and_then(|v| rows.iter().find(|(k, _)| k.split_once(':').is_some_and(|(_, q)| norm(q) == norm(v))))
        .or_else(|| if variant.is_some() { rows.iter().find(|(k, _)| !k.contains(':')) } else { rows.first() })?;
    Some((pick.0.clone(), pick.1.as_object().cloned().unwrap_or_default()))
}

/// Motore scelto: "engine" della configurazione, poi quello salvato in Studio; "auto" = llama.cpp.
fn engine_of(opzioni: &Map<String, Value>, saved: &Map<String, Value>) -> String {
    [opzioni.get("engine"), saved.get("engine")]
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str())
        .map(|e| e.trim().to_lowercase())
        .find(|e| !e.is_empty())
        .unwrap_or_else(|| "auto".into())
}

/// Nome da mostrare di un motore di Studio.
pub fn engine_label(e: &str) -> String {
    match e {
        "" | "auto" => "llama.cpp".into(),
        "strata" => "Strata".into(),
        "vllm" => "vLLM".into(),
        "sglang" => "SGLang".into(),
        o => o.to_string(),
    }
}

// ----- Strata

/// Strata: motore di inferenza (server python `serve.server --engine strata` + strata.exe).
/// Di solito lo installa e lo avvia Unsloth Studio (cartella .unsloth\studio\engines\strata) su
/// una porta a caso; si puo' anche usare da solo con `strata launch` (porta 8080).
pub mod strata {
    use super::*;

    /// Porta predefinita di Strata avviato fuori da Studio.
    pub const STRATA_PORT: u16 = 8080;

    /// Strata installato: da Unsloth Studio o da solo (%LOCALAPPDATA%\Strata).
    pub fn installed() -> bool {
        home().join(".unsloth").join("studio").join("engines").join("strata").join("active.json").is_file()
            || local_appdata().join("Strata").is_dir()
    }

    /// Server di Strata in esecuzione: (pid, porta, avviato da Studio).
    pub fn servers() -> Vec<(u32, u16, bool)> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let Ok(mut sys) = System::new() else { return Vec::new() };
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
        let mut out: Vec<(u32, u16, bool)> = sys
            .processes()
            .iter()
            .filter_map(|(pid, p)| {
                let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
                crate::sources::sys::strata_server_from_args(pid.as_u32(), &args).map(|s| (s.pid, s.port, s.studio))
            })
            .collect();
        out.sort_by_key(|s| s.1);
        out
    }

    /// Processi del motore (strata.exe, strata-vision.exe).
    pub fn engine_pids() -> Vec<u32> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let Ok(mut sys) = System::new() else { return Vec::new() };
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        sys.processes()
            .iter()
            .filter(|(_, p)| crate::sources::sys::is_strata_engine_name(&p.name().to_string_lossy()))
            .map(|(pid, _)| pid.as_u32())
            .collect()
    }

    pub fn running() -> bool {
        !servers().is_empty() || !engine_pids().is_empty()
    }

    /// Modello servito da un server di Strata (da /health, che non chiede la chiave).
    pub fn model(port: u16) -> Option<String> {
        let v = http_json("GET", &format!("http://127.0.0.1:{port}/health"), None, 5).ok()?;
        if v.get("service").and_then(|s| s.as_str()) != Some("strata") || v.get("loaded").and_then(|l| l.as_bool()) == Some(false) {
            return None;
        }
        v.get("model").and_then(|m| m.as_str()).map(String::from)
    }

    /// Porta su cui un profilo con `external` serve il modello: "port", oppure quella di un
    /// indirizzo locale ("url", "base_url", "health"...); predefinita 8080.
    pub fn external_port(ext: &Value) -> u16 {
        let num = |v: &Value| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()).and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0);
        if let Some(p) = ext.get("port").and_then(num) {
            return p;
        }
        strings(ext)
            .iter()
            .filter_map(|s| s.strip_prefix("http://"))
            .find_map(|s| s.split('/').next()?.rsplit_once(':')?.1.parse().ok())
            .unwrap_or(STRATA_PORT)
    }

    /// Il modello `served` (da /health) e' quello del profilo: compare tra i nomi dati oppure in
    /// `external`, per nome, per file di configurazione (strata-<modello>.json, run-<modello>.bat)
    /// o come "model_name" dentro quel file.
    pub fn external_serves(ext: &Value, names: &[&str], served: &str) -> bool {
        let want = norm(served);
        if want.is_empty() {
            return false;
        }
        let mut found: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        for s in strings(ext).into_iter().chain(names.iter().map(|n| n.to_string())) {
            let file = s.rsplit(['/', '\\']).next().unwrap_or("");
            let stem = file.rsplit_once('.').map_or(file, |(a, _)| a);
            for prefix in ["", "strata-", "run-"] {
                found.extend(stem.strip_prefix(prefix).map(String::from));
            }
            if s.to_lowercase().ends_with(".json") {
                let cfg = std::fs::read_to_string(&s).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
                found.extend(cfg.and_then(|c| Some(c.get("model_name")?.as_str()?.to_string())));
            }
            found.push(s);
        }
        found.iter().any(|f| norm(f) == want)
    }

    /// Tutte le stringhe dentro un valore JSON.
    fn strings(v: &Value) -> Vec<String> {
        match v {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().flat_map(strings).collect(),
            Value::Object(o) => o.values().flat_map(strings).collect(),
            _ => vec![],
        }
    }

    /// Ferma ogni server e motore di Strata (libera la VRAM); ritorna quanti processi ha chiuso.
    pub fn stop_all() -> usize {
        let mut n = 0;
        for (pid, _, _) in servers() {
            n += kill_tree(pid) as usize;
        }
        // Il server chiude i suoi figli; quelli rimasti (lancio interrotto, Studio chiuso a meta') si chiudono qui.
        std::thread::sleep(Duration::from_secs(1));
        for pid in engine_pids() {
            n += kill_tree(pid) as usize;
        }
        n
    }
}

/// Toglie il prefisso interno degli errori di connessione per mostrarli all'utente.
pub fn clean_err(e: String) -> String {
    match e.strip_prefix("connessione:") {
        Some(r) => format!("Unsloth Studio non risponde ({r})."),
        None => e,
    }
}

// ----- Ollama e LM Studio

pub const OLLAMA_PORT: u16 = 11434;
pub const LMSTUDIO_PORT: u16 = 1234;

fn local_appdata() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Local"))
}

fn http_json(method: &str, url: &str, body: Option<&Value>, secs: u64) -> Result<Value, String> {
    let a = agent(secs);
    let res = match body {
        Some(b) => a.post(url).content_type("application/json").send(b.to_string()),
        None => a.get(url).call(),
    };
    let mut r = res.map_err(|e| format!("connessione:{e}"))?;
    let status = r.status().as_u16();
    let txt = r.body_mut().read_to_string().unwrap_or_default();
    if status >= 400 {
        let short: String = txt.chars().take(300).collect();
        let _ = method;
        return Err(format!("HTTP {status} {short}"));
    }
    Ok(serde_json::from_str(&txt).unwrap_or(Value::String(txt)))
}

/// Ollama: modelli installati e caricati con l'API su 127.0.0.1:11434.
pub mod ollama {
    use super::*;

    fn url(path: &str) -> String {
        let base = user_env("OLLAMA_HOST")
            .map(|h| if h.starts_with("http") { h } else { format!("http://{h}") })
            .unwrap_or_else(|| format!("http://127.0.0.1:{OLLAMA_PORT}"));
        // 0.0.0.0 vuol dire "in ascolto ovunque": ci si collega in locale.
        format!("{}{path}", base.trim_end_matches('/').replace("0.0.0.0", "127.0.0.1"))
    }

    pub fn exe() -> Option<PathBuf> {
        let p = local_appdata().join("Programs").join("Ollama").join("ollama.exe");
        p.is_file().then_some(p)
    }

    pub fn installed() -> bool {
        exe().is_some() || port_open(OLLAMA_PORT)
    }

    pub fn running() -> bool {
        port_open(OLLAMA_PORT)
    }

    /// Avvia il server di Ollama senza finestra (se e' installato) e aspetta che risponda.
    pub fn start() -> Result<(), String> {
        let exe = exe().ok_or("Ollama non e' acceso e non trovo ollama.exe.")?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("serve").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        hidden(&mut cmd);
        cmd.spawn().map_err(|e| format!("Impossibile avviare Ollama: {e}"))?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(60) {
            if running() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Err("Ollama non e' partito entro 1 minuto.".into())
    }

    pub fn models() -> Result<Vec<StudioModel>, String> {
        let v = http_json("GET", &url("/api/tags"), None, 15)?;
        Ok(v.get("models")
            .and_then(|m| m.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                    .map(|n| StudioModel { motore: "ollama".into(), path: n.into(), nome: n.into(), model_id: n.into(), formato: "ollama".into(), origine: String::new() })
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn loaded() -> Vec<String> {
        http_json("GET", &url("/api/ps"), None, 10)
            .ok()
            .and_then(|v| v.get("models").and_then(|m| m.as_array()).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m.get("name").and_then(|n| n.as_str()).map(String::from))
            .collect()
    }

    /// Carica il modello e lo tiene in memoria finche' non lo si scarica (keep_alive -1).
    pub fn load(model: &str) -> Result<(), String> {
        http_json("POST", &url("/api/generate"), Some(&json!({ "model": model, "keep_alive": -1 })), 1800).map(|_| ())
    }

    pub fn unload_all() -> Vec<String> {
        let ids = loaded();
        for m in &ids {
            let _ = http_json("POST", &url("/api/generate"), Some(&json!({ "model": m, "keep_alive": 0 })), 120);
        }
        ids
    }
}

/// LM Studio: elenco dei modelli dall'API REST (porta 1234), caricamento e scarico con il
/// suo programma a riga di comando `lms`.
pub mod lmstudio {
    use super::*;

    pub fn lms() -> Option<PathBuf> {
        let p = home().join(".lmstudio").join("bin").join(if cfg!(windows) { "lms.exe" } else { "lms" });
        p.is_file().then_some(p)
    }

    pub fn installed() -> bool {
        lms().is_some() || port_open(LMSTUDIO_PORT)
    }

    pub fn running() -> bool {
        port_open(LMSTUDIO_PORT)
    }

    fn run(args: &[&str], secs: u64) -> Result<String, String> {
        let exe = lms().ok_or("Non trovo il programma lms di LM Studio (%USERPROFILE%\\.lmstudio\\bin\\lms.exe).")?;
        let mut cmd = std::process::Command::new(exe);
        cmd.args(args);
        #[cfg(windows)]
        hidden(&mut cmd);
        let mut child = cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let t = Instant::now();
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            if t.elapsed() > Duration::from_secs(secs) {
                kill_tree(child.id());
                return Err(format!("lms {} non ha risposto entro {secs} s.", args.join(" ")));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let txt = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        if out.status.success() {
            Ok(txt)
        } else {
            Err(format!("lms {}: {}", args.join(" "), txt.trim()))
        }
    }

    /// Accende il server di LM Studio (serve per l'elenco e per gli altri programmi).
    pub fn start() -> Result<(), String> {
        run(&["server", "start"], 120)?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(60) {
            if running() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Err("Il server di LM Studio non e' partito entro 1 minuto.".into())
    }

    fn list() -> Vec<Value> {
        http_json("GET", &format!("http://127.0.0.1:{LMSTUDIO_PORT}/api/v0/models"), None, 15)
            .ok()
            .and_then(|v| v.get("data").and_then(|d| d.as_array()).cloned())
            .unwrap_or_default()
    }

    pub fn models() -> Result<Vec<StudioModel>, String> {
        if !running() {
            return Err("Il server di LM Studio non e' acceso.".into());
        }
        Ok(list()
            .iter()
            .filter(|m| m.get("type").and_then(|t| t.as_str()).is_none_or(|t| t != "embeddings"))
            .filter_map(|m| {
                let id = m.get("id")?.as_str()?.to_string();
                let q = m.get("quantization").and_then(|x| x.as_str()).unwrap_or("").to_string();
                Some(StudioModel { motore: "lmstudio".into(), path: id.clone(), nome: id.clone(), model_id: id, formato: q, origine: String::new() })
            })
            .collect())
    }

    pub fn loaded() -> Vec<String> {
        list()
            .iter()
            .filter(|m| m.get("state").and_then(|s| s.as_str()) == Some("loaded"))
            .filter_map(|m| m.get("id").and_then(|x| x.as_str()).map(String::from))
            .collect()
    }

    pub fn load(model: &str) -> Result<(), String> {
        run(&["load", model, "--yes"], 1800).map(|_| ())
    }

    pub fn unload_all() -> Vec<String> {
        let ids = loaded();
        if !ids.is_empty() {
            let _ = run(&["unload", "--all"], 300);
        }
        ids
    }
}

/// Unsloth Studio installato (programma presente o server in ascolto).
pub fn studio_exe() -> PathBuf {
    home().join(".unsloth").join("studio").join("unsloth_studio").join("Scripts").join("unsloth.exe")
}

pub fn studio_installed() -> bool {
    studio_exe().is_file() || port_open(STUDIO_PORT)
}

// ----- Hindsight

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// Cartella di Hindsight, con avvia.ps1 e ferma.ps1.
pub fn hindsight_dir() -> PathBuf {
    home().join("hindsight")
}

pub fn hindsight_installed() -> bool {
    hindsight_dir().is_dir() || hindsight_up()
}

/// Hindsight e' acceso e pronto: /health risponde 200 (503 se il database non risponde).
pub fn hindsight_up() -> bool {
    port_open(HINDSIGHT_PORT)
        && agent(5).get(&format!("http://127.0.0.1:{HINDSIGHT_PORT}/health")).call().is_ok_and(|r| r.status().as_u16() == 200)
}

/// Lavori di Hindsight in coda o in corso; None se non risponde.
pub fn hindsight_busy() -> Option<u64> {
    let mut r = agent(30).get(&format!("http://127.0.0.1:{HINDSIGHT_PORT}{HINDSIGHT_BANK}/stats")).call().ok()?;
    if r.status().as_u16() >= 400 {
        return None;
    }
    let v: Value = serde_json::from_str(&r.body_mut().read_to_string().ok()?).ok()?;
    Some(hindsight_jobs(&v))
}

fn hindsight_jobs(stats: &Value) -> u64 {
    let n = |k: &str| stats.pointer(&format!("/operations_by_status/{k}")).and_then(|x| x.as_u64()).unwrap_or(0);
    n("pending") + n("processing")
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

/// C'e' almeno una GPU NVIDIA con il driver installato.
pub fn nvidia_present() -> bool {
    nvml_wrapper::Nvml::init().ok().and_then(|n| n.device_count().ok()).is_some_and(|c| c > 0)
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
    fn lavori_di_hindsight() {
        assert_eq!(hindsight_jobs(&json!({"operations_by_status": {"pending": 4, "completed": 28, "processing": 3}})), 7);
        assert_eq!(hindsight_jobs(&json!({"operations_by_status": {"processing": 2}})), 2);
        assert_eq!(hindsight_jobs(&json!({"bank_id": "davide"})), 0);
    }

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

    #[test]
    fn strata_external() {
        let port = strata::external_port;
        assert_eq!(port(&json!({ "engine": "strata" })), 8080);
        assert_eq!(port(&json!({ "port": 8090 })), 8090);
        assert_eq!(port(&json!({ "port": "8091" })), 8091);
        assert_eq!(port(&json!({ "health": "http://127.0.0.1:8092/health" })), 8092);
        let serves = |e: Value, s: &str| strata::external_serves(&e, &["nemochonk-strata", "NemoChonk 95B"], s);
        assert!(serves(json!({ "model": "nemochonk-ultra" }), "nemochonk-ultra"));
        assert!(serves(json!({ "cmd": [r"C:\strata\install\run-nemochonk-ultra.bat"] }), "nemochonk-ultra"));
        assert!(serves(json!({ "config": "C:/strata/strata-nemochonk-ultra.json" }), "nemochonk-ultra"));
        assert!(!serves(json!({ "model": "nemochonk-ultra" }), "qwen4-35b-a3b-ud-iq4_xs"));
        assert!(!serves(json!({ "port": 8080 }), ""));
        let f = std::env::temp_dir().join(format!("mct_ext_{}.json", std::process::id()));
        std::fs::write(&f, r#"{"model_name": "nemochonk-ultra"}"#).unwrap();
        assert!(serves(json!({ "config": f.to_str().unwrap() }), "nemochonk-ultra"));
        std::fs::remove_file(f).ok();
    }

    #[test]
    fn studio_engine() {
        let m = StudioModel { path: "unsloth/Qwen4-35B-A3B-GGUF".into(), model_id: "unsloth/Qwen4-35B-A3B-GGUF".into(), ..Default::default() };
        let ov: Map<String, Value> = serde_json::from_str(
            r#"{"unsloth/Qwen4-35B-A3B-GGUF:UD-Q4_K_XL": {"llama_extra_args": ["--threads", "8"]},
                "unsloth/Qwen4-35B-A3B-GGUF:UD-IQ4_XS": {"engine": "strata", "llama_extra_args": ["--fit-target", "768"]},
                "unsloth/gemma-4-31B-it-GGUF:IQ4_XS": {"engine": "vllm"}}"#,
        )
        .unwrap();
        let none = Map::new();
        let row = |v: Option<&str>| saved_settings(&ov, &m, v).map(|(_, r)| r).unwrap_or_default();
        assert_eq!(engine_of(&none, &row(Some("UD-IQ4_XS"))), "strata");
        assert_eq!(engine_of(&none, &row(Some("UD-Q4_K_XL"))), "auto");
        assert_eq!(engine_of(&none, &row(Some("Q8_0"))), "auto");
        let mut opz = Map::new();
        opz.insert("engine".into(), json!("Strata"));
        assert_eq!(engine_of(&opz, &row(Some("UD-Q4_K_XL"))), "strata");
        assert_eq!(engine_label("auto"), "llama.cpp");
    }
}
