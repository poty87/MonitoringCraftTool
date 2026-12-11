//! Curve delle ventole: ogni profilo assegna a una o piu' ventole controllabili
//! (sensori "Control" di LibreHardwareMonitor: scheda madre e GPU) una curva
//! temperatura -> velocita' %, calcolata a ogni campione e inviata a LHM.
//! Le ventole che il profilo non nomina restano al controllo del BIOS / della scheda.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FanCurve {
    /// Sensore di temperatura che guida la ventola (id del catalogo).
    pub sensore: String,
    /// Punti (temperatura °C, velocita' %), in ordine di temperatura.
    pub punti: Vec<(f64, f64)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FanProfile {
    pub nome: String,
    /// id della ventola (sensore Control, es. "lhm:/lpc/nct6798d/0/control/1") -> curva
    pub ventole: HashMap<String, FanCurve>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FanConfig {
    /// Profilo attivo; vuoto = tutte le ventole al BIOS.
    pub attivo: String,
    pub profili: Vec<FanProfile>,
}

/// Velocita' minima consentita: sotto si rischia che alcune ventole si fermino.
pub const MIN_PCT: f64 = 15.0;

/// Interpola la curva; sotto il primo punto vale il primo, sopra l'ultimo vale l'ultimo.
pub fn interpolate(points: &[(f64, f64)], t: f64) -> f64 {
    let mut p: Vec<(f64, f64)> = points.to_vec();
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    let v = match p.as_slice() {
        [] => 100.0,
        [only] => only.1,
        _ if t <= p[0].0 => p[0].1,
        _ if t >= p[p.len() - 1].0 => p[p.len() - 1].1,
        _ => {
            let i = p.windows(2).position(|w| t >= w[0].0 && t <= w[1].0).unwrap_or(0);
            let (a, b) = (p[i], p[i + 1]);
            if (b.0 - a.0).abs() < f64::EPSILON { b.1 } else { a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0) }
        }
    };
    v.clamp(MIN_PCT, 100.0)
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct FanState {
    pub id: String,
    pub target: f64,
    pub temp: Option<f64>,
}

/// Applica il profilo attivo. Per non far "pompare" le ventole: sale subito,
/// scende al massimo di 2 punti % al secondo e invia a LHM solo i cambi di almeno 1%.
pub struct FanEngine {
    pub config: FanConfig,
    current: HashMap<String, f64>,
    last: Option<Instant>,
    /// Ventole impostate da noi che vanno restituite al BIOS.
    to_release: Vec<String>,
}

impl FanEngine {
    pub fn new(config: FanConfig) -> Self {
        Self { config, current: HashMap::new(), last: None, to_release: vec![] }
    }

    pub fn active(&self) -> Option<&FanProfile> {
        if self.config.attivo.is_empty() {
            return None;
        }
        self.config.profili.iter().find(|p| p.nome == self.config.attivo)
    }

    /// Cambia configurazione: le ventole non piu' controllate tornano al BIOS al prossimo giro.
    pub fn set_config(&mut self, config: FanConfig) {
        self.config = config;
        let keep: Vec<String> = self.active().map(|p| p.ventole.keys().cloned().collect()).unwrap_or_default();
        let drop: Vec<String> = self.current.keys().filter(|k| !keep.contains(k)).cloned().collect();
        for k in drop {
            self.current.remove(&k);
            self.to_release.push(k);
        }
    }

    /// Calcola le velocita' e restituisce (id, Some(%)) da impostare o (id, None) da
    /// restituire al BIOS. `value` legge il valore attuale di un sensore del catalogo.
    pub fn tick(&mut self, value: impl Fn(&str) -> Option<f64>) -> (Vec<(String, Option<f64>)>, Vec<FanState>) {
        let now = Instant::now();
        let dt = self.last.map(|t| now.duration_since(t)).unwrap_or(Duration::from_secs(1)).as_secs_f64().min(5.0);
        self.last = Some(now);
        let mut out: Vec<(String, Option<f64>)> = self.to_release.drain(..).map(|k| (k, None)).collect();
        let mut states = vec![];
        let Some(profile) = self.active().cloned() else { return (out, states) };
        for (id, curve) in &profile.ventole {
            let temp = value(&curve.sensore).filter(|t| t.is_finite() && *t > -50.0 && *t < 150.0);
            // Senza temperatura (sensore sparito) la ventola va al massimo.
            let want = temp.map(|t| interpolate(&curve.punti, t)).unwrap_or(100.0);
            let prev = self.current.get(id).copied();
            let next = match prev {
                Some(p) if want < p => (p - 2.0 * dt).max(want),
                _ => want,
            };
            let v = next.round();
            if prev.is_none_or(|p| p.round() != v) {
                out.push((id.clone(), Some(v)));
            }
            self.current.insert(id.clone(), next);
            states.push(FanState { id: id.clone(), target: next, temp });
        }
        (out, states)
    }

    /// Tutte le ventole controllate da restituire al BIOS (uscita dall'app).
    pub fn release_all(&mut self) -> Vec<String> {
        let mut v: Vec<String> = self.current.drain().map(|(k, _)| k).collect();
        v.append(&mut self.to_release);
        v
    }

    /// Ripete l'impostazione di tutte le ventole (per esempio dopo un riavvio di LHM).
    pub fn resend(&mut self) {
        self.current.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interp() {
        let p = [(30.0, 25.0), (60.0, 55.0), (80.0, 100.0)];
        assert_eq!(interpolate(&p, 20.0), 25.0);
        assert_eq!(interpolate(&p, 45.0), 40.0);
        assert_eq!(interpolate(&p, 90.0), 100.0);
        assert_eq!(interpolate(&[(30.0, 5.0)], 30.0), MIN_PCT);
    }

    #[test]
    fn engine() {
        let mut prof = FanProfile { nome: "A".into(), ..Default::default() };
        prof.ventole.insert("f1".into(), FanCurve { sensore: "t".into(), punti: vec![(30.0, 30.0), (70.0, 100.0)] });
        let mut e = FanEngine::new(FanConfig { attivo: "A".into(), profili: vec![prof] });
        let (set, _) = e.tick(|_| Some(70.0));
        assert_eq!(set, vec![("f1".to_string(), Some(100.0))]);
        // la temperatura scende: la ventola cala gradualmente
        let (set, st) = e.tick(|_| Some(30.0));
        assert!(st[0].target > 90.0);
        assert!(set.iter().all(|s| s.1.unwrap() > 90.0));
        // sensore sparito: massimo
        let (_, st) = e.tick(|_| None);
        assert_eq!(st[0].target, 100.0);
        // profilo spento: la ventola torna al BIOS
        e.set_config(FanConfig { attivo: String::new(), profili: vec![] });
        let (set, _) = e.tick(|_| Some(30.0));
        assert_eq!(set, vec![("f1".to_string(), None)]);
    }
}
