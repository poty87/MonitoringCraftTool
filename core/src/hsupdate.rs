//! Versioni di Hindsight: quella installata nel suo ambiente Python (`hindsight\.venv`), quella piu'
//! recente su PyPI e il pacchetto da installare per passare dall'una all'altra.

use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Pacchetti che contengono il server: quello completo dipende da quello "slim", quindi vale il primo trovato.
const PACKAGES: [&str; 2] = ["hindsight-api", "hindsight-api-slim"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Installato {
    pub pacchetto: String,
    pub versione: String,
    /// Componenti facoltativi presenti (es. "embedded-db", "local-onnx"): vanno richiesti di nuovo.
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ultima {
    pub versione: String,
    /// Giorno di pubblicazione (AAAA-MM-GG).
    pub data: String,
}

/// "1.10.2" -> [1, 10, 2]; None per le versioni di prova (1.5.0rc1, 1.5.0.dev3...).
fn numeri(v: &str) -> Option<Vec<u64>> {
    let mut n: Vec<u64> = v.split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok()).flatten()).collect::<Option<_>>()?;
    while n.last() == Some(&0) {
        n.pop();
    }
    Some(n)
}

/// Versione definitiva, fatta solo di numeri e punti.
pub fn versione_valida(v: &str) -> bool {
    numeri(v).is_some()
}

pub fn piu_recente(nuova: &str, attuale: &str) -> bool {
    matches!((numeri(nuova), numeri(attuale)), (Some(n), Some(a)) if n > a)
}

/// Dall'elenco di PyPI (/pypi/<pacchetto>/json): la versione definitiva piu' alta, senza quelle ritirate.
pub fn ultima(pypi: &Value) -> Option<Ultima> {
    let rel = pypi.get("releases")?.as_object()?;
    rel.iter()
        .filter_map(|(v, files)| {
            let f = files.as_array()?.iter().find(|f| f.get("yanked").and_then(Value::as_bool) != Some(true))?;
            let data = f.get("upload_time").and_then(Value::as_str).unwrap_or("").chars().take(10).collect();
            Some((numeri(v)?, Ultima { versione: v.clone(), data }))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, u)| u)
}

/// Python dell'ambiente di Hindsight.
pub fn python(venv: &Path) -> PathBuf {
    if cfg!(windows) { venv.join("Scripts").join("python.exe") } else { venv.join("bin").join("python") }
}

fn site_packages(venv: &Path) -> Option<PathBuf> {
    let win = venv.join("Lib").join("site-packages");
    if win.is_dir() {
        return Some(win);
    }
    std::fs::read_dir(venv.join("lib")).ok()?.flatten().map(|e| e.path().join("site-packages")).find(|p| p.is_dir())
}

/// Nome di un pacchetto come lo confronta pip: minuscolo, con "-" al posto di "_" e ".".
fn norm(n: &str) -> String {
    n.trim().to_lowercase().replace(['_', '.'], "-")
}

/// Pacchetti installati: (nome, versione, cartella .dist-info).
fn installati(venv: &Path) -> Vec<(String, String, PathBuf)> {
    let Some(dir) = site_packages(venv).and_then(|s| std::fs::read_dir(s).ok()) else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| {
            let f = e.file_name().to_string_lossy().into_owned();
            let (n, v) = f.strip_suffix(".dist-info")?.rsplit_once('-')?;
            Some((norm(n), v.to_string(), e.path()))
        })
        .collect()
}

/// Versione installata, letta dai file: funziona anche con Hindsight spento.
pub fn installato(venv: &Path) -> Option<Installato> {
    let all = installati(venv);
    let (nome, versione, dir) = PACKAGES.iter().find_map(|p| all.iter().find(|(n, _, _)| n == p))?;
    let meta = std::fs::read_to_string(dir.join("METADATA")).unwrap_or_default();
    let nomi = all.iter().map(|(n, _, _)| n.clone()).collect();
    Some(Installato { pacchetto: nome.clone(), versione: versione.clone(), extra: extra_presenti(&meta, &nomi) })
}

/// Componenti facoltativi di cui sono installati tutti i pacchetti (chi ha installato Hindsight li ha chiesti
/// a mano: senza richiederli la versione nuova potrebbe non trovare le librerie che le servono).
fn extra_presenti(metadata: &str, nomi: &BTreeSet<String>) -> Vec<String> {
    let campo = |k: &str| metadata.lines().take_while(|l| !l.is_empty()).filter_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string())).collect::<Vec<_>>();
    let req = campo("Requires-Dist:");
    campo("Provides-Extra:")
        .into_iter()
        .filter(|x| x != "test")
        .filter(|x| {
            let mut suoi = req
                .iter()
                // Quelli per altri sistemi (es. mlx sui Mac) qui non ci sono mai.
                .filter(|r| !r.contains("sys_platform") && !r.contains("platform_machine"))
                .filter(|r| r.contains(&format!("extra == '{x}'")) || r.contains(&format!("extra == \"{x}\"")))
                .map(|r| norm(&r.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect::<String>()))
                .peekable();
            suoi.peek().is_some() && suoi.all(|p| nomi.contains(&p))
        })
        .collect()
}

impl Installato {
    /// Cosa chiedere a uv o pip, es. "hindsight-api-slim[embedded-db,local-onnx]==1.5.0".
    pub fn richiesta(&self, versione: &str) -> String {
        let extra = if self.extra.is_empty() { String::new() } else { format!("[{}]", self.extra.join(",")) };
        format!("{}{extra}=={versione}", self.pacchetto)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn confronto_versioni() {
        assert!(piu_recente("1.10.0", "1.9.3"));
        assert!(piu_recente("1.4.1", "1.4"));
        assert!(!piu_recente("1.4.0", "1.4"));
        assert!(!piu_recente("1.4.1", "1.4.1"));
        assert!(!piu_recente("1.3.9", "1.4.1"));
        assert!(!versione_valida("1.5.0rc1") && !versione_valida("") && !versione_valida("1.5 --x"));
    }

    #[test]
    fn ultima_su_pypi() {
        let f = |y: bool| json!([{ "yanked": y, "upload_time": "2026-12-22T13:39:18" }]);
        let v = json!({ "releases": { "1.9.0": f(false), "1.10.0": f(false), "1.11.0": f(true), "2.0.0rc1": f(false), "1.12.0": [] } });
        assert_eq!(ultima(&v), Some(Ultima { versione: "1.10.0".into(), data: "2026-12-22".into() }));
        assert_eq!(ultima(&json!({})), None);
    }

    #[test]
    fn installazione_letta_dai_file() {
        let venv = std::env::temp_dir().join(format!("mct_hs_{}", std::process::id()));
        let sp = venv.join("Lib").join("site-packages");
        for d in ["hindsight_api_slim-1.4.1", "pg0_embedded-0.18.1", "onnxruntime-1.32.0", "tokenizers-0.23.3"] {
            std::fs::create_dir_all(sp.join(format!("{d}.dist-info"))).unwrap();
        }
        let meta = "Name: hindsight-api-slim\nRequires-Dist: fastapi>=0.1\nProvides-Extra: embedded-db\nRequires-Dist: pg0-embedded>=0.18.1; extra == 'embedded-db'\n\
            Provides-Extra: local-ml\nRequires-Dist: mlx>=0.31; (sys_platform == 'darwin') and extra == 'local-ml'\nRequires-Dist: tokenizers<1; extra == 'local-ml'\nRequires-Dist: torch>=2; extra == 'local-ml'\n\
            Provides-Extra: local-onnx\nRequires-Dist: onnxruntime>=1.17.0; extra == 'local-onnx'\nRequires-Dist: tokenizers<0.24.0,>=0.23.1; extra == 'local-onnx'\n\nProvides-Extra: finto\n";
        std::fs::write(sp.join("hindsight_api_slim-1.4.1.dist-info").join("METADATA"), meta).unwrap();
        let i = installato(&venv).unwrap();
        assert_eq!((i.versione.as_str(), i.richiesta("1.5.0").as_str()), ("1.4.1", "hindsight-api-slim[embedded-db,local-onnx]==1.5.0"));
        std::fs::remove_dir_all(&venv).ok();
        assert_eq!(installato(&venv), None);
    }
}
