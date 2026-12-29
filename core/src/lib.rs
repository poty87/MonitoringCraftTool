//! MonitoringCraftTool - nucleo di raccolta dati.
//!
//! Ogni fonte produce "letture" (sensore + valore). Il `Monitor` le unisce in un
//! catalogo unico di componenti e sensori, tiene minimi e massimi, e restituisce
//! un campione compatto (solo i valori) a ogni giro.
//!
//! Fonti:
//! - `sources::lhm`: LibreHardwareMonitor (tensioni, frequenze, temperature, ventole...)
//! - `sources::sys`: Windows tramite `sysinfo` (carico CPU, RAM, volumi, rete)
//! - `sources::nvml`: driver NVIDIA (GPU)
//! - `sources::llm`: Ollama, LM Studio, llama.cpp

pub mod aura;
pub mod avvio;
pub mod effetti;
pub mod fans;
pub mod gpupower;
pub mod hid;
pub mod history;
pub mod hsupdate;
pub mod keyboard;
pub mod localai;
pub mod logger;
pub mod luci;
pub mod memchat;
pub mod nvapi;
pub mod psu;
pub mod ram;
pub mod sources;

use serde::Serialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Tipo di componente: decide in quale scheda compare.
pub mod kind {
    pub const CPU: &str = "cpu";
    pub const GPU: &str = "gpu";
    pub const MEMORY: &str = "memory";
    pub const MOTHERBOARD: &str = "motherboard";
    pub const PSU: &str = "psu";
    pub const STORAGE: &str = "storage";
    pub const NETWORK: &str = "network";
    pub const LLM: &str = "llm";
    pub const OTHER: &str = "other";
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Hardware {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source: String,
}

/// Descrizione di un sensore (cambia raramente).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SensorMeta {
    pub id: String,
    pub hw: String,
    /// Categoria in inglese, come in LibreHardwareMonitor: Voltage, Clock, Temperature,
    /// Load, Power, Fan, Control, Data, SmallData, Throughput, Current, Level, Factor...
    pub category: String,
    pub name: String,
    pub unit: String,
}

/// Una lettura prodotta da una fonte.
#[derive(Clone, Debug)]
pub struct Reading {
    pub meta: SensorMeta,
    pub value: f64,
}

#[derive(Default)]
pub struct Collect {
    pub hardware: Vec<Hardware>,
    pub readings: Vec<Reading>,
}

impl Collect {
    pub fn hw(&mut self, id: &str, name: &str, kind: &str, source: &str) {
        self.hardware.push(Hardware { id: id.into(), name: name.into(), kind: kind.into(), source: source.into() });
    }
    pub fn add(&mut self, hw: &str, category: &str, name: &str, unit: &str, value: f64) {
        let id = format!("{hw}/{}/{}", category.to_lowercase(), slug(name));
        self.add_with_id(id, hw, category, name, unit, value);
    }
    pub fn add_with_id(&mut self, id: String, hw: &str, category: &str, name: &str, unit: &str, value: f64) {
        if !value.is_finite() {
            return;
        }
        self.readings.push(Reading {
            meta: SensorMeta { id, hw: hw.into(), category: category.into(), name: name.into(), unit: unit.into() },
            value,
        });
    }
    pub fn has_kind(&self, k: &str) -> bool {
        self.hardware.iter().any(|h| h.kind == k)
    }
}

pub fn slug(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

#[derive(Serialize, Clone, Debug)]
pub struct Catalog {
    pub rev: u64,
    pub hardware: Vec<Hardware>,
    pub sensors: Vec<SensorMeta>,
}

#[derive(Serialize, Clone, Debug)]
pub struct SourceStatus {
    pub name: String,
    pub ok: bool,
    pub note: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct ProcStats {
    pub pid: u32,
    pub name: String,
    pub cpu: f32,
    pub mem: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SystemInfo {
    pub hostname: String,
    pub os: String,
    pub cpu_model: String,
    pub cores_physical: Option<usize>,
    pub cores_logical: usize,
    pub ram_total: u64,
}

/// Campione inviato all'interfaccia: i valori sono nello stesso ordine di `Catalog.sensors`.
#[derive(Serialize, Clone, Debug)]
pub struct Sample {
    pub t: i64,
    pub rev: u64,
    pub values: Vec<f64>,
    pub mins: Vec<f64>,
    pub maxs: Vec<f64>,
    pub uptime: u64,
    pub sources: Vec<SourceStatus>,
    pub processes: Vec<ProcStats>,
    pub llm: sources::llm::LlmStatus,
    /// true se un llama-server sta lavorando (richiesta in corso o core GPU usato dal processo)
    pub llm_busy: bool,
}

pub struct Monitor {
    sys: sources::sys::SysSource,
    nvml: sources::nvml::NvmlSource,
    lhm: sources::lhm::LhmSource,
    llm: sources::llm::LlmSource,
    gpu_power: gpupower::PowerFix,
    catalog: Catalog,
    minmax: HashMap<String, (f64, f64)>,
    last_slow: Option<Instant>,
    processes: Vec<ProcStats>,
    llm_status: sources::llm::LlmStatus,
    llm_busy: bool,
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

/// Ogni quanto aggiornare le parti "pesanti" (processi, LLM).
const SLOW_EVERY: Duration = Duration::from_secs(2);

impl Monitor {
    pub fn new() -> Self {
        Self {
            sys: sources::sys::SysSource::new(),
            nvml: sources::nvml::NvmlSource::new(),
            lhm: sources::lhm::LhmSource::new(),
            llm: sources::llm::LlmSource::new(),
            gpu_power: Default::default(),
            catalog: Catalog { rev: 0, hardware: vec![], sensors: vec![] },
            minmax: HashMap::new(),
            last_slow: None,
            processes: vec![],
            llm_status: Default::default(),
            llm_busy: false,
        }
    }

    pub fn system_info(&self) -> SystemInfo {
        self.sys.system_info()
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Imposta (o restituisce al BIOS) una ventola tramite LibreHardwareMonitor.
    pub fn set_fan(&self, id: &str, pct: Option<f64>) -> Result<(), String> {
        self.lhm.set_control(id, pct)
    }

    pub fn reset_minmax(&mut self) {
        self.minmax.clear();
    }

    pub fn sample(&mut self) -> Sample {
        let mut c = Collect::default();

        // 1. LibreHardwareMonitor: la fonte piu' completa, se attiva.
        self.lhm.collect(&mut c);
        let lhm_cpu = c.has_kind(kind::CPU);
        let lhm_mem = c.has_kind(kind::MEMORY);
        let lhm_net = c.has_kind(kind::NETWORK);
        let lhm_nvidia = c.hardware.iter().any(|h| h.kind == kind::GPU && h.name.to_lowercase().contains("nvidia"));

        // 2. NVIDIA, se LHM non la copre gia'.
        if !lhm_nvidia {
            self.nvml.collect(&mut c);
        }
        // Watt della GPU fermi nel driver: si ricavano dalla percentuale di potenza.
        let gpu_power_estimated = self.gpu_power.apply(&mut c, |name| self.nvml.default_power_w(name));

        // 3. Windows / sysinfo, per quello che LHM non copre.
        self.sys.collect(&mut c, !lhm_cpu, !lhm_mem, !lhm_net);

        // 4. Parti lente.
        let slow = self.last_slow.map_or(true, |t| t.elapsed() >= SLOW_EVERY);
        if slow {
            self.last_slow = Some(Instant::now());
            self.processes = self.sys.refresh_processes();
            self.llm_status = self.llm.poll(&self.sys);
            self.llm_busy = self.compute_llm_busy();
        }
        self.llm.collect(&self.llm_status, &mut c);

        // Catalogo: si ricostruisce solo se l'elenco dei sensori e' cambiato.
        let same = c.hardware == self.catalog.hardware
            && c.readings.len() == self.catalog.sensors.len()
            && c.readings.iter().zip(&self.catalog.sensors).all(|(r, m)| r.meta == *m);
        if !same {
            self.catalog = Catalog {
                rev: self.catalog.rev + 1,
                hardware: c.hardware.clone(),
                sensors: c.readings.iter().map(|r| r.meta.clone()).collect(),
            };
        }

        let mut values = Vec::with_capacity(c.readings.len());
        let mut mins = Vec::with_capacity(c.readings.len());
        let mut maxs = Vec::with_capacity(c.readings.len());
        for r in &c.readings {
            let e = self.minmax.entry(r.meta.id.clone()).or_insert((r.value, r.value));
            e.0 = e.0.min(r.value);
            e.1 = e.1.max(r.value);
            values.push(r.value);
            mins.push(e.0);
            maxs.push(e.1);
        }

        Sample {
            t: chrono::Local::now().timestamp_millis(),
            rev: self.catalog.rev,
            values,
            mins,
            maxs,
            uptime: sysinfo::System::uptime().unwrap_or(0),
            sources: vec![
                self.lhm.status(),
                self.nvml.status(lhm_nvidia, gpu_power_estimated),
                SourceStatus { name: "Windows".into(), ok: true, note: "Carico CPU, RAM, volumi e rete".into() },
                self.llm_status.source_status(),
            ],
            processes: self.processes.clone(),
            llm: self.llm_status.clone(),
            llm_busy: self.llm_busy,
        }
    }

    /// Un LLM sta lavorando se un server llama.cpp o Strata ha una richiesta in corso, oppure
    /// (per i server che non lo dicono) se un llama-server o il motore di Strata usa il core della GPU.
    fn compute_llm_busy(&self) -> bool {
        let requests = self
            .llm_status
            .runtimes
            .iter()
            .any(|r| (r.name.starts_with("llama.cpp") || r.name.starts_with("Strata")) && r.request.as_ref().is_some_and(|q| q.processing));
        if requests {
            return true;
        }
        let mut pids: Vec<u32> = self.sys.llama_servers().iter().map(|s| s.0).collect();
        // Strata: la GPU la usa il motore (strata.exe), non il server python.
        pids.extend(self.sys.strata_engine_pids());
        !pids.is_empty() && self.nvml.processes_sm_util(&pids).is_some_and(|u| u >= 20)
    }
}
