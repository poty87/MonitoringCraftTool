//! Gestione di LibreHardwareMonitor dall'app: stato, installazione (con UAC) e avvio.
//! Il lavoro vero lo fa scripts/setup-lhm.ps1, lo stesso usato dall'installer.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;


#[derive(Serialize)]
pub struct LhmInfo {
    pub supported: bool,
    pub installed: bool,
    pub folder: String,
    pub log_tail: Vec<String>,
}

fn root() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("MonitoringCraftTool")
}

fn find_exe(dir: &Path, depth: u32) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("LibreHardwareMonitor.exe")) {
            return Some(p);
        }
        if p.is_dir() && depth > 0 {
            if let Some(x) = find_exe(&p, depth - 1) {
                return Some(x);
            }
        }
    }
    None
}

pub fn info() -> LhmInfo {
    let dir = root().join("LibreHardwareMonitor");
    let log = std::fs::read_to_string(root().join("setup-lhm.log")).unwrap_or_default();
    let lines: Vec<String> = log.lines().map(String::from).collect();
    LhmInfo {
        supported: cfg!(target_os = "windows"),
        installed: find_exe(&dir, 2).is_some(),
        folder: dir.to_string_lossy().into_owned(),
        log_tail: lines[lines.len().saturating_sub(12)..].to_vec(),
    }
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

pub const TASK: &str = "MonitoringCraftTool LibreHardwareMonitor";

/// Avvia LHM: prima con l'attivita' pianificata (privilegi senza UAC), se non va con lo
/// script senza privilegi (modalita' Start), che come ultima risorsa chiede l'UAC.
pub fn start(script: &Path) -> Result<(), String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    if hidden(Command::new("schtasks.exe").args(["/Run", "/TN", TASK])).output().is_ok_and(|o| o.status.success()) {
        return Ok(());
    }
    hidden(Command::new("powershell.exe").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).args(["-Mode", "Start"]))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Esegue l'installazione con privilegi di amministratore (compare la richiesta UAC).
pub fn install(script: &Path) -> Result<(), String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    let inner = format!(
        "-NoProfile -ExecutionPolicy Bypass -File \"{}\" -Mode Install -Force",
        script.to_string_lossy()
    );
    let ps = format!(
        "Start-Process -FilePath powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '{}'",
        inner.replace('\'', "''")
    );
    hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", &ps]))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Chiude LHM (modalita' Stop dello script) e aspetta al massimo qualche secondo:
/// si usa quando l'app esce, cosi' LHM non resta acceso da solo.
pub fn stop(script: &Path) {
    if !cfg!(target_os = "windows") {
        return;
    }
    let child = hidden(Command::new("powershell.exe").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).args(["-Mode", "Stop"]))
        .spawn();
    if let Ok(mut c) = child {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(8) {
            if let Ok(Some(_)) = c.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
