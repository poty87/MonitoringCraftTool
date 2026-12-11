//! Curva tensione/frequenza delle GPU NVIDIA tramite NVAPI (nvapi64.dll).
//!
//! Le funzioni della curva non sono documentate da NVIDIA: identificativi e disposizione
//! delle strutture sono quelli ricostruiti dalla comunita' (gli stessi usati da Afterburner
//! e da strumenti aperti come NvApiOc). Questo modulo li legge e, con `write_deltas`,
//! imposta lo scostamento di frequenza di ogni punto (chi scrive deve rileggere la curva
//! e, se non corrisponde, riportarla ai valori di fabbrica).

#![cfg_attr(not(windows), allow(dead_code))]

use serde::Serialize;

#[derive(Serialize, Clone, Debug, Default)]
pub struct VfPoint {
    /// Tensione del punto in microvolt.
    pub uv: u32,
    /// Frequenza attuale del punto (gia' comprensiva dello scostamento), kHz.
    pub khz: u32,
    /// Scostamento come restituito dal driver (kHz, grezzo).
    pub delta_raw: i32,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct VfCurve {
    pub gpu: String,
    pub bus: u32,
    pub points: Vec<VfPoint>,
}

const ID_INITIALIZE: u32 = 0x0150_E828;
const ID_ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
const ID_GET_FULL_NAME: u32 = 0xCEEE_8E9F;
const ID_GET_BUS_ID: u32 = 0x1BE0_B8E5;
const ID_CLK_MASKS: u32 = 0x507B_4B59; // ClockClientClkVfPointsGetInfo
const ID_VFP_STATUS: u32 = 0x2153_7AD4; // ClockClientClkVfPointsGetStatus
const ID_VFP_GET_CONTROL: u32 = 0x23F1_B133; // ClockClientClkVfPointsGetControl
const ID_VFP_SET_CONTROL: u32 = 0x0733_E009; // ClockClientClkVfPointsSetControl
const ID_GET_PSTATES20: u32 = 0x6FF8_1213; // NvAPI_GPU_GetPstates20 (pubblica)
const ID_SET_PSTATES20: u32 = 0x0F4D_AE6B; // NvAPI_GPU_SetPstates20

// NV_GPU_PERF_PSTATES20_INFO_V2 (SDK pubblico di NVAPI)
const PS20_SIZE: usize = 20 + 16 * PS20_PSTATE + 4 + 4 * 24; // 0x1CF8
const PS20_PSTATE: usize = 8 + 8 * PS20_CLOCK + 4 * 24;
const PS20_CLOCK: usize = 44;

const N: usize = 255;
const HDR: usize = 4 + 32 + 32;
const MASKS_STRIDE: usize = 24;
const STATUS_STRIDE: usize = 28;
const CONTROL_STRIDE: usize = 36;
const MASKS_SIZE: usize = HDR + N * MASKS_STRIDE; // 0x182C
const STATUS_SIZE: usize = HDR + N * STATUS_STRIDE; // 0x1C28
const CONTROL_SIZE: usize = HDR + N * CONTROL_STRIDE; // 0x2420

fn version(size: usize) -> u32 {
    size as u32 | (1 << 16)
}
fn rd_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd_i32(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn wr_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// Buffer allineato a 4 byte per le strutture NVAPI.
struct Buf(Vec<u32>);
impl Buf {
    fn new(size: usize) -> Self {
        let mut b = Buf(vec![0u32; size.div_ceil(4)]);
        let v = version(size);
        b.bytes_mut()[..4].copy_from_slice(&v.to_le_bytes());
        b
    }
    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.0.as_ptr() as *const u8, self.0.len() * 4) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr() as *mut u8, self.0.len() * 4) }
    }
    fn ptr(&mut self) -> *mut std::ffi::c_void {
        self.0.as_mut_ptr() as *mut _
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;

    type QueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
    type Init = unsafe extern "C" fn() -> i32;
    type EnumGpus = unsafe extern "C" fn(*mut *mut c_void, *mut u32) -> i32;
    type GetName = unsafe extern "C" fn(*mut c_void, *mut u8) -> i32;
    type GetBus = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    type StructCall = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;

    pub struct NvApi {
        _lib: libloading::Library,
        qi: QueryInterface,
        gpus: Vec<*mut c_void>,
    }

    // Gli handle della GPU sono validi in tutto il processo.
    unsafe impl Send for NvApi {}

    impl NvApi {
        pub fn new() -> Result<Self, String> {
            unsafe {
                let lib = libloading::Library::new("nvapi64.dll").map_err(|e| format!("nvapi64.dll non trovata: {e}"))?;
                let qi: QueryInterface = *lib
                    .get::<QueryInterface>(b"nvapi_QueryInterface\0")
                    .map_err(|e| format!("nvapi_QueryInterface: {e}"))?;
                let mut me = NvApi { _lib: lib, qi, gpus: vec![] };
                let init: Init = me.func(ID_INITIALIZE)?;
                check(init(), "NvAPI_Initialize")?;
                let enumg: EnumGpus = me.func(ID_ENUM_PHYSICAL_GPUS)?;
                let mut handles = [std::ptr::null_mut(); 64];
                let mut count = 0u32;
                check(enumg(handles.as_mut_ptr(), &mut count), "EnumPhysicalGPUs")?;
                me.gpus = handles[..count as usize].to_vec();
                if me.gpus.is_empty() {
                    return Err("Nessuna GPU NVIDIA".into());
                }
                Ok(me)
            }
        }

        unsafe fn func<T: Copy>(&self, id: u32) -> Result<T, String> {
            let p = (self.qi)(id);
            if p.is_null() {
                return Err(format!("Funzione NVAPI 0x{id:08X} non disponibile in questo driver"));
            }
            Ok(std::mem::transmute_copy::<*const c_void, T>(&p))
        }

        fn call(&self, gpu: usize, id: u32, buf: &mut Buf, what: &str) -> Result<(), String> {
            unsafe {
                let f: StructCall = self.func(id)?;
                check(f(self.gpus[gpu], buf.ptr()), what)
            }
        }

        pub fn gpu_count(&self) -> usize {
            self.gpus.len()
        }

        pub fn name(&self, gpu: usize) -> String {
            unsafe {
                let Ok(f) = self.func::<GetName>(ID_GET_FULL_NAME) else { return "GPU NVIDIA".into() };
                let mut b = [0u8; 64];
                if f(self.gpus[gpu], b.as_mut_ptr()) != 0 {
                    return "GPU NVIDIA".into();
                }
                let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                String::from_utf8_lossy(&b[..end]).into_owned()
            }
        }

        pub fn bus(&self, gpu: usize) -> u32 {
            unsafe {
                let mut bus = 0u32;
                if let Ok(f) = self.func::<GetBus>(ID_GET_BUS_ID) {
                    f(self.gpus[gpu], &mut bus);
                }
                bus
            }
        }

        /// Indici dei punti della curva del core (abilitati, tipo 0) e maschera da copiare.
        fn masks(&self, gpu: usize) -> Result<(Vec<usize>, [u8; 32]), String> {
            let mut m = Buf::new(MASKS_SIZE);
            self.call(gpu, ID_CLK_MASKS, &mut m, "ClkVfPointsGetInfo")?;
            let b = m.bytes();
            let mut mask = [0u8; 32];
            mask.copy_from_slice(&b[4..36]);
            let idx = (0..N)
                .filter(|&i| {
                    let o = HDR + i * MASKS_STRIDE;
                    rd_u32(b, o) == 0 && b[o + 4] == 1
                })
                .collect();
            Ok((idx, mask))
        }

        fn control(&self, gpu: usize, mask: &[u8; 32]) -> Result<Buf, String> {
            let mut t = Buf::new(CONTROL_SIZE);
            t.bytes_mut()[4..36].copy_from_slice(mask);
            self.call(gpu, ID_VFP_GET_CONTROL, &mut t, "ClkVfPointsGetControl")?;
            Ok(t)
        }

        pub fn read_curve(&self, gpu: usize) -> Result<VfCurve, String> {
            let (idx, mask) = self.masks(gpu)?;
            let mut s = Buf::new(STATUS_SIZE);
            s.bytes_mut()[4..36].copy_from_slice(&mask);
            self.call(gpu, ID_VFP_STATUS, &mut s, "ClkVfPointsGetStatus")?;
            let t = self.control(gpu, &mask)?;
            let (sb, tb) = (s.bytes(), t.bytes());
            let points = idx
                .iter()
                .map(|&i| {
                    let so = HDR + i * STATUS_STRIDE;
                    let to = HDR + i * CONTROL_STRIDE;
                    VfPoint { khz: rd_u32(sb, so + 4), uv: rd_u32(sb, so + 8), delta_raw: rd_i32(tb, to + 20) }
                })
                .filter(|p| p.uv > 0)
                .collect();
            Ok(VfCurve { gpu: self.name(gpu), bus: self.bus(gpu), points })
        }

        /// Scostamenti di core e memorie dello stato P0 (kHz) secondo Pstates20.
        pub fn pstate_offsets(&self, gpu: usize) -> Result<(Option<i32>, Option<i32>), String> {
            let mut b = Buf(vec![0u32; PS20_SIZE.div_ceil(4)]);
            let v = (PS20_SIZE as u32) | (2 << 16);
            b.bytes_mut()[..4].copy_from_slice(&v.to_le_bytes());
            self.call(gpu, ID_GET_PSTATES20, &mut b, "GetPstates20")?;
            let d = b.bytes();
            let (nps, ncl) = (rd_u32(d, 8) as usize, rd_u32(d, 12) as usize);
            let (mut core, mut mem) = (None, None);
            for i in 0..nps.min(16) {
                let po = 20 + i * PS20_PSTATE;
                if rd_u32(d, po) != 0 {
                    continue; // solo P0
                }
                for k in 0..ncl.min(8) {
                    let co = po + 8 + k * PS20_CLOCK;
                    let delta = rd_i32(d, co + 12);
                    match rd_u32(d, co) {
                        0 => core = Some(delta),
                        4 => mem = Some(delta),
                        _ => {}
                    }
                }
            }
            Ok((core, mem))
        }

        /// Imposta lo scostamento delle memorie nello stato P0 (kHz, lo stesso valore che
        /// Afterburner salva come MemClkBoost) e lo rilegge.
        pub fn set_mem_delta(&self, gpu: usize, khz: i32) -> Result<i32, String> {
            let mut last = String::new();
            // Prima la struttura V2 (quella che legge GetPstates20), poi la V1 senza la parte finale.
            for (ver, size) in [(2u32, PS20_SIZE), (1u32, 20 + 16 * PS20_PSTATE)] {
                let mut b = Buf(vec![0u32; PS20_SIZE.div_ceil(4)]);
                {
                    let d = b.bytes_mut();
                    wr_u32(d, 0, (size as u32) | (ver << 16));
                    wr_u32(d, 8, 1); // numPstates
                    wr_u32(d, 12, 1); // numClocks
                    wr_u32(d, 16, 0); // numBaseVoltages
                    let po = 20;
                    wr_u32(d, po, 0); // P0
                    let co = po + 8;
                    wr_u32(d, co, 4); // dominio memorie
                    d[co + 12..co + 16].copy_from_slice(&khz.to_le_bytes());
                }
                match self.call(gpu, ID_SET_PSTATES20, &mut b, "SetPstates20") {
                    Ok(()) => {
                        let (_, mem) = self.pstate_offsets(gpu)?;
                        let got = mem.unwrap_or(0);
                        if got != khz {
                            return Err(format!("Memorie: scritto {} MHz, il driver riporta {} MHz", khz / 1000, got / 1000));
                        }
                        return Ok(got);
                    }
                    Err(e) => last = e,
                }
            }
            Err(last)
        }

        /// Applica gli scostamenti indicati per tensione (uV -> kHz); i punti non nominati
        /// vanno a zero. Poi rilegge: se i valori non coincidono rimette la curva di fabbrica.
        pub fn apply_curve(&self, gpu: usize, target: &[(u32, i32)]) -> Result<usize, String> {
            let cur = self.read_curve(gpu)?;
            let deltas: Vec<i32> = cur
                .points
                .iter()
                .map(|p| target.iter().find(|t| t.0.abs_diff(p.uv) <= 1000).map(|t| t.1).unwrap_or(0))
                .collect();
            let matched = cur.points.iter().filter(|p| target.iter().any(|t| t.0.abs_diff(p.uv) <= 1000)).count();
            if !target.is_empty() && matched * 10 < cur.points.len() * 9 {
                return Err(format!("La curva del profilo non corrisponde a questa GPU ({matched} punti su {})", cur.points.len()));
            }
            self.write_deltas(gpu, Some(&deltas))?;
            let back = self.read_curve(gpu)?;
            let ok = back.points.len() == deltas.len() && back.points.iter().zip(&deltas).all(|(p, d)| p.delta_raw == *d);
            if !ok {
                let _ = self.write_deltas(gpu, None);
                return Err("La curva riletta non corrisponde a quella scritta: rimessa la curva di fabbrica".into());
            }
            Ok(matched)
        }

        /// Imposta lo scostamento grezzo di ogni punto (stesso ordine di `read_curve`).
        /// `None` = scostamento a zero su tutta la curva (curva di fabbrica).
        pub fn write_deltas(&self, gpu: usize, deltas: Option<&[i32]>) -> Result<(), String> {
            let (idx, mask) = self.masks(gpu)?;
            let mut t = self.control(gpu, &mask)?;
            {
                let tb = t.bytes_mut();
                wr_u32(tb, 0, version(CONTROL_SIZE));
                for (k, &i) in idx.iter().enumerate() {
                    let v = deltas.map(|d| d.get(k).copied().unwrap_or(0)).unwrap_or(0);
                    let o = HDR + i * CONTROL_STRIDE + 20;
                    tb[o..o + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            self.call(gpu, ID_VFP_SET_CONTROL, &mut t, "ClkVfPointsSetControl")
        }
    }

    fn check(r: i32, what: &str) -> Result<(), String> {
        match r {
            0 => Ok(()),
            -5 => Err(format!("{what}: serve l'amministratore (NVAPI_INVALID_USER_PRIVILEGE)")),
            -104 => Err(format!("{what}: versione della struttura non supportata dal driver")),
            r => Err(format!("{what}: errore NVAPI {r}")),
        }
    }
}

#[cfg(windows)]
pub use imp::NvApi;

#[cfg(not(windows))]
pub struct NvApi;

#[cfg(not(windows))]
impl NvApi {
    pub fn new() -> Result<Self, String> {
        Err("NVAPI disponibile solo su Windows".into())
    }
    pub fn gpu_count(&self) -> usize {
        0
    }
    pub fn read_curve(&self, _gpu: usize) -> Result<VfCurve, String> {
        Err("NVAPI disponibile solo su Windows".into())
    }
    pub fn write_deltas(&self, _gpu: usize, _d: Option<&[i32]>) -> Result<(), String> {
        Err("NVAPI disponibile solo su Windows".into())
    }
    pub fn apply_curve(&self, _gpu: usize, _t: &[(u32, i32)]) -> Result<usize, String> {
        Err("NVAPI disponibile solo su Windows".into())
    }
    pub fn pstate_offsets(&self, _gpu: usize) -> Result<(Option<i32>, Option<i32>), String> {
        Err("NVAPI disponibile solo su Windows".into())
    }
    pub fn set_mem_delta(&self, _gpu: usize, _khz: i32) -> Result<i32, String> {
        Err("NVAPI disponibile solo su Windows".into())
    }
}

// ----- profili di MSI Afterburner

#[derive(Serialize, Clone, Debug, Default)]
pub struct AbPoint {
    pub mv: f32,
    /// Frequenza di fabbrica del punto (MHz).
    pub base: f32,
    /// Scostamento del punto (MHz).
    pub offset: f32,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct AbProfile {
    /// "Profile1".."Profile5", "Startup", "Defaults"
    pub name: String,
    pub power_limit: Option<u32>,
    pub thermal_limit: Option<u32>,
    /// Scostamento delle memorie in MHz (MemClkBoost / 1000).
    pub mem_offset: Option<i32>,
    pub core_offset: Option<i32>,
    pub points: Vec<AbPoint>,
    /// Frequenza massima risultante e tensione a cui si raggiunge.
    pub max_mhz: f32,
    pub max_mv: f32,
}

/// Curva di Afterburner: intestazione di 12 byte (formato, numero di punti, 0), poi per ogni
/// punto tre float: tensione (mV), frequenza di fabbrica (MHz), scostamento (MHz).
pub fn parse_ab_curve(hex: &str) -> Option<Vec<AbPoint>> {
    let hex = hex.trim();
    if hex.len() < 24 || !hex.len().is_multiple_of(2) {
        return None;
    }
    let b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16)).collect::<Result<_, _>>().ok()?;
    let n = rd_u32(&b, 4) as usize;
    if b.len() < 12 + n * 12 {
        return None;
    }
    let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    Some((0..n).map(|i| AbPoint { mv: f(12 + i * 12), base: f(16 + i * 12), offset: f(20 + i * 12) }).collect())
}

pub fn parse_ab_profiles(cfg: &str) -> Vec<AbProfile> {
    let mut out: Vec<AbProfile> = Vec::new();
    let mut cur: Option<AbProfile> = None;
    for line in cfg.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            out.extend(cur.take());
            let name = &line[1..line.len() - 1];
            if name.starts_with("Profile") || name == "Startup" || name == "Defaults" {
                cur = Some(AbProfile { name: name.to_string(), ..Default::default() });
            }
            continue;
        }
        let Some(p) = cur.as_mut() else { continue };
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "PowerLimit" => p.power_limit = v.parse().ok(),
            "ThermalLimit" => p.thermal_limit = v.parse().ok(),
            "MemClkBoost" => p.mem_offset = v.parse::<i64>().ok().map(|x| (x / 1000) as i32),
            "CoreClkBoost" => p.core_offset = v.parse::<i64>().ok().map(|x| (x / 1000) as i32),
            "VFCurve" => p.points = parse_ab_curve(v).unwrap_or_default(),
            _ => {}
        }
    }
    out.extend(cur);
    out.retain(|p| !p.points.is_empty());
    for p in &mut out {
        let mut best = (0f32, 0f32);
        for q in &p.points {
            let f = q.base + q.offset;
            if f > best.0 + 0.5 {
                best = (f, q.mv);
            }
        }
        (p.max_mhz, p.max_mv) = best;
    }
    out.sort_by_key(|p| match p.name.as_str() {
        "Startup" => 10,
        "Defaults" => 11,
        n => n.trim_start_matches("Profile").parse().unwrap_or(9),
    });
    out
}

/// Trova il file dei profili di Afterburner della scheda NVIDIA usato per ultimo.
pub fn find_ab_profiles() -> Option<(std::path::PathBuf, String)> {
    let base = std::env::var_os("ProgramFiles(x86)").map(std::path::PathBuf::from)?;
    let dir = base.join("MSI Afterburner").join("Profiles");
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for e in std::fs::read_dir(&dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("VEN_10DE") || !name.ends_with(".cfg") {
            continue;
        }
        let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|b| t > b.0) {
            best = Some((t, e.path()));
        }
    }
    let path = best?.1;
    let txt = std::fs::read(&path).ok()?;
    Some((path, String::from_utf8_lossy(&txt).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ab_curve() {
        // 2 punti: 450 mV 210 MHz -300; 925 mV 1680 MHz +300
        let mut b = vec![];
        b.extend(0x0002_0000u32.to_le_bytes());
        b.extend(2u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        for (v, f, o) in [(450f32, 210f32, -300f32), (925.0, 1680.0, 300.0)] {
            b.extend(v.to_le_bytes());
            b.extend(f.to_le_bytes());
            b.extend(o.to_le_bytes());
        }
        let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
        let cfg = format!("[Profile1]\nPowerLimit=85\nMemClkBoost=600000\nVFCurve={hex}\n[Settings]\nX=1\n");
        let p = parse_ab_profiles(&cfg);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].power_limit, Some(85));
        assert_eq!(p[0].mem_offset, Some(600));
        assert_eq!(p[0].points.len(), 2);
        assert_eq!(p[0].max_mhz, 1980.0);
        assert_eq!(p[0].max_mv, 925.0);
    }

    #[test]
    fn sizes() {
        assert_eq!(MASKS_SIZE, 0x182C);
        assert_eq!(STATUS_SIZE, 0x1C28);
        assert_eq!(CONTROL_SIZE, 0x2420);
    }
}

// ----- regolazioni ufficiali tramite NVML (scostamenti e limite di potenza)

#[derive(Serialize, Clone, Debug, Default)]
pub struct NvmlTuning {
    /// Scostamenti di P0 letti con NVAPI Pstates20 (kHz, grezzi).
    pub ps20_core_khz: Option<i32>,
    pub ps20_mem_khz: Option<i32>,
    pub ps20_error: Option<String>,
    pub gpc_offset_mhz: Option<i32>,
    pub mem_offset_mhz: Option<i32>,
    pub power_limit_w: Option<f64>,
    pub power_default_w: Option<f64>,
    pub power_min_w: Option<f64>,
    pub power_max_w: Option<f64>,
    pub error: Option<String>,
}

pub fn nvml_tuning() -> NvmlTuning {
    let mut t = nvml_only();
    match NvApi::new().and_then(|n| n.pstate_offsets(0)) {
        Ok((c, m)) => (t.ps20_core_khz, t.ps20_mem_khz) = (c, m),
        Err(e) => t.ps20_error = Some(e),
    }
    t
}

/// Imposta il limite di potenza in percentuale del valore di fabbrica (serve l'amministratore).
pub fn set_power_limit_pct(pct: u32) -> Result<f64, String> {
    let nvml = nvml_wrapper::Nvml::init().map_err(|e| e.to_string())?;
    let mut d = nvml.device_by_index(0).map_err(|e| e.to_string())?;
    let def = d.power_management_limit_default().map_err(|e| e.to_string())?;
    let c = d.power_management_limit_constraints().map_err(|e| e.to_string())?;
    let mw = ((def as u64 * pct as u64) / 100).clamp(c.min_limit as u64, c.max_limit as u64) as u32;
    d.set_power_management_limit(mw).map_err(|e| format!("limite di potenza: {e}"))?;
    Ok(mw as f64 / 1000.0)
}

fn nvml_only() -> NvmlTuning {
    let nvml = match nvml_wrapper::Nvml::init() {
        Ok(n) => n,
        Err(e) => return NvmlTuning { error: Some(e.to_string()), ..Default::default() },
    };
    let d = match nvml.device_by_index(0) {
        Ok(d) => d,
        Err(e) => return NvmlTuning { error: Some(e.to_string()), ..Default::default() },
    };
    let c = d.power_management_limit_constraints().ok();
    NvmlTuning {
        gpc_offset_mhz: d.gpc_clock_vf_offset().ok(),
        mem_offset_mhz: d.mem_clock_vf_offset().ok(),
        power_limit_w: d.power_management_limit().ok().map(|v| v as f64 / 1000.0),
        power_default_w: d.power_management_limit_default().ok().map(|v| v as f64 / 1000.0),
        power_min_w: c.as_ref().map(|c| c.min_limit as f64 / 1000.0),
        power_max_w: c.as_ref().map(|c| c.max_limit as f64 / 1000.0),
        ..Default::default()
    }
}
