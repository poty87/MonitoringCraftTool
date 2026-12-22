//! Consumo della GPU quando il driver NVIDIA restituisce un valore bloccato.
//!
//! "GPU Package" arriva da NVML. Su alcune schede (visto su una RTX 3090 dopo un
//! aggiornamento del BIOS) quel valore resta fermo anche a pieno carico, mentre la
//! percentuale "GPU Power", che LHM legge da NVAPI, continua a muoversi. La percentuale e'
//! riferita al limite di potenza di fabbrica, quindi: watt = percentuale x limite di fabbrica.
//! Su una registrazione con entrambi i valori funzionanti lo scarto medio e' sotto 1 W.

use crate::Collect;
use std::collections::HashMap;

/// Letture nuove di fila (percentuale cambiata) con i watt immobili prima di dirli bloccati.
/// Con il sensore sano, sotto carico, i watt si ripetono al massimo per 3 letture.
const STUCK_AFTER: u32 = 10;
/// Cambi del valore del driver, vicini alla stima, prima di tornare a fidarsi.
const TRUST_AFTER: u32 = 3;

#[derive(Default)]
struct State {
    raw: f64,
    pct: f64,
    frozen: u32,
    good: u32,
    stuck: bool,
}

#[derive(Default)]
pub struct PowerFix {
    gpus: HashMap<String, State>,
}

impl State {
    /// Aggiorna lo stato con una lettura e dice se il valore del driver e' da sostituire.
    fn update(&mut self, raw: f64, pct: f64, est: f64) -> bool {
        let far = (est - raw).abs() > f64::max(15.0, est * 0.15);
        let raw_moved = raw != self.raw;
        // Se nemmeno la percentuale cambia, LHM sta ripetendo l'ultima lettura: non dice nulla.
        let fresh = pct != self.pct;
        if raw_moved {
            self.frozen = 0;
            self.good = if far { 0 } else { self.good + 1 };
        } else if fresh {
            self.frozen = self.frozen.saturating_add(1);
            self.good = 0;
        }
        (self.raw, self.pct) = (raw, pct);
        if self.stuck {
            self.stuck = self.good < TRUST_AFTER;
        } else {
            self.stuck = far && self.frozen >= STUCK_AFTER;
        }
        self.stuck
    }
}

impl PowerFix {
    /// Corregge "GPU Package" nelle letture di LHM. `default_w` da' il limite di potenza di
    /// fabbrica della scheda con quel nome. Restituisce true se almeno un valore e' stimato.
    pub fn apply(&mut self, c: &mut Collect, default_w: impl Fn(&str) -> Option<f64>) -> bool {
        let mut fixed = false;
        for h in c.hardware.iter().filter(|h| h.id.starts_with("lhm:/gpu-nvidia")) {
            let find = |cat: &str, name: &str| {
                c.readings.iter().position(|r| r.meta.hw == h.id && r.meta.category == cat && r.meta.name == name)
            };
            let (Some(w), Some(p)) = (find("Power", "GPU Package"), find("Load", "GPU Power")) else { continue };
            let Some(limit) = default_w(&h.name) else { continue };
            let (raw, pct) = (c.readings[w].value, c.readings[p].value);
            let est = pct * limit / 100.0;
            if self.gpus.entry(h.id.clone()).or_default().update(raw, pct, est) {
                c.readings[w].value = (est * 10.0).round() / 10.0;
                fixed = true;
            }
        }
        fixed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind;

    const HW: &str = "lhm:/gpu-nvidia/0";

    fn step(f: &mut PowerFix, raw: f64, pct: f64) -> (f64, bool) {
        let mut c = Collect::default();
        c.hw(HW, "NVIDIA GeForce RTX 3090", kind::GPU, "LibreHardwareMonitor");
        c.add(HW, "Load", "GPU Power", "%", pct);
        c.add(HW, "Power", "GPU Package", "W", raw);
        let fixed = f.apply(&mut c, |_| Some(350.0));
        (c.readings[1].value, fixed)
    }

    #[test]
    fn stuck_value_is_replaced_and_then_trusted_again() {
        let mut f = PowerFix::default();
        for i in 0..STUCK_AFTER {
            assert_eq!(step(&mut f, 21.3, 90.0 + (i % 2) as f64), (21.3, false));
        }
        assert_eq!(step(&mut f, 21.3, 91.8), (321.3, true));
        // Il driver si muove ma resta lontano dal vero: si continua con la stima.
        assert_eq!(step(&mut f, 21.5, 90.0), (315.0, true));
        // Torna a funzionare: dopo qualche lettura coerente si usa di nuovo il driver.
        assert!(step(&mut f, 314.0, 90.0).1);
        assert!(step(&mut f, 316.0, 90.2).1);
        assert_eq!(step(&mut f, 317.0, 90.4), (317.0, false));
    }

    #[test]
    fn estimate_stays_on_when_load_drops_near_the_stuck_value() {
        let mut f = PowerFix::default();
        for i in 0..20 {
            step(&mut f, 21.3, 90.0 + (i % 2) as f64);
        }
        assert_eq!(step(&mut f, 21.3, 6.0), (21.0, true));
        assert_eq!(step(&mut f, 21.3, 8.0), (28.0, true));
    }

    #[test]
    fn healthy_or_repeated_readings_are_left_alone() {
        let mut f = PowerFix::default();
        // Watt che si muovono, anche con uno sfasamento momentaneo rispetto alla percentuale.
        for i in 0..50 {
            let raw = 340.0 + (i % 5) as f64;
            assert_eq!(step(&mut f, raw, if i % 7 == 0 { 34.0 } else { 98.0 }), (raw, false));
        }
        // LHM lento: la stessa lettura ripetuta non e' un sensore bloccato.
        for _ in 0..30 {
            assert_eq!(step(&mut f, 100.0, 95.0), (100.0, false));
        }
        // A riposo i watt possono restare uguali: la stima e' vicina, non si tocca nulla.
        for i in 0..30 {
            assert_eq!(step(&mut f, 25.0, 7.0 + (i % 2) as f64), (25.0, false));
        }
    }
}
