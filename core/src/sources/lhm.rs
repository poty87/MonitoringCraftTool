//! LibreHardwareMonitor: legge http://127.0.0.1:8085/data.json
//! (in LHM: Options > Remote Web Server > Run). Fornisce tensioni, frequenze,
//! temperature, ventole, consumi di CPU, GPU, scheda madre, RAM e SSD.

use crate::{kind, slug, Collect, SourceStatus};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_URL: &str = "http://127.0.0.1:8085/data.json";

/// Tempo massimo per una risposta di LHM. Con CPU/GPU sature (es. un LLM al lavoro) LHM
/// puo' metterci anche un paio di secondi a preparare data.json: non e' un distacco.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Per quanto si continua a mostrare l'ultima lettura buona se LHM tarda o salta una risposta.
/// Solo oltre questo tempo LHM viene considerato scollegato.
const GRACE: Duration = Duration::from_secs(15);
/// Attesa massima della primissima lettura, per non partire con "non attivo" per niente.
const FIRST_WAIT: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct Shared {
    /// Ultimo albero letto e quando e' arrivato.
    latest: Option<(Instant, Arc<Value>)>,
    /// Ultimo errore (vuoto se l'ultima lettura e' andata bene).
    error: String,
    /// Durata dell'ultima lettura riuscita.
    last_ms: u128,
}

/// La lettura di data.json avviene in un thread a parte: un LHM lento non blocca il
/// campionamento delle altre fonti e non viene scambiato per un LHM spento.
pub struct LhmSource {
    url: String,
    http: ureq::Agent,
    shared: Arc<Mutex<Shared>>,
    busy: Arc<AtomicBool>,
    tx: Sender<()>,
    started: Instant,
    first_done: bool,
    ok: bool,
    note: String,
}

impl Default for LhmSource {
    fn default() -> Self {
        Self::new()
    }
}

impl LhmSource {
    pub fn new() -> Self {
        let url = DEFAULT_URL.to_string();
        let http: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(READ_TIMEOUT)).build().into();
        let shared = Arc::new(Mutex::new(Shared { error: "Non ancora contattato".into(), ..Default::default() }));
        let busy = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<()>();
        {
            let (http, url, shared, busy) = (http.clone(), url.clone(), shared.clone(), busy.clone());
            let _ = std::thread::Builder::new().name("lhm-reader".into()).spawn(move || {
                while rx.recv().is_ok() {
                    let t = Instant::now();
                    let res = http
                        .get(&url)
                        .call()
                        .map_err(|e| e.to_string())
                        .and_then(|mut r| r.body_mut().read_to_string().map_err(|e| e.to_string()))
                        .and_then(|b| serde_json::from_str::<Value>(&b).map_err(|e| e.to_string()));
                    if let Ok(mut s) = shared.lock() {
                        match res {
                            Ok(tree) => {
                                s.latest = Some((Instant::now(), Arc::new(tree)));
                                s.error.clear();
                                s.last_ms = t.elapsed().as_millis();
                            }
                            Err(e) => s.error = e,
                        }
                    }
                    busy.store(false, Ordering::Release);
                }
            });
        }
        Self {
            url,
            http,
            shared,
            busy,
            tx,
            started: Instant::now(),
            first_done: false,
            ok: false,
            note: "Non ancora contattato".into(),
        }
    }

    pub fn status(&self) -> SourceStatus {
        SourceStatus { name: "LibreHardwareMonitor".into(), ok: self.ok, note: self.note.clone() }
    }

    /// Imposta una ventola controllabile (id del catalogo, "lhm:/...") a una percentuale,
    /// o la restituisce al controllo predefinito (BIOS) con `None`.
    pub fn set_control(&self, id: &str, pct: Option<f64>) -> Result<(), String> {
        let sid = id.strip_prefix("lhm:").ok_or_else(|| format!("{id}: non e' una ventola di LHM"))?;
        let base = self.url.trim_end_matches("data.json");
        let value = pct.map(|v| format!("{v:.0}")).unwrap_or_else(|| "null".into());
        let enc: String = sid
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect();
        let url = format!("{base}Sensor?action=Set&id={enc}&value={value}");
        let mut r = self.http.get(&url).call().map_err(|e| e.to_string())?;
        let body = r.body_mut().read_to_string().unwrap_or_default();
        if body.contains("\"fail\"") {
            return Err(body);
        }
        Ok(())
    }

    /// Chiede una nuova lettura al thread, se non ce n'e' gia' una in corso.
    fn request(&self) {
        if !self.busy.swap(true, Ordering::AcqRel) && self.tx.send(()).is_err() {
            self.busy.store(false, Ordering::Release);
        }
    }

    pub fn collect(&mut self, c: &mut Collect) {
        self.request();
        if !self.first_done {
            // Solo all'avvio: si aspetta un attimo la prima risposta.
            while self.busy.load(Ordering::Acquire) && self.started.elapsed() < FIRST_WAIT {
                std::thread::sleep(Duration::from_millis(20));
            }
            self.first_done = true;
        }
        let (latest, error, last_ms) = match self.shared.lock() {
            Ok(s) => (s.latest.clone(), s.error.clone(), s.last_ms),
            Err(_) => (None, "errore interno".into(), 0),
        };
        match latest {
            Some((at, tree)) if at.elapsed() <= GRACE => {
                self.ok = true;
                let age = at.elapsed().as_secs();
                self.note = if age >= 3 {
                    format!("Collegato, risponde lentamente (ultima lettura {age} s fa)")
                } else if last_ms >= 1000 {
                    format!("Collegato, risposta lenta ({:.1} s)", last_ms as f64 / 1000.0)
                } else {
                    "Collegato: tensioni, frequenze, temperature, ventole".into()
                };
                parse(&tree, c);
            }
            Some((at, _)) => {
                self.ok = false;
                self.note = format!("Non risponde da {} s ({error})", at.elapsed().as_secs());
            }
            None => {
                self.ok = false;
                self.note = "Non attivo: avvia LibreHardwareMonitor con il Remote Web Server".into();
            }
        }
    }
}

fn children(n: &Value) -> &[Value] {
    n.get("Children").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[])
}
fn text<'a>(n: &'a Value, k: &str) -> &'a str {
    n.get(k).and_then(|v| v.as_str()).unwrap_or("")
}
fn is_leaf(n: &Value) -> bool {
    children(n).is_empty()
}
fn is_group(n: &Value) -> bool {
    let ch = children(n);
    !ch.is_empty() && ch.iter().all(is_leaf)
}

/// Primo SensorId trovato sotto un nodo, per ricavare l'id dell'hardware.
fn first_sensor_id(n: &Value) -> Option<&str> {
    if let Some(id) = n.get("SensorId").and_then(|v| v.as_str()) {
        return Some(id);
    }
    children(n).iter().filter(|c| is_group(c) || is_leaf(c)).find_map(first_sensor_id)
}

fn hw_kind(hw_id: &str, image: &str, name: &str) -> &'static str {
    let first = hw_id.trim_start_matches('/').split('/').next().unwrap_or("").to_lowercase();
    let img = image.to_lowercase();
    let name = name.to_lowercase();
    if first.contains("cpu") || img.ends_with("cpu.png") {
        kind::CPU
    } else if first.starts_with("gpu") || img.contains("nvidia") || img.contains("ati") || img.contains("amd") || (img.contains("intel") && name.contains("graphics")) {
        kind::GPU
    } else if first.contains("ram") || first.contains("memory") || img.contains("ram") {
        kind::MEMORY
    } else if ["nvme", "hdd", "ssd", "ata", "storage"].iter().any(|k| first.contains(k)) || img.contains("hdd") {
        kind::STORAGE
    } else if first.contains("nic") || first.contains("network") || img.contains("nic") {
        kind::NETWORK
    } else if first == "psu" {
        kind::PSU
    } else if ["lpc", "mainboard", "motherboard", "ec"].iter().any(|k| first == *k || first.starts_with(k)) || img.contains("mainboard") || img.contains("chip") {
        kind::MOTHERBOARD
    } else {
        kind::OTHER
    }
}

fn group_to_type(g: &str) -> String {
    let t = match g {
        "Voltages" => "Voltage",
        "Currents" => "Current",
        "Powers" => "Power",
        "Clocks" => "Clock",
        "Temperatures" => "Temperature",
        "Load" | "Loads" => "Load",
        "Frequencies" => "Frequency",
        "Fans" => "Fan",
        "Flows" => "Flow",
        "Controls" => "Control",
        "Levels" => "Level",
        "Factors" => "Factor",
        "Data" => "Data",
        "Throughput" => "Throughput",
        "Energy" => "Energy",
        "Timing" | "Timings" => "Timing",
        other => other,
    };
    t.to_string()
}

/// Durata di LHM, "[giorni:]ore:minuti:secondi" -> secondi.
fn parse_timespan(s: &str) -> Option<f64> {
    let parts = s.trim().split(':').map(|p| p.replace(',', ".").parse::<f64>().ok()).collect::<Option<Vec<_>>>()?;
    match parts[..] {
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        [d, h, m, s] => Some(d * 86400.0 + h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

/// Nomi chiari per i sensori dell'alimentatore: LHM chiama "Case" sia la temperatura sia la ventola.
fn psu_name<'a>(category: &str, name: &'a str) -> &'a str {
    match (category, name) {
        ("Temperature", "VRM") => "Regolatori (VRM)",
        ("Temperature", "Case") => "Interno alimentatore",
        ("Fan", _) => "Ventola alimentatore",
        ("Voltage" | "Current", "Input") => "Ingresso dalla presa",
        ("Power", "Total watts") => "Potenza totale erogata",
        ("Power", "Total Output") => "Somma delle tre linee",
        ("TimeSpan", "Uptime") => "Acceso da",
        ("TimeSpan", "Total uptime") => "Funzionamento totale",
        _ => name,
    }
}

/// Potenza nominale dal nome del modello: "Corsair HX1000i" -> 1000.
fn rated_watts(name: &str) -> Option<f64> {
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).find(|w| (300.0..=2500.0).contains(w))
}

/// Aggiunge il carico in percentuale della potenza nominale, che LHM non da'.
fn add_psu_load(c: &mut Collect) {
    let psus: Vec<_> = c.hardware.iter().filter(|h| h.kind == kind::PSU).map(|h| (h.id.clone(), rated_watts(&h.name))).collect();
    for (id, rated) in psus {
        let total = c.readings.iter().find(|r| r.meta.hw == id && r.meta.name == "Potenza totale erogata").map(|r| r.value);
        if let (Some(w), Some(max)) = (total, rated) {
            c.add(&id, "Load", "Carico sulla potenza nominale", "%", w / max * 100.0);
        }
    }
}

/// "1,250 V" -> (1.25, "V"); le velocita' vengono convertite in B/s.
pub fn parse_value(s: &str) -> Option<(f64, String)> {
    let s = s.trim();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',' || c == '-')).unwrap_or(s.len());
    let num: f64 = s[..split].trim().replace(',', ".").parse().ok()?;
    let unit = s[split..].trim().to_string();
    let mult = match unit.as_str() {
        "KB/s" => Some(1024.0),
        "MB/s" => Some(1024.0 * 1024.0),
        "GB/s" => Some(1024.0 * 1024.0 * 1024.0),
        "B/s" => Some(1.0),
        _ => None,
    };
    Some(match mult {
        Some(m) => (num * m, "B/s".into()),
        None => (num, unit),
    })
}

pub fn parse(root: &Value, c: &mut Collect) {
    walk(root, 0, None, "", c);
    add_psu_load(c);
}

fn walk(n: &Value, depth: usize, hw: Option<&str>, group: &str, c: &mut Collect) {
    if is_leaf(n) {
        let Some(hw) = hw else { return };
        let mut name = text(n, "Text");
        let category = match text(n, "Type") {
            "" => group_to_type(group),
            t => t.to_string(),
        };
        let raw = text(n, "Value");
        let parsed = if category == "TimeSpan" { parse_timespan(raw).map(|s| (s, "s".into())) } else { parse_value(raw) };
        let Some((value, unit)) = parsed else { return };
        let id = match n.get("SensorId").and_then(|v| v.as_str()) {
            Some(s) => format!("lhm:{s}"),
            None => format!("{hw}/{}/{}", category.to_lowercase(), slug(name)),
        };
        if hw.starts_with("lhm:/psu/") {
            name = psu_name(&category, name);
        }
        c.add_with_id(id, hw, &category, name, &unit, value);
        return;
    }
    if is_group(n) && depth >= 2 {
        for ch in children(n) {
            walk(ch, depth + 1, hw, text(n, "Text"), c);
        }
        return;
    }
    if depth >= 2 {
        // Nodo hardware (CPU, GPU, scheda madre, chip Super I/O, SSD...)
        let name = text(n, "Text");
        let hw_id = match first_sensor_id(n) {
            Some(sid) => {
                let parts: Vec<&str> = sid.trim_start_matches('/').split('/').collect();
                format!("lhm:/{}", parts[..parts.len().saturating_sub(2)].join("/"))
            }
            None => format!("lhm:{}", slug(name)),
        };
        let k = hw_kind(hw_id.trim_start_matches("lhm:"), text(n, "ImageURL"), name);
        c.hw(&hw_id, name, k, "LibreHardwareMonitor");
        for ch in children(n) {
            walk(ch, depth + 1, Some(&hw_id), "", c);
        }
        return;
    }
    for ch in children(n) {
        walk(ch, depth + 1, hw, group, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valori letti dall'HX1000i di Davide con LHM 0.9.6.
    #[test]
    fn corsair_psu() {
        let leaf = |id: &str, t: &str, name: &str, v: &str| serde_json::json!({"Text": name, "Value": v, "SensorId": id, "Type": t, "Children": []});
        let v = serde_json::json!({"Text": "Sensor", "Children": [{"Text": "PC", "Children": [
            {"Text": "Corsair HX1000i", "HardwareId": "/psu/corsair/0", "ImageURL": "images_icon/power-supply.png", "Children": [
                {"Text": "Voltages", "Children": [leaf("/psu/corsair/0/voltage/3", "Voltage", "Input", "230,000 V"), leaf("/psu/corsair/0/voltage/4", "Voltage", "+12V", "12,125 V")]},
                {"Text": "Fans", "Children": [leaf("/psu/corsair/0/fan/2", "Fan", "Case", "0 RPM")]},
                {"Text": "Powers", "Children": [leaf("/psu/corsair/0/power/13", "Power", "Total watts", "188,0 W")]},
                {"Text": "Times", "Children": [leaf("/psu/corsair/0/timespan/15", "TimeSpan", "Uptime", "0:05:16"), leaf("/psu/corsair/0/timespan/16", "TimeSpan", "Total uptime", "327:10:05:16")]}
            ]}]}]});
        let mut c = Collect::default();
        parse(&v, &mut c);
        assert_eq!(c.hardware.len(), 1);
        assert_eq!(c.hardware[0].kind, kind::PSU);
        let got: Vec<_> = c.readings.iter().map(|r| (r.meta.name.as_str(), r.value, r.meta.unit.as_str())).collect();
        assert_eq!(got, vec![
            ("Ingresso dalla presa", 230.0, "V"),
            ("+12V", 12.125, "V"),
            ("Ventola alimentatore", 0.0, "RPM"),
            ("Potenza totale erogata", 188.0, "W"),
            ("Acceso da", 316.0, "s"),
            ("Funzionamento totale", 28_289_116.0, "s"),
            ("Carico sulla potenza nominale", 18.8, "%"),
        ]);
        assert_eq!(c.readings[1].meta.id, "lhm:/psu/corsair/0/voltage/4");
        assert_eq!(rated_watts("Corsair RM650i"), Some(650.0));
        assert_eq!(rated_watts("Alimentatore"), None);
        assert_eq!(parse_timespan("-"), None);
    }

    #[test]
    fn parses_lhm_tree() {
        let json = r#"{"id":0,"Text":"Sensor","Children":[{"id":1,"Text":"POTY-PC","ImageURL":"images_icon/computer.png","Children":[
          {"id":2,"Text":"ASUS ROG STRIX B650","ImageURL":"images_icon/mainboard.png","Value":"","Children":[
            {"id":3,"Text":"Nuvoton NCT6799D","ImageURL":"images_icon/chip.png","Value":"","Children":[
              {"id":4,"Text":"Voltages","ImageURL":"images_icon/voltage.png","Value":"","Children":[
                {"id":5,"Text":"Vcore","Min":"0,336 V","Value":"1,248 V","Max":"1,4 V","SensorId":"/lpc/nct6799d/0/voltage/0","Type":"Voltage","Children":[]}]},
              {"id":6,"Text":"Fans","ImageURL":"images_icon/fan.png","Value":"","Children":[
                {"id":7,"Text":"Fan #1","Value":"812 RPM","SensorId":"/lpc/nct6799d/0/fan/0","Type":"Fan","Children":[]}]}]}]},
          {"id":8,"Text":"AMD Ryzen 7 7800X3D","ImageURL":"images_icon/cpu.png","Value":"","Children":[
            {"id":9,"Text":"Temperatures","Value":"","Children":[
              {"id":10,"Text":"Core (Tctl/Tdie)","Value":"52.3 °C","SensorId":"/amdcpu/0/temperature/2","Type":"Temperature","Children":[]}]}]},
          {"id":11,"Text":"NVIDIA GeForce RTX 4080","ImageURL":"images_icon/nvidia.png","Value":"","Children":[
            {"id":12,"Text":"Throughput","Value":"","Children":[
              {"id":13,"Text":"GPU PCIe Rx","Value":"2.0 MB/s","SensorId":"/gpu-nvidia/0/throughput/0","Type":"Throughput","Children":[]}]}]},
          {"id":14,"Text":"Samsung SSD 990 PRO","ImageURL":"images_icon/hdd.png","Value":"","Children":[
            {"id":15,"Text":"Temperatures","Value":"","Children":[
              {"id":16,"Text":"Temperature","Value":"41 °C","Children":[]}]}]}
        ]}]}"#;
        let v: Value = serde_json::from_str(json).unwrap();
        let mut c = Collect::default();
        parse(&v, &mut c);
        let kinds: Vec<_> = c.hardware.iter().map(|h| (h.name.as_str(), h.kind.as_str())).collect();
        assert_eq!(kinds, vec![
            ("ASUS ROG STRIX B650", "motherboard"),
            ("Nuvoton NCT6799D", "motherboard"),
            ("AMD Ryzen 7 7800X3D", "cpu"),
            ("NVIDIA GeForce RTX 4080", "gpu"),
            ("Samsung SSD 990 PRO", "storage"),
        ]);
        assert_eq!(c.readings.len(), 5);
        assert_eq!(c.readings[0].meta.id, "lhm:/lpc/nct6799d/0/voltage/0");
        assert_eq!(c.readings[0].meta.hw, "lhm:/lpc/nct6799d/0");
        assert!((c.readings[0].value - 1.248).abs() < 1e-9);
        assert_eq!(c.readings[1].meta.category, "Fan");
        assert_eq!(c.readings[3].meta.unit, "B/s");
        assert_eq!(c.readings[3].value, 2.0 * 1024.0 * 1024.0);
        assert_eq!(c.readings[4].meta.category, "Temperature");
    }
}
