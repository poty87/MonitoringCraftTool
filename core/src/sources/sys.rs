//! Dati letti da Windows tramite `sysinfo`: carico CPU, RAM, volumi, rete, processi.

use crate::{kind, Collect, ProcStats, SystemInfo};
use std::time::Instant;
use sysinfo::{Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

pub struct SysSource {
    sys: Option<System>,
    disks: Option<Disks>,
    nets: Option<Networks>,
    last: Instant,
}

impl Default for SysSource {
    fn default() -> Self {
        Self::new()
    }
}

impl SysSource {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            s.refresh_cpu_all();
            s.refresh_memory();
        }
        Self {
            sys,
            disks: Disks::new_with_refreshed_list().ok(),
            nets: Networks::new_with_refreshed_list().ok(),
            last: Instant::now(),
        }
    }

    pub fn system_info(&self) -> SystemInfo {
        let (cpu_model, logical, ram) = match &self.sys {
            Some(s) => (
                s.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
                s.cpus().len(),
                s.total_memory(),
            ),
            None => (String::new(), 0, 0),
        };
        SystemInfo {
            hostname: System::host_name().unwrap_or_default(),
            os: System::long_os_version().unwrap_or_default(),
            cpu_model,
            cores_physical: System::physical_core_count().ok(),
            cores_logical: logical,
            ram_total: ram,
        }
    }

    pub fn collect(&mut self, c: &mut Collect, cpu: bool, mem: bool, net: bool) {
        let dt = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();

        if let Some(s) = self.sys.as_mut() {
            if cpu {
                s.refresh_cpu_all();
                let name = s.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_else(|| "Processore".into());
                let hw = "sys/cpu";
                c.hw(hw, &name, kind::CPU, "Windows");
                c.add(hw, "Load", "CPU Total", "%", s.global_cpu_usage() as f64);
                for (i, core) in s.cpus().iter().enumerate() {
                    c.add(hw, "Load", &format!("CPU Thread #{}", i + 1), "%", core.usage() as f64);
                }
                let f = s.cpus().iter().map(|c| c.frequency()).max().unwrap_or(0);
                if f > 0 {
                    c.add(hw, "Clock", "CPU", "MHz", f as f64);
                }
            }
            if mem {
                s.refresh_memory();
                let hw = "sys/ram";
                c.hw(hw, "Memoria di sistema", kind::MEMORY, "Windows");
                let total = s.total_memory() as f64;
                let used = s.used_memory() as f64;
                if total > 0.0 {
                    c.add(hw, "Load", "Memoria", "%", used * 100.0 / total);
                }
                c.add(hw, "Data", "Memoria usata", "GB", used / GB);
                c.add(hw, "Data", "Memoria disponibile", "GB", s.available_memory() as f64 / GB);
                c.add(hw, "Data", "File di paging usato", "GB", s.used_swap() as f64 / GB);
            }
        }

        // Volumi (partizioni): spazio e velocita'. LHM mostra i dischi fisici, non le lettere.
        if let Some(d) = self.disks.as_mut() {
            d.refresh(true);
            let hw = "sys/volumes";
            let mut any = false;
            for disk in d.iter().filter(|d| d.total_space() > 0) {
                if !any {
                    c.hw(hw, "Volumi (unita' C:, D:, ...)", kind::STORAGE, "Windows");
                    any = true;
                }
                let m = disk.mount_point().to_string_lossy().into_owned();
                let total = disk.total_space() as f64;
                let free = disk.available_space() as f64;
                let io = disk.usage();
                c.add(hw, "Load", &format!("{m} spazio usato"), "%", (total - free) * 100.0 / total);
                c.add(hw, "Data", &format!("{m} spazio libero"), "GB", free / GB);
                c.add(hw, "Throughput", &format!("{m} lettura"), "B/s", io.read_bytes as f64 / dt);
                c.add(hw, "Throughput", &format!("{m} scrittura"), "B/s", io.written_bytes as f64 / dt);
            }
        }

        if net {
            if let Some(n) = self.nets.as_mut() {
                n.refresh(true);
                let mut list: Vec<_> = n
                    .iter()
                    .filter(|(name, d)| {
                        let l = name.to_string_lossy().to_lowercase();
                        !l.contains("loopback") && !l.starts_with("lo") && (d.total_received() + d.total_transmitted()) > 0
                    })
                    .collect();
                list.sort_by_key(|(_, d)| std::cmp::Reverse(d.total_received() + d.total_transmitted()));
                for (name, d) in list.into_iter().take(6) {
                    let name = name.to_string_lossy().into_owned();
                    let hw = format!("sys/net/{}", crate::slug(&name));
                    c.hw(&hw, &name, kind::NETWORK, "Windows");
                    c.add(&hw, "Throughput", "Download", "B/s", d.received() as f64 / dt);
                    c.add(&hw, "Throughput", "Upload", "B/s", d.transmitted() as f64 / dt);
                    c.add(&hw, "Data", "Dati ricevuti", "GB", d.total_received() as f64 / GB);
                    c.add(&hw, "Data", "Dati inviati", "GB", d.total_transmitted() as f64 / GB);
                }
            }
        }
    }

    /// Aggiorna l'elenco processi (operazione costosa: chiamata ogni 2 s).
    pub fn refresh_processes(&mut self) -> Vec<ProcStats> {
        let Some(s) = self.sys.as_mut() else { return vec![] };
        // la riga di comando serve a trovare la porta dei server llama.cpp
        s.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );
        let ncpu = s.cpus().len().max(1) as f32;
        let mut v: Vec<ProcStats> = s
            .processes()
            .iter()
            .filter(|(pid, _)| pid.as_u32() != 0)
            .map(|(pid, p)| ProcStats {
                pid: pid.as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                cpu: p.cpu_usage() / ncpu,
                mem: p.memory(),
            })
            .collect();
        v.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal).then(b.mem.cmp(&a.mem)));
        v.truncate(12);
        v
    }

    /// Somma CPU e RAM dei processi il cui nome contiene uno dei pattern.
    pub fn processes_matching(&self, patterns: &[&str]) -> (f32, u64, Vec<String>) {
        let Some(s) = self.sys.as_ref() else { return (0.0, 0, vec![]) };
        let ncpu = s.cpus().len().max(1) as f32;
        let (mut cpu, mut mem, mut names) = (0.0, 0, Vec::new());
        for p in s.processes().values() {
            let n = p.name().to_string_lossy().to_lowercase();
            if patterns.iter().any(|pat| n.contains(pat)) {
                cpu += p.cpu_usage() / ncpu;
                mem += p.memory();
                let n = p.name().to_string_lossy().into_owned();
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        (cpu, mem, names)
    }

    /// CPU (% del totale) e RAM di un processo.
    pub fn process_stats(&self, pid: u32) -> (f32, u64) {
        let Some(s) = self.sys.as_ref() else { return (0.0, 0) };
        let ncpu = s.cpus().len().max(1) as f32;
        s.process(sysinfo::Pid::from_u32(pid)).map(|p| (p.cpu_usage() / ncpu, p.memory())).unwrap_or((0.0, 0))
    }

    /// Server llama.cpp in esecuzione: (pid, nome processo, host, porta) letti dalla riga di comando.
    /// llama-server in esecuzione: (pid, nome, host, porta, chiave API se il server ne richiede una).
    pub fn llama_servers(&self) -> Vec<(u32, String, String, u16, Option<String>)> {
        let Some(s) = self.sys.as_ref() else { return vec![] };
        let mut out = Vec::new();
        for (pid, p) in s.processes() {
            let name = p.name().to_string_lossy().to_lowercase();
            if !(name.contains("llama-server") || name.contains("llama_server")) {
                continue;
            }
            let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            let (host, port) = parse_server_args(&args);
            let key = server_api_key(&args);
            out.push((pid.as_u32(), p.name().to_string_lossy().into_owned(), host, port, key));
        }
        out.sort_by_key(|x| x.3);
        out.dedup_by_key(|x| x.3);
        out
    }
}

/// Estrae --host e --port dagli argomenti di llama-server (predefiniti 127.0.0.1:8080).
pub fn parse_server_args(args: &[String]) -> (String, u16) {
    let mut host = "127.0.0.1".to_string();
    let mut port = 8080u16;
    for (i, a) in args.iter().enumerate() {
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (a.as_str(), None),
        };
        let val = || inline.clone().or_else(|| args.get(i + 1).cloned());
        match key {
            "--port" => {
                if let Some(p) = val().and_then(|v| v.parse().ok()) {
                    port = p;
                }
            }
            "--host" => {
                if let Some(h) = val() {
                    host = if h == "0.0.0.0" || h == "::" { "127.0.0.1".into() } else { h };
                }
            }
            _ => {}
        }
    }
    (host, port)
}

/// Chiave API di llama-server: `--api-key K` (anche lista separata da virgole) oppure
/// `--api-key-file F` (una chiave per riga). Unsloth Studio, per esempio, usa un file.
pub fn server_api_key(args: &[String]) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (a.as_str(), None),
        };
        let val = || inline.clone().or_else(|| args.get(i + 1).cloned());
        match key {
            "--api-key" => {
                if let Some(k) = val().and_then(|v| v.split(',').map(str::trim).find(|k| !k.is_empty()).map(String::from)) {
                    return Some(k);
                }
            }
            "--api-key-file" => {
                if let Some(text) = val().and_then(|f| std::fs::read_to_string(f.trim_matches('"')).ok()) {
                    if let Some(k) = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')) {
                        return Some(k.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn server_args() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(super::parse_server_args(&a(&["llama-server", "-m", "x.gguf", "--port", "8001"])), ("127.0.0.1".into(), 8001));
        assert_eq!(super::parse_server_args(&a(&["llama-server", "--host=0.0.0.0", "--port=9000"])), ("127.0.0.1".into(), 9000));
        assert_eq!(super::parse_server_args(&a(&["llama-server"])), ("127.0.0.1".into(), 8080));
        assert_eq!(super::server_api_key(&a(&["llama-server", "--api-key", "k1,k2"])), Some("k1".into()));
        let f = std::env::temp_dir().join(format!("mct_key_{}", std::process::id()));
        std::fs::write(&f, "\nsegreta\n").unwrap();
        assert_eq!(super::server_api_key(&a(&["llama-server", "--port", "64660", "--api-key-file", f.to_str().unwrap()])), Some("segreta".into()));
        std::fs::remove_file(f).ok();
        assert_eq!(super::server_api_key(&a(&["llama-server"])), None);
    }
}
