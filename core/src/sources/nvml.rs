//! GPU NVIDIA tramite il driver (NVML). Funziona anche senza LibreHardwareMonitor.

use crate::{kind, Collect, SourceStatus};
use nvml_wrapper::enum_wrappers::device::{Clock, PcieUtilCounter, TemperatureSensor};

const MB: f64 = 1024.0 * 1024.0;

pub struct NvmlSource {
    nvml: Option<nvml_wrapper::Nvml>,
    /// Ultimo campione di utilizzo per processo gia' letto (microsecondi, orologio del driver).
    proc_seen: std::cell::Cell<Option<u64>>,
}

impl Default for NvmlSource {
    fn default() -> Self {
        Self::new()
    }
}

impl NvmlSource {
    pub fn new() -> Self {
        Self { nvml: nvml_wrapper::Nvml::init().ok(), proc_seen: Default::default() }
    }

    /// Massimo utilizzo del core (SM, %) dei processi indicati dall'ultima lettura;
    /// None se il driver non fornisce l'utilizzo per processo.
    pub fn processes_sm_util(&self, pids: &[u32]) -> Option<u32> {
        let nvml = self.nvml.as_ref()?;
        let since = self.proc_seen.get();
        let mut best = None;
        let mut newest = since;
        for i in 0..nvml.device_count().ok()? {
            let Ok(d) = nvml.device_by_index(i) else { continue };
            let samples = match d.process_utilization_stats(since) {
                Ok(s) => s,
                Err(nvml_wrapper::error::NvmlError::NotFound) => vec![], // nessun campione nuovo
                Err(_) => continue,
            };
            best = Some(best.unwrap_or(0));
            for s in samples {
                newest = Some(newest.map_or(s.timestamp, |n: u64| n.max(s.timestamp)));
                if pids.contains(&s.pid) {
                    best = Some(best.unwrap_or(0).max(s.sm_util));
                }
            }
        }
        self.proc_seen.set(newest);
        best
    }

    /// Limite di potenza di fabbrica (W) della scheda con quel nome.
    pub fn default_power_w(&self, name: &str) -> Option<f64> {
        let nvml = self.nvml.as_ref()?;
        (0..nvml.device_count().ok()?)
            .filter_map(|i| nvml.device_by_index(i).ok())
            .find(|d| d.name().is_ok_and(|n| n == name))
            .and_then(|d| d.power_management_limit_default().ok())
            .map(|mw| mw as f64 / 1000.0)
    }

    pub fn status(&self, covered_by_lhm: bool, power_estimated: bool) -> SourceStatus {
        let (ok, note) = match (&self.nvml, covered_by_lhm) {
            _ if power_estimated => (true, "I watt della GPU dati dal driver sono bloccati: consumo ricavato dalla percentuale di potenza".to_string()),
            (_, true) => (true, "GPU NVIDIA letta da LibreHardwareMonitor".to_string()),
            (Some(_), _) => (true, "GPU NVIDIA letta dal driver".to_string()),
            (None, _) => (false, "Nessuna GPU NVIDIA o driver non trovato".to_string()),
        };
        SourceStatus { name: "Driver NVIDIA".into(), ok, note }
    }

    pub fn collect(&self, c: &mut Collect) {
        let Some(nvml) = &self.nvml else { return };
        for i in 0..nvml.device_count().unwrap_or(0) {
            let Ok(d) = nvml.device_by_index(i) else { continue };
            let hw = format!("nvml/{i}");
            let name = d.name().unwrap_or_else(|_| "GPU NVIDIA".into());
            c.hw(&hw, &name, kind::GPU, "Driver NVIDIA");
            if let Ok(u) = d.utilization_rates() {
                c.add(&hw, "Load", "GPU Core", "%", u.gpu as f64);
                c.add(&hw, "Load", "GPU Memory Controller", "%", u.memory as f64);
            }
            if let Ok(u) = d.encoder_utilization() {
                c.add(&hw, "Load", "GPU Video Encode", "%", u.utilization as f64);
            }
            if let Ok(u) = d.decoder_utilization() {
                c.add(&hw, "Load", "GPU Video Decode", "%", u.utilization as f64);
            }
            if let Ok(m) = d.memory_info() {
                if m.total > 0 {
                    c.add(&hw, "Load", "GPU Memory", "%", m.used as f64 * 100.0 / m.total as f64);
                }
                c.add(&hw, "SmallData", "GPU Memory Used", "MB", m.used as f64 / MB);
                c.add(&hw, "SmallData", "GPU Memory Free", "MB", m.free as f64 / MB);
                c.add(&hw, "SmallData", "GPU Memory Total", "MB", m.total as f64 / MB);
            }
            if let Ok(t) = d.temperature(TemperatureSensor::Gpu) {
                c.add(&hw, "Temperature", "GPU Core", "°C", t as f64);
            }
            if let Ok(p) = d.power_usage() {
                c.add(&hw, "Power", "GPU Package", "W", p as f64 / 1000.0);
            }
            if let Ok(p) = d.enforced_power_limit() {
                c.add(&hw, "Power", "Limite di potenza", "W", p as f64 / 1000.0);
            }
            for (clk, n) in [(Clock::Graphics, "GPU Core"), (Clock::Memory, "GPU Memory"), (Clock::SM, "GPU Shader"), (Clock::Video, "GPU Video")] {
                if let Ok(v) = d.clock_info(clk) {
                    c.add(&hw, "Clock", n, "MHz", v as f64);
                }
            }
            let fans = d.num_fans().unwrap_or(1).max(1);
            for f in 0..fans {
                if let Ok(v) = d.fan_speed(f) {
                    c.add(&hw, "Control", &format!("GPU Fan {}", f + 1), "%", v as f64);
                }
                if let Ok(v) = d.fan_speed_rpm(f) {
                    c.add(&hw, "Fan", &format!("GPU Fan {}", f + 1), "RPM", v as f64);
                }
            }
            if let Ok(v) = d.pcie_throughput(PcieUtilCounter::Receive) {
                c.add(&hw, "Throughput", "GPU PCIe Rx", "B/s", v as f64 * 1024.0);
            }
            if let Ok(v) = d.pcie_throughput(PcieUtilCounter::Send) {
                c.add(&hw, "Throughput", "GPU PCIe Tx", "B/s", v as f64 * 1024.0);
            }
            if let (Ok(g), Ok(w)) = (d.current_pcie_link_gen(), d.current_pcie_link_width()) {
                c.add(&hw, "Factor", "PCIe generazione", "", g as f64);
                c.add(&hw, "Factor", "PCIe linee", "x", w as f64);
            }
        }
    }
}
