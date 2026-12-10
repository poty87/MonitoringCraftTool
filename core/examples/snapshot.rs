//! Stampa il catalogo e un campione: `cargo run -p mct-core --example snapshot`
fn main() {
    let mut m = mct_core::Monitor::new();
    m.sample();
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let s = m.sample();
    let cat = m.catalog();
    for h in &cat.hardware {
        println!("== [{}] {} ({})", h.kind, h.name, h.source);
        for (i, se) in cat.sensors.iter().enumerate().filter(|(_, s)| s.hw == h.id) {
            println!("   {:<12} {:<35} {:>12.2} {}", se.category, se.name, s.values[i], se.unit);
        }
    }
    for src in &s.sources {
        println!("{} {}: {}", if src.ok { "OK " } else { "-- " }, src.name, src.note);
    }
}
