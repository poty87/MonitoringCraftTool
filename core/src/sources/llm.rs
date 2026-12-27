//! Modelli LLM caricati: Ollama, LM Studio, llama.cpp (llama-server), Strata.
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

/// Statistiche dell'ultima richiesta (o di quella in corso) di un server llama.cpp.
#[derive(Serialize, Clone, Debug, Default)]
pub struct LlmRequest {
    /// true mentre il modello sta elaborando
    pub processing: bool,
    /// token occupati nel contesto dall'ultima richiesta (prompt + generati)
    pub context_used: Option<u64>,
    pub context_max: Option<u64>,
    pub prompt_tokens: Option<u64>,
    pub prompt_tps: Option<f64>,
    pub gen_tokens: Option<u64>,
    pub gen_tps: Option<f64>,
    /// "metrics" se letti da /metrics (completi), "slots" se stimati da /slots
    pub source: String,
}

/// Contatori di llama.cpp tra un'interrogazione e l'altra.
#[derive(Default, Clone)]
struct LlamaState {
    prompt_tokens: f64,
    prompt_secs: f64,
    gen_tokens: f64,
    gen_secs: f64,
    task: Option<i64>,
    decoded: u64,
    at: Option<std::time::Instant>,
    last: LlmRequest,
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
    pub request: Option<LlmRequest>,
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
            note: if online.is_empty() { "Nessun runtime LLM attivo (Ollama, LM Studio, llama.cpp, Strata)".into() } else { format!("Attivo: {}", online.join(", ")) },
        }
    }
}

pub struct LlmSource {
    http: ureq::Agent,
    pub ollama_url: String,
    pub lmstudio_url: String,
    pub llamacpp_url: String,
    llama: std::collections::HashMap<u16, LlamaState>,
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
            llama: Default::default(),
        }
    }

    fn get(&self, url: &str) -> Option<String> {
        self.get_auth(url, None)
    }
    /// GET con eventuale chiave API (llama-server avviato con --api-key / --api-key-file).
    fn get_auth(&self, url: &str, key: Option<&str>) -> Option<String> {
        let mut req = self.http.get(url);
        if let Some(k) = key {
            req = req.header("Authorization", &format!("Bearer {k}"));
        }
        req.call().ok()?.body_mut().read_to_string().ok()
    }
    fn get_json(&self, url: &str) -> Option<Value> {
        serde_json::from_str(&self.get(url)?).ok()
    }

    pub fn poll(&mut self, sys: &SysSource) -> LlmStatus {
        let mut runtimes = vec![self.ollama(), self.lmstudio()];
        let pats: [&[&str]; 2] = [&["ollama"], &["lm studio", "lmstudio", "lms.exe", "llmworker"]];
        for (r, p) in runtimes.iter_mut().zip(pats) {
            let (cpu, mem, names) = sys.processes_matching(p);
            r.proc_cpu = cpu;
            r.proc_mem = mem;
            r.processes = names;
        }
        // llama.cpp: tutti i llama-server in esecuzione (anche quelli avviati da
        // Unsloth Studio, Hermes, ecc.), piu' la porta predefinita 8080.
        let mut servers = sys.llama_servers();
        // Strata sulla 8080 risponde anche a /props come llama.cpp: li' ci pensa il blocco di Strata.
        let strata = sys.strata_servers();
        if !servers.iter().any(|s| s.3 == 8080) && !strata.iter().any(|s| s.port == 8080) {
            servers.push((0, String::new(), "127.0.0.1".into(), 8080, None));
        }
        let mut seen = Vec::new();
        for (pid, pname, host, port, key) in servers {
            let mut r = self.llamacpp(&host, port, key.as_deref());
            if !r.online && pid == 0 {
                continue;
            }
            if pid != 0 {
                let (cpu, mem) = sys.process_stats(pid);
                r.proc_cpu = cpu;
                r.proc_mem = mem;
                r.processes = vec![format!("{pname} (PID {pid})")];
            }
            seen.push(port);
            runtimes.push(r);
        }
        // Strata: il server python `serve.server --engine strata` (anche quello avviato da
        // Unsloth Studio su una porta a caso). Il motore vero (strata.exe) e' un suo figlio.
        let engines = sys.strata_engine_pids();
        for srv in strata {
            if seen.contains(&srv.port) {
                continue;
            }
            let mut r = self.strata(&srv.host, srv.port, srv.key.as_deref());
            let (mut cpu, mut mem) = sys.process_stats(srv.pid);
            let mut procs = vec![format!("server Strata{} (PID {})", if srv.studio { " di Unsloth Studio" } else { "" }, srv.pid)];
            for pid in &engines {
                let (c, m) = sys.process_stats(*pid);
                cpu += c;
                mem += m;
                procs.push(format!("{} (PID {pid})", sys.process_name(*pid).unwrap_or_else(|| "strata".into())));
            }
            r.proc_cpu = cpu;
            r.proc_mem = mem;
            r.processes = procs;
            seen.push(srv.port);
            runtimes.push(r);
        }
        self.llama.retain(|p, _| seen.contains(p));
        if !runtimes.iter().any(|r| r.name.starts_with("llama.cpp")) {
            runtimes.push(LlmRuntime { name: "llama.cpp".into(), endpoint: self.llamacpp_url.clone(), ..Default::default() });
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

    fn llamacpp(&mut self, host: &str, port: u16, key: Option<&str>) -> LlmRuntime {
        let base = format!("http://{host}:{port}");
        let mut r = LlmRuntime { name: format!("llama.cpp :{port}"), endpoint: base.clone(), ..Default::default() };
        let get_json = |me: &Self, url: String| me.get_auth(&url, key).and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let Some(props) = get_json(self, format!("{base}/props")) else { return r };
        // /props esiste anche in altri server: controlliamo che sia llama.cpp
        if props.get("default_generation_settings").is_none() && props.get("model_path").is_none() {
            return r;
        }
        r.online = true;
        let path = props["model_path"].as_str().or(props["default_generation_settings"]["model"].as_str()).unwrap_or("modello");
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let n_ctx = props["default_generation_settings"]["n_ctx"].as_u64().or(props["n_ctx"].as_u64());
        r.models.push(LlmModel { name, context: n_ctx, ..Default::default() });

        let slots = get_json(self, format!("{base}/slots"));
        let metrics_text = self.get_auth(&format!("{base}/metrics"), key).filter(|t| t.contains("llamacpp:"));
        if let Some(text) = &metrics_text {
            r.metrics = parse_llamacpp_metrics(text);
        }
        r.request = Some(self.llama_request(port, n_ctx, slots.as_ref(), metrics_text.as_deref()));
        r
    }

    /// Strata: /health (senza chiave) dice modello e contesto; /slots e /metrics/prometheus
    /// (con la chiave) usano gli stessi nomi di llama.cpp, quindi il calcolo e' lo stesso.
    fn strata(&mut self, host: &str, port: u16, key: Option<&str>) -> LlmRuntime {
        let base = format!("http://{host}:{port}");
        let mut r = LlmRuntime { name: format!("Strata :{port}"), endpoint: base.clone(), ..Default::default() };
        let Some(health) = self.get_auth(&format!("{base}/health"), key).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
            return r;
        };
        if health["service"].as_str() != Some("strata") {
            return r;
        }
        r.online = true;
        let n_ctx = health["max_context"].as_u64();
        if health["loaded"].as_bool() != Some(false) {
            let name = health["model"].as_str().unwrap_or("modello").to_string();
            r.models.push(LlmModel { name, family: health["family"].as_str().unwrap_or("").into(), context: n_ctx, ..Default::default() });
        }
        let slots = self.get_auth(&format!("{base}/slots"), key).and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|v| v.is_array());
        let metrics_text = self.get_auth(&format!("{base}/metrics/prometheus"), key).filter(|t| t.contains("llamacpp:"));
        if let Some(text) = &metrics_text {
            r.metrics = parse_llamacpp_metrics(text);
            let drafts = (metric_value(text, "strata:drafts_offered_total"), metric_value(text, "strata:drafts_accepted_total"));
            if let (Some(o), Some(a)) = drafts {
                if o > 0.0 {
                    r.metrics.push(("Bozze MTP accettate".into(), a * 100.0 / o, "%".into()));
                }
            }
        }
        if slots.is_none() && metrics_text.is_none() {
            // La chiave non e' stata trovata (o e' sbagliata): solo il modello, niente richieste.
            return r;
        }
        r.request = Some(self.llama_request(port, n_ctx, slots.as_ref(), metrics_text.as_deref()));
        r
    }

    /// Calcola token e velocita' dell'ultima richiesta confrontando i contatori
    /// cumulativi di /metrics (se attivo) o l'avanzamento degli slot.
    fn llama_request(&mut self, port: u16, n_ctx: Option<u64>, slots: Option<&Value>, metrics: Option<&str>) -> LlmRequest {
        let now = std::time::Instant::now();
        let st = self.llama.entry(port).or_default();
        let slot = slots.and_then(|v| v.as_array()).and_then(|a| {
            a.iter().find(|s| s["is_processing"].as_bool() == Some(true)).or_else(|| a.first())
        });
        let processing = slot.and_then(|s| s["is_processing"].as_bool()).unwrap_or(false);
        let task = slot.and_then(|s| s["id_task"].as_i64());
        let decoded = slot.and_then(|s| s["next_token"]["n_decoded"].as_u64()).unwrap_or(0);
        let ctx_max = slot.and_then(|s| s["n_ctx"].as_u64()).or(n_ctx);
        let mut req = st.last.clone();
        req.processing = processing;
        req.context_max = ctx_max;

        if let Some(text) = metrics {
            let get = |k: &str| metric_value(text, k);
            let (pt, ps, gt, gs) = (
                get("llamacpp:prompt_tokens_total").unwrap_or(0.0),
                get("llamacpp:prompt_seconds_total").unwrap_or(0.0),
                get("llamacpp:tokens_predicted_total").unwrap_or(0.0),
                get("llamacpp:tokens_predicted_seconds_total").unwrap_or(0.0),
            );
            let first = st.at.is_none();
            if !first && pt > st.prompt_tokens {
                // nuovo prompt elaborato: inizia una nuova richiesta
                let dt = pt - st.prompt_tokens;
                req.prompt_tokens = Some(dt as u64);
                req.prompt_tps = (ps > st.prompt_secs).then(|| dt / (ps - st.prompt_secs));
                req.gen_tokens = Some(0);
                req.gen_tps = None;
            }
            if !first && gt > st.gen_tokens {
                let dg = gt - st.gen_tokens;
                req.gen_tokens = Some(req.gen_tokens.unwrap_or(0) + dg as u64);
                if gs > st.gen_secs {
                    req.gen_tps = Some(dg / (gs - st.gen_secs));
                }
            }
            (st.prompt_tokens, st.prompt_secs, st.gen_tokens, st.gen_secs) = (pt, ps, gt, gs);
            req.source = "metrics".into();
        } else {
            // Senza --metrics: stima della generazione dall'avanzamento dello slot.
            if processing {
                if task != st.task {
                    req = LlmRequest { processing, context_max: ctx_max, gen_tokens: Some(decoded), ..Default::default() };
                } else if let Some(at) = st.at {
                    let dt = now.duration_since(at).as_secs_f64();
                    if decoded > st.decoded && dt > 0.0 {
                        req.gen_tps = Some((decoded - st.decoded) as f64 / dt);
                    }
                    req.gen_tokens = Some(decoded);
                }
            }
            req.source = "slots".into();
        }
        if let (Some(p), g) = (req.prompt_tokens, req.gen_tokens.unwrap_or(0)) {
            req.context_used = Some(p + g);
        }
        st.task = task;
        st.decoded = decoded;
        st.at = Some(now);
        st.last = req.clone();
        req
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
            if let Some(q) = &r.request {
                c.add(&hw, "Factor", "In elaborazione", "", if q.processing { 1.0 } else { 0.0 });
                if let Some(v) = q.context_used {
                    c.add(&hw, "Factor", "Contesto usato", "token", v as f64);
                    if let Some(m) = q.context_max.filter(|m| *m > 0) {
                        c.add(&hw, "Load", "Contesto usato", "%", v as f64 * 100.0 / m as f64);
                    }
                }
                if let Some(v) = q.prompt_tokens {
                    c.add(&hw, "Factor", "Token del prompt", "token", v as f64);
                }
                if let Some(v) = q.prompt_tps {
                    c.add(&hw, "Factor", "Lettura prompt", "token/s", v);
                }
                if let Some(v) = q.gen_tokens {
                    c.add(&hw, "Factor", "Token generati", "token", v as f64);
                }
                if let Some(v) = q.gen_tps {
                    c.add(&hw, "Factor", "Velocita' generazione", "token/s", v);
                }
            }
            for (n, v, u) in &r.metrics {
                c.add(&hw, "Factor", n, u, *v);
            }
        }
    }
}

/// Valore di una metrica Prometheus (somma delle righe con quel nome).
pub fn metric_value(text: &str, key: &str) -> Option<f64> {
    let mut found = None;
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
        if k.split('{').next() == Some(key) {
            if let Ok(v) = v.parse::<f64>() {
                found = Some(found.unwrap_or(0.0) + v);
            }
        }
    }
    found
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
