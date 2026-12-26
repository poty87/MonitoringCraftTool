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

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// Ogni quanto si rimandano i colori: 7 pacchetti, costo trascurabile.
const REFRESH: Duration = Duration::from_secs(5);
/// Se la tastiera non c'e' si riprova piu' di rado: cercarla interroga tutti i dispositivi HID.
const RETRY: Duration = Duration::from_secs(10);
const LEDS_PER_PACKET: usize = 15;

pub type Rgb = [u8; 3];
/// Report HID: byte 0 = numero del report (sempre 0), poi 64 byte di dati.
pub type Packet = [u8; 65];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct KbProfile {
    pub nome: String,
    /// Luminosita' 0-100, applicata ai colori prima di inviarli.
    pub luminosita: u8,
    /// Codice del LED -> colore "#rrggbb".
    pub tasti: BTreeMap<u8, String>,
}

impl Default for KbProfile {
    fn default() -> Self {
        Self { nome: String::new(), luminosita: 100, tasti: BTreeMap::new() }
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
    /// Colori da tenere sulla tastiera, se l'app la gestisce.
    fn active_leds(&self) -> Option<Vec<(u8, Rgb)>> {
        if !self.gestita {
            return None;
        }
        self.profili.iter().find(|p| p.nome == self.attivo).map(|p| p.leds())
    }
}

impl KbProfile {
    pub fn leds(&self) -> Vec<(u8, Rgb)> {
        let lum = u32::from(self.luminosita.min(100));
        self.tasti
            .iter()
            .filter_map(|(led, hex)| Some((*led, parse_hex(hex)?.map(|c| (u32::from(c) * lum / 100) as u8))))
            .collect()
    }
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn packet(data: &[u8]) -> Packet {
    let mut p = [0u8; 65];
    p[1..=data.len()].copy_from_slice(data);
    p
}

/// Pacchetti che impostano subito il colore dei LED indicati.
pub fn direct_packets(leds: &[(u8, Rgb)]) -> Vec<Packet> {
    leds.chunks(LEDS_PER_PACKET)
        .map(|chunk| {
            let mut d = vec![0xC0, 0x81, chunk.len() as u8, 0x00];
            for (led, [r, g, b]) in chunk {
                d.extend([*led, *r, *g, *b]);
            }
            packet(&d)
        })
        .collect()
}

/// Colore unico e fisso, salvato nella memoria della tastiera: lo mostra appena accesa,
/// prima che l'app sia partita. Sostituisce l'effetto salvato li' in precedenza.
pub fn boot_color_packets([r, g, b]: Rgb) -> [Packet; 2] {
    // effetto 0 = fisso, luminosita' 100, un colore
    [packet(&[0x51, 0x2C, 0x00, 0x00, 0x00, 100, 0x00, 0x00, 0x02, r, g, b]), packet(&[0x50, 0x55])]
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

#[cfg(windows)]
mod hw {
    use super::*;
    use hidapi::{HidApi, HidDevice};

    const ASUS_VID: u16 = 0x0B05;
    const MODELS: [(u16, &str); 2] = [(0x18AA, "ASUS TUF Gaming K7"), (0x194B, "ASUS TUF Gaming K3")];
    const VENDOR_PAGE: u16 = 0xFF00;
    const INTERFACE: i32 = 1;

    pub struct Device {
        dev: HidDevice,
        pub info: KbInfo,
    }

    impl Device {
        /// Ok(None) = nessuna tastiera supportata collegata.
        pub fn open() -> Result<Option<Self>, String> {
            HidApi::disable_device_discovery();
            let mut api = HidApi::new().map_err(|e| e.to_string())?;
            api.reset_devices().map_err(|e| e.to_string())?;
            for (pid, nome) in MODELS {
                api.add_devices(ASUS_VID, pid).map_err(|e| e.to_string())?;
                let found = api
                    .device_list()
                    .find(|d| d.product_id() == pid && d.interface_number() == INTERFACE && d.usage_page() == VENDOR_PAGE);
                let Some(d) = found else { continue };
                let dev = d.open_device(&api).map_err(|e| format!("{nome} trovata ma non accessibile: {e}"))?;
                let mut me = Device { dev, info: KbInfo { nome: nome.into(), ..Default::default() } };
                me.info.firmware = me.ask(&[0x12, 0x00]).map(|r| format!("{:02X}.{:02X}.{:02X}", r[5], r[6], r[7]));
                me.info.layout = me.ask(&[0x12, 0x12]).map(|r| u16::from(r[4]) * 100 + u16::from(r[5]));
                return Ok(Some(me));
            }
            Ok(None)
        }

        /// Invia una domanda e restituisce la risposta, riconosciuta dai primi due byte.
        fn ask(&self, data: &[u8; 2]) -> Option<[u8; 65]> {
            self.write(&packet(data)).ok()?;
            for _ in 0..5 {
                let mut buf = [0u8; 65];
                if self.dev.read_timeout(&mut buf, 200).ok()? == 0 {
                    return None;
                }
                if buf[..2] == data[..] {
                    return Some(buf);
                }
            }
            None
        }

        fn write(&self, p: &Packet) -> Result<(), String> {
            // Svuota le risposte arretrate, poi scrive.
            let mut buf = [0u8; 65];
            for _ in 0..64 {
                if self.dev.read_timeout(&mut buf, 0).map_err(|e| e.to_string())? == 0 {
                    break;
                }
            }
            self.dev.write(p).map(|_| ()).map_err(|e| e.to_string())
        }

        /// Invia i pacchetti aspettando la conferma di ognuno (la tastiera ne perde se arrivano di fila).
        pub fn send(&self, packets: &[Packet]) -> Result<(), String> {
            let mut buf = [0u8; 65];
            for p in packets {
                self.write(p)?;
                let wait = if p[1] == 0x50 { 60 } else { 20 };
                self.dev.read_timeout(&mut buf, wait).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod hw {
    use super::*;

    pub struct Device {
        pub info: KbInfo,
    }

    impl Device {
        pub fn open() -> Result<Option<Self>, String> {
            Err("Disponibile solo su Windows".into())
        }
        pub fn send(&self, _packets: &[Packet]) -> Result<(), String> {
            Err("Disponibile solo su Windows".into())
        }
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
    let mut dev: Option<hw::Device> = None;
    let mut error: Option<String> = None;
    let mut apply = true;
    loop {
        if apply {
            if let Some(leds) = config.active_leds() {
                error = push(&mut dev, &direct_packets(&leds)).err();
            }
        }
        let msg = if config.gestita {
            match rx.recv_timeout(if dev.is_some() { REFRESH } else { RETRY }) {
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

fn serve(cmd: Cmd, dev: &mut Option<hw::Device>, error: &mut Option<String>) {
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

fn ensure(dev: &mut Option<hw::Device>) -> Result<(), String> {
    if dev.is_none() {
        *dev = hw::Device::open()?;
    }
    if dev.is_some() { Ok(()) } else { Err("Tastiera non trovata".into()) }
}

/// Invia; se la tastiera e' stata scollegata o il PC era in sospensione la riapre una volta.
fn push(dev: &mut Option<hw::Device>, packets: &[Packet]) -> Result<(), String> {
    let was_open = dev.is_some();
    ensure(dev)?;
    let Some(d) = dev.as_ref() else { return Err("Tastiera non trovata".into()) };
    let Err(e) = d.send(packets) else { return Ok(()) };
    *dev = None;
    if !was_open {
        return Err(e);
    }
    ensure(dev)?;
    let res = dev.as_ref().map_or(Err(e), |d| d.send(packets));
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
        assert_eq!(c.active_leds(), Some(vec![(24, [1, 2, 3])]));
        assert_eq!(serde_json::from_str::<KbConfig>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
        assert_eq!(KbConfig { gestita: false, ..c }.active_leds(), None);
    }

    #[test]
    fn boot_color() {
        let [set, save] = boot_color_packets([1, 2, 3]);
        assert_eq!(set[..13], [0, 0x51, 0x2C, 0, 0, 0, 100, 0, 0, 2, 1, 2, 3]);
        assert_eq!(save[..3], [0, 0x50, 0x55]);
    }
}
