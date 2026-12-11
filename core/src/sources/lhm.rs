//! LibreHardwareMonitor: legge http://127.0.0.1:8085/data.json
//! (in LHM: Options > Remote Web Server > Run). Fornisce tensioni, frequenze,
//! temperature, ventole, consumi di CPU, GPU, scheda madre, RAM e SSD.

use crate::{kind, slug, Collect, SourceStatus};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const DEFAULT_URL: &str = "http://127.0.0.1:8085/data.json";

pub struct LhmSource {
    url: String,
    http: ureq::Agent,
    retry_at: Option<Instant>,
    ok: bool,
    last_error: String,
}

impl Default for LhmSource {
    fn default() -> Self {
        Self::new()
    }
}

impl LhmSource {
    pub fn new() -> Self {
        Self {
            url: DEFAULT_URL.into(),
            http: ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(500))).build().into(),
            retry_at: None,
            ok: false,
            last_error: "Non ancora contattato".into(),
        }
    }

    pub fn status(&self) -> SourceStatus {
        SourceStatus {
            name: "LibreHardwareMonitor".into(),
            ok: self.ok,
            note: if self.ok { "Collegato: tensioni, frequenze, temperature, ventole".into() } else { self.last_error.clone() },
        }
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

    pub fn collect(&mut self, c: &mut Collect) {
        if self.retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let body = self.http.get(&self.url).call().map_err(|e| e.to_string()).and_then(|mut r| r.body_mut().read_to_string().map_err(|e| e.to_string()));
        match body.and_then(|b| serde_json::from_str::<Value>(&b).map_err(|e| e.to_string())) {
            Ok(tree) => {
                self.ok = true;
                self.retry_at = None;
                parse(&tree, c);
            }
            Err(_) => {
                self.ok = false;
                self.last_error = "Non attivo: avvia LibreHardwareMonitor con il Remote Web Server".into();
                self.retry_at = Some(Instant::now() + Duration::from_secs(5));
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
}

fn walk(n: &Value, depth: usize, hw: Option<&str>, group: &str, c: &mut Collect) {
    if is_leaf(n) {
        let (Some(hw), Some((value, unit))) = (hw, parse_value(text(n, "Value"))) else { return };
        let name = text(n, "Text");
        let category = match text(n, "Type") {
            "" => group_to_type(group),
            t => t.to_string(),
        };
        let id = match n.get("SensorId").and_then(|v| v.as_str()) {
            Some(s) => format!("lhm:{s}"),
            None => format!("{hw}/{}/{}", category.to_lowercase(), slug(name)),
        };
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
