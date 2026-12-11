//! "Dimentica chat": elenca le chat salvate in Supermemory (Hermes, Claude, ricordi salvati)
//! e cancella quelle scelte. Cancellando i documenti di una chat Supermemory dimentica anche
//! i ricordi estratti da li' (forgetReason "source_document_deleted").
//! Porta di dimentica_chat.py di local-llm.

use crate::localai::{port_open, SUPERMEMORY_PORT};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Chat {
    /// Chiave del gruppo (stabile tra un aggiornamento e l'altro).
    pub key: String,
    pub da: String,
    pub quando: String,
    pub primo: String,
    pub testo: String,
    pub ids: Vec<String>,
    pub ricordi: usize,
    pub in_lavorazione: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct Esito {
    pub cancellati: usize,
    pub occupati: usize,
    pub errori: Vec<String>,
}

fn key_file() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    home.join(".supermemory").join("api-key")
}

struct Client {
    key: String,
    agent: ureq::Agent,
}

impl Client {
    fn new() -> Result<Self, String> {
        let key = std::fs::read_to_string(key_file())
            .map(|k| k.trim().to_string())
            .ok()
            .filter(|k| !k.is_empty())
            .ok_or_else(|| format!("Manca la chiave di Supermemory ({}).", key_file().display()))?;
        if !port_open(SUPERMEMORY_PORT) {
            return Err("Supermemory è spento: avvialo (bottone qui sotto o modalità IA) e riprova.".into());
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self { key, agent })
    }

    /// Risposta JSON e stato HTTP.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        let url = format!("http://127.0.0.1:{SUPERMEMORY_PORT}{path}");
        let auth = format!("Bearer {}", self.key);
        let res = match (method, body) {
            ("POST", Some(b)) => self.agent.post(&url).header("Authorization", &auth).content_type("application/json").send(b.to_string()),
            ("DELETE", _) => self.agent.delete(&url).header("Authorization", &auth).call(),
            _ => self.agent.get(&url).header("Authorization", &auth).call(),
        };
        let mut r = res.map_err(|e| format!("Supermemory non risponde ({method} {path}): {e}"))?;
        let status = r.status().as_u16();
        let txt = r.body_mut().read_to_string().unwrap_or_default();
        if status == 401 || status == 403 {
            return Err(format!("Supermemory ha rifiutato la chiave ({}).", key_file().display()));
        }
        Ok((status, serde_json::from_str(&txt).unwrap_or(Value::String(txt))))
    }

    fn ok(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (status, v) = self.call(method, path, body)?;
        if status >= 400 {
            let t: String = v.to_string().chars().take(300).collect();
            return Err(format!("{method} {path}: HTTP {status} {t}"));
        }
        Ok(v)
    }
}

/// Prima domanda dell'utente nel testo salvato (formati di Hermes e di Claude).
fn prima_domanda(t: &str) -> String {
    for (a, b) in [("[role: user]", "[user:end]"), ("<|start|>user<|message|>", "<|end|>")] {
        if let Some(i) = t.find(a) {
            let rest = &t[i + a.len()..];
            let end = rest.find(b).unwrap_or(rest.len());
            return rest[..end].trim().to_string();
        }
    }
    t.to_string()
}

/// Testo leggibile: toglie i marcatori dei turni.
fn pulisci(t: &str) -> String {
    let mut s = t.replace("<|turn_start|>", "").replace("<|end|>", "");
    while let Some(i) = s.find("<|start|>") {
        let rest = &s[i + 9..];
        match rest.find("<|message|>") {
            Some(j) if j < 30 => {
                let ruolo = rest[..j].to_string();
                s.replace_range(i..i + 9 + j + 11, &format!("[{ruolo}] "));
            }
            _ => break,
        }
    }
    s
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

/// Le chat salvate, dalla piu' recente.
pub fn list() -> Result<Vec<Chat>, String> {
    let c = Client::new()?;
    let lista = c.ok("POST", "/v3/documents/list", Some(&json!({ "limit": 500 })))?;
    let docs = lista
        .get("memories")
        .filter(|m| m.as_array().is_some_and(|a| !a.is_empty()))
        .or_else(|| lista.get("documents"))
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default();
    let mut gruppi: HashMap<String, (Chat, Vec<(String, String)>, String)> = HashMap::new();
    for d in docs {
        let id = s(&d, "id").to_string();
        if id.is_empty() {
            continue;
        }
        let meta = d.get("metadata").cloned().unwrap_or(Value::Null);
        if s(&meta, "fonte") == "claude-code-memory" {
            continue; // note dei progetti importate: non sono chat
        }
        let pieno = c.ok("GET", &format!("/v3/documents/{id}"), None).unwrap_or_else(|_| d.clone());
        let tipo = meta.get("type").and_then(|t| t.as_str());
        let (da, key) = match tipo {
            Some("session_turn") => {
                let prog = s(&meta, "project");
                let da = if prog.is_empty() || prog.starts_with("scratch-") { "Claude".to_string() } else { format!("Claude ({prog})") };
                let cid = Some(s(&pieno, "customId")).filter(|x| !x.is_empty()).unwrap_or(&id);
                (da, format!("claude:{cid}"))
            }
            Some("conversation") => {
                let sid = Some(s(&meta, "session_id")).filter(|x| !x.is_empty()).unwrap_or(&id);
                ("Hermes".to_string(), format!("hermes:{sid}"))
            }
            None | Some("explicit_memory") => ("Ricordo salvato".to_string(), format!("doc:{id}")),
            Some(t) => (t.to_string(), format!("doc:{id}")),
        };
        let quando: String = [s(&meta, "timestamp"), s(&pieno, "updatedAt"), s(&pieno, "createdAt"), s(&d, "updatedAt")]
            .into_iter()
            .find(|x| !x.is_empty())
            .unwrap_or("")
            .chars()
            .take(16)
            .collect::<String>()
            .replace('T', " ");
        let content = s(&pieno, "content").to_string();
        let status = s(&pieno, "status").to_string();
        let ricordi = pieno.get("memories").and_then(|m| m.as_array()).map_or(0, |a| a.len());
        let g = gruppi.entry(key.clone()).or_insert_with(|| (Chat { key, da, ..Default::default() }, vec![], "9999".into()));
        g.0.ids.push(id);
        g.0.ricordi += ricordi;
        if !status.is_empty() && status != "done" && status != "failed" {
            g.0.in_lavorazione = true;
        }
        if quando > g.0.quando {
            g.0.quando = quando.clone();
        }
        if quando < g.2 {
            g.2 = quando.clone();
            g.0.primo = prima_domanda(&content);
        }
        g.1.push((quando, content));
    }
    let mut out: Vec<Chat> = gruppi
        .into_values()
        .map(|(mut ch, mut testi, _)| {
            testi.sort();
            let t = testi.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join("\n\n");
            ch.testo = pulisci(&t).chars().take(20000).collect();
            ch.primo = ch.primo.split_whitespace().collect::<Vec<_>>().join(" ");
            ch
        })
        .collect();
    out.sort_by(|a, b| b.quando.cmp(&a.quando));
    Ok(out)
}

/// Cancella i documenti indicati. 404 = gia' cancellato; 409 = ancora in lavorazione.
pub fn forget(ids: &[String]) -> Result<Esito, String> {
    let c = Client::new()?;
    let mut e = Esito::default();
    for id in ids {
        if id.is_empty() || id.contains(['/', '?', '#']) {
            continue;
        }
        match c.call("DELETE", &format!("/v3/documents/{id}"), None) {
            Ok((st, _)) if st < 300 || st == 404 => e.cancellati += 1,
            Ok((409, _)) => e.occupati += 1,
            Ok((st, v)) => e.errori.push(format!("{id}: HTTP {st} {}", v.to_string().chars().take(200).collect::<String>())),
            Err(err) => e.errori.push(err),
        }
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn testo() {
        assert_eq!(prima_domanda("x [role: user] ciao come va [user:end] y"), "ciao come va");
        assert_eq!(prima_domanda("<|start|>user<|message|>domanda<|end|>"), "domanda");
        assert_eq!(pulisci("<|turn_start|><|start|>user<|message|>ciao<|end|>"), "[user] ciao");
    }
}
