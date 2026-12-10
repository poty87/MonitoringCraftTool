//! Modelli LLM caricati: Ollama, LM Studio, llama.cpp (llama-server).
//! Interroga le API locali ogni 2 secondi e somma CPU/RAM dei processi del runtime.

use super::sys::SysSource;
use crate::{kind, Collect, SourceStatus};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

#[derive(Serialize, Clone, Debug, Default)]
pub struct LlmModel {
    pub name: String,
    pub family: String,
    pub params: String,
    pub quant: String,
    pub size: Option<u64>,
    pub vram: Option<u64>,
    pub context: Option<u64>,
    pub expires: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct LlmRuntime {
    pub name: String,
    pub endpoint: String,
    pub online: bool,
    pub version: Option<String>,
    pub models: Vec<LlmModel>,
    /// Metriche numeriche aggiuntive (es. token/s di llama.cpp)
    pub metrics: Vec<(String, f64, String)>,
    pub proc_cpu: f32,
    pub proc_mem: u64,
    pub processes: Vec<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct LlmStatus {
    pub runtimes: Vec<LlmRuntime>,
}

impl LlmStatus {
    pub fn source_status(&self) -> SourceStatus {
        let online: Vec<_> = self.runtimes.iter().filter(|r| r.online).map(|r| r.name.clone()).collect();
        SourceStatus {
            name: "LLM".into(),
            ok: !online.is_empty(),
            note: if online.is_empty() { "Nessun runtime LLM attivo (Ollama, LM Studio, llama.cpp)".into() } else { format!("Attivo: {}", online.join(", ")) },
        }
    }
}

pub struct LlmSource {
    http: ureq::Agent,
    pub ollama_url: String,
    pub lmstudio_url: String,
    pub llamacpp_url: String,
}

impl Default for LlmSource {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmSource {
    pub fn new() -> Self {
        Self {
            http: ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(400))).build().into(),
            ollama_url: "http://127.0.0.1:11434".into(),
            lmstudio_url: "http://127.0.0.1:1234".into(),
            llamacpp_url: "http://127.0.0.1:8080".into(),
        }
    }

    fn get(&self, url: &str) -> Option<String> {
        self.http.get(url).call().ok()?.body_mut().read_to_string().ok()
    }
    fn get_json(&self, url: &str) -> Option<Value> {
        serde_json::from_str(&self.get(url)?).ok()
    }

    pub fn poll(&self, sys: &SysSource) -> LlmStatus {
        let mut runtimes = vec![self.ollama(), self.lmstudio(), self.llamacpp()];
        let pats: [&[&str]; 3] = [&["ollama"], &["lm studio", "lmstudio", "lms.exe", "llmworker"], &["llama-server", "llama-cli", "llama-run"]];
        for (r, p) in runtimes.iter_mut().zip(pats) {
            let (cpu, mem, names) = sys.processes_matching(p);
            r.proc_cpu = cpu;
            r.proc_mem = mem;
            r.processes = names;
        }
        LlmStatus { runtimes }
    }

    fn ollama(&self) -> LlmRuntime {
        let base = &self.ollama_url;
        let mut r = LlmRuntime { name: "Ollama".into(), endpoint: base.clone(), ..Default::default() };
        let Some(ps) = self.get_json(&format!("{base}/api/ps")) else { return r };
        r.online = true;
        r.version = self.get_json(&format!("{base}/api/version")).and_then(|v| v["version"].as_str().map(String::from));
        for m in ps["models"].as_array().into_iter().flatten() {
            let d = &m["details"];
            r.models.push(LlmModel {
                name: m["name"].as_str().unwrap_or("").into(),
                family: d["family"].as_str().unwrap_or("").into(),
                params: d["parameter_size"].as_str().unwrap_or("").into(),
                quant: d["quantization_level"].as_str().unwrap_or("").into(),
                size: m["size"].as_u64(),
                vram: m["size_vram"].as_u64(),
                context: m["context_length"].as_u64(),
                expires: m["expires_at"].as_str().map(String::from),
            });
        }
        r
    }

    fn lmstudio(&self) -> LlmRuntime {
        let base = &self.lmstudio_url;
        let mut r = LlmRuntime { name: "LM Studio".into(), endpoint: base.clone(), ..Default::default() };
        let Some(list) = self.get_json(&format!("{base}/api/v0/models")) else { return r };
        r.online = true;
        for m in list["data"].as_array().into_iter().flatten() {
            if m["state"].as_str() != Some("loaded") {
                continue;
            }
            r.models.push(LlmModel {
                name: m["id"].as_str().unwrap_or("").into(),
                family: m["arch"].as_str().unwrap_or("").into(),
                params: String::new(),
                quant: m["quantization"].as_str().unwrap_or("").into(),
                size: None,
                vram: None,
                context: m["loaded_context_length"].as_u64().or(m["max_context_length"].as_u64()),
                expires: None,
            });
        }
        r
    }

    fn llamacpp(&self) -> LlmRuntime {
        let base = &self.llamacpp_url;
        let mut r = LlmRuntime { name: "llama.cpp".into(), endpoint: base.clone(), ..Default::default() };
        let Some(props) = self.get_json(&format!("{base}/props")) else { return r };
        // /props esiste anche in altri server: controlliamo che sia llama.cpp
        if props.get("default_generation_settings").is_none() && props.get("model_path").is_none() {
            return r;
        }
        r.online = true;
        let path = props["model_path"].as_str().or(props["default_generation_settings"]["model"].as_str()).unwrap_or("modello");
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        r.models.push(LlmModel {
            name,
            context: props["default_generation_settings"]["n_ctx"].as_u64().or(props["n_ctx"].as_u64()),
            ..Default::default()
        });
        // /metrics e' disponibile se il server e' avviato con --metrics
        if let Some(text) = self.get(&format!("{base}/metrics")) {
            r.metrics = parse_llamacpp_metrics(&text);
        }
        r
    }

    /// Trasforma lo stato LLM in sensori, cosi' si possono mettere in dashboard e registrare.
    pub fn collect(&self, st: &LlmStatus, c: &mut Collect) {
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        for r in st.runtimes.iter().filter(|r| r.online || !r.processes.is_empty()) {
            let hw = format!("llm/{}", crate::slug(&r.name));
            c.hw(&hw, &r.name, kind::LLM, &r.name);
            c.add(&hw, "Load", "Processo CPU", "%", r.proc_cpu as f64);
            c.add(&hw, "Data", "Processo RAM", "GB", r.proc_mem as f64 / GB);
            c.add(&hw, "Factor", "Modelli caricati", "", r.models.len() as f64);
            for m in &r.models {
                if let Some(v) = m.vram {
                    c.add(&hw, "Data", &format!("{} VRAM", m.name), "GB", v as f64 / GB);
                }
                if let (Some(s), Some(v)) = (m.size, m.vram) {
                    c.add(&hw, "Data", &format!("{} in RAM di sistema", m.name), "GB", s.saturating_sub(v) as f64 / GB);
                    if s > 0 {
                        c.add(&hw, "Load", &format!("{} su GPU", m.name), "%", v as f64 * 100.0 / s as f64);
                    }
                }
                if let Some(ctx) = m.context {
                    c.add(&hw, "Factor", &format!("{} contesto", m.name), "token", ctx as f64);
                }
            }
            for (n, v, u) in &r.metrics {
                c.add(&hw, "Factor", n, u, *v);
            }
        }
    }
}

pub fn parse_llamacpp_metrics(text: &str) -> Vec<(String, f64, String)> {
    let wanted = [
        ("llamacpp:predicted_tokens_seconds", "Generazione", "token/s"),
        ("llamacpp:prompt_tokens_seconds", "Elaborazione prompt", "token/s"),
        ("llamacpp:requests_processing", "Richieste in corso", ""),
        ("llamacpp:requests_deferred", "Richieste in coda", ""),
        ("llamacpp:kv_cache_usage_ratio", "Cache KV usata", "%"),
        ("llamacpp:kv_cache_tokens", "Token in cache KV", "token"),
    ];
    let mut out = vec![];
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
        let key = k.split('{').next().unwrap_or(k);
        if let Some((_, name, unit)) = wanted.iter().find(|(w, _, _)| *w == key) {
            if let Ok(mut v) = v.parse::<f64>() {
                if *unit == "%" {
                    v *= 100.0;
                }
                out.push((name.to_string(), v, unit.to_string()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn metrics() {
        let m = super::parse_llamacpp_metrics("# HELP x\nllamacpp:predicted_tokens_seconds 42.5\nllamacpp:kv_cache_usage_ratio 0.25\nother 1\n");
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].1, 42.5);
        assert_eq!(m[1].1, 25.0);
    }
}
