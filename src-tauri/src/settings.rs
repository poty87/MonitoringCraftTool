//! Salvataggio delle impostazioni dell'interfaccia (dashboard, registrazione, tema...)
//! su file, con copie di backup automatiche, esportazione e ripristino.
//!
//! - settings.json nella cartella dati dell'app, scritto in modo atomico (file temporaneo + rinomina)
//! - prima di sovrascriverlo, se e' cambiato e l'ultimo backup ha piu' di 10 minuti,
//!   ne viene salvata una copia in backups/ (ne restano le 5 piu' recenti)
//! - ogni 10 minuti si salva una copia anche se sono cambiati solo gli altri file (luci, ventole...)

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const KEEP: usize = 5;
pub const BACKUP_EVERY: Duration = Duration::from_secs(600);

#[derive(Serialize)]
pub struct BackupInfo {
    pub name: String,
    pub date: String,
    pub pins: usize,
    pub bytes: u64,
}

pub struct Settings {
    pub dir: PathBuf,
    pub export_dir: PathBuf,
    /// Altri file di configurazione salvati dentro ogni backup ed esportazione, sotto la
    /// chiave "mct-files" (profili GPU, ventole, modalita' e IA locale).
    pub extra: Vec<(&'static str, PathBuf)>,
}

const FILES_KEY: &str = "mct-files";

impl Settings {
    fn file(&self) -> PathBuf {
        self.dir.join("settings.json")
    }
    fn backups(&self) -> PathBuf {
        self.dir.join("backups")
    }

    pub fn load(&self) -> Option<String> {
        let s = std::fs::read_to_string(self.file()).ok()?;
        serde_json::from_str::<serde_json::Value>(&s).ok()?;
        Some(s)
    }

    pub fn save(&self, json: &str) -> Result<(), String> {
        serde_json::from_str::<serde_json::Value>(json).map_err(|e| format!("Impostazioni non valide: {e}"))?;
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let current = std::fs::read_to_string(self.file()).ok();
        if current.as_deref() == Some(json) {
            return Ok(());
        }
        if let Some(old) = current {
            if self.last_backup_age().map_or(true, |a| a >= BACKUP_EVERY) {
                self.write_backup(&old)?;
            }
        }
        atomic_write(&self.file(), json)
    }

    fn last_backup_age(&self) -> Option<Duration> {
        let newest = self.list_paths().into_iter().next()?;
        let m = std::fs::metadata(newest).ok()?.modified().ok()?;
        SystemTime::now().duration_since(m).ok()
    }

    fn write_backup(&self, json: &str) -> Result<(), String> {
        let dir = self.backups();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = format!("dashboard_{}.json", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
        atomic_write(&dir.join(name), &self.bundle(json))?;
        for old in self.list_paths().into_iter().skip(KEEP) {
            let _ = std::fs::remove_file(old);
        }
        Ok(())
    }

    /// Backup dal piu' recente al piu' vecchio.
    fn list_paths(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(self.backups())
            .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect())
            .unwrap_or_default();
        v.sort();
        v.reverse();
        v
    }

    pub fn list(&self) -> Vec<BackupInfo> {
        self.list_paths()
            .into_iter()
            .filter_map(|p| {
                let text = std::fs::read_to_string(&p).ok()?;
                let v: serde_json::Value = serde_json::from_str(&text).ok()?;
                let name = p.file_name()?.to_string_lossy().into_owned();
                let date = p.metadata().ok()?.modified().ok().map(|m| {
                    chrono::DateTime::<chrono::Local>::from(m).format("%d/%m/%Y %H:%M").to_string()
                })?;
                Some(BackupInfo { pins: pins_count(&v), bytes: text.len() as u64, name, date })
            })
            .collect()
    }

    pub fn read_backup(&self, name: &str) -> Result<String, String> {
        if name.contains(['/', '\\']) || name.contains("..") {
            return Err("Nome non valido".into());
        }
        std::fs::read_to_string(self.backups().join(name)).map_err(|e| e.to_string())
    }

    /// Salva subito una copia (prima di un ripristino o su richiesta).
    pub fn backup_now(&self) -> Result<(), String> {
        match std::fs::read_to_string(self.file()) {
            Ok(s) => self.write_backup(&s),
            Err(_) => Ok(()),
        }
    }

    /// Copia periodica: solo se qualcosa e' diverso dall'ultimo backup.
    pub fn backup_if_changed(&self) -> Result<(), String> {
        let Ok(current) = std::fs::read_to_string(self.file()) else { return Ok(()) };
        let newest = self.list_paths().into_iter().next().and_then(|p| std::fs::read_to_string(p).ok());
        if newest == Some(self.bundle(&current)) {
            return Ok(());
        }
        self.write_backup(&current)
    }

    pub fn export(&self, json: &str) -> Result<String, String> {
        std::fs::create_dir_all(&self.export_dir).map_err(|e| e.to_string())?;
        let p = self.export_dir.join(format!("MonitoringCraftTool_dashboard_{}.json", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
        atomic_write(&p, &self.bundle(json))?;
        Ok(p.to_string_lossy().into_owned())
    }

    /// Aggiunge alle impostazioni dell'interfaccia il contenuto degli altri file di configurazione.
    fn bundle(&self, json: &str) -> String {
        let Ok(serde_json::Value::Object(mut ui)) = serde_json::from_str::<serde_json::Value>(json) else {
            return json.to_string();
        };
        let mut files = serde_json::Map::new();
        for (name, path) in &self.extra {
            if let Some(v) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
                files.insert((*name).to_string(), v);
            }
        }
        if files.is_empty() {
            return json.to_string();
        }
        ui.insert(FILES_KEY.into(), serde_json::Value::Object(files));
        serde_json::to_string(&ui).unwrap_or_else(|_| json.to_string())
    }

    /// Ripristina gli altri file di configurazione contenuti in un backup. Restituisce
    /// i nomi dei file ripristinati (nessuno per i backup creati prima della 0.10.3).
    pub fn restore_files(&self, json: &str) -> Result<Vec<String>, String> {
        let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("Backup non valido: {e}"))?;
        let Some(files) = v.get(FILES_KEY).and_then(|f| f.as_object()) else {
            return Ok(vec![]);
        };
        let mut done = vec![];
        for (name, path) in &self.extra {
            let Some(content) = files.get(*name) else { continue };
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            atomic_write(path, &serde_json::to_string_pretty(content).unwrap_or_default())?;
            done.push((*name).to_string());
        }
        Ok(done)
    }
}

fn pins_count(v: &serde_json::Value) -> usize {
    v.get("mct-pins").and_then(|p| p.as_array()).map_or(0, |a| a.len())
}

/// Scrive in un file temporaneo e poi lo rinomina: il file non resta mai a meta'.
pub fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let tmp = path.with_extension("json.tmp");
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_backup_restore() {
        let dir = std::env::temp_dir().join(format!("mct_settings_{}", std::process::id()));
        let s = Settings { dir: dir.clone(), export_dir: dir.join("export"), extra: vec![] };
        s.save(r#"{"mct-pins":[{"id":"a"}]}"#).unwrap();
        s.save(r#"{"mct-pins":[{"id":"a"},{"id":"b"}]}"#).unwrap(); // crea il primo backup
        s.save(r#"{"mct-pins":[]}"#).unwrap(); // backup recente: non ne crea un altro
        let l = s.list();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].pins, 1);
        assert_eq!(s.read_backup(&l[0].name).unwrap(), r#"{"mct-pins":[{"id":"a"}]}"#);
        assert!(s.save("non json").is_err());
        assert!(s.read_backup("../x").is_err());
        assert_eq!(s.load().unwrap(), r#"{"mct-pins":[]}"#);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn backup_includes_other_files() {
        let dir = std::env::temp_dir().join(format!("mct_settings_files_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gpu = dir.join("gpu-profili.json");
        std::fs::write(&gpu, r#"{"attivo":"P1","profili":[]}"#).unwrap();
        let s = Settings { dir: dir.clone(), export_dir: dir.join("export"), extra: vec![("gpu-profili.json", gpu.clone()), ("ventole.json", dir.join("ventole.json"))] };
        s.save(r#"{"mct-pins":[]}"#).unwrap();
        s.backup_now().unwrap();
        let b = s.read_backup(&s.list()[0].name).unwrap();
        assert!(b.contains(r#""mct-files":{"gpu-profili.json":{"#));
        // Cambia solo un altro file: la copia periodica se ne accorge, e poi non si ripete.
        std::fs::remove_file(dir.join("backups").join(&s.list()[0].name)).unwrap();
        s.backup_if_changed().unwrap();
        let first = s.list_paths()[0].clone();
        let old = first.with_file_name("dashboard_2000-01-01_00-00-00.json");
        std::fs::rename(&first, &old).unwrap();
        s.backup_if_changed().unwrap();
        assert_eq!(s.list().len(), 1);
        std::fs::write(&gpu, r#"{"attivo":"P2"}"#).unwrap();
        s.backup_if_changed().unwrap();
        assert_eq!(s.list().len(), 2);
        assert!(s.read_backup(&s.list()[0].name).unwrap().contains("P2"));
        std::fs::write(&gpu, "{}").unwrap();
        assert_eq!(s.restore_files(&b).unwrap(), vec!["gpu-profili.json".to_string()]);
        let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&gpu).unwrap()).unwrap();
        assert_eq!(back["attivo"], "P1");
        assert!(s.restore_files(r#"{"mct-pins":[]}"#).unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
