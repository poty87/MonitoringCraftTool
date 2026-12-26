//! Luci delle RAM con controller ENE (G.Skill Trident Z RGB e simili), attraverso il driver PawnIO.
//!
//! Il controller delle luci sta sullo stesso bus (SMBus) dei dati di configurazione dei moduli, la
//! SPD: scriverci per sbaglio puo' impedire l'avvio del PC. Tutte le operazioni passano da `Guard`:
//! - nessuna scrittura agli indirizzi 0x50-0x57, dove sta la SPD
//! - a 0x36 e 0x37 solo il comando standard che sceglie quale meta' della SPD leggere
//! - ai controller ENE solo i registri elencati, mai il salvataggio permanente
//! - alla prima risposta inattesa ci si ferma
//!
//! Registri ricavati dal protocollo documentato dal progetto OpenRGB. Serve l'amministratore.

#![cfg_attr(not(windows), allow(dead_code))]

use crate::hid::{parse_hex, scale, Rgb};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

// ----- configurazione

/// Posizioni di colore: i controller hanno in genere 5 LED.
pub const LED: usize = 5;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct RamConfig {
    pub gestita: bool,
    /// "fisso", "spento", "respiro", "lampeggio", "ciclo", "arcobaleno", "inseguimento"
    pub effetto: String,
    pub colori: [String; LED],
    pub luminosita: u8,
    /// Da 1 (molto lento) a 5 (molto veloce).
    pub velocita: u8,
}

impl Default for RamConfig {
    fn default() -> Self {
        Self { gestita: false, effetto: "fisso".into(), colori: std::array::from_fn(|_| "#ffffff".into()), luminosita: 100, velocita: 3 }
    }
}

/// Valori dei registri per una configurazione, uguali per tutti i moduli.
#[derive(Debug, PartialEq)]
struct Look {
    /// None = colori comandati direttamente; altrimenti l'effetto lo esegue il controller.
    mode: Option<u8>,
    speed: u8,
    colors: [Rgb; LED],
}

impl Look {
    fn new(c: &RamConfig) -> Result<Self, String> {
        let mode = match c.effetto.as_str() {
            "fisso" | "spento" => None,
            "respiro" => Some(2),
            "lampeggio" => Some(3),
            "ciclo" => Some(4),
            "arcobaleno" => Some(5),
            "inseguimento" => Some(7),
            _ => return Err("Effetto delle RAM non valido".into()),
        };
        let mut colors = [[0; 3]; LED];
        if c.effetto != "spento" {
            for (out, h) in colors.iter_mut().zip(&c.colori) {
                *out = scale(parse_hex(h).ok_or("Colore delle RAM non valido")?, c.luminosita);
            }
        }
        Ok(Self { mode, speed: 5 - c.velocita.clamp(1, 5), colors })
    }

    /// Registri da scrivere, in ordine; la conferma si manda a parte.
    fn registers(&self, c: &Controller) -> Vec<(u16, u8)> {
        let first = if self.mode.is_none() { c.direct } else { c.effect };
        let mut out = vec![];
        for led in 0..c.leds {
            let [r, g, b] = self.colors[led * LED / c.leds];
            for (k, v) in [r, b, g].into_iter().enumerate() {
                out.push((first + (led * 3 + k) as u16, v)); // l'ordine del controller e' rosso, blu, verde
            }
        }
        if let Some(mode) = self.mode {
            out.extend([(MODE, mode), (SPEED, self.speed), (DIRECTION, 0)]);
        }
        out.push((DIRECT, u8::from(self.mode.is_none())));
        out
    }
}

// ----- bus

const DIRECT: u16 = 0x8020;
const MODE: u16 = 0x8021;
const SPEED: u16 = 0x8022;
const DIRECTION: u16 = 0x8023;
const APPLY: u16 = 0x80A0;

/// Risposta di PawnIO quando nessun dispositivo conferma l'indirizzo.
const NACK: i32 = 0x8007_01B1_u32 as i32;

/// Indirizzi possibili di un controller: 0x77 all'accensione, gli altri se un programma li ha separati.
const ADDRESSES: [u8; 16] = [0x77, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x4F, 0x66, 0x67, 0x39, 0x3A, 0x3B, 0x3C, 0x3D];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Byte = 1,
    ByteData = 2,
    WordData = 3,
}

/// Una transazione SMBus. L'errore e' il codice del driver.
pub trait Bus {
    fn read(&mut self, addr: u8, command: u8, kind: Kind) -> Result<u8, i32>;
    fn write(&mut self, addr: u8, command: u8, kind: Kind, data: u16) -> Result<(), i32>;
    /// Blocco condiviso con gli altri programmi che usano il bus (LibreHardwareMonitor, Core Temp...).
    fn lock(&mut self) -> Result<(), String>;
    fn unlock(&mut self);
}

/// Unico punto da cui passano le operazioni: qui si decide cosa e' permesso.
struct Guard<'a> {
    bus: &'a mut dyn Bus,
    /// Indirizzi riconosciuti come controller ENE.
    ene: Vec<u8>,
}

impl Guard<'_> {
    fn locked<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.bus.lock()?;
        let r = f(self);
        self.bus.unlock();
        r
    }

    fn present(&mut self, addr: u8, tries: u8) -> bool {
        (0..tries).any(|n| {
            if n > 0 {
                sleep(Duration::from_millis(5));
            }
            self.bus.read(addr, 0, Kind::Byte).is_ok()
        })
    }

    fn read(&mut self, addr: u8, command: u8) -> Result<u8, String> {
        let mut err = 0;
        for _ in 0..3 {
            match self.bus.read(addr, command, Kind::ByteData) {
                Ok(v) => return Ok(v),
                Err(e) => err = e,
            }
            sleep(Duration::from_millis(5));
        }
        Err(format!("lettura non riuscita a 0x{addr:02X} ({err:08X})"))
    }

    /// Sceglie quale meta' della SPD leggere. Alcune memorie cambiano pagina senza confermare:
    /// vale quella attiva dopo il comando (a 0x36 si risponde solo sulla pagina 0).
    fn page(&mut self, page: u8) -> Result<(), String> {
        for _ in 0..3 {
            let sent = self.bus.write(0x36 + (page & 1), 0, Kind::Byte, 0);
            sleep(Duration::from_millis(2));
            if matches!(sent, Ok(()) | Err(NACK)) {
                let active = match self.bus.read(0x36, 0, Kind::Byte) {
                    Ok(_) => Some(0),
                    Err(NACK) => Some(1),
                    Err(_) => None,
                };
                if active == Some(page & 1) {
                    return Ok(());
                }
            }
        }
        Err(format!("pagina {page} dei dati delle RAM non selezionata"))
    }

    /// Sola lettura: i registri A0-AF di un controller ENE valgono 0-15.
    fn is_ene(&mut self, addr: u8) -> bool {
        let ok = (0..16).all(|i| self.bus.read(addr, 0xA0 + i, Kind::ByteData) == Ok(i));
        if ok && !self.ene.contains(&addr) {
            self.ene.push(addr);
        }
        ok
    }

    fn point(&mut self, addr: u8, reg: u16) -> Result<(), String> {
        if !ADDRESSES.contains(&addr) || !self.ene.contains(&addr) {
            return Err(format!("0x{addr:02X} non riconosciuto come controller delle luci"));
        }
        self.bus
            .write(addr, 0x00, Kind::WordData, reg.swap_bytes())
            .map_err(|e| format!("controller 0x{addr:02X}: registro {reg:04X} non selezionato ({e:08X})"))
    }

    fn get(&mut self, addr: u8, reg: u16) -> Result<u8, String> {
        self.locked(|g| {
            g.point(addr, reg)?;
            g.read(addr, 0x81)
        })
    }

    fn set(&mut self, addr: u8, reg: u16, val: u8) -> Result<(), String> {
        let allowed = match reg {
            DIRECT | DIRECTION => val <= 1,
            MODE => val <= 13,
            SPEED => val <= 4,
            APPLY => val == 1, // AA salverebbe in modo permanente
            0x8000..=0x801E | 0x8100..=0x811D | 0x8160..=0x817D => true,
            _ => false,
        };
        if !allowed {
            return Err(format!("scrittura non ammessa: {reg:04X}={val:02X}"));
        }
        self.locked(|g| {
            g.point(addr, reg)?;
            g.bus.write(addr, 0x01, Kind::ByteData, val.into()).map_err(|e| format!("controller 0x{addr:02X}: scrittura {reg:04X} non riuscita ({e:08X})"))
        })?;
        sleep(Duration::from_millis(1));
        Ok(())
    }

    fn text(&mut self, addr: u8, reg: u16) -> Result<String, String> {
        let mut s = String::new();
        for i in 0..16 {
            match self.get(addr, reg + i)? {
                0 => break,
                v => s.push(if v.is_ascii_graphic() { v as char } else { '?' }),
            }
        }
        Ok(s)
    }
}

// ----- SPD, sola lettura

struct Spd {
    slot: u8,
    data: Vec<u8>,
}

impl Spd {
    fn part(&self) -> String {
        self.data[329..349].iter().map(|b| *b as char).filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
    }

    /// Il nome cambia con il numero di serie: un modulo sostituito ha la sua copia.
    fn file(&self) -> String {
        let id = self.data[320..329].iter().fold(0xCBF2_9CE4_u32, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193));
        format!("spd-{:02X}-{}-{id:08x}.bin", 0x50 + self.slot, self.part())
    }
}

fn read_spd(g: &mut Guard, slot: u8) -> Result<Vec<u8>, String> {
    g.locked(|g| {
        let half = |g: &mut Guard, page: u8| -> Result<Vec<u8>, String> {
            g.page(page)?;
            (0..=255).map(|i| g.read(0x50 + slot, i)).collect()
        };
        let all = half(g, 0).and_then(|mut a| {
            a.extend(half(g, 1)?);
            Ok(a)
        });
        g.page(0)?; // gli altri programmi si aspettano la pagina 0
        all
    })
}

fn read_modules(g: &mut Guard) -> Result<Vec<Spd>, String> {
    let mut out = vec![];
    for slot in 0..8 {
        if !g.locked(|g| Ok(g.present(0x50 + slot, 5)))? {
            continue;
        }
        let data = read_spd(g, slot)?;
        if data != read_spd(g, slot)? {
            return Err(format!("dati del modulo 0x{:02X} letti in modo diverso due volte", 0x50 + slot));
        }
        if data[2] != 0x0C {
            return Err("sono supportate solo le RAM DDR4".into());
        }
        if data[..256] == data[256..] {
            return Err(format!("dati del modulo 0x{:02X} letti a meta'", 0x50 + slot));
        }
        out.push(Spd { slot, data });
    }
    if out.is_empty() {
        return Err("nessun modulo trovato".into());
    }
    Ok(out)
}

fn changed(dir: &Path) -> String {
    format!("I dati di un modulo sono diversi dalla copia salvata: non spegnere il PC prima di averli controllati. Copie in {}", dir.display())
}

fn save_copies(modules: &[Spd], dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for m in modules {
        let f = dir.join(m.file());
        if !f.exists() {
            std::fs::write(&f, &m.data).map_err(|e| format!("copia dei dati non salvata: {e}"))?;
        }
        if std::fs::read(&f).map_err(|e| e.to_string())? != m.data {
            return Err(changed(dir));
        }
    }
    Ok(())
}

pub fn has_copies(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|d| d.flatten().any(|f| f.file_name().to_string_lossy().starts_with("spd-")))
}

// ----- controller

struct Controller {
    addr: u8,
    leds: usize,
    /// Primo registro dei colori diretti e di quelli usati dagli effetti.
    direct: u16,
    effect: u16,
}

fn find(g: &mut Guard) -> Result<Vec<Controller>, String> {
    let mut out = vec![];
    for addr in ADDRESSES {
        if !g.locked(|g| Ok(g.present(addr, 2) && g.is_ene(addr)))? {
            continue;
        }
        if g.text(addr, 0x1030)?.starts_with("Micron") {
            g.ene.retain(|a| *a != addr);
            continue;
        }
        let name = g.text(addr, 0x1000)?;
        let (direct, effect, max) = match name.as_str() {
            "DIMM_LED-0102" | "DIMM_LED-0103" => (0x8000, 0x8010, 5),
            "AUDA0-E6K5-0101" => (0x8100, 0x8160, 10),
            _ => return Err(format!("controller delle luci non supportato ({name})")),
        };
        let leds = usize::from(g.get(addr, 0x1C02)?);
        if !(1..=max).contains(&leds) {
            return Err(format!("numero di LED inatteso: {leds}"));
        }
        out.push(Controller { addr, leds, direct, effect });
    }
    if out.is_empty() {
        return Err("nessun controller delle luci trovato sulle RAM".into());
    }
    Ok(out)
}

// ----- operazioni

/// Applica la configurazione. All'inizio i moduli rispondono tutti a 0x77 e ricevono insieme gli
/// stessi valori: non serve separarli. Con `check` si salva prima una copia dei dati dei moduli e
/// alla fine si controlla che non siano cambiati; senza `force` si scrive solo cio' che e' diverso.
pub fn apply(bus: &mut dyn Bus, c: &RamConfig, copies: &Path, check: bool, force: bool) -> Result<String, String> {
    let look = Look::new(c)?;
    let g = &mut Guard { bus, ene: vec![] };
    if !check {
        return write_look(g, &look, force);
    }
    let before = read_modules(g)?;
    save_copies(&before, copies)?;
    let result = write_look(g, &look, force);
    let after = read_modules(g).map_err(|e| format!("Dopo la prova i dati dei moduli non si rileggono: {e}"))?;
    if before.len() != after.len() || before.iter().zip(&after).any(|(a, b)| a.slot != b.slot || a.data != b.data) {
        return Err(changed(copies));
    }
    result
}

fn write_look(g: &mut Guard, look: &Look, force: bool) -> Result<String, String> {
    let list = find(g)?;
    let (mut leds, mut written) = (0, false);
    for c in &list {
        leds = leds.max(c.leds);
        let regs = look.registers(c);
        let mut same = !force;
        for (reg, val) in &regs {
            same = same && g.get(c.addr, *reg)? == *val;
        }
        if same {
            continue;
        }
        for (reg, val) in regs {
            g.set(c.addr, reg, val)?;
        }
        g.set(c.addr, APPLY, 1)?;
        written = true;
    }
    // Un solo indirizzo 0x77 puo' essere piu' di un modulo: non si dichiara quanti sono.
    let done = if written { "luci applicate" } else { "luci gia' a posto" };
    Ok(format!("{done}, {leds} LED per modulo"))
}

// ----- PawnIO

#[cfg(windows)]
mod pawn {
    use super::{Bus, Kind};
    use libloading::Library;
    use std::ffi::{c_char, c_void, CStr};
    use std::path::PathBuf;

    static MODULE: &[u8] = include_bytes!("../pawnio/SmbusPIIX4.bin");

    type Open = unsafe extern "system" fn(*mut *mut c_void) -> i32;
    type Load = unsafe extern "system" fn(*mut c_void, *const u8, usize) -> i32;
    type Execute = unsafe extern "system" fn(*mut c_void, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
    type Close = unsafe extern "system" fn(*mut c_void) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(sec: *const c_void, owner: i32, name: *const u16) -> *mut c_void;
        fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
        fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
        fn ReleaseMutex(h: *mut c_void) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    pub struct Pawn {
        execute: Execute,
        close: Close,
        handle: *mut c_void,
        mutex: *mut c_void,
        _lib: Library,
    }

    impl Pawn {
        pub fn open() -> Result<Self, String> {
            let base = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| r"C:\Program Files".into());
            let missing = "driver PawnIO non trovato: lo installa LibreHardwareMonitor";
            let name: Vec<u16> = "Global\\Access_SMBUS.HTP.Method\0".encode_utf16().collect();
            unsafe {
                let lib = Library::new(base.join("PawnIO").join("PawnIOLib.dll")).map_err(|_| missing)?;
                let open: Open = *lib.get(b"pawnio_open\0").map_err(|_| missing)?;
                let load: Load = *lib.get(b"pawnio_load\0").map_err(|_| missing)?;
                let execute: Execute = *lib.get(b"pawnio_execute\0").map_err(|_| missing)?;
                let close: Close = *lib.get(b"pawnio_close\0").map_err(|_| missing)?;
                let mut handle = std::ptr::null_mut();
                let r = open(&mut handle);
                if r != 0 {
                    return Err(format!("PawnIO non si apre ({r:08X})"));
                }
                // Da qui la chiusura la fa Drop.
                let mut p = Pawn { execute, close, handle, mutex: std::ptr::null_mut(), _lib: lib };
                match load(handle, MODULE.as_ptr(), MODULE.len()) {
                    0 => {}
                    r if r == 0x8007_0032_u32 as i32 => return Err("per ora funziona solo sulle schede madri AMD Ryzen".into()),
                    r => return Err(format!("modulo SMBus rifiutato da PawnIO ({r:08X})")),
                }
                p.mutex = OpenMutexW(0x0010_0001, 0, name.as_ptr()); // SYNCHRONIZE | MUTEX_MODIFY_STATE
                if p.mutex.is_null() {
                    p.mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                }
                if p.mutex.is_null() {
                    return Err("blocco condiviso dello SMBus non disponibile".into());
                }
                // Le memorie sono sulla porta 0: si controlla che sia gia' quella attiva, senza cambiarla.
                p.lock()?;
                let port = p.run(c"ioctl_piix4_port_sel", &[u64::MAX], 1);
                p.unlock();
                match port {
                    Ok(o) if o[0] == 0 => Ok(p),
                    Ok(o) => Err(format!("porta SMBus attiva inattesa: {}", o[0])),
                    Err(e) => Err(format!("porta SMBus non letta ({e:08X})")),
                }
            }
        }

        fn run(&self, name: &CStr, input: &[u64], n: usize) -> Result<[u64; 5], i32> {
            let (mut out, mut used) = ([0u64; 5], 0usize);
            let r = unsafe { (self.execute)(self.handle, name.as_ptr(), input.as_ptr(), input.len(), out.as_mut_ptr(), n, &mut used) };
            if r == 0 { Ok(out) } else { Err(r) }
        }

        fn xfer(&self, addr: u8, read: bool, command: u8, kind: Kind, data: u16) -> Result<u8, i32> {
            let input = [addr.into(), read.into(), command.into(), kind as u64, data.into(), 0, 0, 0, 0];
            self.run(c"ioctl_smbus_xfer", &input, 5).map(|o| o[0] as u8)
        }
    }

    impl Bus for Pawn {
        fn read(&mut self, addr: u8, command: u8, kind: Kind) -> Result<u8, i32> {
            self.xfer(addr, true, command, kind, 0)
        }
        fn write(&mut self, addr: u8, command: u8, kind: Kind, data: u16) -> Result<(), i32> {
            self.xfer(addr, false, command, kind, data).map(|_| ())
        }
        fn lock(&mut self) -> Result<(), String> {
            // 0 = ottenuto, 0x80 = lasciato da un programma terminato.
            match unsafe { WaitForSingleObject(self.mutex, 5000) } {
                0 | 0x80 => Ok(()),
                _ => Err("SMBus occupato da un altro programma".into()),
            }
        }
        fn unlock(&mut self) {
            unsafe { ReleaseMutex(self.mutex) };
        }
    }

    impl Drop for Pawn {
        fn drop(&mut self) {
            unsafe {
                (self.close)(self.handle);
                if !self.mutex.is_null() {
                    CloseHandle(self.mutex);
                }
            }
        }
    }
}

/// Apre il bus vero e applica la configurazione. Va eseguito come amministratore.
#[cfg(windows)]
pub fn apply_now(c: &RamConfig, copies: &Path, check: bool, force: bool) -> Result<String, String> {
    apply(&mut pawn::Pawn::open()?, c, copies, check, force)
}

#[cfg(not(windows))]
pub fn apply_now(_c: &RamConfig, _copies: &Path, _check: bool, _force: bool) -> Result<String, String> {
    Err("Disponibile solo su Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Module {
        addr: u8,
        pointer: u16,
        regs: HashMap<u16, u8>,
    }

    /// Quattro moduli, i primi due con le luci. Come quelle vere, cambiano pagina senza confermare.
    struct Fake {
        spd: Vec<Vec<u8>>,
        lights: Vec<Module>,
        page: usize,
        locks: i32,
        writes: usize,
        ops: usize,
        fail_from: usize,
        corrupt: bool,
    }

    impl Fake {
        fn new(name: &str, addrs: [u8; 2]) -> Self {
            let spd = (0..4u32)
                .map(|m| {
                    let mut d: Vec<u8> = (0..512u32).map(|i| (i * 7 + m * 13 + i / 256 * 5) as u8).collect();
                    d[2] = 0x0C;
                    d[329..349].copy_from_slice(b"F4-3600C17-16GTZR   ");
                    d
                })
                .collect();
            let light = |addr| {
                let mut regs: HashMap<u16, u8> = name.bytes().enumerate().map(|(i, b)| (0x1000 + i as u16, b)).collect();
                regs.insert(0x1C02, 5);
                Module { addr, pointer: 0, regs }
            };
            Fake { spd, lights: addrs.map(light).into(), page: 0, locks: 0, writes: 0, ops: 0, fail_from: usize::MAX, corrupt: false }
        }

        fn step(&mut self, addr: u8) -> Result<(), i32> {
            assert_eq!(self.locks, 1, "operazione senza blocco");
            self.ops += 1;
            // Dopo il guasto resta possibile solo tornare alla pagina 0.
            if self.ops >= self.fail_from && addr != 0x36 { Err(-1) } else { Ok(()) }
        }
    }

    impl Bus for Fake {
        fn read(&mut self, addr: u8, command: u8, kind: Kind) -> Result<u8, i32> {
            self.step(addr)?;
            match addr {
                0x36 => return if self.page == 0 { Ok(0) } else { Err(NACK) },
                0x50..=0x53 => {
                    let v = self.spd[usize::from(addr - 0x50)][self.page * 256 + usize::from(command)];
                    return Ok(if self.corrupt && self.writes > 0 && command == 9 { v ^ 1 } else { v });
                }
                _ => {}
            }
            // Piu' moduli allo stesso indirizzo: sul filo vince lo zero.
            let mut out = Err(NACK);
            for m in self.lights.iter().filter(|m| m.addr == addr) {
                let v = match (kind, command) {
                    (Kind::Byte, _) => 0,
                    (_, 0xA0..=0xAF) => command - 0xA0,
                    (_, 0x81) => m.regs.get(&m.pointer).copied().unwrap_or(0),
                    _ => panic!("lettura inattesa {command:02X}"),
                };
                out = Ok(out.unwrap_or(0xFF) & v);
            }
            out
        }

        fn write(&mut self, addr: u8, command: u8, kind: Kind, data: u16) -> Result<(), i32> {
            assert!(!(0x50..=0x57).contains(&addr), "scrittura sulla SPD");
            assert!(!(0x30..=0x35).contains(&addr), "comando di protezione della SPD");
            self.step(addr)?;
            if addr == 0x36 || addr == 0x37 {
                assert_eq!((command, kind, data), (0, Kind::Byte, 0));
                self.page = usize::from(addr - 0x36);
                return Err(NACK);
            }
            let mut out = Err(NACK);
            for m in self.lights.iter_mut().filter(|m| m.addr == addr) {
                match (command, kind) {
                    (0, Kind::WordData) => m.pointer = data.swap_bytes(),
                    (1, Kind::ByteData) => {
                        assert!(m.pointer != APPLY || data == 1, "salvataggio permanente");
                        m.regs.insert(m.pointer, data as u8);
                        self.writes += 1;
                    }
                    _ => panic!("scrittura inattesa"),
                }
                out = Ok(());
            }
            out
        }

        fn lock(&mut self) -> Result<(), String> {
            self.locks += 1;
            Ok(())
        }
        fn unlock(&mut self) {
            self.locks -= 1;
            assert_eq!(self.page, 0, "pagina 1 lasciata attiva");
        }
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mct-ram-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn config(effetto: &str) -> RamConfig {
        RamConfig { effetto: effetto.into(), colori: std::array::from_fn(|i| format!("#80{i:02}ff")), ..Default::default() }
    }

    #[test]
    fn fixed_colors() {
        // Indirizzi separati da un altro programma, oppure tutti a 0x77 come all'accensione.
        for addrs in [[0x39, 0x3A], [0x77, 0x77]] {
            let (mut b, d) = (Fake::new("DIMM_LED-0103", addrs), dir(&format!("fisso{}", addrs[0])));
            assert!(!has_copies(&d));
            apply(&mut b, &config("fisso"), &d, true, true).unwrap();
            assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4);
            assert!(has_copies(&d));
            for m in &b.lights {
                assert_eq!([0x8000, 0x8001, 0x8002, 0x800E, DIRECT, APPLY].map(|r| m.regs[&r]), [0x80, 0xFF, 0, 4, 1, 1]);
            }
            // Senza forzare non si riscrive cio' che e' gia' giusto.
            let before = b.writes;
            assert!(apply(&mut b, &config("fisso"), &d, false, false).unwrap().contains("posto"));
            assert_eq!(b.writes, before);
            b.lights.iter_mut().for_each(|m| m.regs.clear());
            std::fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn effects_run_on_the_controller() {
        let (mut b, d) = (Fake::new("AUDA0-E6K5-0101", [0x70, 0x71]), dir("effetti"));
        let mut c = config("respiro");
        c.velocita = 5;
        apply(&mut b, &c, &d, false, true).unwrap();
        assert_eq!([0x8160, 0x8161, MODE, SPEED, DIRECT].map(|r| b.lights[1].regs[&r]), [0x80, 0xFF, 2, 0, 0]);
        c.effetto = "boh".into();
        assert!(apply(&mut b, &c, &d, false, true).is_err());
        assert_eq!(Look::new(&config("spento")).unwrap().colors, [[0; 3]; LED]);
    }

    #[test]
    fn stops_when_something_is_wrong() {
        let d = dir("guasti");
        let mut b = Fake::new("SCONOSCIUTO", [0x77, 0x77]);
        assert!(apply(&mut b, &config("fisso"), &d, true, true).is_err());
        assert_eq!(b.writes, 0);
        let mut b = Fake::new("DIMM_LED-0102", [0x39, 0x3A]);
        b.corrupt = true;
        assert!(apply(&mut b, &config("fisso"), &d, true, true).unwrap_err().contains("diversi dalla copia"));
        // Un guasto in qualunque momento non deve far scrivere dove non si puo' (lo controlla Fake).
        for n in [1, 300, 3000, 4100, 4150, 4250, 4300, 6000, 8000] {
            let mut b = Fake::new("DIMM_LED-0102", [0x39, 0x3A]);
            b.fail_from = n;
            assert!(apply(&mut b, &config("fisso"), &d, true, true).is_err(), "guasto {n}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn guard_refuses_other_registers() {
        let mut b = Fake::new("DIMM_LED-0102", [0x39, 0x3A]);
        let mut g = Guard { bus: &mut b, ene: vec![0x50, 0x39] };
        assert!(g.set(0x50, DIRECT, 1).is_err());
        assert!(g.set(0x3A, DIRECT, 1).is_err()); // non riconosciuto
        assert!(g.set(0x39, APPLY, 0xAA).is_err());
        assert!(g.set(0x39, 0x80F9, 0xE0).is_err()); // cambio di indirizzo
        assert!(g.set(0x39, DIRECT, 1).is_ok());
        assert_eq!(b.writes, 1);
    }
}
