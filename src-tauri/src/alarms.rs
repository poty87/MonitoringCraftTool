//! Allarmi sui sensori della dashboard.
//!
//! Le regole arrivano dall'interfaccia (soglia "sopra" o "sotto" un valore). Il controllo gira
//! nel thread di campionamento, quindi funziona anche con la finestra nascosta nella tray.
//! Quando un allarme scatta parte una notifica di Windows, ripetuta ogni minuto finche' la
//! condizione resta vera e l'allarme non viene posticipato dall'app.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Ogni quanto ripetere la notifica di un allarme ancora attivo e non posticipato.
const REPEAT: Duration = Duration::from_secs(60);

#[derive(Deserialize, Clone, Debug)]
pub struct AlarmRule {
    pub id: String,
    /// ">" = scatta quando il valore e' maggiore o uguale alla soglia, "<" = minore o uguale.
    pub op: String,
    pub value: f64,
    /// Testo per la notifica, es. "RTX 4080 SUPER - GPU Memory Junction".
    pub label: String,
    /// Soglia gia' formattata con l'unita', es. "80 °C".
    pub value_text: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct AlarmStatus {
    pub id: String,
    pub active: bool,
    /// Millisecondi epoch fino a cui l'allarme e' posticipato.
    pub snoozed_until: Option<i64>,
    /// Millisecondi epoch dell'ultima volta in cui e' scattato.
    pub since: Option<i64>,
}

#[derive(Default)]
struct State {
    active: bool,
    since: Option<i64>,
    last_notify: Option<Instant>,
}

/// Una notifica da mostrare.
pub struct Fire {
    pub title: String,
    pub body: String,
}

#[derive(Default)]
pub struct Alarms {
    rules: Vec<AlarmRule>,
    state: HashMap<String, State>,
    /// Posticipi per regola, tenuti a parte dallo stato: se il valore rientra e poi supera di
    /// nuovo la soglia durante il posticipo, l'allarme resta in silenzio fino alla scadenza.
    snoozed: HashMap<String, (Instant, i64)>,
}

impl Alarms {
    pub fn set_rules(&mut self, rules: Vec<AlarmRule>) {
        self.state.retain(|id, _| rules.iter().any(|r| &r.id == id));
        self.snoozed.retain(|id, _| rules.iter().any(|r| &r.id == id));
        self.rules = rules;
    }

    /// Posticipa un allarme (o tutti, con `id` = None) di `minutes` minuti.
    pub fn snooze(&mut self, id: Option<&str>, minutes: u64, now_ms: i64) {
        let until = (Instant::now() + Duration::from_secs(minutes * 60), now_ms + minutes as i64 * 60_000);
        for (k, st) in self.state.iter() {
            if id.is_none_or(|i| i == k) && st.active {
                self.snoozed.insert(k.clone(), until);
            }
        }
    }

    /// Controlla le regole sul campione attuale. Restituisce lo stato di ogni allarme e le
    /// notifiche da mostrare adesso.
    pub fn check(&mut self, now_ms: i64, value: impl Fn(&str) -> Option<f64>) -> (Vec<AlarmStatus>, Vec<Fire>) {
        let now = Instant::now();
        let mut out = Vec::with_capacity(self.rules.len());
        let mut fire = Vec::new();
        for r in &self.rules {
            let st = self.state.entry(r.id.clone()).or_default();
            let v = value(&r.id).filter(|v| v.is_finite());
            // Isteresi: per spegnersi il valore deve rientrare di un margine (2%, almeno 0,5),
            // cosi' un valore che oscilla sulla soglia non accende e spegne di continuo.
            let margin = (r.value.abs() * 0.02).max(0.5);
            let (on, off) = match (r.op.as_str(), v) {
                (">", Some(v)) => (v >= r.value, v < r.value - margin),
                ("<", Some(v)) => (v <= r.value, v > r.value + margin),
                _ => (false, false),
            };
            if !st.active && on {
                st.active = true;
                st.since = Some(now_ms);
                st.last_notify = None;
            } else if st.active && off {
                *st = State::default();
            }
            if self.snoozed.get(&r.id).is_some_and(|(t, _)| now >= *t) {
                self.snoozed.remove(&r.id);
                st.last_notify = None; // finito il posticipo, avvisa di nuovo subito
            }
            let snoozed = self.snoozed.get(&r.id).map(|(_, ms)| *ms);
            if st.active && snoozed.is_none() && st.last_notify.is_none_or(|t| now.duration_since(t) >= REPEAT) {
                st.last_notify = Some(now);
                let verb = if r.op == "<" { "sotto" } else { "sopra" };
                fire.push(Fire {
                    title: format!("Allarme: {}", r.label),
                    body: format!(
                        "Valore {} la soglia di {}. Apri MonitoringCraftTool per posticiparlo.",
                        verb, r.value_text
                    ),
                });
            }
            out.push(AlarmStatus {
                id: r.id.clone(),
                active: st.active,
                snoozed_until: snoozed,
                since: st.since,
            });
        }
        (out, fire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(op: &str, value: f64) -> AlarmRule {
        AlarmRule { id: "t".into(), op: op.into(), value, label: "VRAM".into(), value_text: format!("{value} °C") }
    }

    #[test]
    fn fires_snoozes_and_clears() {
        let mut a = Alarms::default();
        a.set_rules(vec![rule(">", 80.0)]);
        let (s, f) = a.check(0, |_| Some(79.0));
        assert!(!s[0].active && f.is_empty());
        let (s, f) = a.check(1, |_| Some(80.0));
        assert!(s[0].active && f.len() == 1);
        // ancora attivo: niente nuova notifica prima di un minuto
        let (_, f) = a.check(2, |_| Some(81.0));
        assert!(f.is_empty());
        a.snooze(None, 15, 3);
        let (s, f) = a.check(4, |_| Some(85.0));
        assert!(s[0].active && s[0].snoozed_until == Some(3 + 15 * 60_000) && f.is_empty());
        // dentro il margine di isteresi resta attivo, sotto si spegne
        let (s, _) = a.check(5, |_| Some(79.0));
        assert!(s[0].active);
        let (s, _) = a.check(6, |_| Some(78.0));
        assert!(!s[0].active);
        // se torna sopra la soglia durante il posticipo resta in silenzio
        let (s, f) = a.check(7, |_| Some(90.0));
        assert!(s[0].active && s[0].snoozed_until.is_some() && f.is_empty());
    }

    #[test]
    fn snooze_expires_and_notifies_again() {
        let mut a = Alarms::default();
        a.set_rules(vec![rule(">", 80.0)]);
        a.check(0, |_| Some(90.0));
        // posticipo gia' scaduto (0 minuti): la notifica riparte subito
        a.snooze(Some("t"), 0, 1);
        let (s, f) = a.check(2, |_| Some(90.0));
        assert!(s[0].active && s[0].snoozed_until.is_none() && f.len() == 1);
    }

    #[test]
    fn below_threshold_and_missing_value() {
        let mut a = Alarms::default();
        a.set_rules(vec![rule("<", 500.0)]);
        let (s, f) = a.check(0, |_| None);
        assert!(!s[0].active && f.is_empty());
        let (s, f) = a.check(1, |_| Some(300.0));
        assert!(s[0].active && f.len() == 1);
    }
}
