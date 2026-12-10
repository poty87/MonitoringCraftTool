//! Registrazione su file CSV, pensata per resistere a un crash del PC.
//!
//! - Ogni riga viene scritta con una sola chiamata di sistema (niente buffer in memoria),
//!   quindi un crash dell'app non perde righe gia' scritte.
//! - Ogni `sync_every` il file viene forzato su disco (fsync): in caso di blackout o
//!   schermata blu si perdono al massimo gli ultimi secondi.
//! - Nel caso peggiore resta troncata solo l'ultima riga: intestazione e righe
//!   precedenti restano leggibili da Excel o da qualsiasi lettore CSV.
//! - Formato italiano: separatore ";" e virgola decimale, UTF-8 con BOM per Excel.

use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct LogColumn {
    pub id: String,
    pub label: String,
}

pub struct Logger {
    file: File,
    path: PathBuf,
    columns: Vec<LogColumn>,
    rows: u64,
    bytes: u64,
    last_sync: Instant,
    sync_every: Duration,
    started: chrono::DateTime<chrono::Local>,
}

#[derive(Serialize, Clone, Debug)]
pub struct LogStatus {
    pub active: bool,
    pub path: Option<String>,
    pub rows: u64,
    pub bytes: u64,
    pub columns: usize,
    pub started: Option<String>,
}

impl Logger {
    /// Crea `dir/<name>.csv`. L'ultima colonna e' testuale ("Note"): l'app ci scrive
    /// i processi che usano piu' CPU, utili per capire cosa girava durante un problema.
    pub fn start(dir: &Path, name: &str, columns: Vec<LogColumn>) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let started = chrono::Local::now();
        let path = dir.join(format!("{name}.csv"));
        let mut file = OpenOptions::new().create_new(true).write(true).open(&path)?;
        let mut header = String::from("\u{FEFF}Data e ora");
        for c in &columns {
            header.push(';');
            header.push_str(&csv_escape(&c.label));
        }
        header.push_str(";Processi principali (CPU %)\r\n");
        file.write_all(header.as_bytes())?;
        file.sync_all()?;
        Ok(Self {
            bytes: header.len() as u64,
            file,
            path,
            columns,
            rows: 0,
            last_sync: Instant::now(),
            sync_every: Duration::from_secs(5),
            started,
        })
    }

    pub fn column_ids(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|c| c.id.as_str())
    }

    /// `lookup` restituisce il valore attuale di un sensore (None = non disponibile).
    /// `note` finisce nell'ultima colonna (testo libero).
    pub fn write_row(&mut self, t_ms: i64, lookup: impl Fn(&str) -> Option<f64>, note: &str) -> std::io::Result<()> {
        let ts = chrono::DateTime::from_timestamp_millis(t_ms)
            .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        let mut line = ts;
        for c in &self.columns {
            line.push(';');
            if let Some(v) = lookup(&c.id) {
                if v.is_finite() {
                    line.push_str(&fmt_num(v).replace('.', ","));
                }
            }
        }
        line.push(';');
        line.push_str(&csv_escape(note));
        line.push_str("\r\n");
        self.file.write_all(line.as_bytes())?; // una sola scrittura per riga
        self.rows += 1;
        self.bytes += line.len() as u64;
        if self.last_sync.elapsed() >= self.sync_every {
            self.file.sync_data()?;
            self.last_sync = Instant::now();
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stop(self) -> std::io::Result<PathBuf> {
        self.file.sync_all()?;
        Ok(self.path)
    }

    pub fn status(&self) -> LogStatus {
        LogStatus {
            active: true,
            path: Some(self.path.to_string_lossy().into_owned()),
            rows: self.rows,
            bytes: self.bytes,
            columns: self.columns.len(),
            started: Some(self.started.format("%d/%m/%Y %H:%M:%S").to_string()),
        }
    }

    pub fn inactive() -> LogStatus {
        LogStatus { active: false, path: None, rows: 0, bytes: 0, columns: 0, started: None }
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = if v.abs() >= 100.0 { format!("{v:.1}") } else { format!("{v:.3}") };
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writes_valid_csv() {
        let dir = std::env::temp_dir().join(format!("mct_test_{}", std::process::id()));
        let cols = vec![
            LogColumn { id: "a".into(), label: "CPU Package [°C]".into() },
            LogColumn { id: "b".into(), label: "Vcore; \"x\" [V]".into() },
        ];
        let mut l = Logger::start(&dir, "MCT_test", cols).unwrap();
        l.write_row(1_700_000_000_000, |id| if id == "a" { Some(52.25) } else { None }, "chrome 12").unwrap();
        l.write_row(1_700_000_001_000, |_| Some(1.248), "a; b").unwrap();
        let p = l.stop().unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<_> = text.trim_start_matches('\u{FEFF}').lines().collect();
        assert_eq!(lines[0], "Data e ora;CPU Package [°C];\"Vcore; \"\"x\"\" [V]\";Processi principali (CPU %)");
        assert!(lines[1].ends_with(";52,25;;chrome 12"));
        assert!(lines[2].ends_with(";1,248;1,248;\"a; b\""));
        std::fs::remove_dir_all(dir).ok();
    }
}
