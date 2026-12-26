//! Effetti di luce calcolati dall'app: dal tempo e dai colori scelti al colore di ogni LED.

use crate::hid::{scale, Rgb};
use std::f64::consts::{PI, TAU};
use std::sync::atomic::{AtomicU32, Ordering};

/// Temperatura della CPU in decimi di grado (0 = sconosciuta), per l'effetto "temperatura".
static CPU_TEMP: AtomicU32 = AtomicU32::new(0);

pub fn set_cpu_temp(celsius: Option<f64>) {
    CPU_TEMP.store(celsius.map_or(0, |t| (t.clamp(0.0, 150.0) * 10.0) as u32), Ordering::Relaxed);
}

/// Un effetto su una fila di LED.
pub struct Effect<'a> {
    pub name: &'a str,
    /// Colori scelti; vuoto = quelli propri dell'effetto (arcobaleno, fiamme, blu-verde-rosso).
    pub palette: Vec<Rgb>,
    pub brightness: u8,
    /// Durata di un ciclo in secondi.
    pub period: f64,
    /// Numero di LED dopo cui il disegno si ripete.
    pub length: usize,
    pub reverse: bool,
}

/// Durata di un ciclo per ogni velocita', da molto lenta a molto veloce. None = effetto sconosciuto.
pub fn periods(name: &str) -> Option<[f64; 5]> {
    Some(match name {
        "respiro" => [12.0, 8.0, 5.0, 3.0, 1.5],
        "lampeggio" => [4.0, 2.5, 1.5, 0.8, 0.5],
        "ciclo" => [90.0, 45.0, 20.0, 10.0, 5.0],
        "arcobaleno" | "onda" | "scorrimento" => [15.0, 9.0, 5.0, 3.0, 1.5],
        "inseguimento" => [8.0, 5.0, 3.0, 1.8, 1.0],
        "rimbalzo" => [10.0, 6.0, 4.0, 2.5, 1.5],
        "riempimento" => [12.0, 8.0, 5.0, 3.0, 1.5],
        "stelle" => [8.0, 5.0, 3.0, 2.0, 1.0],
        "fuoco" => [1.5, 1.0, 0.6, 0.35, 0.2],
        // Non si muovono: la velocita' non conta.
        "fisso" | "temperatura" => [1.0; 5],
        _ => return None,
    })
}

/// Effetti che esistono solo nell'app: i dispositivi non li sanno eseguire.
pub fn app_only(name: &str) -> bool {
    matches!(name, "scorrimento" | "rimbalzo" | "riempimento" | "stelle" | "fuoco" | "temperatura")
}

/// Effetti fermi, da rimandare solo ogni tanto.
pub fn still(name: &str) -> bool {
    matches!(name, "fisso" | "temperatura")
}

/// Effetti che senza colori scelti usano i propri.
pub fn own_colors(name: &str) -> bool {
    matches!(name, "ciclo" | "arcobaleno" | "onda" | "fuoco" | "temperatura")
}

fn dim(c: Rgb, k: f64) -> Rgb {
    c.map(|v| (f64::from(v) * k.clamp(0.0, 1.0)).round() as u8)
}

fn mix(a: Rgb, b: Rgb, k: f64) -> Rgb {
    std::array::from_fn(|i| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * k).round() as u8)
}

/// Colore pieno per una tinta da 0 a 1 (rosso, verde, blu, rosso).
pub fn hue(h: f64) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let v = |n: f64| {
        let k = (n + h) % 6.0;
        (255.0 * (1.0 - k.min(4.0 - k).clamp(0.0, 1.0))).round() as u8
    };
    [v(5.0), v(3.0), v(1.0)]
}

/// Numero casuale fra 0 e 1, sempre uguale per la stessa coppia.
fn random(a: i64, b: i64) -> f64 {
    let mut x = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

impl Effect<'_> {
    fn pick(&self, n: f64) -> Rgb {
        self.palette.get((n as i64).rem_euclid(self.palette.len().max(1) as i64) as usize).copied().unwrap_or([0; 3])
    }

    /// Sfumatura continua fra i colori, che torna al primo.
    fn blend(&self, x: f64) -> Rgb {
        if self.palette.is_empty() {
            return scale(hue(x), self.brightness);
        }
        let x = x.rem_euclid(1.0) * self.palette.len() as f64;
        mix(self.pick(x.floor()), self.pick(x.floor() + 1.0), x.fract())
    }

    /// Sfumatura dal primo all'ultimo colore, con x da 0 a 1.
    fn ramp(&self, own: [Rgb; 3], x: f64) -> Rgb {
        let own = own.map(|c| scale(c, self.brightness));
        let p = if self.palette.is_empty() { &own[..] } else { &self.palette[..] };
        let x = x.clamp(0.0, 1.0) * (p.len() - 1) as f64;
        let i = x.floor() as usize;
        mix(p[i], p[(i + 1).min(p.len() - 1)], x.fract())
    }

    /// Colore del LED `led` al tempo `t` (secondi).
    pub fn color(&self, led: usize, t: f64) -> Rgb {
        let turn = t / self.period;
        let phase = turn.rem_euclid(1.0);
        let length = self.length.max(1);
        let at = if self.reverse { length - 1 - led % length } else { led % length };
        let along = at as f64 / length as f64;
        let colors = self.palette.len().max(1) as f64;
        match self.name {
            "fisso" => self.pick((along * colors).floor()),
            "respiro" => dim(self.pick(turn.floor()), (1.0 - (phase * TAU).cos()) / 2.0),
            "lampeggio" => dim(self.pick(turn.floor()), if phase < 0.5 { 1.0 } else { 0.0 }),
            "ciclo" => self.blend(phase),
            "arcobaleno" => self.blend(phase - along),
            "onda" => dim(self.blend(t / (self.period * 6.0)), (1.0 + ((phase - along) * TAU).cos()) / 2.0),
            // Una testa luminosa con la scia che sfuma; ogni passaggio ha il colore successivo.
            "inseguimento" => dim(self.pick((turn - along).floor()), 1.0 - (phase - along).rem_euclid(1.0) * 2.0),
            // Fasce di colore pieno in movimento; con un colore solo si alternano al buio.
            "scorrimento" => {
                let x = (along - phase).rem_euclid(1.0);
                if self.palette.len() < 2 { dim(self.pick(0.0), if x < 0.5 { 1.0 } else { 0.0 }) } else { self.pick((x * colors).floor()) }
            }
            // Un punto che va avanti e indietro; cambia colore a ogni estremo.
            "rimbalzo" => {
                let place = (1.0 - (phase * 2.0 - 1.0).abs()) * (length - 1) as f64;
                let width = (length as f64 / 6.0).max(1.0);
                dim(self.pick((turn * 2.0).floor()), 1.0 - (at as f64 - place).abs() / width)
            }
            // Il colore nuovo copre il precedente un LED alla volta; con uno solo si riempie e si svuota.
            "riempimento" => {
                let n = if self.palette.len() < 2 { 2.0 } else { colors };
                let color = |k: f64| if self.palette.len() < 2 && k.rem_euclid(n) >= 1.0 { [0; 3] } else { self.pick(k) };
                color(if along < phase { turn.floor() } else { turn.floor() - 1.0 })
            }
            // Ogni LED si accende e si spegne per conto suo.
            "stelle" => {
                let x = turn + random(led as i64, 0);
                let k = x.floor() as i64;
                let on = random(led as i64, k + 1) < 0.4;
                let c = self.pick((random(led as i64, -1 - k) * colors).floor());
                dim(c, if on { (x.fract() * PI).sin() } else { 0.0 })
            }
            "fuoco" => {
                let x = turn + random(led as i64, 0);
                let k = x.floor() as i64;
                let s = x.fract() * x.fract() * (3.0 - 2.0 * x.fract());
                let heat = random(led as i64, k + 1) * (1.0 - s) + random(led as i64, k + 2) * s;
                dim(self.ramp([[255, 20, 0], [255, 80, 0], [255, 170, 20]], heat), 0.25 + 0.75 * heat)
            }
            // Dal primo colore a 40 gradi all'ultimo a 85.
            "temperatura" => {
                let c = f64::from(CPU_TEMP.load(Ordering::Relaxed)) / 10.0;
                self.ramp([[0, 80, 255], [0, 255, 60], [255, 0, 0]], (c - 40.0) / 45.0)
            }
            _ => [0; 3],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rgb = [200, 0, 0];
    const G: Rgb = [0, 200, 0];
    const B: Rgb = [0, 0, 200];

    fn fx<'a>(name: &'a str, palette: &[Rgb]) -> Effect<'a> {
        Effect { name, palette: palette.to_vec(), brightness: 100, period: 2.0, length: 6, reverse: false }
    }

    fn row(e: &Effect, t: f64) -> Vec<Rgb> {
        (0..6).map(|i| e.color(i, t)).collect()
    }

    #[test]
    fn groups_and_direction() {
        let mut e = fx("fisso", &[R, G, B]);
        assert_eq!(row(&e, 0.0), [R, R, G, G, B, B]);
        assert_eq!(e.color(6, 0.0), R); // il disegno si ripete
        e.reverse = true;
        assert_eq!(row(&e, 9.0), [B, B, G, G, R, R]);
    }

    #[test]
    fn colors_take_turns() {
        let e = fx("respiro", &[R, G]);
        assert_eq!([e.color(0, 1.0), e.color(0, 3.0), e.color(0, 5.0), e.color(0, 2.0)], [R, G, R, [0; 3]]);
        let e = fx("lampeggio", &[R, G]);
        assert_eq!([e.color(0, 0.1), e.color(0, 1.1), e.color(0, 2.1)], [R, [0; 3], G]);
        let e = fx("inseguimento", &[R, G]);
        assert_eq!([e.color(0, 0.0), e.color(0, 2.0)], [R, G]);
    }

    #[test]
    fn blends() {
        let e = fx("ciclo", &[R, B]);
        assert_eq!([e.color(3, 0.0), e.color(3, 0.5), e.color(3, 1.0)], [R, [100, 0, 100], B]);
        assert_eq!(fx("ciclo", &[]).color(0, 0.0), [255, 0, 0]);
        assert_eq!(hue(1.0 / 6.0), [255, 255, 0]);
    }

    #[test]
    fn moving_patterns() {
        let e = fx("scorrimento", &[R, G]);
        assert_eq!(row(&e, 0.0), [R, R, R, G, G, G]);
        assert_eq!(row(&e, 1.0), [G, G, G, R, R, R]);
        let e = fx("rimbalzo", &[R]);
        assert_eq!((e.color(0, 0.0), e.color(5, 1.0), e.color(0, 1.0)), (R, R, [0; 3]));
        let e = fx("riempimento", &[R]);
        assert_eq!(row(&e, 1.0), [R, R, R, [0; 3], [0; 3], [0; 3]]);
        assert_eq!(row(&e, 3.0), [[0; 3], [0; 3], [0; 3], R, R, R]);
    }

    #[test]
    fn random_effects_stay_in_the_palette() {
        for t in 0..200 {
            let t = f64::from(t) * 0.13;
            for c in row(&fx("stelle", &[R, G]), t) {
                assert!(c[2] == 0 && (c[0] == 0 || c[1] == 0));
            }
            assert!(row(&fx("fuoco", &[R]), t).iter().all(|c| c[0] >= 49 && c[1] == 0));
        }
    }

    #[test]
    fn temperature() {
        let e = fx("temperatura", &[R, B]);
        set_cpu_temp(Some(30.0));
        assert_eq!(e.color(0, 0.0), R);
        set_cpu_temp(Some(62.5));
        assert_eq!(e.color(0, 0.0), [100, 0, 100]);
        set_cpu_temp(Some(95.0));
        assert_eq!(e.color(0, 0.0), B);
    }

    #[test]
    fn every_effect_has_a_period() {
        for n in ["fisso", "respiro", "lampeggio", "ciclo", "arcobaleno", "onda", "inseguimento", "scorrimento", "rimbalzo", "riempimento", "stelle", "fuoco", "temperatura"] {
            assert!(periods(n).is_some());
            for palette in [&[][..], &[R][..], &[R, G, B][..]] {
                for length in [0, 1, 60] {
                    let e = Effect { length, ..fx(n, palette) };
                    for i in 0..120 {
                        let _ = e.color(i, 1e6 + i as f64 / 7.0);
                    }
                }
            }
        }
        assert!(periods("spento").is_none());
    }
}
