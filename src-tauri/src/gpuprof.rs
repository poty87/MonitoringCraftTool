//! Profili della GPU (curva tensione/frequenza + limite di potenza) al posto di MSI Afterburner.
//!
//! - I profili si importano dai file di Afterburner e restano nell'app (%APPDATA%\MonitoringCraftTool\gpu-profili.json).
//! - Scrivere la curva richiede l'amministratore: l'app scrive la richiesta in
//!   %ProgramData%\MonitoringCraftTool\profili\gpu-profilo.json e avvia l'attivita' pianificata
//!   "MonitoringCraftTool - GpuProfilo", che esegue questo stesso programma con `--gpu-apply`.
//! - Dopo la scrittura la curva viene riletta; se non coincide torna quella di fabbrica.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const TASK: &str = "MonitoringCraftTool - GpuProfilo";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct GpuProfile {
    pub nome: String,
    /// (tensione mV, scostamento MHz) per punto, come in Afterburner.
    pub punti: Vec<(f32, f32)>,
    /// Limite di potenza in % del valore di fabbrica.
    pub power_limit: Option<u32>,
    /// Scostamento delle memorie (MHz, come in Afterburner).
    pub mem_offset: Option<i32>,
    pub max_mhz: f32,
    pub max_mv: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct GpuProfiles {
    /// Ultimo profilo applicato ("" = curva di fabbrica): si riapplica all'avvio.
    pub attivo: String,
    pub profili: Vec<GpuProfile>,
}

pub fn config_file() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("MonitoringCraftTool").join("gpu-profili.json")
}

fn shared_dir() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("MonitoringCraftTool").join("profili")
}

pub fn load() -> GpuProfiles {
    std::fs::read_to_string(config_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(c: &GpuProfiles) -> Result<(), String> {
    let f = config_file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&f, serde_json::to_string_pretty(c).unwrap_or_default()).map_err(|e| e.to_string())
}

/// Curva di fabbrica (uV, kHz) letta con tutti gli scostamenti a zero: serve all'editor, perche'
/// con un profilo attivo il driver riporta la curva "effettiva" (appiattita) e non quella di base.
fn factory_file() -> PathBuf {
    shared_dir().join("curva-fabbrica.json")
}

pub fn factory_curve() -> Option<Vec<(u32, u32)>> {
    std::fs::read_to_string(factory_file()).ok().and_then(|t| serde_json::from_str(&t).ok())
}

pub fn save_factory_curve(c: &mct_core::nvapi::VfCurve) {
    if c.points.is_empty() || c.points.iter().any(|p| p.delta_raw != 0) {
        return;
    }
    let v: Vec<(u32, u32)> = c.points.iter().map(|p| (p.uv, p.khz)).collect();
    let _ = std::fs::create_dir_all(shared_dir());
    let _ = std::fs::write(factory_file(), serde_json::to_string(&v).unwrap_or_default());
}

/// Limite di sicurezza per le memorie (Afterburner arriva a +1500 MHz sulle schede recenti).
const MEM_MAX_KHZ: i32 = 1_500_000;

/// Salva un profilo creato o modificato nell'app; `vecchio` = nome prima della modifica.
pub fn save_profile(p: GpuProfile, vecchio: Option<String>) -> Result<GpuProfiles, String> {
    let nome = p.nome.trim().to_string();
    if nome.is_empty() {
        return Err("Dai un nome al profilo.".into());
    }
    if p.punti.is_empty() || p.punti.len() > 255 {
        return Err("La curva del profilo e' vuota o ha troppi punti.".into());
    }
    if let Some(bad) = p.punti.iter().find(|(mv, off)| !(400.0..=1300.0).contains(mv) || !(-1000.0..=600.0).contains(off)) {
        return Err(format!("Punto fuori dai limiti: {} mV, {:+} MHz", bad.0, bad.1));
    }
    if let Some(pl) = p.power_limit {
        if !(40..=115).contains(&pl) {
            return Err(format!("Limite di potenza fuori scala: {pl}% (da 40 a 115)."));
        }
    }
    if let Some(m) = p.mem_offset {
        if !(-1000..=MEM_MAX_KHZ / 1000).contains(&m) {
            return Err(format!("Scostamento delle memorie fuori scala: {m} MHz (da -1000 a +{}).", MEM_MAX_KHZ / 1000));
        }
    }
    let mut c = load();
    let old = vecchio.unwrap_or_default();
    if nome != old && c.profili.iter().any(|x| x.nome == nome) {
        return Err(format!("Esiste gia' un profilo \"{nome}\"."));
    }
    let gp = GpuProfile { nome: nome.clone(), ..p };
    match c.profili.iter_mut().find(|x| x.nome == old && !old.is_empty()) {
        Some(x) => *x = gp,
        None => c.profili.push(gp),
    }
    if !old.is_empty() && c.attivo == old {
        c.attivo = nome;
    }
    c.profili.sort_by(|a, b| a.nome.cmp(&b.nome));
    save(&c)?;
    Ok(c)
}

/// Importa i profili 1-5 di Afterburner (sostituisce quelli con lo stesso nome).
pub fn import_afterburner() -> Result<GpuProfiles, String> {
    let (_, txt) = mct_core::nvapi::find_ab_profiles().ok_or("Profili di MSI Afterburner non trovati")?;
    let mut c = load();
    let mut n = 0;
    for p in mct_core::nvapi::parse_ab_profiles(&txt) {
        let Some(num) = p.name.strip_prefix("Profile") else { continue };
        let nome = format!("Profilo {num}");
        let gp = GpuProfile {
            nome: nome.clone(),
            punti: p.points.iter().map(|q| (q.mv, q.offset)).collect(),
            power_limit: p.power_limit,
            mem_offset: p.mem_offset,
            max_mhz: p.max_mhz,
            max_mv: p.max_mv,
        };
        match c.profili.iter_mut().find(|x| x.nome == nome) {
            Some(x) => *x = gp,
            None => c.profili.push(gp),
        }
        n += 1;
    }
    if n == 0 {
        return Err("Nel file di Afterburner non ci sono profili salvati".into());
    }
    c.profili.sort_by(|a, b| a.nome.cmp(&b.nome));
    save(&c)?;
    Ok(c)
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Request {
    id: String,
    nome: String,
    /// (uV, kHz); None = curva di fabbrica
    punti: Option<Vec<(u32, i32)>>,
    power_limit: Option<u32>,
    /// Scostamento delle memorie in kHz (0 = fabbrica); None = non toccarle.
    mem_khz: Option<i32>,
    /// Solo lettura della curva di fabbrica (per l'editor), poi si rimette `punti`.
    rileva: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Outcome {
    id: String,
    ok: bool,
    msg: String,
}

pub fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Applica un profilo ("" = curva di fabbrica) tramite l'attivita' con privilegi e aspetta l'esito.
pub fn apply(nome: &str) -> Result<String, String> {
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    let mut cfg = load();
    let req = if nome.is_empty() {
        Request { nome: String::new(), punti: None, power_limit: Some(100), mem_khz: Some(0), ..Default::default() }
    } else {
        let p = cfg.profili.iter().find(|p| p.nome == nome).ok_or_else(|| format!("Profilo GPU \"{nome}\" non trovato"))?;
        Request {
            nome: nome.into(),
            punti: Some(p.punti.iter().map(|(mv, off)| ((mv * 1000.0).round() as u32, (off * 1000.0).round() as i32)).collect()),
            power_limit: p.power_limit,
            mem_khz: Some(p.mem_offset.unwrap_or(0) * 1000),
            ..Default::default()
        }
    };
    let msg = send(req)?;
    cfg.attivo = nome.to_string();
    let _ = save(&cfg);
    Ok(msg)
}

/// Curva di fabbrica per l'editor: quella salvata, altrimenti la rileva l'attivita' con privilegi
/// (scostamenti a zero per un attimo, lettura, poi rimette il profilo attivo).
pub fn ensure_factory_curve() -> Result<Vec<(u32, u32)>, String> {
    if let Some(c) = factory_curve() {
        return Ok(c);
    }
    if !cfg!(target_os = "windows") {
        return Err("Disponibile solo su Windows".into());
    }
    let cfg = load();
    let punti = cfg
        .profili
        .iter()
        .find(|p| p.nome == cfg.attivo && !cfg.attivo.is_empty())
        .map(|p| p.punti.iter().map(|(mv, off)| ((mv * 1000.0).round() as u32, (off * 1000.0).round() as i32)).collect());
    send(Request { nome: "lettura curva di fabbrica".into(), punti, rileva: true, ..Default::default() })?;
    factory_curve().ok_or_else(|| "Curva di fabbrica non letta".to_string())
}

/// Scrive la richiesta, avvia l'attivita' con privilegi e aspetta l'esito.
fn send(req: Request) -> Result<String, String> {
    let id = format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis());
    let req = Request { id: id.clone(), ..req };
    let dir = shared_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("gpu-profilo.json"), serde_json::to_string(&req).unwrap_or_default())
        .map_err(|e| format!("Impossibile scrivere la richiesta: {e}"))?;
    let out = hidden(std::process::Command::new("schtasks.exe").args(["/Run", "/TN", TASK])).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("Attivita' \"{TASK}\" non trovata: reinstalla l'ultima versione di MonitoringCraftTool."));
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(300));
        let Some(o) = std::fs::read_to_string(dir.join("gpu-profilo-esito.json")).ok().and_then(|t| serde_json::from_str::<Outcome>(&t).ok()) else {
            continue;
        };
        if o.id != id {
            continue;
        }
        if o.ok {
            return Ok(o.msg);
        }
        return Err(o.msg);
    }
    Err("Nessuna risposta dall'attivita' della GPU entro 20 secondi".into())
}

/// Eseguito con privilegi dall'attivita' pianificata: legge la richiesta, applica, scrive l'esito.
pub fn run_elevated() -> i32 {
    let dir = shared_dir();
    let req: Request = match std::fs::read_to_string(dir.join("gpu-profilo.json")).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        Some(r) => r,
        None => return 2,
    };
    let res = apply_now(&req);
    let o = match &res {
        Ok(m) => Outcome { id: req.id.clone(), ok: true, msg: m.clone() },
        Err(e) => Outcome { id: req.id.clone(), ok: false, msg: e.clone() },
    };
    let _ = std::fs::write(dir.join("gpu-profilo-esito.json"), serde_json::to_string(&o).unwrap_or_default());
    let line = format!(
        "{} [GpuProfilo] {} -> {}\r\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        if req.nome.is_empty() { "fabbrica" } else { &req.nome },
        o.msg
    );
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("profili.log")) {
        let _ = f.write_all(line.as_bytes());
    }
    if res.is_ok() { 0 } else { 1 }
}

fn apply_now(req: &Request) -> Result<String, String> {
    // Controlli: la richiesta arriva da un file che ogni utente puo' scrivere.
    if let Some(p) = &req.punti {
        if p.len() > 255 {
            return Err("Troppi punti nella curva".into());
        }
        if let Some(bad) = p.iter().find(|(uv, d)| !(400_000..=1_300_000).contains(uv) || !(-1_000_000..=600_000).contains(d)) {
            return Err(format!("Punto fuori dai limiti: {} mV, {} MHz", bad.0 / 1000, bad.1 / 1000));
        }
    }
    if let Some(pl) = req.power_limit {
        if !(40..=115).contains(&pl) {
            return Err(format!("Limite di potenza fuori scala: {pl}%"));
        }
    }
    if let Some(m) = req.mem_khz {
        if !(-1_000_000..=MEM_MAX_KHZ).contains(&m) {
            return Err(format!("Scostamento delle memorie fuori scala: {} MHz", m / 1000));
        }
    }
    let nv = mct_core::nvapi::NvApi::new()?;
    if req.rileva {
        nv.write_deltas(0, None)?;
        let c = nv.read_curve(0)?;
        save_factory_curve(&c);
        if let Some(p) = &req.punti {
            nv.apply_curve(0, p)?;
        }
        return Ok("Curva di fabbrica letta".into());
    }
    // Prima le memorie: SetPstates20 riporta la curva tensione/frequenza a quella di fabbrica,
    // quindi la curva si scrive dopo.
    let mem_note = req.mem_khz.map(|m| match nv.set_mem_delta(0, m) {
        Ok(k) => format!(", memorie {:+} MHz", k / 1000),
        Err(e) => format!(", memorie non applicate ({e})"),
    });
    // Curva di fabbrica: scostamenti a zero, lettura (salvata per l'editor), poi il profilo.
    nv.write_deltas(0, None)?;
    if let Ok(c) = nv.read_curve(0) {
        save_factory_curve(&c);
    }
    let mut msg = match &req.punti {
        Some(p) => {
            let n = nv.apply_curve(0, p)?;
            format!("{} applicato: {n} punti della curva", req.nome)
        }
        None => {
            nv.write_deltas(0, None)?;
            "Curva di fabbrica ripristinata".to_string()
        }
    };
    if let Some(pl) = req.power_limit {
        match mct_core::nvapi::set_power_limit_pct(pl) {
            Ok(w) => msg.push_str(&format!(", limite di potenza {pl}% ({w:.0} W)")),
            Err(e) => msg.push_str(&format!(", limite di potenza non applicato ({e})")),
        }
    }
    if let Some(m) = mem_note {
        msg.push_str(&m);
    }
    // Verifica finale: la curva deve essere ancora quella scritta.
    if let Some(p) = &req.punti {
        let back = nv.read_curve(0)?;
        let wrong = back.points.iter().filter(|q| p.iter().any(|t| t.0.abs_diff(q.uv) <= 1000 && t.1 != q.delta_raw)).count();
        if wrong > 0 {
            return Err(format!("Dopo l'applicazione {wrong} punti della curva non corrispondono: riprova o usa la curva di fabbrica"));
        }
    }
    Ok(msg)
}
