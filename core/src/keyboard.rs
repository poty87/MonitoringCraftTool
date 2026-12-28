//! Illuminazione delle tastiere ASUS con un LED per tasto (TUF Gaming K7 e K3).
//!
//! La tastiera espone un'interfaccia HID del produttore (pagina 0xFF00) che accetta
//! pacchetti da 64 byte. Quelli usati qui, documentati dal progetto OpenRGB:
//! - `C0 81 n 00` + n x (LED, R, G, B), al massimo 15 per pacchetto: colore immediato, non resta in memoria
//! - `51 2C 00 ...` colore unico su tutta la tastiera, seguito da `50 55`: salva nella memoria della tastiera
//! - `12 00` versione del firmware, `12 12` disposizione dei tasti (es. 208 = ISO italiana)
//!
//! I colori immediati si perdono a ogni riavvio, sospensione o scollegamento, e gli altri
//! programmi possono sovrascriverli: per questo `run` li rimanda ogni pochi secondi.

use crate::hid::{dim, dim_level, packet, parse_hex, scale, Hid, Model, Packet, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime};

/// Ogni quanto si rimandano i colori: 7 pacchetti, costo trascurabile.
const REFRESH: Duration = Duration::from_secs(5);
/// Tastiera appena scollegata: si cerca spesso per il primo minuto, poi piu' di rado, perche'
/// cercarla interroga tutti i dispositivi HID.
const RETRY: Duration = Duration::from_secs(2);
const RETRY_SLOW: Duration = Duration::from_secs(10);
const FAST_TRIES: u32 = 30;
/// Un'attesa piu' lunga di cosi' vuol dire che il PC era in sospensione.
const SLEPT: Duration = Duration::from_secs(20);
const LEDS_PER_PACKET: usize = 15;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct KbProfile {
    pub nome: String,
    /// Luminosita' 0-100, applicata ai colori prima di inviarli.
    pub luminosita: u8,
    /// Codice del LED -> colore "#rrggbb".
    pub tasti: BTreeMap<u8, String>,
    /// Effetto della tastiera; se c'e', i colori dei singoli tasti restano salvati ma non si usano.
    pub effetto: Option<KbEffect>,
}

/// Effetto animato eseguito dalla tastiera stessa.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct KbEffect {
    /// "respiro", "ciclo", "reattivo", "onda", "increspatura", "stelle", "corrente", "pioggia"
    pub tipo: String,
    pub colore: String,
    /// Secondo colore facoltativo (vuoto = nessuno).
    pub colore2: String,
    /// Colori scelti dalla tastiera; per l'onda e l'increspatura e' l'arcobaleno.
    pub casuale: bool,
    /// 0 = lento, 100 = veloce.
    pub velocita: u8,
    /// Verso dell'onda: "destra", "sinistra", "su", "giu".
    pub direzione: String,
}

impl Default for KbEffect {
    fn default() -> Self {
        Self { tipo: "respiro".into(), colore: "#ffffff".into(), colore2: String::new(), casuale: false, velocita: 50, direzione: "destra".into() }
    }
}

const RAINBOW: [Rgb; 7] = [[255, 0, 0], [255, 128, 0], [255, 255, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [255, 0, 255]];

/// `51 2C effetto 00 velocita' luminosita' colori verso 02 ...`, dove "colori" vale 1 se casuali, 16 se due.
/// Onda e increspatura hanno invece una sfumatura: numero di colori, poi (posizione %, R, G, B).
pub fn effect_packet(e: &KbEffect, luminosita: u8) -> Option<Packet> {
    let (mode, gradient) = match e.tipo.as_str() {
        "spento" => (0, false),
        "respiro" => (1, false),
        "ciclo" => (2, false),
        "reattivo" => (3, false),
        "onda" => (4, true),
        "increspatura" => (5, true),
        "stelle" => (6, false),
        "corrente" => (8, false),
        "pioggia" => (9, false),
        _ => return None,
    };
    let direction = match e.direzione.as_str() {
        _ if mode != 4 => 0,
        "sinistra" => 4,
        "su" => 6,
        "giu" => 2,
        _ => 0,
    };
    let colors: Vec<Rgb> = match (mode, e.casuale, gradient) {
        (0, _, _) => vec![[0; 3]],
        (2, _, _) | (_, true, false) => vec![],
        (_, true, true) => RAINBOW.to_vec(),
        _ => [&e.colore, &e.colore2].into_iter().filter_map(|c| parse_hex(c)).collect(),
    };
    let color_mode = match colors.len() {
        _ if gradient || mode == 2 => 0,
        0 => 1,
        1 => 0,
        _ => 16,
    };
    let speed = 15 - (u16::from(e.velocita.min(100)) * 15 / 100) as u8; // 15 = lento, 0 = veloce
    let brightness = (luminosita.min(100) + 12) / 25 * 25; // la tastiera ha 5 livelli
    let mut d = vec![0x51, 0x2C, mode, 0, speed, brightness, color_mode, direction, 0x02];
    if gradient {
        d.push(colors.len() as u8);
        for (i, c) in colors.iter().enumerate() {
            d.push((100 * (i + 1) / colors.len()) as u8);
            d.extend(c);
        }
    } else {
        d.extend(colors.iter().flatten());
    }
    Some(packet(0, &d))
}

impl Default for KbProfile {
    fn default() -> Self {
        Self { nome: String::new(), luminosita: 100, tasti: BTreeMap::new(), effetto: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct KbConfig {
    /// Se spento l'app non tocca la tastiera.
    pub gestita: bool,
    pub attivo: String,
    /// Disposizione scelta a mano ("it", "uk", "us"); vuoto = quella dichiarata dalla tastiera.
    pub schema: String,
    /// Il servizio luci di ASUS e' stato spento da qui: l'interfaccia offre di riaccenderlo.
    pub asus_spento: bool,
    pub profili: Vec<KbProfile>,
}

impl KbConfig {
    /// Profilo da tenere sulla tastiera, se l'app la gestisce.
    fn active(&self) -> Option<&KbProfile> {
        self.profili.iter().find(|p| self.gestita && p.nome == self.attivo)
    }

    /// La stessa configurazione a luci spente: tutta la tastiera nera, anche i tasti senza un colore.
    pub fn dark(mut self) -> Self {
        for p in &mut self.profili {
            p.effetto = Some(KbEffect { tipo: "spento".into(), ..Default::default() });
        }
        self
    }

    /// Luminosita' ridotta a una percentuale di quella scelta. Gli effetti della tastiera hanno solo
    /// 5 livelli: si resta almeno al primo, per non spegnerla.
    pub fn dimmed(mut self, percent: u8) -> Self {
        for p in &mut self.profili {
            p.luminosita = if p.effetto.is_some() { dim_level(p.luminosita, percent) } else { dim(p.luminosita, percent) };
        }
        self
    }
}

impl KbProfile {
    pub fn leds(&self) -> Vec<(u8, Rgb)> {
        self.tasti
            .iter()
            .filter_map(|(led, hex)| Some((*led, scale(parse_hex(hex)?, self.luminosita))))
            .collect()
    }
}

/// Pacchetti che impostano subito il colore dei LED indicati.
pub fn direct_packets(leds: &[(u8, Rgb)]) -> Vec<Packet> {
    leds.chunks(LEDS_PER_PACKET)
        .map(|chunk| {
            let mut d = vec![0xC0, 0x81, chunk.len() as u8, 0x00];
            for (led, [r, g, b]) in chunk {
                d.extend([*led, *r, *g, *b]);
            }
            packet(0, &d)
        })
        .collect()
}

/// Colore unico e fisso, salvato nella memoria della tastiera: lo mostra appena accesa,
/// prima che l'app sia partita. Sostituisce l'effetto salvato li' in precedenza.
pub fn boot_color_packets([r, g, b]: Rgb) -> [Packet; 2] {
    // effetto 0 = fisso, luminosita' 100, un colore
    [packet(0, &[0x51, 0x2C, 0x00, 0x00, 0x00, 100, 0x00, 0x00, 0x02, r, g, b]), packet(0, &[0x50, 0x55])]
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct KbInfo {
    pub nome: String,
    /// Codice della disposizione: centinaia 1 = ANSI, 2 = ISO; il resto e' la lingua (8 = italiana).
    pub layout: Option<u16>,
    pub firmware: Option<String>,
}

/// Stato mostrato nell'interfaccia.
#[derive(Serialize, Clone, Debug, Default)]
pub struct KbStatus {
    pub tastiera: Option<KbInfo>,
    pub errore: Option<String>,
    /// Il servizio luci di ASUS e' attivo e puo' riscrivere i suoi colori sopra i nostri.
    pub conflitto: bool,
}

const MODELS: [Model; 2] = [
    Model { pid: 0x18AA, nome: "ASUS TUF Gaming K7", interface: 1, usage_page: 0xFF00 },
    Model { pid: 0x194B, nome: "ASUS TUF Gaming K3", interface: 1, usage_page: 0xFF00 },
];
const VERSION: [u8; 2] = [0x12, 0x00];
const LAYOUT: [u8; 2] = [0x12, 0x12];

struct Device {
    hid: Hid,
    info: KbInfo,
}

impl Device {
    fn open() -> Result<Option<Self>, String> {
        let Some((hid, model)) = Hid::open(&MODELS)? else { return Ok(None) };
        // Il report 0 non compare nelle risposte: iniziano direttamente con i byte della domanda.
        let ask = |q: [u8; 2]| hid.ask(&packet(0, &q), &q);
        let firmware = ask(VERSION).map(|r| format!("{:02X}.{:02X}.{:02X}", r[5], r[6], r[7]));
        let layout = ask(LAYOUT).map(|r| u16::from(r[4]) * 100 + u16::from(r[5]));
        Ok(Some(Device { hid, info: KbInfo { nome: model.nome.into(), layout, firmware } }))
    }

    /// La tastiera accetta ancora i comandi (non e' stata scollegata).
    fn alive(&self) -> bool {
        self.hid.write(&packet(0, &VERSION)).is_ok()
    }
}

pub enum Cmd {
    /// Nuova configurazione: i colori vanno subito sulla tastiera.
    Config(KbConfig),
    /// Cerca la tastiera (se serve) e restituisce lo stato.
    Status(Sender<KbStatus>),
    /// Salva un colore unico nella memoria della tastiera.
    BootColor(Rgb, Sender<Result<(), String>>),
}

/// Unico proprietario della tastiera: gira nel suo thread, riceve i comandi e
/// rimanda i colori a intervalli regolari. Fermo (nessun risveglio) se l'app non la gestisce.
pub fn run(rx: Receiver<Cmd>, config: KbConfig) {
    let mut config = config;
    let mut dev: Option<Device> = None;
    let mut error: Option<String> = None;
    let mut apply = true;
    let mut changed = true;
    let mut missing = 0;
    loop {
        if apply {
            if let Some(p) = config.active() {
                error = keep(&mut dev, p, changed).err();
            }
        }
        missing = if dev.is_some() { 0 } else { u32::saturating_add(missing, 1) };
        let wait = match missing {
            0 => REFRESH,
            n if n <= FAST_TRIES => RETRY,
            _ => RETRY_SLOW,
        };
        let before = SystemTime::now();
        let msg = if config.gestita {
            match rx.recv_timeout(wait) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        };
        apply = true;
        // Attesa molto piu' lunga del previsto: il PC era in sospensione.
        changed = msg.is_some() || before.elapsed().map_or(true, |t| t > SLEPT);
        match msg {
            None => {}
            Some(Cmd::Config(c)) => {
                config = c;
                // Trascinando nel selettore i colori arrivano a raffica: vale solo l'ultima configurazione.
                // Gli altri comandi in coda si servono comunque.
                while let Ok(next) = rx.try_recv() {
                    match next {
                        Cmd::Config(c) => config = c,
                        other => serve(other, &mut dev, &mut error),
                    }
                }
            }
            Some(other) => {
                // Dopo il colore di accensione vanno rimessi quelli dei singoli tasti.
                apply = matches!(other, Cmd::BootColor(..));
                serve(other, &mut dev, &mut error);
            }
        }
        if !config.gestita {
            dev = None;
            error = None;
        }
    }
}

/// Tiene il profilo sulla tastiera. I colori dei tasti si rimandano ogni volta; un effetto solo se
/// e' cambiato o se la tastiera e' stata ricollegata, altrimenti ripartirebbe da capo.
fn keep(dev: &mut Option<Device>, p: &KbProfile, changed: bool) -> Result<(), String> {
    let Some(effect) = p.effetto.as_ref().and_then(|e| effect_packet(e, p.luminosita)) else {
        return push(dev, &direct_packets(&p.leds()));
    };
    if !changed && dev.as_ref().is_some_and(Device::alive) {
        return Ok(());
    }
    if !changed {
        *dev = None;
    }
    push(dev, &[effect])
}

fn serve(cmd: Cmd, dev: &mut Option<Device>, error: &mut Option<String>) {
    match cmd {
        Cmd::Config(_) => {}
        Cmd::Status(tx) => {
            if dev.is_none() {
                *error = ensure(dev).err();
            }
            let _ = tx.send(KbStatus { tastiera: dev.as_ref().map(|d| d.info.clone()), errore: error.clone(), ..Default::default() });
        }
        Cmd::BootColor(c, tx) => {
            let _ = tx.send(push(dev, &boot_color_packets(c)));
        }
    }
}

fn ensure(dev: &mut Option<Device>) -> Result<(), String> {
    if dev.is_none() {
        *dev = Device::open()?;
    }
    if dev.is_some() { Ok(()) } else { Err("Tastiera non trovata".into()) }
}

/// Invia; se la tastiera e' stata scollegata o il PC era in sospensione la riapre una volta.
fn push(dev: &mut Option<Device>, packets: &[Packet]) -> Result<(), String> {
    let was_open = dev.is_some();
    ensure(dev)?;
    let Some(d) = dev.as_ref() else { return Err("Tastiera non trovata".into()) };
    let Err(e) = d.hid.send(packets) else { return Ok(()) };
    *dev = None;
    if !was_open {
        return Err(e);
    }
    ensure(dev)?;
    let res = dev.as_ref().map_or(Err(e), |d| d.hid.send(packets));
    if res.is_err() {
        *dev = None;
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_split_in_packets_of_15() {
        let leds: Vec<(u8, Rgb)> = (0..32).map(|i| (i, [i, 2, 3])).collect();
        let p = direct_packets(&leds);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0][..9], [0, 0xC0, 0x81, 15, 0, 0, 0, 2, 3]);
        assert_eq!(p[0][61..65], [14, 14, 2, 3]);
        assert_eq!(p[2][3], 2);
        assert_eq!(p[2][5..13], [30, 30, 2, 3, 31, 31, 2, 3]);
        assert_eq!(p[2][13..], [0; 52]);
    }

    #[test]
    fn brightness_and_bad_colors() {
        let mut p = KbProfile { luminosita: 50, ..Default::default() };
        p.tasti.insert(0x18, "#ff8000".into());
        p.tasti.insert(0x19, "rosso".into());
        p.tasti.insert(0x20, "#12345é".into());
        assert_eq!(p.leds(), vec![(0x18, [127, 64, 0])]);
    }

    #[test]
    fn config_roundtrip_and_unmanaged() {
        let c: KbConfig = serde_json::from_str(r##"{"gestita":true,"attivo":"A","profili":[{"nome":"A","tasti":{"24":"#010203"}}]}"##).unwrap();
        assert_eq!(c.profili[0].luminosita, 100);
        assert_eq!(c.active().unwrap().leds(), vec![(24, [1, 2, 3])]);
        assert_eq!(serde_json::from_str::<KbConfig>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
        assert_eq!(KbConfig { gestita: false, ..c }.active(), None);
    }

    #[test]
    fn dark_keeps_the_colors() {
        let p = KbProfile { nome: "A".into(), tasti: BTreeMap::from([(24, "#010203".to_string())]), ..Default::default() };
        let c = KbConfig { gestita: true, attivo: "A".into(), profili: vec![p], ..Default::default() }.dark();
        let p = c.active().unwrap();
        assert_eq!(p.leds().len(), 1);
        // come il colore di accensione, ma senza il salvataggio nella memoria della tastiera
        let off = effect_packet(p.effetto.as_ref().unwrap(), p.luminosita).unwrap();
        assert_eq!((off[1..5].to_vec(), off[7], off[10..13].to_vec()), (vec![0x51, 0x2C, 0, 0], 0, vec![0; 3]));
        assert!(KbConfig { gestita: false, ..c }.active().is_none());
    }

    #[test]
    fn boot_color() {
        let [set, save] = boot_color_packets([1, 2, 3]);
        assert_eq!(set[..13], [0, 0x51, 0x2C, 0, 0, 0, 100, 0, 0, 2, 1, 2, 3]);
        assert_eq!(save[..3], [0, 0x50, 0x55]);
    }

    #[test]
    fn effects() {
        let e = KbEffect { colore: "#010203".into(), ..Default::default() };
        assert_eq!(effect_packet(&e, 100).unwrap()[..14], [0, 0x51, 0x2C, 1, 0, 8, 100, 0, 0, 2, 1, 2, 3, 0]);
        let two = KbEffect { colore2: "#040506".into(), velocita: 100, ..e.clone() };
        assert_eq!(effect_packet(&two, 40).unwrap()[..16], [0, 0x51, 0x2C, 1, 0, 0, 50, 16, 0, 2, 1, 2, 3, 4, 5, 6]);
        let random = KbEffect { tipo: "stelle".into(), casuale: true, ..e.clone() };
        assert_eq!(effect_packet(&random, 100).unwrap()[6..14], [100, 1, 0, 2, 0, 0, 0, 0]);
        let wave = KbEffect { tipo: "onda".into(), casuale: true, direzione: "sinistra".into(), ..e.clone() };
        let w = effect_packet(&wave, 100).unwrap();
        assert_eq!(w[7..15], [0, 4, 2, 7, 14, 255, 0, 0]);
        assert_eq!(w[35..39], [100, 255, 0, 255]);
        assert!(effect_packet(&KbEffect { tipo: "x".into(), ..e }, 100).is_none());
    }
}
