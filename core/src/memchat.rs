//! "Dimentica chat": elenca le chat salvate in Hindsight (Claude, Hermes), le cerca per significato
//! e cancella quelle scelte. Cancellando il documento di una chat Hindsight cancella anche i
//! ricordi estratti da li'.

use crate::localai::{hindsight_busy, hindsight_up, HINDSIGHT_BANK, HINDSIGHT_PORT};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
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
    pub ricordi: u64,
}

#[derive(Serialize, Debug, Default)]
pub struct Esito {
    pub cancellati: usize,
    /// Lavori che Hindsight ha ancora in coda o in corso dopo la cancellazione.
    pub lavori: u64,
    pub errori: Vec<String>,
}

/// Ricordo trovato da una ricerca, con il documento da cui viene.
#[derive(Serialize, Debug, PartialEq)]
pub struct Trovato {
    pub id: String,
    pub testo: String,
}

struct Client {
    agent: ureq::Agent,
}

impl Client {
    fn new() -> Result<Self, String> {
        if !hindsight_up() {
            return Err("Hindsight è spento o non ancora pronto: avvialo (bottone qui sotto o modalità IA) e riprova.".into());
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self { agent })
    }

    /// Risposta JSON e stato HTTP; `path` e' relativo alla banca dei ricordi.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        let url = format!("http://127.0.0.1:{HINDSIGHT_PORT}{HINDSIGHT_BANK}{path}");
        let res = match (method, body) {
            ("POST", Some(b)) => self.agent.post(&url).content_type("application/json").send(b.to_string()),
            ("DELETE", _) => self.agent.delete(&url).call(),
            _ => self.agent.get(&url).call(),
        };
        let mut r = res.map_err(|e| format!("Hindsight non risponde ({method} {path}): {e}"))?;
        let status = r.status().as_u16();
        // Una chat lunga supera il limite predefinito di 10 MB di ureq.
        let txt = r
            .body_mut()
            .with_config()
            .limit(200 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| format!("Risposta di Hindsight non leggibile ({method} {path}): {e}"))?;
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

    /// Tutti i documenti della banca (senza testo), una pagina alla volta.
    fn documents(&self) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let mut path = "/documents?limit=1000".to_string();
        loop {
            let v = self.ok("GET", &path, None)?;
            out.extend(v.get("items").and_then(|d| d.as_array()).cloned().unwrap_or_default());
            match v.get("next_cursor").and_then(|c| c.as_str()) {
                Some(c) => path = format!("/documents?limit=1000&cursor={}", encode(c)),
                None => return Ok(out),
            }
        }
    }
}

/// Codifica un pezzo di URL: gli id dei documenti possono contenere ':' '/' '?' '#'.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

/// Valore di un'etichetta "nome:valore" del documento.
fn tag<'a>(d: &'a Value, nome: &str) -> &'a str {
    d.get("tags")
        .and_then(|t| t.as_array())
        .and_then(|t| t.iter().filter_map(|x| x.as_str()).find_map(|x| x.strip_prefix(nome)?.strip_prefix(':')))
        .unwrap_or("")
}

/// Testo di un messaggio: una stringa oppure una lista di blocchi {"text": ...}.
fn testo_di(content: &Value) -> String {
    match content {
        Value::String(t) => t.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b.as_str().or_else(|| b.get("text")?.as_str())).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Una chat e' salvata come un messaggio JSON per riga (role, content, timestamp).
/// Ritorna testo leggibile, prima domanda e ora dell'ultimo messaggio; None se il formato e' un altro.
fn leggi_chat(testo: &str) -> Option<(String, String, String)> {
    let (mut out, mut primo, mut ultimo) = (Vec::new(), String::new(), String::new());
    for riga in testo.lines().filter(|r| !r.trim().is_empty()) {
        let m: Value = serde_json::from_str(riga).ok()?;
        let ruolo = m.get("role")?.as_str()?;
        if s(&m, "timestamp") > ultimo.as_str() {
            ultimo = s(&m, "timestamp").to_string();
        }
        let t = testo_di(m.get("content")?);
        let t = t.trim();
        // La prima riga e' solo il riferimento alla sessione.
        if t.is_empty() || t.starts_with("REF-ID:") {
            continue;
        }
        if primo.is_empty() && ruolo == "user" {
            primo = t.to_string();
        }
        out.push(format!("[{ruolo}] {t}"));
    }
    (!out.is_empty()).then(|| (out.join("\n\n"), primo, ultimo))
}

/// Programma da cui viene la chat, con il progetto se ne ha uno.
fn provenienza(d: &Value) -> String {
    let meta = d.get("document_metadata").unwrap_or(&Value::Null);
    let da = [s(meta, "harness"), tag(d, "harness"), tag(d, "fonte")].into_iter().find(|x| !x.is_empty()).unwrap_or("");
    let nome = match da.to_lowercase().as_str() {
        "" => return "Ricordo salvato".into(),
        x if x.starts_with("claude") => "Claude".to_string(),
        x if x.starts_with("hermes") => "Hermes".to_string(),
        _ => da.to_string(),
    };
    let progetto = tag(d, "progetto");
    if progetto.is_empty() || progetto.starts_with("scratch-") { nome } else { format!("{nome} ({progetto})") }
}

/// Compone la riga dell'elenco da un documento completo di testo.
fn chat(id: &str, d: &Value) -> Chat {
    let testo = s(d, "original_text");
    let (testo, primo, ultimo) = leggi_chat(testo).unwrap_or_else(|| (testo.to_string(), testo.to_string(), String::new()));
    let evento = d.get("retain_params").map_or("", |r| s(r, "event_date"));
    // updated_at e' quando Hindsight ha riletto la chat, non quando e' avvenuta: vale solo come ripiego.
    let quando = [ultimo.as_str(), evento, s(d, "updated_at"), s(d, "created_at")].into_iter().find(|x| !x.is_empty()).unwrap_or("");
    Chat {
        key: format!("doc:{id}"),
        da: provenienza(d),
        quando: quando.chars().take(16).collect::<String>().replace('T', " "),
        primo: primo.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect(),
        testo: testo.chars().take(20000).collect(),
        ids: vec![id.to_string()],
        ricordi: d.get("memory_unit_count").and_then(|n| n.as_u64()).unwrap_or(0),
    }
}

/// Le chat salvate, dalla piu' recente.
pub fn list() -> Result<Vec<Chat>, String> {
    let c = Client::new()?;
    let mut out = Vec::new();
    for d in c.documents()? {
        let id = s(&d, "id");
        // Le note dei progetti importate non sono chat.
        if id.is_empty() || tag(&d, "fonte") == "nota" {
            continue;
        }
        let pieno = c.ok("GET", &format!("/documents/{}", encode(id)), None).unwrap_or_else(|_| d.clone());
        out.push(chat(id, &pieno));
    }
    out.sort_by(|a, b| b.quando.cmp(&a.quando));
    Ok(out)
}

/// Cerca nei ricordi per significato; i risultati sono in ordine di pertinenza.
pub fn search(query: &str) -> Result<Vec<Trovato>, String> {
    let v = Client::new()?.ok("POST", "/memories/recall", Some(&json!({ "query": query })))?;
    Ok(trovati(&v))
}

/// Un ricordo per documento, il piu' pertinente. Le osservazioni riassumono piu' chat e non hanno un documento.
fn trovati(v: &Value) -> Vec<Trovato> {
    let mut visti = HashSet::new();
    let mut out = Vec::new();
    for r in v.get("results").and_then(|r| r.as_array()).into_iter().flatten() {
        let id = s(r, "document_id");
        if !id.is_empty() && visti.insert(id) {
            out.push(Trovato { id: id.to_string(), testo: s(r, "text").to_string() });
        }
    }
    out
}

/// Cancella i documenti indicati. 404 = gia' cancellato.
pub fn forget(ids: &[String]) -> Result<Esito, String> {
    let c = Client::new()?;
    let mut e = Esito::default();
    // Vuoto, "." e ".." porterebbero la cancellazione su un indirizzo diverso dal documento.
    for id in ids.iter().filter(|id| !["", ".", ".."].contains(&id.trim())) {
        match c.call("DELETE", &format!("/documents/{}", encode(id)), None) {
            Ok((st, _)) if st < 300 || st == 404 => e.cancellati += 1,
            Ok((st, v)) => e.errori.push(format!("{id}: HTTP {st} {}", v.to_string().chars().take(200).collect::<String>())),
            Err(err) => e.errori.push(err),
        }
    }
    e.lavori = hindsight_busy().unwrap_or(0);
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_di_claude() {
        let testo = [
            r#"{"role":"system","content":"REF-ID: conversation:abc","timestamp":"2026-12-02T13:17:20Z"}"#,
            r#"{"role":"user","content":"Rivedi il\n piano","timestamp":"2026-12-02T13:17:21Z"}"#,
            r#"{"role":"assistant","content":[{"type":"text","text":"Fatto"}],"timestamp":"2026-12-03T08:05:00Z"}"#,
        ]
        .join("\n");
        let d = json!({"original_text": testo, "updated_at": "2026-12-27T16:31:13Z", "memory_unit_count": 78,
            "tags": ["fonte:claude-code", "progetto:PCA"], "document_metadata": {"harness": "claude-code"}});
        let c = chat("conversation:abc", &d);
        assert_eq!((c.da.as_str(), c.quando.as_str(), c.primo.as_str(), c.ricordi), ("Claude (PCA)", "2026-12-03 08:05", "Rivedi il piano", 78));
        assert_eq!(c.testo, "[user] Rivedi il\n piano\n\n[assistant] Fatto");
    }

    #[test]
    fn documento_di_solo_testo() {
        let c = chat("x", &json!({"original_text": "Uso una 3090", "retain_params": {"event_date": "2026-12-09T09:12:00Z"}, "updated_at": "2026-12-27T16:31:13Z"}));
        assert_eq!((c.da.as_str(), c.quando.as_str(), c.primo.as_str()), ("Ricordo salvato", "2026-12-09 09:12", "Uso una 3090"));
    }

    #[test]
    fn id_e_ricerca() {
        assert_eq!(encode("nota:a/b?c#d"), "nota%3Aa%2Fb%3Fc%23d");
        let v = json!({"results": [{"text": "riassunto"}, {"text": "uno", "document_id": "a"}, {"text": "due", "document_id": "a"}]});
        assert_eq!(trovati(&v), vec![Trovato { id: "a".into(), testo: "uno".into() }]);
    }
}
