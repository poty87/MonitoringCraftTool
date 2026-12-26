//! Colori per tasto salvati dai programmi ASUS. La tastiera non permette di leggerli, ma il servizio
//! luci (LightingService) tiene in LastScript.xml l'ultimo effetto di Aura Creator:
//! - `effectProvider/queue/effect`: nome dell'effetto e della zona (`viewport`)
//! - `viewport/group`: tasti di ogni zona, per dispositivo
//! - `effectList/effect`: colore dell'effetto (`initColor`, HSL con valori 0-1)

use std::collections::BTreeMap;
use std::path::Path;

const K7: &str = "0B0518AA";
/// La griglia dei LED di ASUS ha 23 colonne; la tastiera usa invece colonna * 8 + riga.
const COLUMNS: u32 = 23;

pub fn service_running() -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut s) = System::new() else { return false };
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    s.processes().values().any(|p| p.name().eq_ignore_ascii_case("LightingService.exe"))
}

/// Legge l'ultimo effetto dei programmi ASUS; se sono stati disinstallati usa `copy`,
/// una copia dello stesso file messa da parte prima.
pub fn import(copy: &Path) -> Result<BTreeMap<u8, String>, String> {
    let original = std::env::var_os("ProgramFiles(x86)")
        .map(|base| Path::new(&base).join("LightingService").join("script").join("LastScript.xml"));
    let xml = original
        .and_then(|f| std::fs::read_to_string(f).ok())
        .or_else(|| std::fs::read_to_string(copy).ok())
        .ok_or("Nessun effetto di Aura Creator trovato su questo PC")?;
    let colors = parse(&xml)?;
    if colors.is_empty() {
        return Err("L'ultimo effetto di Aura Creator non contiene colori per i tasti della TUF Gaming K7".into());
    }
    Ok(colors)
}

pub fn parse(xml: &str) -> Result<BTreeMap<u8, String>, String> {
    let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}')).map_err(|e| format!("File di Aura Creator non leggibile: {e}"))?;
    let nodes = |parent: &'static str, name: &'static str| {
        doc.descendants().filter(move |n| n.has_tag_name(name) && n.parent().is_some_and(|p| p.has_tag_name(parent)))
    };
    let text = |n: roxmltree::Node, name: &str| {
        n.descendants().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).map(|t| t.trim().to_string())
    };
    let mut out = BTreeMap::new();
    for item in nodes("queue", "effect") {
        let (Some(key), Some(zone)) = (item.attribute("key"), text(item, "viewport")) else { continue };
        let color = nodes("effectList", "effect")
            .find(|e| e.attribute("key") == Some(key))
            .and_then(|e| e.descendants().find(|c| c.has_tag_name("initColor")))
            .and_then(|c| {
                let v = |name| text(c, name)?.parse::<f64>().ok();
                Some(hsl_hex(v("hue")?, v("saturation")?, v("lightness")?))
            });
        let Some(color) = color else { continue };
        let devices = nodes("viewport", "group")
            .filter(|g| g.attribute("key") == Some(zone.as_str()))
            .flat_map(|g| g.descendants().filter(|d| d.has_tag_name("device")));
        for d in devices.filter(|d| text(*d, "vidpid").is_some_and(|v| v.eq_ignore_ascii_case(K7))) {
            for led in d.descendants().filter(|l| l.has_tag_name("led")) {
                let code = led.attribute("key").and_then(|k| k.parse::<u32>().ok()).map(|n| n % COLUMNS * 8 + n / COLUMNS);
                if let Some(code) = code.and_then(|c| u8::try_from(c).ok()) {
                    out.entry(code).or_insert_with(|| color.clone());
                }
            }
        }
    }
    Ok(out)
}

fn hsl_hex(h: f64, s: f64, l: f64) -> String {
    let a = s * l.min(1.0 - l);
    let channel = |n: f64| {
        let k = (n + h * 12.0).rem_euclid(12.0);
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round().clamp(0.0, 255.0) as u8
    };
    format!("#{:02x}{:02x}{:02x}", channel(0.0), channel(8.0), channel(4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl() {
        assert_eq!(hsl_hex(0.0, 1.0, 0.5), "#ff0000");
        assert_eq!(hsl_hex(1.0 / 3.0, 1.0, 0.5), "#00ff00");
        assert_eq!(hsl_hex(0.11, 1.0, 0.5), "#ffa800");
        assert_eq!(hsl_hex(0.4, 0.0, 1.0), "#ffffff");
    }

    #[test]
    fn last_script() {
        let xml = r#"<?xml version="1.0"?><root>
          <effectProvider><queue>
            <effect key="Static4"><viewport>Layer 6_4</viewport><trigger>OneTime</trigger><layer>4</layer></effect>
            <effect key="Static5"><viewport>Layer 7</viewport></effect>
            <effect key="Breathing1"><viewport>Altro</viewport></effect>
          </queue></effectProvider>
          <viewport>
            <group key="Layer 6_4"><device><model>TUF GAMING K7</model><vidpid>0B0518AA</vidpid><usage><led key="38" /></usage></device></group>
            <group key="Layer 7"><device><vidpid>0B0518AA</vidpid><usage><led key="131"/><led key="38"/></usage></device>
              <device><vidpid>0B051846</vidpid><usage><led key="0"/></usage></device></group>
          </viewport>
          <effectList>
            <effect key="Static4"><initColor><hue>0</hue><saturation>1</saturation><lightness>0.5</lightness><alpha>1</alpha></initColor></effect>
            <effect key="Static5"><initColor><hue>0.3333333</hue><saturation>1</saturation><lightness>0.5</lightness><alpha>1</alpha></initColor></effect>
          </effectList></root>"#;
        let c = parse(xml).unwrap();
        assert_eq!(c, BTreeMap::from([(0x79, "#ff0000".to_string()), (0x85, "#00ff00".to_string())]));
        assert!(parse("<a>").is_err());
        assert!(parse("<a/>").unwrap().is_empty());
    }
}
