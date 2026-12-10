//! Stampa per 12 secondi lo stato dei runtime LLM: `cargo run -p mct-core --example llm`
fn main() {
    let mut m = mct_core::Monitor::new();
    for _ in 0..6 {
        let s = m.sample();
        for r in s.llm.runtimes.iter().filter(|r| r.online) {
            println!("{} {:?}", r.name, r.request);
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}
