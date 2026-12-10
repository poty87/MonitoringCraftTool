//! Storico in memoria degli ultimi N campioni di ogni sensore (buffer circolare).

use serde::Serialize;
use std::collections::{HashMap, VecDeque};

pub struct History {
    cap: usize,
    t: VecDeque<i64>,
    series: HashMap<String, (VecDeque<f32>, usize)>, // valori, campioni consecutivi mancanti
}

#[derive(Serialize)]
pub struct HistoryOut {
    pub t: Vec<i64>,
    pub series: HashMap<String, Vec<Option<f32>>>,
}

impl History {
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(10), t: VecDeque::new(), series: HashMap::new() }
    }

    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    pub fn push<'a>(&mut self, t: i64, samples: impl Iterator<Item = (&'a str, f64)>) {
        let full = self.t.len() >= self.cap;
        if full {
            self.t.pop_front();
        }
        self.t.push_back(t);
        let n = self.t.len();
        for (_, (v, missing)) in self.series.iter_mut() {
            if full {
                v.pop_front();
            }
            v.push_back(f32::NAN);
            *missing += 1;
        }
        for (id, val) in samples {
            let entry = self.series.entry(id.to_string()).or_insert_with(|| {
                let mut v = VecDeque::with_capacity(self.cap);
                v.resize(n, f32::NAN);
                (v, 0)
            });
            if let Some(last) = entry.0.back_mut() {
                *last = val as f32;
            }
            entry.1 = 0;
        }
        let cap = self.cap;
        self.series.retain(|_, (_, missing)| *missing < cap);
    }

    /// Ultimi `last` campioni (o tutti) dei sensori richiesti.
    pub fn get(&self, ids: &[String], last: Option<usize>) -> HistoryOut {
        let n = self.t.len();
        let from = last.map_or(0, |l| n.saturating_sub(l));
        HistoryOut {
            t: self.t.iter().skip(from).copied().collect(),
            series: ids
                .iter()
                .filter_map(|id| {
                    self.series.get(id).map(|(v, _)| {
                        (id.clone(), v.iter().skip(from).map(|x| if x.is_nan() { None } else { Some(*x) }).collect())
                    })
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_buffer() {
        let mut h = History::new(10);
        for i in 0..15 {
            let mut s = vec![("a", i as f64)];
            if i >= 12 {
                s.push(("b", 1.0));
            }
            h.push(i, s.into_iter());
        }
        let o = h.get(&["a".into(), "b".into()], None);
        assert_eq!(o.t.len(), 10);
        assert_eq!(o.series["a"][0], Some(5.0));
        assert_eq!(o.series["b"].len(), 10);
        assert_eq!(o.series["b"][6], None);
        assert_eq!(o.series["b"][9], Some(1.0));
    }
}
