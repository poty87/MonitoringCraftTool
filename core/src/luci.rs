//! Luci del mouse (ASUS ROG Pugio) e della scheda madre ASUS con controller AURA USB.
//! Gli effetti li eseguono i dispositivi: si mandano solo quando cambiano o quando il dispositivo
//! viene ricollegato. Fa eccezione la scheda madre con una velocita' scelta: li' li calcola l'app.
//! Non si scrive mai nella loro memoria permanente.
//! Comandi ricavati dal protocollo documentato dal progetto OpenRGB.

use crate::keyboard::KbConfig;
use crate::effetti::{app_only, own_colors, periods, still, Effect};
use crate::hid::{dim, dim_level, packet, parse_hex, scale, Hid, Model, Packet, Rgb};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

const CHECK: Duration = Duration::from_secs(10);
/// Circa 30 aggiornamenti al secondo per gli effetti calcolati dall'app.
const FRAME: Duration = Duration::from_millis(33);
/// Colori calcolati dall'app che non si muovono.
const STILL: Duration = Duration::from_secs(1);

// ----- configurazione

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MouseConfig {
    pub gestito: bool,
    /// "fisso", "respiro", "ciclo", "onda", "reattivo", "cometa"
    pub effetto: String,
    /// Logo, rotella, base. Vuoto = zona non impostata, non viene toccata.
    pub colori: [String; 3],
    pub luminosita: u8,
    pub velocita: u8,
}

impl Default for MouseConfig {
    fn default() -> Self {
        Self { gestito: false, effetto: "fisso".into(), colori: Default::default(), luminosita: 100, velocita: 50 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Channel {
    /// "spento", "fisso", "respiro", "lampeggio", "ciclo", "arcobaleno", "inseguimento", "onda" e
    /// quelli calcolati solo dall'app (vedi `effetti`).
    pub effetto: String,
    pub colore: String,
    /// Colori usati dall'effetto quando sono piu' di uno; con uno solo vale `colore`.
    pub colori: Vec<String>,
    /// LED dopo cui il disegno si ripete sui connettori indirizzabili (0 = 16).
    pub lunghezza: u8,
    pub inverso: bool,
    /// 0 = effetto eseguito dalla scheda madre alla sua velocita'; da 1 (molto lento) a 5 (molto
    /// veloce) lo calcola l'app.
    pub velocita: u8,
}

impl Default for Channel {
    fn default() -> Self {
        Self { effetto: "fisso".into(), colore: "#ffffff".into(), colori: vec![], lunghezza: 0, inverso: false, velocita: 0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BoardConfig {
    pub gestita: bool,
    pub luminosita: u8,
    /// "scheda" (luci integrate), "chipset" (se manca segue la scheda), "rgb" (connettori a 12 V; se il controller non li separa hanno
    /// l'effetto della scheda ma colore proprio), "argb1", "argb2"... Un canale assente non viene toccato.
    pub canali: BTreeMap<String, Channel>,
    /// Nomi dati dall'utente ai connettori, solo per l'interfaccia.
    pub nomi: BTreeMap<String, String>,
}

impl Default for BoardConfig {
    fn default() -> Self {
        Self { gestita: false, luminosita: 100, canali: BTreeMap::new(), nomi: BTreeMap::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct LuciConfig {
    pub mouse: MouseConfig,
    pub scheda: BoardConfig,
    /// La applica l'attivita' con privilegi, non questo modulo.
    pub ram: crate::ram::RamConfig,
    /// Liste di colori con un nome, scelte dall'utente. Le usa solo l'interfaccia.
    pub preset: Vec<Preset>,
    /// Luci salvate per ogni profilo (i nomi sono quelli dei profili della tastiera). Le scambia
    /// l'interfaccia: i dispositivi seguono sempre i campi qui sopra.
    pub profili: BTreeMap<String, Scene>,
}

/// Comando unico per tutte le luci. Quello che e' salvato nelle configurazioni non cambia: si applica
/// a una copia, mandata ai dispositivi. Quello che l'app non gestisce resta com'e'.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Master {
    pub spente: bool,
    /// Percentuale della luminosita' scelta per ogni dispositivo.
    pub luminosita: u8,
    /// Tastiera e mouse restano come sono: ne' spenti ne' attenuati.
    pub escludi: bool,
}

impl Default for Master {
    fn default() -> Self {
        Self { spente: false, luminosita: 100, escludi: false }
    }
}

impl Master {
    /// Legge il file salvato; fino alla 0.18.0 conteneva solo `true` o `false`.
    pub fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_else(|_| Self { spente: text.trim() == "true", ..Default::default() })
    }

    pub fn keyboard(&self, c: KbConfig) -> KbConfig {
        match self {
            Self { escludi: true, .. } => c,
            Self { spente: true, .. } => c.dark(),
            _ => c.dimmed(self.luminosita),
        }
    }

    pub fn lights(&self, mut c: LuciConfig) -> LuciConfig {
        if !self.escludi {
            self.mouse(&mut c.mouse);
        }
        if self.spente {
            for ch in c.scheda.canali.values_mut() {
                *ch = Channel { effetto: "spento".into(), colore: "#000000".into(), ..Default::default() };
            }
            c.ram.effetto = "spento".into();
        } else if self.luminosita < 100 {
            c.scheda.luminosita = dim(c.scheda.luminosita, self.luminosita);
            c.ram.luminosita = dim(c.ram.luminosita, self.luminosita);
            // Il controller esegue l'arcobaleno sempre a piena luce: lo calcola l'app.
            for ch in c.scheda.canali.values_mut().filter(|ch| ch.velocita == 0 && own_colors(&ch.effetto)) {
                ch.velocita = 3;
            }
        }
        c
    }

    fn mouse(&self, m: &mut MouseConfig) {
        if self.spente {
            m.effetto = "fisso".into();
            m.colori = std::array::from_fn(|_| "#000000".into());
        } else if matches!(m.effetto.as_str(), "ciclo" | "onda") {
            m.luminosita = dim_level(m.luminosita, self.luminosita);
        } else {
            // Il mouse ha solo 5 livelli: attenuando i colori la regolazione e' graduale.
            for h in &mut m.colori {
                if let Some([r, g, b]) = parse_hex(h).map(|c| scale(c, self.luminosita)) {
                    *h = format!("#{r:02x}{g:02x}{b:02x}");
                }
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub nome: String,
    pub colori: Vec<String>,
}

/// Effetti e colori di un profilo; che cosa gestisce l'app e i nomi dei connettori sono comuni a tutti.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Scene {
    pub mouse: MouseConfig,
    pub scheda: BoardConfig,
    pub ram: crate::ram::RamConfig,
}

// ----- mouse

#[derive(Serialize, Clone, Debug, Default)]
pub struct MouseInfo {
    pub nome: String,
}

/// `51 28 zona 00 effetto luminosita' R G B verso casuale velocita'`; zona 3 = tutto il mouse.
pub fn mouse_packets(c: &MouseConfig) -> Vec<Packet> {
    let (mode, per_zone) = match c.effetto.as_str() {
        "fisso" => (0, true),
        "respiro" => (1, true),
        "ciclo" => (2, false),
        "onda" => (3, false),
        "reattivo" => (4, true),
        "cometa" => (5, false),
        _ => return vec![],
    };
    let brightness = (c.luminosita.min(100) + 12) / 25; // 0-4
    let speed = if mode == 3 { 255 - (u16::from(c.velocita.min(100)) * 254 / 100) as u8 } else { 0 }; // 255 = lento
    let make = |zone: u8, [r, g, b]: [u8; 3]| packet(0, &[0x51, 0x28, zone, 0, mode, brightness, r, g, b, 0, 0, speed]);
    let zones = c.colori.iter().enumerate().filter_map(|(i, h)| Some((i as u8, parse_hex(h)?)));
    if per_zone {
        zones.map(|(z, rgb)| make(z, rgb)).collect()
    } else {
        vec![make(3, zones.map(|(_, rgb)| rgb).next().unwrap_or([255; 3]))]
    }
}

fn open_mouse() -> Result<Option<(Hid, MouseInfo)>, String> {
    const MODELS: [Model; 1] = [Model { pid: 0x1846, nome: "ASUS ROG Pugio", interface: 2, usage_page: 0xFF01 }];
    Ok(Hid::open(&MODELS)?.map(|(hid, m)| (hid, MouseInfo { nome: m.nome.into() })))
}

// ----- scheda madre

const REPORT: u8 = 0xEC;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct BoardInfo {
    pub firmware: String,
    /// LED comandati a gruppi, compresi i connettori a 12 V (gli ultimi).
    pub fissi: u8,
    pub rgb: u8,
    /// Connettori per strisce indirizzabili.
    pub argb: u8,
    /// I connettori a 12 V hanno un effetto proprio.
    pub rgb_separati: bool,
    /// LED vicino al chipset comandabili a parte.
    pub chipset: u8,
    /// Canali delle luci integrate (e dei connettori a 12 V, se non separati).
    #[serde(skip)]
    fixed_channels: Vec<u8>,
    #[serde(skip)]
    rgb_channels: Vec<u8>,
    /// LED del chipset: con un canale per LED il numero vale anche come canale.
    #[serde(skip)]
    chipset_leds: Vec<u8>,
    #[serde(skip)]
    argb_channels: Vec<u8>,
}

impl BoardInfo {
    /// `table`: tabella di configurazione del controller; `channels`: canali che dichiara (numero, tipo, posizione).
    fn new(firmware: String, table: &[u8], channels: &[(u8, u8, u8)]) -> Self {
        let (fissi, argb) = (table[0x1B], table[0x02]);
        let rgb = if table[0x1D] <= fissi { table[0x1D] } else { 0 };
        // Tipo 0x1n = luci fisse, 0x2n = connettore indirizzabile n.
        let fixed: Vec<_> = channels.iter().filter(|c| c.1 & 0xF0 == 0x10).collect();
        let headers: Option<Vec<u8>> = (0..argb).map(|i| channels.iter().find(|c| c.1 == 0x20 | i).map(|c| c.0)).collect();
        // Alcuni controller (AULA3-6K75-0222) hanno un canale per ogni LED: l'effetto va mandato a tutti.
        // La posizione 0x11 indica i connettori a 12 V.
        let (strips, board): (Vec<_>, Vec<_>) = fixed.iter().partition(|c| c.2 == 0x11);
        let rgb_separati = rgb > 0 && strips.len() == usize::from(rgb) && !board.is_empty();
        let numbers = |v: &[&(u8, u8, u8)]| v.iter().map(|c| c.0).collect::<Vec<_>>();
        // Posizione 3 = chipset. Si separa solo se il LED n e' il canale n.
        let one_per_led = fixed.len() == usize::from(fissi) && fixed.iter().enumerate().all(|(i, c)| usize::from(c.0) == i);
        let mut chipset_leds: Vec<u8> = fixed.iter().filter(|c| one_per_led && c.2 == 3).map(|c| c.0).collect();
        if chipset_leds.len() == board.len() {
            chipset_leds.clear(); // non c'e' altro da cui separarli
        }
        let mut rgb_channels = vec![];
        let (fixed_channels, argb_channels) = match headers {
            Some(h) if !fixed.is_empty() || (fissi == 0 && !h.is_empty()) => {
                if rgb_separati {
                    rgb_channels = numbers(&strips);
                    (numbers(&board), h)
                } else {
                    (numbers(&fixed), h)
                }
            }
            // Il controller non li dichiara: prima le strisce sugli AR32, altrimenti prima la scheda.
            _ if firmware.starts_with("AULA3-AR32") => (vec![argb], (0..argb).collect()),
            _ => {
                let first = u8::from(fissi > 0);
                (vec![0], (first..first + argb).collect())
            }
        };
        Self {
            firmware,
            fissi,
            rgb,
            argb,
            rgb_separati: !rgb_channels.is_empty(),
            chipset: chipset_leds.len() as u8,
            fixed_channels,
            rgb_channels,
            chipset_leds,
            argb_channels,
        }
    }
}

/// LED che condividono lo stesso effetto.
struct Zone<'a> {
    ch: &'a Channel,
    /// Canali degli effetti eseguiti dal controller.
    channels: Vec<u8>,
    /// LED nella numerazione del controller, con il colore scelto.
    leds: Vec<(u8, Rgb)>,
    /// Connettore indirizzabile (None = LED fissi).
    header: Option<u8>,
}

fn zones<'a>(c: &'a BoardConfig, info: &BoardInfo) -> Vec<Zone<'a>> {
    let mut out = vec![];
    let color = |ch: &Channel| parse_hex(&ch.colore).map_or([0; 3], |rgb| scale(rgb, c.luminosita));
    let first_strip = info.fissi - info.rgb;
    if info.rgb_separati {
        if let Some(ch) = c.canali.get("rgb") {
            let leds = (first_strip..info.fissi).map(|i| (i, color(ch))).collect();
            out.push(Zone { ch, channels: info.rgb_channels.clone(), leds, header: None });
        }
    }
    // Senza una scelta propria il chipset resta insieme alla scheda madre.
    let chipset = c.canali.get("chipset").filter(|_| info.chipset > 0);
    if let Some(ch) = chipset {
        let leds = info.chipset_leds.iter().map(|i| (*i, color(ch))).collect();
        out.push(Zone { ch, channels: info.chipset_leds.clone(), leds, header: None });
    }
    if info.fissi > 0 {
        if let Some(ch) = c.canali.get("scheda") {
            let strip = color(c.canali.get("rgb").unwrap_or(ch));
            let last = if info.rgb_separati { first_strip } else { info.fissi };
            let own = |i: &u8| chipset.is_none() || !info.chipset_leds.contains(i);
            let leds = (0..last).filter(own).map(|i| (i, if i < first_strip { color(ch) } else { strip })).collect();
            out.push(Zone { ch, channels: info.fixed_channels.iter().copied().filter(own).collect(), leds, header: None });
        }
    }
    for (i, channel) in (0u8..).zip(&info.argb_channels) {
        if let Some(ch) = c.canali.get(&format!("argb{}", i + 1)) {
            out.push(Zone { ch, channels: vec![*channel], leds: vec![(info.fissi + i, color(ch))], header: Some(i) });
        }
    }
    out
}

const DIRECT: u8 = 0xFF;

/// Pacchetti da mandare quando la configurazione cambia.
pub fn board_packets(c: &BoardConfig, info: &BoardInfo) -> Vec<Packet> {
    let mut out = vec![];
    for z in zones(c, info) {
        // `35 canale 00 00 effetto`, poi `36 maschera 00` + colori: ogni LED ha un bit e tre byte.
        let animated = z.ch.period().is_some();
        let mode = match z.ch.effetto.as_str() {
            _ if animated => DIRECT, // i colori li manda `board_frame`
            "spento" => 0,
            "fisso" => 1,
            "respiro" => 2,
            "lampeggio" => 3,
            "ciclo" => 4,
            "arcobaleno" => 5,
            "inseguimento" => 7,
            "onda" => 11,
            _ => continue,
        };
        out.extend(z.channels.iter().map(|n| packet(REPORT, &[0x35, *n, 0, 0, mode])));
        if animated {
            continue;
        }
        let mut p = packet(REPORT, &[0x36]);
        let mut mask = 0u16;
        for (led, rgb) in z.leds.into_iter().filter(|l| l.0 < 16) {
            mask |= 1 << led;
            let at = 5 + 3 * usize::from(led);
            p[at..at + 3].copy_from_slice(&rgb);
        }
        p[2..4].copy_from_slice(&mask.to_be_bytes());
        out.push(p);
    }
    out
}

// ----- effetti calcolati dall'app: il controller non sa cambiare velocita'

/// LED mandati a ogni connettore indirizzabile: quelli in piu' non hanno conseguenze.
const STRIP: usize = 120;
/// Lunghezza su cui si ripete il disegno degli effetti in movimento.
const PATTERN: usize = 16;
const MAX_COLORS: usize = 8;

impl Channel {
    /// Durata di un ciclo in secondi, se l'effetto lo calcola l'app: quando il controller non lo
    /// conosce, non sa usare piu' colori o non sa cambiare velocita'.
    fn period(&self) -> Option<f64> {
        let table = periods(&self.effetto)?;
        let software = app_only(&self.effetto) || self.colori.len() > 1 || (!still(&self.effetto) && (self.velocita > 0 || self.inverso));
        let speed = if self.velocita == 0 { 3 } else { usize::from(self.velocita.min(5)) };
        software.then(|| table[speed - 1])
    }

    /// `base` e' il colore del LED quando se ne usa uno solo.
    fn effect(&self, base: Rgb, brightness: u8, length: usize, period: f64) -> Effect<'_> {
        let palette = if self.colori.len() > 1 {
            self.colori.iter().take(MAX_COLORS).map(|h| scale(parse_hex(h).unwrap_or([0; 3]), brightness)).collect()
        } else if own_colors(&self.effetto) {
            vec![]
        } else {
            vec![base]
        };
        Effect { name: &self.effetto, palette, brightness, period, length, reverse: self.inverso }
    }
}

/// Colori degli effetti animati al tempo `t`: `40 canale inizio quanti` + colori, 20 LED alla volta;
/// il bit 80 nell'ultimo pacchetto li mostra. Vuoto se non c'e' niente da animare.
pub fn board_frame(c: &BoardConfig, info: &BoardInfo, t: f64) -> Vec<Packet> {
    let mut fixed: Option<Vec<Rgb>> = None;
    let mut out = vec![];
    for z in zones(c, info) {
        let Some(period) = z.ch.period() else { continue };
        if let Some(header) = z.header {
            let base = z.leds[0].1;
            let length = if z.ch.lunghezza == 0 { PATTERN } else { usize::from(z.ch.lunghezza) };
            let effect = z.ch.effect(base, c.luminosita, length, period);
            let colors: Vec<Rgb> = (0..STRIP).map(|i| effect.color(i, t)).collect();
            direct(&mut out, header, &colors);
        } else {
            let all = fixed.get_or_insert_with(|| vec![[0; 3]; usize::from(info.fissi)]);
            for (i, (led, base)) in z.leds.iter().enumerate() {
                all[usize::from(*led)] = z.ch.effect(*base, c.luminosita, z.leds.len(), period).color(i, t);
            }
        }
    }
    if let Some(all) = fixed {
        direct(&mut out, 4, &all); // 4 = LED fissi
    }
    out
}

fn direct(out: &mut Vec<Packet>, channel: u8, colors: &[Rgb]) {
    let last = colors.len().div_ceil(20) - 1;
    for (i, part) in colors.chunks(20).enumerate() {
        let apply = if i == last { 0x80 } else { 0 };
        let mut p = packet(REPORT, &[0x40, channel | apply, (i * 20) as u8, part.len() as u8]);
        for (k, rgb) in part.iter().enumerate() {
            p[5 + 3 * k..8 + 3 * k].copy_from_slice(rgb);
        }
        out.push(p);
    }
}

fn open_board() -> Result<Option<(Hid, BoardInfo)>, String> {
    const MODELS: [Model; 1] = [Model { pid: 0x18F3, nome: "Controller luci della scheda madre", interface: 2, usage_page: 0xFF72 }];
    let Some((hid, _)) = Hid::open(&MODELS)? else { return Ok(None) };
    let firmware = hid
        .ask(&packet(REPORT, &[0x82]), &[REPORT, 0x02])
        .map(|r| r[2..18].iter().take_while(|b| b.is_ascii_graphic()).map(|b| *b as char).collect())
        .unwrap_or_default();
    let table = hid.ask(&packet(REPORT, &[0xB0]), &[REPORT, 0x30]).ok_or("Il controller luci della scheda madre non risponde")?;
    let mut channels = vec![];
    for n in 0..16 {
        hid.write(&packet(REPORT, &[0x31, n]))?;
        match hid.ask(&packet(REPORT, &[0xB1]), &[REPORT, 0x31, n]) {
            Some(r) if r[3] != 0 => channels.push((n, r[3], r[6])),
            _ => break,
        }
    }
    Ok(Some((hid, BoardInfo::new(firmware, &table[4..64], &channels))))
}

// ----- thread

#[derive(Serialize, Clone, Debug, Default)]
pub struct LuciStatus {
    pub mouse: Option<MouseInfo>,
    pub mouse_errore: Option<String>,
    pub scheda: Option<BoardInfo>,
    pub scheda_errore: Option<String>,
}

pub enum Cmd {
    Config(LuciConfig),
    Status(Sender<LuciStatus>),
}

/// Un dispositivo: aperto quando serve, riaperto se e' stato scollegato.
struct Slot<T> {
    dev: Option<(Hid, T)>,
    error: Option<String>,
    open: fn() -> Result<Option<(Hid, T)>, String>,
    /// Domanda innocua, per capire se il dispositivo c'e' ancora.
    ping: Packet,
    /// Quante volte e' stato aperto: nel registro mostra le riaperture.
    opened: u32,
}

impl<T> Slot<T> {
    fn new(open: fn() -> Result<Option<(Hid, T)>, String>, ping: Packet) -> Self {
        Self { dev: None, error: None, open, ping, opened: 0 }
    }

    /// Restituisce true se il dispositivo e' stato appena aperto.
    fn ensure(&mut self) -> bool {
        if self.dev.as_ref().is_some_and(|(hid, _)| hid.write(&self.ping).is_ok()) {
            return false;
        }
        self.dev = None;
        match (self.open)() {
            Ok(d) => {
                self.error = None;
                self.dev = d;
            }
            Err(e) => self.error = Some(e),
        }
        self.opened += u32::from(self.dev.is_some());
        self.dev.is_some()
    }

    fn state(&self) -> String {
        match (&self.dev, &self.error) {
            (_, Some(e)) => format!("errore: {e}"),
            (Some(_), None) => format!("collegato, apertura {}", self.opened),
            (None, None) => "non trovato".into(),
        }
    }

    fn keep(&mut self, changed: bool, packets: impl Fn(&T) -> Vec<Packet>) {
        let opened = self.ensure();
        let Some((hid, info)) = self.dev.as_ref().filter(|_| changed || opened) else { return };
        if let Err(e) = hid.send(&packets(info)) {
            self.dev = None; // al prossimo giro si riapre e si rimanda tutto
            self.error = Some(e);
        }
    }

    /// Un fotogramma: senza attese fra un pacchetto e l'altro.
    fn frame(&mut self, packets: impl Fn(&T) -> Vec<Packet>) {
        let Some((hid, info)) = &self.dev else { return };
        if let Err(e) = packets(info).iter().try_for_each(|p| hid.write(p)) {
            self.dev = None;
            self.error = Some(e);
        }
    }
}

/// Registro di cio' che cambia (dispositivi, errori, effetti), per capire dopo che cosa e' successo.
struct Log {
    file: PathBuf,
    last: String,
}

impl Log {
    const MAX: u64 = 512 * 1024;

    fn write(&mut self, state: String) {
        if state == self.last {
            return;
        }
        if std::fs::metadata(&self.file).is_ok_and(|m| m.len() > Self::MAX) {
            let _ = std::fs::rename(&self.file, self.file.with_extension("vecchio.log"));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.file) {
            let _ = writeln!(f, "{} {state}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        }
        self.last = state;
    }
}

/// Effetti in uso, senza i colori: trascinando nel selettore cambierebbero di continuo.
fn summary(c: &LuciConfig) -> String {
    let mut out = String::new();
    if c.mouse.gestito {
        let _ = write!(out, " mouse={}", c.mouse.effetto);
    }
    if c.scheda.gestita {
        for (id, ch) in &c.scheda.canali {
            let by = if ch.period().is_some() { "app" } else { "scheda" };
            let _ = write!(out, " {id}={}/{} colori/{by}", ch.effetto, ch.colori.len().max(1));
        }
    }
    out
}

/// Attesa fra un fotogramma e l'altro. I colori fermi si rimandano solo a ogni controllo: una
/// modifica sveglia comunque il ciclo.
fn frame_time<'a>(effects: impl Iterator<Item = &'a str> + Clone) -> Duration {
    if effects.clone().all(|e| e == "fisso") {
        CHECK
    } else if effects.clone().all(still) {
        STILL
    } else {
        FRAME
    }
}

/// `log`: file del registro.
pub fn run(rx: Receiver<Cmd>, config: LuciConfig, log: PathBuf) {
    let mut log = Log { file: log, last: String::new() };
    let mut config = config;
    let mut mouse = Slot::new(open_mouse, packet(0, &[0x12, 0x00]));
    let mut board = Slot::new(open_board, packet(REPORT, &[0x82]));
    let (mut mouse_changed, mut board_changed) = (true, true);
    let start = Instant::now();
    let mut checked: Option<Instant> = None;
    loop {
        let check = checked.is_none_or(|t| t.elapsed() >= CHECK);
        if check {
            checked = Some(Instant::now());
        }
        if config.mouse.gestito && (check || mouse_changed) {
            // I colori fissi si rimandano a ogni controllo, nel caso un altro programma li abbia cambiati
            // (il servizio luci ASUS all'avvio); un effetto invece ripartirebbe da capo.
            let resend = mouse_changed || config.mouse.effetto == "fisso";
            mouse.keep(resend, |_| mouse_packets(&config.mouse));
        }
        let computed = || config.scheda.canali.values().filter(|c| c.period().is_some());
        let animated = config.scheda.gestita && computed().next().is_some();
        let frame = frame_time(computed().map(|c| c.effetto.as_str()));
        if config.scheda.gestita && (check || board_changed) {
            board.keep(board_changed, |info| board_packets(&config.scheda, info));
        }
        if animated {
            board.frame(|info| board_frame(&config.scheda, info, start.elapsed().as_secs_f64()));
        }
        if config.mouse.gestito || config.scheda.gestita {
            log.write(format!("mouse {}; scheda madre {};{}", mouse.state(), board.state(), summary(&config)));
        }
        // Senza dispositivo non c'e' niente da animare: si aspetta il prossimo controllo.
        let wait = if animated && board.dev.is_some() { frame } else { CHECK };
        let before = SystemTime::now();
        let mut msg = if config.mouse.gestito || config.scheda.gestita {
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
        // Attesa molto piu' lunga del previsto: il PC era in sospensione, le luci vanno rimandate.
        let slept = msg.is_none() && before.elapsed().map_or(true, |t| t > CHECK * 2);
        (mouse_changed, board_changed) = (slept, slept);
        if slept {
            log.write("ripresa dopo una pausa: rimando tutto".into());
        }
        // Trascinando un cursore le configurazioni arrivano a raffica: vale l'ultima.
        while let Some(m) = msg {
            match m {
                Cmd::Config(c) => {
                    mouse_changed |= c.mouse != config.mouse;
                    // Rinominare un connettore non deve far ripartire gli effetti.
                    let old = &config.scheda;
                    board_changed |= (c.scheda.gestita, c.scheda.luminosita, &c.scheda.canali) != (old.gestita, old.luminosita, &old.canali);
                    config = c;
                }
                Cmd::Status(tx) => {
                    // Un dispositivo aperto adesso non ha ancora ricevuto la sua configurazione.
                    mouse_changed |= mouse.ensure();
                    board_changed |= board.ensure();
                    let _ = tx.send(LuciStatus {
                        mouse: mouse.dev.as_ref().map(|d| d.1.clone()),
                        mouse_errore: mouse.error.clone(),
                        scheda: board.dev.as_ref().map(|d| d.1.clone()),
                        scheda_errore: board.error.clone(),
                    });
                }
            }
            msg = rx.try_recv().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_zones_and_effects() {
        let mut c = MouseConfig { colori: ["#010203".into(), "".into(), "#040506".into()], ..Default::default() };
        let p = mouse_packets(&c);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0][..13], [0, 0x51, 0x28, 0, 0, 0, 4, 1, 2, 3, 0, 0, 0]);
        assert_eq!(p[1][3], 2);
        c.effetto = "onda".into();
        c.velocita = 100;
        let p = mouse_packets(&c);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0][3], p[0][5], p[0][12]), (3, 3, 1));
    }

    #[test]
    fn dark_turns_off_what_is_managed() {
        let mut c = LuciConfig::default();
        c.scheda.canali.insert("argb1".into(), Channel { effetto: "fuoco".into(), velocita: 3, ..Default::default() });
        let d = Master { spente: true, ..Default::default() }.lights(c.clone());
        assert_eq!(mouse_packets(&d.mouse).iter().map(|p| (p[3], p[7..10].to_vec())).collect::<Vec<_>>(), [0, 1, 2].map(|z| (z, vec![0; 3])));
        assert_eq!(d.scheda.canali.len(), 1);
        assert_eq!((d.scheda.canali["argb1"].effetto.as_str(), d.scheda.canali["argb1"].period()), ("spento", None));
        assert_eq!((d.ram.effetto.as_str(), d.ram.gestita), ("spento", c.ram.gestita));
    }

    #[test]
    fn master_dims_and_excludes() {
        let mut c = LuciConfig::default();
        c.mouse.colori[0] = "#6432c8".into();
        c.scheda.canali.insert("argb1".into(), Channel { effetto: "arcobaleno".into(), ..Default::default() });
        assert_eq!(Master::default().lights(c.clone()), c);
        let half = Master { luminosita: 50, ..Default::default() };
        let d = half.lights(c.clone());
        assert_eq!((d.mouse.colori[0].as_str(), d.mouse.colori[1].as_str()), ("#321964", ""));
        assert_eq!((d.scheda.luminosita, d.ram.luminosita), (50, 50));
        assert!(d.scheda.canali["argb1"].period().is_some());
        for m in [Master { escludi: true, ..half }, Master { escludi: true, spente: true, ..half }] {
            let d = m.lights(c.clone());
            assert_eq!(d.mouse, c.mouse);
            assert_ne!(d.scheda, c.scheda);
            assert_ne!(d.ram, c.ram);
        }
        c.mouse.effetto = "onda".into();
        assert_eq!(Master { luminosita: 5, ..half }.lights(c).mouse.luminosita, 25);
    }

    #[test]
    fn master_and_keyboard() {
        use crate::keyboard::{KbEffect, KbProfile};
        let still = KbProfile { nome: "A".into(), ..Default::default() };
        let moving = KbProfile { nome: "B".into(), effetto: Some(KbEffect::default()), ..Default::default() };
        let c = KbConfig { gestita: true, attivo: "A".into(), profili: vec![still, moving], ..Default::default() };
        assert_eq!(Master::default().keyboard(c.clone()), c);
        let m = Master { luminosita: 5, ..Default::default() };
        assert_eq!(m.keyboard(c.clone()).profili.iter().map(|p| p.luminosita).collect::<Vec<_>>(), [5, 25]);
        assert_eq!(Master { spente: true, escludi: true, ..m }.keyboard(c.clone()), c);
        assert_ne!(Master { spente: true, ..m }.keyboard(c.clone()), c);
    }

    #[test]
    fn master_reads_the_old_file() {
        assert_eq!(Master::parse("true"), Master { spente: true, ..Default::default() });
        assert_eq!(Master::parse("false"), Master::default());
        let m = Master { spente: true, luminosita: 40, escludi: true };
        assert_eq!(Master::parse(&serde_json::to_string(&m).unwrap()), m);
    }

    #[test]
    fn still_colors_are_sent_rarely() {
        assert_eq!(frame_time(["fisso", "fisso"].into_iter()), CHECK);
        assert_eq!(frame_time(["fisso", "temperatura"].into_iter()), STILL);
        assert_eq!(frame_time(["fisso", "fuoco"].into_iter()), FRAME);
    }

    #[test]
    fn log_only_changes() {
        let file = std::env::temp_dir().join(format!("mct-luci-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut log = Log { file: file.clone(), last: String::new() };
        for s in ["a", "a", "b"] {
            log.write(s.into());
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!(text.lines().map(|l| &l[20..]).collect::<Vec<_>>(), ["a", "b"]);
        let mut c = LuciConfig::default();
        c.scheda.gestita = true;
        c.scheda.canali.insert("argb1".into(), Channel { colori: vec!["#010101".into(); 5], ..Default::default() });
        assert_eq!(summary(&c), " argb1=fisso/5 colori/app");
    }

    fn table(fissi: u8, rgb: u8, argb: u8) -> [u8; 60] {
        let mut t = [0; 60];
        (t[0x1B], t[0x1D], t[0x02]) = (fissi, rgb, argb);
        t
    }

    #[test]
    fn board_channels() {
        let b = BoardInfo::new("AULA3-6K75".into(), &table(8, 2, 2), &[]);
        assert_eq!((b.fixed_channels, b.argb_channels), (vec![0], vec![1, 2]));
        let b = BoardInfo::new("AULA3-AR32-0304".into(), &table(8, 2, 3), &[]);
        assert_eq!((b.fixed_channels, b.argb_channels), (vec![3], vec![0, 1, 2]));
        let b = BoardInfo::new("X".into(), &table(8, 2, 2), &[(0, 0x10, 5), (1, 0x11, 3), (3, 0x20, 0x25), (4, 0x21, 0x25)]);
        assert_eq!((b.fixed_channels, b.argb_channels, b.rgb_separati), (vec![0, 1], vec![3, 4], false));
    }

    /// Risposte vere di una ROG STRIX X570-E: un canale per ogni LED, 6 e 7 sono i connettori a 12 V.
    #[test]
    fn board_one_channel_per_led() {
        let position = [5, 5, 5, 3, 3, 3, 0x11, 0x11];
        let mut list: Vec<_> = (0u8..8).map(|n| (n, 0x10, position[usize::from(n)])).collect();
        list.extend([(8, 0x20, 0x25), (9, 0x21, 0x25)]);
        let b = BoardInfo::new("AULA3-6K75-0222".into(), &table(8, 2, 2), &list);
        assert_eq!((&b.fixed_channels[..], &b.rgb_channels[..], &b.argb_channels[..]), (&[0, 1, 2, 3, 4, 5][..], &[6, 7][..], &[8, 9][..]));
        let mut c = BoardConfig::default();
        c.canali.insert("rgb".into(), Channel { effetto: "respiro".into(), colore: "#010203".into(), ..Default::default() });
        let p = board_packets(&c, &b);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0][..6].to_vec(), p[1][2]), (vec![0xEC, 0x35, 6, 0, 0, 2], 7));
        assert_eq!(p[2][..4], [0xEC, 0x36, 0, 0b1100_0000]);
        assert_eq!(p[2][23..29], [1, 2, 3, 1, 2, 3]);
        c.canali.insert("scheda".into(), Channel { effetto: "fisso".into(), colore: "#040506".into(), ..Default::default() });
        let p = board_packets(&c, &b);
        assert_eq!(p.len(), 3 + 7);
        assert_eq!(p[9][..4], [0xEC, 0x36, 0, 0b11_1111]);
        // Chipset con un effetto suo: tre canali a testa e colori separati.
        assert_eq!((b.chipset, &b.chipset_leds[..]), (3, &[3, 4, 5][..]));
        c.canali.remove("rgb");
        c.canali.insert("chipset".into(), Channel { effetto: "respiro".into(), colore: "#070809".into(), ..Default::default() });
        let p = board_packets(&c, &b);
        assert_eq!(p.iter().map(|p| (p[1], p[2], p[5])).take(3).collect::<Vec<_>>(), [(0x35, 3, 2), (0x35, 4, 2), (0x35, 5, 2)]);
        assert_eq!((p[3][3], p[3][14..17].to_vec()), (0b11_1000, vec![7, 8, 9]));
        assert_eq!(p[4..7].iter().map(|p| (p[2], p[5])).collect::<Vec<_>>(), [(0, 1), (1, 1), (2, 1)]);
        assert_eq!((p.len(), p[7][3]), (8, 0b111));
    }

    #[test]
    fn board_colors() {
        let info = BoardInfo::new("AULA3-6K75".into(), &table(4, 1, 2), &[]);
        let ch = |e: &str, c: &str| Channel { effetto: e.into(), colore: c.into(), ..Default::default() };
        let mut c = BoardConfig { luminosita: 50, ..Default::default() };
        assert!(board_packets(&c, &info).is_empty());
        c.canali.insert("scheda".into(), ch("fisso", "#020406"));
        c.canali.insert("rgb".into(), ch("fisso", "#ffffff"));
        c.canali.insert("argb2".into(), ch("ciclo", "#080808"));
        let p = board_packets(&c, &info);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0][..6], [0xEC, 0x35, 0, 0, 0, 1]);
        assert_eq!(p[1][..18], [0xEC, 0x36, 0, 0b1111, 0, 1, 2, 3, 1, 2, 3, 1, 2, 3, 127, 127, 127, 0]);
        assert_eq!(p[2][..6], [0xEC, 0x35, 2, 0, 0, 4]);
        assert_eq!(p[3][..4], [0xEC, 0x36, 0, 0b10_0000]);
        assert_eq!(p[3][20..23], [4, 4, 4]);
    }

    #[test]
    fn software_effects() {
        let info = BoardInfo::new("AULA3-6K75".into(), &table(4, 0, 2), &[]);
        let mut c = BoardConfig { luminosita: 50, ..Default::default() };
        let ch = |e: &str, v| Channel { effetto: e.into(), colore: "#c86400".into(), velocita: v, ..Default::default() };
        c.canali.insert("argb2".into(), ch("respiro", 0));
        assert!(board_frame(&c, &info, 1.0).is_empty()); // velocita' 0 = lo fa il controller
        c.canali.insert("argb2".into(), ch("fisso", 5));
        assert!(board_frame(&c, &info, 1.0).is_empty());
        c.canali.insert("argb2".into(), ch("respiro", 3));
        assert_eq!(board_packets(&c, &info).iter().map(|p| p[..6].to_vec()).collect::<Vec<_>>(), [[0xEC, 0x35, 2, 0, 0, 0xFF]]);
        let p = board_frame(&c, &info, 2.5); // meta' ciclo = colore pieno
        assert_eq!(p.len(), 6);
        assert_eq!(p[0][..8], [0xEC, 0x40, 1, 0, 20, 100, 50, 0]);
        assert_eq!(p[5][..8], [0xEC, 0x40, 0x81, 100, 20, 100, 50, 0]);
        assert_eq!(board_frame(&c, &info, 5.0)[0][5..8], [0, 0, 0]);
        c.canali.clear();
        c.canali.insert("scheda".into(), ch("arcobaleno", 1));
        let p = board_frame(&c, &info, 0.0);
        assert_eq!((p.len(), p[0][..8].to_vec()), (1, vec![0xEC, 0x40, 0x84, 0, 4, 127, 0, 0]));
        assert_ne!(p[0][5..8], p[0][8..11]);
    }

    #[test]
    fn presets_and_profiles_are_kept() {
        let old: LuciConfig = serde_json::from_str(r##"{"scheda":{"gestita":true}}"##).unwrap();
        assert!(old.scheda.gestita && old.preset.is_empty() && old.profili.is_empty());
        let mut c = old;
        c.preset.push(Preset { nome: "Miei".into(), colori: vec!["#010203".into()] });
        c.profili.insert("Colori ASUS".into(), Scene { scheda: c.scheda.clone(), ..Default::default() });
        let back: LuciConfig = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn many_colors_are_computed_by_the_app() {
        let info = BoardInfo::new("AULA3-6K75".into(), &table(4, 0, 2), &[]);
        let mut c = BoardConfig::default();
        let mut ch = Channel { colori: vec!["#010101".into(), "#020202".into()], lunghezza: 4, ..Default::default() };
        c.canali.insert("scheda".into(), ch.clone());
        c.canali.insert("argb1".into(), ch.clone());
        assert!(board_packets(&c, &info).iter().all(|p| p[1] == 0x35 && p[5] == DIRECT));
        let p = board_frame(&c, &info, 0.0);
        assert_eq!(p[0][5..20], [1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 1, 1, 1]);
        assert_eq!(p[6][..18], [0xEC, 0x40, 0x84, 0, 4, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 0]);
        // Con un colore solo il fisso resta al controller; gli effetti nuovi mai.
        ch.colori.truncate(1);
        assert!(ch.period().is_none());
        ch.effetto = "stelle".into();
        assert_eq!(ch.period(), Some(3.0));
        // Le configurazioni salvate prima non hanno i campi nuovi.
        let old: Channel = serde_json::from_str(r##"{"effetto":"respiro","colore":"#010203","velocita":2}"##).unwrap();
        assert_eq!((old.period(), old.colori.len()), (Some(8.0), 0));
    }
}
