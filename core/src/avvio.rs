//! Scelta "Avvia con il computer". Windows la tiene nella voce Run del registro, che si perde quando
//! si installa a mano sopra una versione precedente (l'installer prima la disinstalla): una copia su
//! file permette di rimetterla al primo avvio del programma nuovo.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub attivo: bool,
    /// Data del programma (secondi) quando la scelta e' stata salvata.
    pub programma: u64,
}

impl Saved {
    /// La voce manca perche' il programma e' stato reinstallato? Con lo stesso programma l'ha tolta
    /// qualcuno di proposito e resta cosi'.
    pub fn lost(&self, programma: u64, entry_present: bool) -> bool {
        self.attivo && !entry_present && self.programma != programma
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_only_after_a_reinstall() {
        let on = Saved { attivo: true, programma: 10 };
        assert!(on.lost(20, false));
        assert!(!on.lost(10, false)); // tolta a mano
        assert!(!on.lost(20, true)); // c'e' ancora, o spenta da Gestione attivita'
        assert!(!Saved { attivo: false, programma: 10 }.lost(20, false));
        assert!(!Saved::default().lost(20, false));
    }
}
