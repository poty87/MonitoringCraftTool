//! Accesso HID alle periferiche ASUS con luci: apertura, domande e invio di pacchetti da 65 byte
//! (il primo e' il numero del report).

pub type Rgb = [u8; 3];
pub type Packet = [u8; 65];

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

pub fn scale(c: Rgb, percent: u8) -> Rgb {
    c.map(|v| (u32::from(v) * u32::from(percent.min(100)) / 100) as u8)
}

/// Percentuale di una luminosita' gia' in percentuale.
pub fn dim(value: u8, percent: u8) -> u8 {
    (u16::from(value.min(100)) * u16::from(percent.min(100)) / 100) as u8
}

/// Come `dim`, per i dispositivi con 5 livelli (0, 25, 50, 75, 100): spento solo se lo era gia'.
pub fn dim_level(value: u8, percent: u8) -> u8 {
    let level = |v: u8| (v.min(100) + 12) / 25 * 25;
    if level(value) == 0 { 0 } else { level(dim(value, percent)).max(25) }
}

/// Pacchetto con il numero di report indicato, completato con zeri.
pub fn packet(report: u8, data: &[u8]) -> Packet {
    let mut p = [0u8; 65];
    p[0] = report;
    p[1..=data.len()].copy_from_slice(data);
    p
}

/// Come riconoscere l'interfaccia giusta di un dispositivo.
pub struct Model {
    pub pid: u16,
    pub nome: &'static str,
    pub interface: i32,
    pub usage_page: u16,
}

#[cfg(windows)]
mod imp {
    use super::{Model, Packet};
    use hidapi::{HidApi, HidDevice};

    const ASUS_VID: u16 = 0x0B05;

    pub struct Hid(HidDevice);

    impl Hid {
        /// Apre il primo modello collegato; Ok(None) se non ce n'e' nessuno.
        pub fn open(models: &'static [Model]) -> Result<Option<(Self, &'static Model)>, String> {
            HidApi::disable_device_discovery();
            let mut api = HidApi::new().map_err(|e| e.to_string())?;
            api.reset_devices().map_err(|e| e.to_string())?;
            for m in models {
                api.add_devices(ASUS_VID, m.pid).map_err(|e| e.to_string())?;
                let found = api
                    .device_list()
                    .find(|d| d.product_id() == m.pid && d.interface_number() == m.interface && d.usage_page() == m.usage_page);
                if let Some(d) = found {
                    let dev = d.open_device(&api).map_err(|e| format!("{} trovato ma non accessibile: {e}", m.nome))?;
                    return Ok(Some((Hid(dev), m)));
                }
            }
            Ok(None)
        }

        /// Apre il primo dispositivo collegato fra quelli indicati, quando ha una sola interfaccia.
        pub fn open_any(vid: u16, pids: &[u16]) -> Result<Option<Self>, String> {
            HidApi::disable_device_discovery();
            let mut api = HidApi::new().map_err(|e| e.to_string())?;
            api.reset_devices().map_err(|e| e.to_string())?;
            api.add_devices(vid, 0).map_err(|e| e.to_string())?;
            let found = api.device_list().find(|d| pids.contains(&d.product_id()));
            found.map(|d| d.open_device(&api).map(Hid).map_err(|e| e.to_string())).transpose()
        }

        /// Invia una domanda e restituisce la prima risposta che inizia con `prefix`.
        pub fn ask(&self, question: &Packet, prefix: &[u8]) -> Option<Packet> {
            self.write(question).ok()?;
            for _ in 0..5 {
                let mut buf = [0u8; 65];
                if self.0.read_timeout(&mut buf, 200).ok()? == 0 {
                    return None;
                }
                if buf.starts_with(prefix) {
                    return Some(buf);
                }
            }
            None
        }

        pub fn write(&self, p: &Packet) -> Result<(), String> {
            // Svuota le risposte arretrate, poi scrive.
            let mut buf = [0u8; 65];
            for _ in 0..64 {
                if self.0.read_timeout(&mut buf, 0).map_err(|e| e.to_string())? == 0 {
                    break;
                }
            }
            self.0.write(p).map(|_| ()).map_err(|e| e.to_string())
        }

        /// Invia i pacchetti lasciando fra l'uno e l'altro il tempo di una risposta
        /// (i dispositivi ne perdono se arrivano di fila).
        pub fn send(&self, packets: &[Packet]) -> Result<(), String> {
            let mut buf = [0u8; 65];
            for p in packets {
                self.write(p)?;
                let wait = if p[1] == 0x50 { 60 } else { 20 }; // 50 = salva in memoria, piu' lento
                self.0.read_timeout(&mut buf, wait).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Model, Packet};

    pub struct Hid;

    impl Hid {
        pub fn open(_models: &'static [Model]) -> Result<Option<(Self, &'static Model)>, String> {
            Err("Disponibile solo su Windows".into())
        }
        pub fn open_any(_vid: u16, _pids: &[u16]) -> Result<Option<Self>, String> {
            Err("Disponibile solo su Windows".into())
        }
        pub fn ask(&self, _question: &Packet, _prefix: &[u8]) -> Option<Packet> {
            None
        }
        pub fn write(&self, _p: &Packet) -> Result<(), String> {
            Err("Disponibile solo su Windows".into())
        }
        pub fn send(&self, _packets: &[Packet]) -> Result<(), String> {
            Err("Disponibile solo su Windows".into())
        }
    }
}

pub use imp::Hid;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_hex("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_hex("#12345é"), None);
        assert_eq!(parse_hex("rosso"), None);
        assert_eq!(scale([255, 128, 0], 50), [127, 64, 0]);
    }
}
