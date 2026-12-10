//! Dati letti da Windows tramite `sysinfo`: carico CPU, RAM, volumi, rete, processi.

use crate::{kind, Collect, ProcStats, SystemInfo};
use std::time::Instant;
use sysinfo::{Disks, Networks, ProcessesToUpdate, System};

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
        s.refresh_processes(ProcessesToUpdate::All, true);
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
}
