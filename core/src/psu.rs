//! Impostazioni dell'alimentatore Corsair HXi/RMi lette via USB: protezione della +12 V
//! (linea unica o divisa) e controllo della ventola. Le misure arrivano da LibreHardwareMonitor.
//!
//! Solo lettura. LHM interroga lo stesso dispositivo ogni secondo: qui si usano soltanto comandi
//! che non cambiano la linea selezionata (comando 00), altrimenti LHM leggerebbe la linea sbagliata.

use crate::hid::{packet, Hid};
use serde::Serialize;

const CORSAIR_VID: u16 = 0x1B1C;
/// HX550i-HX1200i, HX1000i 2022, HX1500i, RM550i-RM1000i: gli stessi che LHM riconosce.
const PIDS: [u16; 13] =
    [0x1C03, 0x1C04, 0x1C05, 0x1C06, 0x1C07, 0x1C08, 0x1C1E, 0x1C1F, 0x1C09, 0x1C0A, 0x1C0B, 0x1C0C, 0x1C0D];
const OCP_MODE: u8 = 0xD8;
const FAN_MODE: u8 = 0xF0;

/// Un campo e' None se l'alimentatore non risponde o risponde un valore sconosciuto.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct PsuInfo {
    /// true = linea +12 V unica (single rail), false = divisa (multi rail)
    pub single_rail: Option<bool>,
    /// true = ventola gestita dall'alimentatore, false = velocita' fissa
    pub fan_auto: Option<bool>,
}

fn decode(ocp: Option<u8>, fan: Option<u8>) -> PsuInfo {
    PsuInfo {
        single_rail: match ocp {
            Some(1) => Some(true),
            Some(2) => Some(false),
            _ => None,
        },
        fan_auto: match fan {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        },
    }
}

/// Ok(None) se non c'e' un alimentatore Corsair collegato via USB.
pub fn read() -> Result<Option<PsuInfo>, String> {
    let Some(hid) = Hid::open_any(CORSAIR_VID, &PIDS)? else { return Ok(None) };
    // [lunghezza, comando]; la risposta ripete i due byte e poi da' il valore.
    let ask = |cmd: u8| (0..3).find_map(|_| hid.ask(&packet(0, &[3, cmd]), &[3, cmd])).map(|r| r[2]);
    Ok(Some(decode(ask(OCP_MODE), ask(FAN_MODE))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        assert_eq!(decode(Some(1), Some(0)), PsuInfo { single_rail: Some(true), fan_auto: Some(true) });
        assert_eq!(decode(Some(2), Some(1)), PsuInfo { single_rail: Some(false), fan_auto: Some(false) });
        assert_eq!(decode(Some(0), None), PsuInfo::default());
    }
}
