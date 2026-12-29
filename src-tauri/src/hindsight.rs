//! Aggiornamento di Hindsight dall'app: controlla su PyPI se c'e' una versione nuova e la installa nel suo
//! ambiente Python (%USERPROFILE%\hindsight\.venv).
//!
//! Dietro Hindsight c'e' un database con tutti i ricordi e la versione nuova lo converte al primo avvio:
//! prima di toccare qualcosa l'app lo chiude con ferma.ps1 e copia database e programma. Se la versione nuova
//! non si installa o non parte, rimette tutto com'era. L'ultima copia del database resta sul disco.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use mct_core::{hsupdate, localai};

use crate::profiles::{self, ModeUi};

const TITOLO: &str = "Aggiornamento di Hindsight";

/// A che punto e' l'aggiornamento in corso; None = nessuno.
static FASE: Mutex<Option<String>> = Mutex::new(None);

pub fn fase() -> Option<String> {
    FASE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_fase(f: Option<String>) {
    *FASE.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn venv() -> PathBuf {
    localai::hindsight_dir().join(".venv")
}

/// Dati del database incorporato (pg0): lo stesso percorso che usa ferma.ps1.
fn database() -> PathBuf {
    profiles::user_home().join(".pg0").join("instances").join("hindsight").join("data")
}

fn copie() -> PathBuf {
    localai::hindsight_dir().join("copie-aggiornamento")
}

fn copia_venv() -> PathBuf {
    copie().join("venv")
}

fn copia_database(versione: &str) -> PathBuf {
    copie().join(format!("database-{versione}"))
}

// ----- controllo

#[derive(Serialize, Clone, Default)]
pub struct Stato {
    /// Versione installata; vuota se in hindsight\.venv non c'e'.
    pub installata: String,
    /// Aggiornamento in corso e a che punto e'.
    pub fase: Option<String>,
}

pub fn stato() -> Stato {
    Stato { installata: hsupdate::installato(&venv()).map(|i| i.versione).unwrap_or_default(), fase: fase() }
}

#[derive(Serialize, Clone)]
pub struct Controllo {
    pub installata: String,
    pub ultima: String,
    pub data: String,
    pub nuova: bool,
}

/// Prima di un controllo sistema un aggiornamento rimasto a meta', altrimenti la versione letta sarebbe sbagliata.
pub fn sistema() -> Result<(), String> {
    if fase().is_some() || !segno().exists() {
        return Ok(());
    }
    let _script = profiles::hindsight_lock();
    recupera()
}

pub async fn controlla() -> Result<Controllo, String> {
    let inst = hsupdate::installato(&venv()).ok_or_else(non_trovato)?;
    let url = format!("https://pypi.org/pypi/{}/json", inst.pacchetto);
    let err = |e: &dyn std::error::Error| format!("Non riesco a leggere le versioni di Hindsight da pypi.org: {}", crate::update::chain(e));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("MonitoringCraftTool")
        .build()
        .map_err(|e| err(&e))?;
    let res = client.get(&url).send().await.and_then(|r| r.error_for_status()).map_err(|e| err(&e))?;
    let txt = res.text().await.map_err(|e| err(&e))?;
    let u = serde_json::from_str(&txt).ok().and_then(|v| hsupdate::ultima(&v)).ok_or("pypi.org ha risposto senza l'elenco delle versioni di Hindsight.")?;
    Ok(Controllo { nuova: hsupdate::piu_recente(&u.versione, &inst.versione), installata: inst.versione, ultima: u.versione, data: u.data })
}

fn non_trovato() -> String {
    format!("Non trovo Hindsight in {}: l'app aggiorna solo l'installazione che sta lì.", venv().display())
}

// ----- installazione

/// Installa la versione indicata e ritorna il messaggio finale. Una sola alla volta, e mai durante un
/// cambio di modalita' (che avvia o chiude Hindsight).
pub fn aggiorna(nuova: &str, ui: &dyn ModeUi) -> Result<String, String> {
    if !hsupdate::versione_valida(nuova) {
        return Err(format!("Versione non valida: {nuova}"));
    }
    profiles::if_idle(|| {
        if fase().is_some() {
            return Err("L'aggiornamento di Hindsight è già in corso.".to_string());
        }
        set_fase(Some("Preparo l'aggiornamento…".into()));
        Ok(())
    })??;
    struct Fine;
    impl Drop for Fine {
        fn drop(&mut self) {
            set_fase(None);
        }
    }
    let _fine = Fine;
    let p = |t: &str| {
        set_fase(Some(t.to_string()));
        ui.progress(t);
    };
    p("Preparo l'aggiornamento…");
    // Se qualcuno lo sta avviando si aspetta che abbia finito; poi nessun altro lo avvia o lo chiude.
    let _script = profiles::hindsight_lock();
    recupera()?;
    let inst = hsupdate::installato(&venv()).ok_or_else(non_trovato)?;
    if !hsupdate::piu_recente(nuova, &inst.versione) {
        return Err(format!("Hindsight è già alla versione {}.", inst.versione));
    }
    if !database().join("PG_VERSION").is_file() {
        return Err(format!("Non trovo il database di Hindsight in {}: senza poterne fare una copia non aggiorno.", database().display()));
    }
    let come = Installatore::trova()?;

    let acceso = localai::port_open(localai::HINDSIGHT_PORT);
    if acceso {
        let lavori = match localai::hindsight_busy() {
            Some(0) => None,
            Some(1) => Some("Hindsight ha 1 lavoro in corso. Se continuo si interrompe e riprende da solo al prossimo avvio.".to_string()),
            Some(n) => Some(format!("Hindsight ha {n} lavori in corso. Se continuo si interrompono e riprendono da soli al prossimo avvio.")),
            None => Some("Hindsight è acceso ma non risponde: non so se ha lavori in corso.".to_string()),
        };
        if let Some(l) = lavori {
            if !ui.ask(TITOLO, &format!("{l}\n\nLo chiudo e installo la {nuova}?")) {
                return Ok("Aggiornamento annullato: Hindsight è rimasto com'era.".into());
            }
        }
    }

    // Fino a qui non e' cambiato niente. Da qui in poi, se qualcosa va storto si torna alla versione di prima.
    p("Chiudo Hindsight…");
    let fatto = spegni().map_err(Guasto::from).and_then(|_| installa(&inst, nuova, &come, &p));
    let (vecchia, dati) = (&inst.versione, copia_database(&inst.versione));
    let (motivo, ripristino) = match fatto {
        Ok(()) => {
            // La copia del programma pesa piu' di 1 GB e non serve piu'; quella del database resta (solo l'ultima).
            togli(&copia_venv());
            togli_altri_database(&dati);
            let mut m = format!("Hindsight aggiornato dalla {vecchia} alla {nuova}");
            if acceso {
                m.push_str(" e riacceso.");
            } else {
                p("Era spento: lo richiudo…");
                m.push_str(if spegni().is_ok() { ". Era spento e l'ho richiuso." } else { ". Era spento, ma dopo la prova non sono riuscito a richiuderlo." });
            }
            m.push_str(&format!(" La copia del database di prima è in {}.", dati.display()));
            return Ok(m);
        }
        Err(Guasto { motivo, ripristina: None }) => (motivo, Ok(())),
        Err(Guasto { motivo, ripristina: Some(con_database) }) => {
            p(&format!("Non riuscito: rimetto la {vecchia}…"));
            (motivo, ripristina(vecchia, con_database))
        }
    };
    if let Err(e) = ripristino {
        return Err(format!(
            "{motivo} Non sono riuscito a rimettere la {vecchia}: {e} Non avviare Hindsight: le copie di programma e database sono in {}.",
            copie().display()
        ));
    }
    let motivo = if motivo.ends_with('.') { motivo } else { motivo + "." };
    let mut m = format!("{motivo} Hindsight è rimasto alla {vecchia}, con i ricordi di prima.");
    if acceso {
        p("Riaccendo Hindsight…");
        if let Err(e) = avvia(Duration::from_secs(60)) {
            m.push_str(&format!(" Non si è riacceso: {e}."));
        }
    }
    Err(m)
}

/// Cosa e' andato storto e cosa rimettere a posto: None = niente, Some(true) = programma e database,
/// Some(false) = solo il programma.
struct Guasto {
    motivo: String,
    ripristina: Option<bool>,
}

impl From<String> for Guasto {
    fn from(motivo: String) -> Self {
        Guasto { motivo, ripristina: None }
    }
}

/// Con Hindsight spento: copie, installazione, primo avvio.
fn installa(inst: &hsupdate::Installato, nuova: &str, come: &Installatore, p: &dyn Fn(&str)) -> Result<(), Guasto> {
    p("Copio il database dei ricordi…");
    copia(&database(), &copia_database(&inst.versione))?;
    p("Copio il programma, per poter tornare indietro…");
    copia(&venv(), &copia_venv())?;
    // Un altro programma potrebbe averlo riacceso nel frattempo: la copia del database non varrebbe.
    if in_uso() {
        return Err("Un altro programma ha riacceso Hindsight durante la copia: riprova.".to_string().into());
    }
    segna(&InCorso { da: inst.versione.clone(), a: nuova.into(), avviata: false })?;

    p(&format!("Scarico e installo la {nuova}…"));
    let guasto = |ripristina| move |motivo| Guasto { motivo, ripristina: Some(ripristina) };
    come.installa(inst, nuova, p).map_err(guasto(false))?;
    if hsupdate::installato(&venv()).is_none_or(|i| i.versione != nuova) {
        return Err(guasto(false)(format!("L'installazione è finita ma la versione non è la {nuova}.")));
    }

    segna(&InCorso { da: inst.versione.clone(), a: nuova.into(), avviata: true }).map_err(guasto(false))?;
    p(&format!("Avvio la {nuova}: al primo avvio può dover convertire il database…"));
    // Se dopo i 2 minuti dello script il server e' ancora al lavoro (conversione lunga) si aspetta.
    if let Err(e) = avvia(Duration::from_secs(20 * 60)) {
        let log = profiles::app_dir().join("hindsight-avvio-non-riuscito.log");
        let mut t = String::new();
        for f in ["server.err.log", "server.log"] {
            t.push_str(&String::from_utf8_lossy(&std::fs::read(localai::hindsight_dir().join(f)).unwrap_or_default()));
        }
        let _ = std::fs::write(&log, t);
        return Err(guasto(true)(format!("La {nuova} si è installata ma non parte ({e}). Registro: {}.", log.display())));
    }
    let _ = std::fs::remove_file(segno());
    Ok(())
}

/// Avvia Hindsight con il suo script e controlla che risponda. `ancora`: quanto aspettare in piu' se lo
/// script si arrende ma il server sta ancora lavorando.
fn avvia(ancora: Duration) -> Result<(), String> {
    let esito = profiles::run_hindsight_script("avvia.ps1", 130);
    let t = Instant::now();
    loop {
        if localai::hindsight_up() {
            return Ok(());
        }
        if t.elapsed() >= ancora || localai::find_processes(Some("hindsight-api"), &[]).is_empty() {
            return Err(match esito {
                Err(e) => e,
                Ok(_) => "avvia.ps1 è finito ma Hindsight non risponde".into(),
            });
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Chiude Hindsight e il suo database, solo con ferma.ps1, e controlla che niente li stia piu' usando.
fn spegni() -> Result<(), String> {
    profiles::stop_hindsight()?;
    let t = Instant::now();
    while in_uso() {
        if t.elapsed() > Duration::from_secs(20) {
            return Err(format!("Dopo ferma.ps1 qualcosa usa ancora Hindsight o il suo database: {}. Chiudilo e riprova.", chi_lo_usa()));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Processi del database e programmi avviati dall'ambiente Python di Hindsight.
fn processi() -> Vec<(u32, String)> {
    let bin = hsupdate::python(&venv()).parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut v = localai::find_processes(Some("postgres"), &[".pg0"]);
    // Conta il programma avviato, non chi nomina quella cartella nei suoi argomenti (es. un terminale).
    v.extend(localai::find_processes(None, &[&bin]).into_iter().filter(|(_, c)| c.trim_start_matches('"').starts_with(&bin)));
    v
}

fn in_uso() -> bool {
    localai::port_open(localai::HINDSIGHT_PORT) || !processi().is_empty()
}

fn chi_lo_usa() -> String {
    let v: Vec<String> = processi().iter().take(3).map(|(pid, c)| format!("processo {pid} ({})", c.chars().take(120).collect::<String>())).collect();
    if v.is_empty() { format!("porta {}", localai::HINDSIGHT_PORT) } else { v.join(", ") }
}

// ----- uv o pip

enum Installatore {
    Uv(PathBuf),
    Pip,
}

impl Installatore {
    /// uv, se c'e' (e' quello che di solito crea l'ambiente), altrimenti pip dell'ambiente stesso.
    fn trova() -> Result<Self, String> {
        let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
        let home = profiles::user_home();
        let mut dove: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        dove.extend([home.join(".local").join("bin"), home.join(".cargo").join("bin"), home.join("scoop").join("shims")]);
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            dove.push(PathBuf::from(l).join("Microsoft").join("WinGet").join("Links"));
        }
        if let Some(uv) = dove.iter().filter(|d| d.is_absolute()).map(|d| d.join(exe)).find(|f| f.is_file()) {
            return Ok(Self::Uv(uv));
        }
        let py = |a: &[&str]| {
            profiles::hidden(Command::new(hsupdate::python(&venv())).args(a))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        // Gli ambienti creati da uv non hanno pip: Python sa aggiungerlo da se', senza scaricare nulla.
        if py(&["-m", "pip", "--version"]) || py(&["-m", "ensurepip"]) {
            return Ok(Self::Pip);
        }
        Err("Per aggiornare Hindsight serve uv, e non lo trovo: installalo con \"winget install astral-sh.uv\" e riprova.".into())
    }

    fn installa(&self, inst: &hsupdate::Installato, nuova: &str, p: &dyn Fn(&str)) -> Result<(), String> {
        let py = hsupdate::python(&venv());
        let mut cmd = match self {
            Self::Uv(uv) => {
                let mut c = Command::new(uv);
                c.args(["pip", "install", "--no-progress", "--refresh-package", &inst.pacchetto, "--python"]).arg(&py);
                c
            }
            Self::Pip => {
                let mut c = Command::new(&py);
                c.args(["-m", "pip", "install", "--disable-pip-version-check", "--progress-bar", "off"]);
                c
            }
        };
        let _ = std::fs::create_dir_all(profiles::app_dir());
        let log = profiles::app_dir().join("hindsight-aggiornamento.log");
        let out = std::fs::File::create(&log).map_err(|e| format!("Non posso scrivere {}: {e}.", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut child = profiles::hidden(cmd.arg(inst.richiesta(nuova)))
            .current_dir(localai::hindsight_dir())
            .env("PYTHONUTF8", "1")
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("Non riesco ad avviare l'installazione: {e}."))?;
        let last = || {
            let t = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
            t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(200).collect::<String>()).unwrap_or_default()
        };
        let (t, mut shown) = (Instant::now(), String::new());
        loop {
            match child.try_wait() {
                Ok(Some(st)) if st.success() => return Ok(()),
                Ok(Some(_)) => return Err(format!("L'installazione della {nuova} non è riuscita: {} Registro: {}.", last(), log.display())),
                Ok(None) if t.elapsed() < Duration::from_secs(3600) => {}
                _ => {
                    localai::kill_tree(child.id());
                    let _ = child.wait();
                    return Err(format!("L'installazione della {nuova} non ha finito entro 1 ora. Registro: {}.", log.display()));
                }
            }
            let l = last();
            if !l.is_empty() && l != shown {
                p(&format!("Installo la {nuova}: {l}"));
                shown = l;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

// ----- copie e ripristino

/// Copia una cartella intera. Finche' non e' completa ha un altro nome, cosi' una copia a meta' non passa per buona.
fn copia(da: &Path, a: &Path) -> Result<(), String> {
    let parziale = a.with_extension("parziale");
    let err = |e: std::io::Error| format!("Non riesco a copiare {} in {}: {e}. Non ho cambiato niente.", da.display(), a.display());
    togli(&parziale);
    let fatto = std::fs::create_dir_all(copie()).and_then(|_| copia_cartella(da, &parziale)).and_then(|_| {
        if a.exists() {
            std::fs::remove_dir_all(a)?;
        }
        rinomina(&parziale, a)
    });
    if fatto.is_err() {
        togli(&parziale);
    }
    fatto.map_err(err)
}

fn copia_cartella(da: &Path, a: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(a)?;
    for e in std::fs::read_dir(da)? {
        let e = e?;
        let (t, dest) = (e.file_type()?, a.join(e.file_name()));
        if t.is_dir() {
            copia_cartella(&e.path(), &dest)?;
        } else if t.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(std::fs::read_link(e.path())?, &dest)?;
            #[cfg(not(unix))]
            return Err(std::io::Error::other(format!("{} è un collegamento", e.path().display())));
        } else {
            std::fs::copy(e.path(), &dest)?;
        }
    }
    std::fs::set_permissions(a, std::fs::metadata(da)?.permissions())
}

/// Su Windows una cartella appena scritta puo' essere ancora tenuta aperta dall'antivirus: si riprova per un po'.
fn rinomina(da: &Path, a: &Path) -> std::io::Result<()> {
    let t = Instant::now();
    loop {
        match std::fs::rename(da, a) {
            Err(_) if t.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(500)),
            r => return r,
        }
    }
}

fn togli(d: &Path) {
    let _ = std::fs::remove_dir_all(d);
}

fn togli_altri_database(tieni: &Path) {
    for e in std::fs::read_dir(copie()).into_iter().flatten().flatten() {
        if e.path() != tieni && e.file_name().to_string_lossy().starts_with("database-") {
            togli(&e.path());
        }
    }
}

/// Mette la copia al posto della cartella attuale con due cambi di nome: o riesce o resta tutto dov'era.
fn scambia(copia: &Path, posto: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}.", posto.display());
    if !copia.is_dir() {
        return Err(format!("manca la copia {}.", copia.display()));
    }
    let scarto = posto.with_extension("scartato");
    togli(&scarto);
    if posto.exists() {
        rinomina(posto, &scarto).map_err(err)?;
    }
    if let Err(e) = rinomina(copia, posto) {
        let _ = rinomina(&scarto, posto);
        return Err(err(e));
    }
    togli(&scarto);
    Ok(())
}

fn ripristina(vecchia: &str, con_database: bool) -> Result<(), String> {
    spegni()?;
    // Il database per primo: la versione vecchia non deve mai partire su dati convertiti da quella nuova.
    if con_database {
        scambia(&copia_database(vecchia), &database())?;
    }
    scambia(&copia_venv(), &venv())?;
    let _ = std::fs::remove_file(segno());
    Ok(())
}

/// Aggiornamento cominciato: resta su disco se l'app o il PC si spengono a meta'.
#[derive(Serialize, Deserialize)]
struct InCorso {
    da: String,
    a: String,
    /// La versione nuova e' gia' stata avviata (quindi il database puo' essere gia' convertito).
    avviata: bool,
}

fn segno() -> PathBuf {
    copie().join("in-corso.json")
}

fn segna(s: &InCorso) -> Result<(), String> {
    std::fs::write(segno(), serde_json::to_string(s).unwrap_or_default()).map_err(|e| format!("Non posso scrivere {}: {e}.", segno().display()))
}

/// Sistema un aggiornamento rimasto a meta' (con `hindsight_lock` preso). Se la versione nuova non era mai
/// partita rimette il programma di prima. Se era partita resta quella: nel database possono esserci ricordi
/// salvati dopo, quindi la copia vecchia non si rimette mai da sola.
pub fn recupera() -> Result<(), String> {
    let Ok(txt) = std::fs::read_to_string(segno()) else { return Ok(()) };
    let ora = |f: &Path| std::fs::metadata(f).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let s: Option<InCorso> = serde_json::from_str(&txt).ok();
    // postmaster.opts viene riscritto a ogni avvio del database: dice se qualcuno l'ha avviato a mano.
    let avviata = s.as_ref().is_none_or(|s| s.avviata) || ora(&database().join("postmaster.opts")) > ora(&segno());
    if !avviata && copia_venv().is_dir() {
        spegni()?;
        scambia(&copia_venv(), &venv()).map_err(|e| format!("L'ultimo aggiornamento di Hindsight si è interrotto e non riesco a rimettere la versione di prima: {e}"))?;
    }
    togli(&copia_venv());
    let _ = std::fs::remove_file(segno());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_copia_torna_al_suo_posto() {
        let d = std::env::temp_dir().join(format!("mct_hsagg_{}", std::process::id()));
        let (posto, copia) = (d.join("data"), d.join("database-1.4.1"));
        std::fs::create_dir_all(posto.join("base")).unwrap();
        std::fs::write(posto.join("base").join("1"), "prima").unwrap();
        copia_cartella(&posto, &copia).unwrap();
        std::fs::write(posto.join("base").join("1"), "convertito").unwrap();
        std::fs::write(posto.join("nuovo"), "x").unwrap();
        scambia(&copia, &posto).unwrap();
        assert_eq!(std::fs::read_to_string(posto.join("base").join("1")).unwrap(), "prima");
        assert!(!posto.join("nuovo").exists() && !copia.exists());
        // Senza copia non si tocca quello che c'e'.
        assert!(scambia(&copia, &posto).is_err() && posto.join("base").is_dir());
        std::fs::remove_dir_all(&d).ok();
    }
}
