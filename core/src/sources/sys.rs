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

    /// Nome di un processo.
    pub fn process_name(&self, pid: u32) -> Option<String> {
        Some(self.sys.as_ref()?.process(sysinfo::Pid::from_u32(pid))?.name().to_string_lossy().into_owned())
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

/// Server di Strata (motore di inferenza, anche quello che Unsloth Studio installa e avvia da se').
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrataServer {
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub key: Option<String>,
    /// Lanciato da Unsloth Studio (configurazione in .unsloth\studio\engines\strata\run). Il programma
    /// da solo non basta: lo Strata installato da Studio si puo' avviare anche fuori da Studio.
    pub studio: bool,
}

impl SysSource {
    /// Server HTTP di Strata in esecuzione (il processo python `serve.server --engine strata`).
    pub fn strata_servers(&self) -> Vec<StrataServer> {
        let Some(s) = self.sys.as_ref() else { return vec![] };
        let mut out: Vec<StrataServer> = Vec::new();
        for (pid, p) in s.processes() {
            let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            if let Some(srv) = strata_server_from_args(pid.as_u32(), &args) {
                out.push(srv);
            }
        }
        out.sort_by_key(|x| x.port);
        out.dedup_by_key(|x| x.port);
        out
    }

    /// Processi del motore di Strata (strata.exe, strata-vision.exe): pid.
    pub fn strata_engine_pids(&self) -> Vec<u32> {
        let Some(s) = self.sys.as_ref() else { return vec![] };
        s.processes()
            .iter()
            .filter(|(_, p)| is_strata_engine_name(&p.name().to_string_lossy()))
            .map(|(pid, _)| pid.as_u32())
            .collect()
    }
}

/// strata.exe / strata-vision.exe (il motore vero e proprio, figlio del server python).
pub fn is_strata_engine_name(name: &str) -> bool {
    let n = name.to_lowercase();
    let n = n.trim_end_matches(".exe");
    n == "strata" || n.starts_with("strata-")
}

/// Riconosce il server di Strata dalla riga di comando: `python -m serve.server --engine strata ...`
/// (o `serve\server.py`), e ne ricava porta e chiave API.
pub fn strata_server_from_args(pid: u32, args: &[String]) -> Option<StrataServer> {
    let low: Vec<String> = args.iter().map(|a| a.to_lowercase().replace('\\', "/")).collect();
    let is_server = low.iter().any(|a| a == "serve.server" || a.ends_with("serve/server.py"));
    let engine = low.iter().position(|a| a == "--engine").and_then(|i| low.get(i + 1)).is_some_and(|e| e == "strata")
        || low.iter().any(|a| a == "--engine=strata");
    if !is_server || !engine {
        return None;
    }
    let (host, port) = parse_server_args(args);
    Some(StrataServer {
        pid,
        host,
        port,
        key: strata_api_key(args),
        studio: low.iter().any(|a| a.contains("/.unsloth/studio/engines/strata/run/")),
    })
}

/// Chiave API di un server di Strata: la scrive `strata launch` nelle scelte del lancio
/// (`<nome>.choices.json`, campo "key") accanto alla configurazione passata con --config;
/// in alternativa "api_key" nella configurazione stessa o la variabile STRATA_API_KEY.
pub fn strata_api_key(args: &[String]) -> Option<String> {
    let read = |p: &std::path::Path, field: &str| -> Option<String> {
        let t = std::fs::read_to_string(p).ok()?;
        let v: serde_json::Value = serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()?;
        v.get(field).and_then(|k| k.as_str()).map(str::trim).filter(|k| !k.is_empty()).map(String::from)
    };
    let config = args
        .iter()
        .enumerate()
        .find_map(|(i, a)| match a.split_once('=') {
            Some(("--config", v)) => Some(v.to_string()),
            _ if a == "--config" => args.get(i + 1).cloned(),
            _ => None,
        })
        .map(|c| std::path::PathBuf::from(c.trim_matches('"')));
    if let Some(cfg) = config {
        if let Some(stem) = cfg.file_stem().and_then(|s| s.to_str()) {
            if let Some(k) = read(&cfg.with_file_name(format!("{stem}.choices.json")), "key") {
                return Some(k);
            }
        }
        if let Some(k) = read(&cfg, "api_key") {
            return Some(k);
        }
    }
    std::env::var("STRATA_API_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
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

    #[test]
    fn strata_server() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let dir = std::env::temp_dir().join(format!("mct_strata_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("ud-iq4_xs-128k.json");
        std::fs::write(&cfg, "{}").unwrap();
        std::fs::write(dir.join("ud-iq4_xs-128k.choices.json"), r#"{"port": 56360, "key": "abc123"}"#).unwrap();
        let args = a(&[
            r"C:\Users\x\.unsloth\studio\engines\strata\env-1\share\strata\terminal\current\python\python.exe",
            "-m", "serve.server", "--engine", "strata", "--config", cfg.to_str().unwrap(), "--host", "127.0.0.1", "--port", "56360",
        ]);
        let s = super::strata_server_from_args(7, &args).unwrap();
        assert_eq!((s.port, s.key.as_deref(), s.studio), (56360, Some("abc123"), false));
        // Lanciato da Studio: la configurazione sta nella cartella run.
        let run = a(&[
            "python.exe", "-m", "serve.server", "--engine", "strata", "--config",
            r"C:\Users\x\.unsloth\studio\engines\strata\run\start-1\Strata\launch\m.json", "--port", "56361",
        ]);
        assert!(super::strata_server_from_args(7, &run).unwrap().studio);
        // Installato da Studio ma avviato a parte (run-<modello>.bat, local_llm.py).
        let ext = a(&[
            "python.exe", r"C:\Users\x\.unsloth\studio\engines\strata\env-1\components\control\0.1.96\serve\server.py", "--engine", "strata",
            "--config", r"C:\Users\x\.unsloth\studio\engines\strata\env-1\install\strata-m.json", "--port", "8080",
        ]);
        assert!(!super::strata_server_from_args(7, &ext).unwrap().studio);
        assert!(super::strata_server_from_args(7, &a(&["python.exe", "-m", "serve.server", "--engine", "vllm"])).is_none());
        assert!(super::strata_server_from_args(7, &a(&["llama-server", "--port", "8080"])).is_none());
        let bat = a(&["python.exe", r"D:\s\serve\server.py", "--engine", "strata", "--port", "8080"]);
        assert_eq!(super::strata_server_from_args(1, &bat).map(|s| (s.port, s.studio)), Some((8080, false)));
        assert!(super::is_strata_engine_name("strata.exe") && super::is_strata_engine_name("strata-vision.exe"));
        assert!(!super::is_strata_engine_name("stratagem.exe"));
        std::fs::remove_dir_all(dir).ok();
    }
}
