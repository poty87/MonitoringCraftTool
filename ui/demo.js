// Backend dimostrativo: usato SOLO quando ui/index.html viene aperto in un browser
// normale (senza Tauri), per vedere e modificare la grafica senza ricompilare.
// Nell'app vera questo file non fa nulla.
(function () {
  if (window.__TAURI__) return;

  const hw = [], sensors = [], gen = [];
  let H = null;
  const addHw = (id, name, kind, source) => { H = id; hw.push({ id, name, kind, source }); };
  // f(t) = base + amp * onda + rumore, deterministica nel tempo
  const add = (category, name, unit, base, amp = 0, period = 60, noise = 0) => {
    const id = `${H}/${category}/${name}`.toLowerCase().replace(/[^a-z0-9/]+/g, "_");
    const ph = sensors.length * 1.7;
    sensors.push({ id, hw: H, category, name, unit });
    gen.push((t) => {
      const s = t / 1000;
      const n = noise ? (Math.sin(s * 12.9898 + ph) * 43758.5453 % 1) * noise : 0;
      return Math.max(0, base + amp * Math.sin((s / period) * 2 * Math.PI + ph) + n);
    });
  };

  addHw("lhm:/amdcpu/0", "AMD Ryzen 7 7800X3D", "cpu", "LibreHardwareMonitor");
  add("Voltage", "Core (SVI3 TFN)", "V", 1.12, 0.06, 23, 0.01);
  add("Voltage", "SoC (SVI3 TFN)", "V", 1.05, 0.004, 40);
  for (let i = 1; i <= 8; i++) add("Voltage", `Core #${i} VID`, "V", 1.15, 0.07, 17 + i, 0.01);
  add("Clock", "Bus Speed", "MHz", 100);
  for (let i = 1; i <= 8; i++) add("Clock", `Core #${i}`, "MHz", 4600, 400, 13 + i, 60);
  add("Temperature", "Core (Tctl/Tdie)", "°C", 66, 14, 45, 1.5);
  add("Temperature", "CCD1 (Tdie)", "°C", 63, 13, 45, 1.5);
  add("Temperature", "Package", "°C", 67, 14, 45, 1.2);
  add("Load", "CPU Total", "%", 38, 28, 30, 6);
  add("Load", "CPU Core Max", "%", 62, 30, 20, 8);
  for (let i = 1; i <= 8; i++) add("Load", `CPU Core #${i}`, "%", 35, 30, 9 + i, 10);
  add("Power", "Package", "W", 68, 35, 30, 3);
  add("Power", "SoC", "W", 18, 2, 50, 0.5);
  add("Current", "Core (SVI3 TFN)", "A", 42, 20, 30, 2);

  addHw("nvml/0", "NVIDIA GeForce RTX 4080 SUPER", "gpu", "Driver NVIDIA");
  add("Temperature", "GPU Core", "°C", 61, 12, 70, 1);
  add("Temperature", "GPU Hot Spot", "°C", 72, 13, 70, 1);
  add("Load", "GPU Core", "%", 55, 40, 50, 8);
  add("Load", "GPU Memory Controller", "%", 30, 20, 50, 5);
  add("Load", "GPU Video Encode", "%", 0);
  add("Load", "GPU Memory", "%", 74, 3, 300);
  add("Clock", "GPU Core", "MHz", 2550, 150, 50, 30);
  add("Clock", "GPU Memory", "MHz", 11500);
  add("Power", "GPU Package", "W", 190, 110, 50, 10);
  add("Power", "Limite di potenza", "W", 320);
  add("Voltage", "GPU Core", "V", 0.98, 0.06, 50, 0.01);
  add("Fan", "GPU Fan 1", "RPM", 1450, 350, 70, 20);
  add("Control", "GPU Fan 1", "%", 48, 12, 70);
  add("SmallData", "GPU Memory Used", "MB", 12100, 400, 300, 30);
  add("SmallData", "GPU Memory Total", "MB", 16376);
  add("Throughput", "GPU PCIe Rx", "B/s", 40e6, 35e6, 20, 5e6);

  addHw("lhm:/lpc/nct6799d/0", "Nuvoton NCT6799D (ASUS ROG STRIX B650E-F)", "motherboard", "LibreHardwareMonitor");
  [["Vcore", 1.12, 0.05], ["+5V", 5.04, 0.01], ["AVSB", 3.36, 0.005], ["3VCC", 3.34, 0.005], ["+3.3V", 3.31, 0.005],
   ["+12V", 12.1, 0.02], ["DRAM", 1.35, 0.002], ["VBAT", 3.15, 0], ["VTT", 1.1, 0.003]].forEach(([n, b, a]) => add("Voltage", n, "V", b, a, 29, a / 3));
  add("Temperature", "Motherboard", "°C", 38, 2, 200, 0.3);
  add("Temperature", "CPU socket", "°C", 52, 8, 60, 0.5);
  add("Temperature", "VRM", "°C", 55, 8, 80, 0.5);
  add("Temperature", "Chipset", "°C", 58, 1, 300, 0.3);
  add("Fan", "CPU Fan", "RPM", 1100, 350, 45, 15);
  add("Fan", "AIO Pump", "RPM", 2650, 40, 90, 10);
  for (let i = 1; i <= 3; i++) add("Fan", `Chassis Fan #${i}`, "RPM", 850, 150, 60 + i * 5, 10);
  add("Control", "CPU Fan", "%", 52, 18, 45);

  addHw("lhm:/psu/corsair/0", "Corsair HX1000i", "psu", "LibreHardwareMonitor");
  add("Temperature", "Regolatori (VRM)", "°C", 38, 2, 200, 0.2);
  add("Temperature", "Interno alimentatore", "°C", 28, 1, 200, 0.2);
  add("Fan", "Ventola alimentatore", "RPM", 0);
  add("Voltage", "Ingresso dalla presa", "V", 230);
  [["+12V", 12.12, 0.03, 18, 7], ["+5V", 5.0, 0.03, 8.6, 0.8], ["+3.3V", 3.3, 0.008, 6.1, 0.4]].forEach(([n, v, dv, a, da]) => {
    add("Voltage", n, "V", v, dv, 50); add("Current", n, "A", a, da, 50); add("Power", n, "W", v * a, v * da, 50); });
  add("Power", "Potenza totale erogata", "W", 280, 85, 50);
  add("Power", "Somma delle tre linee", "W", 280, 85, 50);
  add("TimeSpan", "Acceso da", "s", 4316);
  add("TimeSpan", "Funzionamento totale", "s", 28289116);
  add("Load", "Carico sulla potenza nominale", "%", 28, 8.5, 50);

  addHw("lhm:/ram", "Memoria generica", "memory", "LibreHardwareMonitor");
  add("Load", "Memory", "%", 58, 6, 240, 0.4);
  add("Data", "Memory Used", "GB", 18.6, 2, 240, 0.1);
  add("Data", "Memory Available", "GB", 13.4, 2, 240, 0.1);
  add("Load", "Virtual Memory", "%", 44, 4, 240);
  addHw("lhm:/memory/dimm/0", "G.Skill F5-6000J3038F16G (DIMM 1)", "memory", "LibreHardwareMonitor");
  add("Temperature", "Temperature", "°C", 44, 3, 200, 0.2);
  add("Voltage", "VDD", "V", 1.35);

  addHw("lhm:/nvme/0", "Samsung SSD 990 PRO 2TB", "storage", "LibreHardwareMonitor");
  add("Temperature", "Composite Temperature", "°C", 44, 4, 120, 0.4);
  add("Temperature", "Temperature #2", "°C", 51, 5, 120, 0.4);
  add("Load", "Used Space", "%", 61.3);
  add("Level", "Percentage Used", "%", 3);
  add("Level", "Available Spare", "%", 100);
  add("Data", "Data Read", "GB", 38211);
  add("Data", "Data Written", "GB", 29870);
  add("Throughput", "Read Rate", "B/s", 30e6, 28e6, 15, 4e6);
  add("Throughput", "Write Rate", "B/s", 6e6, 6e6, 11, 1e6);
  addHw("sys/volumes", "Volumi (unità C:, D:, ...)", "storage", "Windows");
  add("Load", "C:\\ spazio usato", "%", 61.3);
  add("Data", "C:\\ spazio libero", "GB", 721);
  add("Load", "P:\\ spazio usato", "%", 22.4);
  add("Data", "P:\\ spazio libero", "GB", 1450);

  addHw("lhm:/nic/ethernet", "Ethernet", "network", "LibreHardwareMonitor");
  add("Throughput", "Upload Speed", "B/s", 3e5, 3e5, 19, 5e4);
  add("Throughput", "Download Speed", "B/s", 3e6, 3e6, 25, 4e5);
  add("Data", "Data Uploaded", "GB", 6.1);
  add("Data", "Data Downloaded", "GB", 48.2);
  add("Load", "Network Utilization", "%", 3, 2, 30, 0.5);
  addHw("lhm:/nic/wifi", "Wi-Fi", "network", "LibreHardwareMonitor");
  add("Throughput", "Upload Speed", "B/s", 2e4, 2e4, 13, 1e3);
  add("Throughput", "Download Speed", "B/s", 1e5, 1e5, 17, 1e4);
  for (const v of ["vEthernet (WSL)", "Bluetooth Network Connection", "Local Area Connection* 1"]) {
    addHw("lhm:/nic/" + v, v, "network", "LibreHardwareMonitor");
    add("Throughput", "Upload Speed", "B/s", 0);
    add("Throughput", "Download Speed", "B/s", 0);
  }

  addHw("llm/ollama", "Ollama", "llm", "Ollama");
  add("Load", "Processo CPU", "%", 4, 3, 20, 1);
  add("Data", "Processo RAM", "GB", 1.6);
  add("Factor", "Modelli caricati", "", 1);
  add("Data", "qwen3:14b VRAM", "GB", 10.2);
  add("Data", "qwen3:14b in RAM di sistema", "GB", 0);
  add("Load", "qwen3:14b su GPU", "%", 100);
  add("Factor", "qwen3:14b contesto", "token", 8192);

  const catalog = { rev: 1, hardware: hw, sensors };
  const minmax = new Map();
  let interval = 1000, timer = null, tickFn = null, log = null, autostart = false;
  const sample = () => {
    const t = Date.now();
    const values = gen.map((g) => g(t));
    const mins = [], maxs = [];
    values.forEach((v, i) => {
      const m = minmax.get(i) ?? [v, v];
      m[0] = Math.min(m[0], v); m[1] = Math.max(m[1], v);
      minmax.set(i, m); mins.push(m[0]); maxs.push(m[1]);
    });
    if (log) { log.rows++; log.bytes += 30 + log.columns * 7; }
    return {
      t, rev: 1, values, mins, maxs, uptime: 98000,
      sources: [
        { name: "LibreHardwareMonitor", ok: true, note: "Dati dimostrativi" },
        { name: "Driver NVIDIA", ok: true, note: "Dati dimostrativi" },
        { name: "Windows", ok: true, note: "Dati dimostrativi" },
        { name: "LLM", ok: true, note: "Attivo: Ollama" },
      ],
      processes: [
        { pid: 4120, name: "ollama.exe", cpu: 4.1, mem: 1.6e9 },
        { pid: 8812, name: "chrome.exe", cpu: 2.3, mem: 1.1e9 },
        { pid: 9932, name: "Code.exe", cpu: 1.2, mem: 9e8 },
        { pid: 7788, name: "monitoring-craft-tool.exe", cpu: 0.3, mem: 4.5e7 },
      ],
      llm: { runtimes: [
        { name: "Ollama", endpoint: "http://127.0.0.1:11434", online: true, version: "0.13.1", processes: ["ollama.exe", "ollama_llama_server.exe"], proc_cpu: 4, proc_mem: 1.6e9, metrics: [],
          models: [{ name: "qwen3:14b", family: "qwen3", params: "14.8B", quant: "Q4_K_M", size: 10.9e9, vram: 10.9e9, context: 8192, expires: new Date(Date.now() + 240000).toISOString() }] },
        { name: "LM Studio", endpoint: "http://127.0.0.1:1234", online: false, models: [], metrics: [], processes: [] },
        { name: "llama.cpp :8080", endpoint: "http://127.0.0.1:8080", online: true, models: [{ name: "Qwen3-14B-Q4_K_M.gguf", context: 131072 }], metrics: [], processes: ["llama-server.exe (PID 5120)"], proc_cpu: 3, proc_mem: 2e9,
          request: { processing: true, context_used: 169, context_max: 131072, prompt_tokens: 168, prompt_tps: 274, gen_tokens: 1, gen_tps: 0, source: "metrics" } },
        { name: "Strata :56360", endpoint: "http://127.0.0.1:56360", online: true, models: [{ name: "qwen4-35b-a3b-ud-iq4_xs", family: "qwen4-35b-a3b", context: 131072 }],
          metrics: [["Generazione", 179.1, "token/s"], ["Richieste in corso", 1, ""], ["Bozze MTP accettate", 71.4, "%"]],
          processes: ["server Strata di Unsloth Studio (PID 40100)", "strata.exe (PID 42192)", "strata-vision.exe (PID 40452)"], proc_cpu: 6, proc_mem: 9.8e9,
          request: { processing: true, context_used: 2310, context_max: 131072, prompt_tokens: 1056, prompt_tps: 3410, gen_tokens: 1254, gen_tps: 179.1, source: "metrics" } },
      ] },
      log: log ? { active: true, ...log } : { active: false, rows: 0, bytes: 0, columns: 0 },
      log_error: null,
      alarms: alarmRules.map((r) => {
        const v = values[sensors.findIndex((x) => x.id === r.id)];
        const st = alarmState.get(r.id) ?? {};
        const on = r.op === ">" ? v >= r.value : v <= r.value;
        if (on && !st.active) Object.assign(st, { active: true, since: t });
        if (!on) Object.assign(st, { active: false, since: null });
        if (st.snoozed_until && st.snoozed_until < t) st.snoozed_until = null;
        alarmState.set(r.id, st);
        return { id: r.id, active: !!st.active, snoozed_until: st.snoozed_until ?? null, since: st.since ?? null };
      }),
    };
  };
  const demoProfile = { supported: true, gpu_locked: false, gpu_mhz: 0, mem_mhz: 0, gpu_target: ",9751", follows_curve: false, last_action: "", last_result: "", last_ok: true, last_when: "" };
  const demoModes = { ia_modello: "unsloth/Qwen4-35B-A3B-GGUF", ia_preset: "qwen4-studio", attiva: "ia", gpu_auto: true,
    studio_motori: { "unsloth/Qwen4-35B-A3B-GGUF:UD-IQ4_XS": "strata" },
    ia_opzioni: { gguf_variant: "UD-IQ4_XS", max_seq_length: 131072, cache_type_kv: "q8_0", n_parallel: 2, llama_extra_args: ["--fit-target", "768", "--temp", "0.6"] },
    preset_file: "C:\\Users\\poty\\.claude\\local-llm\\profiles.json",
    modelli: [
      { path: "unsloth/Qwen4-35B-A3B-GGUF", nome: "Qwen4-35B-A3B-GGUF", model_id: "unsloth/Qwen4-35B-A3B-GGUF", formato: "gguf" },
      { path: "unsloth/gemma-4-31B-it-GGUF", nome: "gemma-4-31B-it-GGUF", model_id: "unsloth/gemma-4-31B-it-GGUF", formato: "gguf" },
      { path: "unsloth/medgemma-2-26B-A4B-it-GGUF", nome: "medgemma-2-26B-A4B-it-GGUF", model_id: "unsloth/medgemma-2-26B-A4B-it-GGUF", formato: "gguf" },
      { path: "unsloth/Inkling-2-Mini-GGUF", nome: "Inkling-2-Mini-GGUF", model_id: "unsloth/Inkling-2-Mini-GGUF", formato: "gguf" },
      { motore: "ollama", path: "llama3.2:3b", nome: "llama3.2:3b", model_id: "llama3.2:3b", formato: "ollama" }],
    preset: [
      { nome: "qwen4-studio", modello: "unsloth/Qwen4-35B-A3B-GGUF", nota: "Predefinito: Hermes, Hindsight, uso diretto.", opzioni: { gguf_variant: "UD-IQ4_XS", max_seq_length: 131072, cache_type_kv: "q8_0", n_parallel: 2, llama_extra_args: ["--fit-target", "768", "--temp", "0.6"] } },
      { nome: "nemochonk-strata", modello: "nemochonk-ultra", nota: "", opzioni: {}, external: { engine: "strata", port: 8080 } },
      { nome: "gemma31-traduzioni", modello: "unsloth/gemma-4-31B-it-GGUF", nota: "Traduzioni.", opzioni: { gguf_variant: "IQ4_XS", max_seq_length: 16384, cache_type_kv: "f16", n_parallel: 1, llama_extra_args: ["--spec-draft-n-max", "8"] } }] };
  const demoGpu = { attivo: "Profilo 2", profili: [
    { nome: "Profilo 1", max_mhz: 1980, max_mv: 925, power_limit: 100, mem_offset: 600, punti: [] },
    { nome: "Profilo 2", max_mhz: 1845, max_mv: 850, power_limit: 100, mem_offset: 600, punti: [] },
    { nome: "Profilo 3", max_mhz: 1845, max_mv: 875, power_limit: 100, mem_offset: 600, punti: [] },
    { nome: "Profilo 4", max_mhz: 1845, max_mv: 875, power_limit: 85, mem_offset: 600, punti: [] },
    { nome: "Profilo 5", max_mhz: 1845, max_mv: 875, power_limit: 70, mem_offset: 600, punti: [] }] };
  const demoFans = { attivo: "Silenzioso", profili: [{ nome: "Silenzioso", ventole: {} }, { nome: "Gaming", ventole: {} }] };
  let demoKb = { gestita: true, attivo: "Gioco", schema: "", profili: [] };
  let demoLuci = { mouse: { gestito: true, effetto: "fisso", colori: ["#ff0000", "", "#00a0ff"], luminosita: 100, velocita: 50 }, scheda: { gestita: true, luminosita: 100, canali: { scheda: { effetto: "fisso", colore: "#ff5000" }, argb1: { effetto: "arcobaleno", colore: "#ffffff" } }, nomi: { argb1: "Ventole e waterblock" } }, ram: { gestita: false, effetto: "fisso", colori: Array(5).fill("#8000ff"), luminosita: 100, velocita: 3 } };
  let demoLights = { spente: false, luminosita: 100, escludi: false };
  let demoHs = { installata: "1.4.1", fase: null }, demoHsFase = null;
  let alarmRules = [];
  const alarmState = new Map();

  window.DemoBackend = {
    async invoke(cmd, a = {}) {
      switch (cmd) {
        case "system_info": return { hostname: "POTY-PC (demo)", os: "Windows 11 Pro 24H2", cpu_model: "AMD Ryzen 7 7800X3D 8-Core Processor", cores_physical: 8, cores_logical: 16, ram_total: 32 * 1024 ** 3 };
        case "catalog": return catalog;
        case "history": {
          const now = Date.now(), n = Math.min(a.last ?? 3600, 3600);
          const t = Array.from({ length: n }, (_, i) => now - (n - i) * interval);
          const series = {};
          for (const id of a.ids) { const i = sensors.findIndex((s) => s.id === id); if (i >= 0) series[id] = t.map((tt) => gen[i](tt)); }
          return { t, series };
        }
        case "set_interval": interval = a.ms; if (tickFn) { clearInterval(timer); timer = setInterval(tickFn, interval); } return;
        case "reset_minmax": minmax.clear(); return;
        case "start_log": log = { path: "C:\\Users\\poty\\Documents\\MonitoringCraftTool\\Registrazioni\\MCT_demo.csv", rows: 0, bytes: 200, columns: catalog.sensors.length, started: new Date().toLocaleString("it-IT") }; return log;
        case "stop_log": { const p = log?.path; log = null; return p; }
        case "log_folder": return "C:\\Users\\poty\\Documents\\MonitoringCraftTool\\Registrazioni";
        case "open_log_folder": return;
        case "lhm_info": return { supported: false, installed: false, folder: "", log_tail: [] };
        case "lhm_install": case "lhm_start": return;
        case "settings_load": return localStorage.getItem("demo-settings");
        case "settings_save": localStorage.setItem("demo-settings", a.json); return;
        case "backups_list": return [{ name: "dashboard_2026-12-10_10-40-00.json", date: "10/12/2026 10:40", pins: 9, bytes: 900 }, { name: "dashboard_2026-12-09_18-02-11.json", date: "09/12/2026 18:02", pins: 6, bytes: 700 }];
        case "backup_read": return JSON.stringify({ "mct-pins": [] });
        case "backup_now": return;
        case "backup_restore_files": return [];
        case "hindsight_start": return;
        case "hindsight_state": return { ...demoHs };
        case "hindsight_check": return { installata: demoHs.installata, ultima: "1.5.0", data: "2026-12-29", nuova: demoHs.installata !== "1.5.0" };
        case "hindsight_update":
          for (const f of ["Chiudo Hindsight…", "Copio il database dei ricordi…", "Scarico e installo la 1.5.0…", "Avvio la 1.5.0: al primo avvio può dover convertire il database…"]) {
            demoHs.fase = f; demoHsFase?.({ payload: f }); await new Promise((r) => setTimeout(r, 700));
          }
          demoHs = { installata: "1.5.0", fase: null }; demoHsFase?.({ payload: null });
          return "Hindsight aggiornato dalla 1.4.1 alla 1.5.0 e riacceso. La copia del database di prima è in C:\\Users\\poty\\hindsight\\copie-aggiornamento\\database-1.4.1.";
        case "memchat_search": return [{ id: "c", testo: "Il piano dei test di PCA va rivisto prima della versione nuova" }];
        case "memchat_forget": return { cancellati: a.ids.length, lavori: 0, errori: [] };
        case "memchat_list": return [
          { key: "hermes:1", da: "Hermes", quando: "2026-12-11 16:20", primo: "Mi aiuti a scegliere la quantizzazione per Qwen?", testo: "[user] Mi aiuti a scegliere la quantizzazione per Qwen?\n\n[assistant] Con 24 GB di VRAM puoi usare Q5_K_M…", ids: ["a", "b"], ricordi: 3 },
          { key: "claude:2", da: "Claude (PCA)", quando: "2026-12-10 22:05", primo: "Rivedi il piano dei test del progetto", testo: "[role: user] Rivedi il piano dei test…", ids: ["c"], ricordi: 1 },
          { key: "doc:3", da: "Ricordo salvato", quando: "2026-12-09 09:12", primo: "Davide usa una RTX 3090", testo: "Davide usa una RTX 3090", ids: ["d"], ricordi: 1 }];
        case "settings_export": return "C:\\Users\\poty\\Documents\\MonitoringCraftTool\\Backup\\MonitoringCraftTool_dashboard_demo.json";
        case "app_version": return "0.5.0";
        case "autostart_get": return autostart;
        case "alarms_set": alarmRules = a.rules; return;
        case "alarm_snooze": for (const [k, st] of alarmState) if ((!a.id || a.id === k) && st.active) st.snoozed_until = Date.now() + a.minutes * 60000; return;
        case "psu_info": return { single_rail: true, fan_auto: true };
        case "net_adapters": return [{ name: "Ethernet", description: "Intel(R) Ethernet Controller I226-V", status: "Up" }, { name: "Wi-Fi", description: "Intel(R) Wi-Fi 7 BE200", status: "Disconnected" }];
        case "autostart_set": autostart = a.enabled; return autostart;
        case "check_update": return { current: "0.5.0", available: true, version: "0.5.1", notes: "Esempio di note di rilascio.", date: null };
        case "install_update": throw "Non disponibile nella modalità dimostrativa";
        case "profiles_state": return { ...demoProfile };
        case "profiles_set_gpu": demoProfile.gpu_target = a.core || a.mem ? `${a.core ?? 0},${a.mem ?? 0}` : ""; return;
        case "profiles_run":
          demoProfile.gpu_locked = a.action === "GpuFissa";
          demoProfile.gpu_mhz = demoProfile.gpu_locked ? 1965 : 0; demoProfile.follows_curve = demoProfile.gpu_locked;
          demoProfile.mem_mhz = demoProfile.gpu_locked ? 9751 : 0;
          demoProfile.last_result = demoProfile.gpu_locked ? "GPU bloccata: core 1965 MHz, memorie 9751 MHz" : "GPU di nuovo automatica";
          return { ...demoProfile };
        case "modes_get": return { ...demoModes, running: null };
        case "modes_models": return { ...demoModes, running: null, loaded: demoModes.attiva === "ia" ? [demoModes.ia_modello] : [] };
        case "modes_loaded": return demoModes.attiva === "ia" ? [demoModes.ia_modello] : [];
        case "modes_import": return { ...demoModes, running: null };
        case "system_caps": return { windows: true, nvidia: true, afterburner: true, studio: true, ollama: true, lmstudio: false, strata: true, hindsight: true };
        case "modes_set_ia": {
          const p = demoModes.preset.find((x) => x.nome === a.preset);
          if (p) { demoModes.ia_preset = p.nome; demoModes.ia_motore = p.external ? "strata" : "studio"; demoModes.ia_modello = p.modello; demoModes.ia_opzioni = { ...p.opzioni }; }
          else { demoModes.ia_preset = ""; demoModes.ia_modello = a.model ?? ""; demoModes.ia_motore = a.engine ?? "studio"; demoModes.ia_opzioni = {}; }
          return { ...demoModes, running: null };
        }
        case "modes_set_gpu_auto": demoModes.gpu_auto = a.enabled; return { ...demoModes, running: null };
        case "fans_get": return JSON.parse(JSON.stringify(demoFans));
        case "fans_save": Object.assign(demoFans, JSON.parse(JSON.stringify(a.config))); return JSON.parse(JSON.stringify(demoFans));
        case "fans_activate":
          if (a.name && !demoFans.profili.some((p) => p.nome === a.name)) throw `Profilo ventole "${a.name}" non trovato`;
          demoFans.attivo = a.name; return JSON.parse(JSON.stringify(demoFans));
        case "gpu_curve_info": {
          const base = (mv) => Math.min(2040, 210 + (mv - 450) * 2.6);
          const prof = (topMv, topMhz) => { const pts = []; for (let mv = 450; mv <= 1150; mv += 6.25) { const eff = Math.min(topMhz, topMhz - (topMv - mv) * 3.1); pts.push({ mv, base: base(mv), offset: Math.max(eff, 210) - base(mv) }); } return pts; };
          const p1 = prof(925, 1980), st = prof(875, 1845);
          return { curve: { gpu: "NVIDIA GeForce RTX 3090", bus: 20, points: st.map((p) => ({ uv: p.mv * 1000, khz: Math.round((p.base + p.offset) * 1000), delta_raw: Math.round(p.offset * 1000) })) },
            nvml: { gpc_offset_mhz: -300, mem_offset_mhz: 600, power_limit_w: 350, power_default_w: 350, power_min_w: 100, power_max_w: 365 },
            factory: st.map((p) => [p.mv * 1000, Math.round(p.base * 1000)]),
            ab_file: "C:\\Program Files (x86)\\MSI Afterburner\\Profiles\\VEN_10DE.cfg", dump: "C:\\ProgramData\\MonitoringCraftTool\\gpu-diagnostica.json",
            ab_profiles: [{ name: "Profile1", power_limit: 100, mem_offset: 600, points: p1, max_mhz: 1980, max_mv: 925 }, { name: "Startup", power_limit: 100, mem_offset: 600, points: st, max_mhz: 1845, max_mv: 875 }] };
        }
        case "gpu_profiles_get": case "gpu_profiles_import": return JSON.parse(JSON.stringify(demoGpu));
        case "gpu_factory_curve": return [];
        case "gpu_profile_save": {
          demoGpu.profili = demoGpu.profili.filter((p) => p.nome !== (a.vecchio ?? a.profilo.nome));
          demoGpu.profili.push(a.profilo); demoGpu.profili.sort((x, y) => x.nome.localeCompare(y.nome));
          return JSON.parse(JSON.stringify(demoGpu));
        }
        case "gpu_profiles_delete": demoGpu.profili = demoGpu.profili.filter((p) => p.nome !== a.nome); return JSON.parse(JSON.stringify(demoGpu));
        case "gpu_profile_apply": demoGpu.attivo = a.nome; return a.nome ? `${a.nome} applicato: 127 punti della curva, limite di potenza 100% (350 W)` : "Curva di fabbrica ripristinata, limite di potenza 100% (350 W)";
        case "luci_master_get": return { ...demoLights, gestite: demoLuci.scheda.gestita || demoLuci.ram.gestita || (!demoLights.escludi && (demoKb.gestita || demoLuci.mouse.gestito)) };
        case "luci_master_set": demoLights = { ...a.stato }; return this.invoke("luci_master_get");
        case "luci_get": return structuredClone(demoLuci);
        case "luci_save": demoLuci = structuredClone(a.config); return;
        case "ram_activate": await new Promise((r) => setTimeout(r, 300)); return "luci applicate, 5 LED per modulo";
        case "ram_status": return { ok: true, msg: "luci applicate, 5 LED per modulo" };
        case "luci_status": return { mouse: { nome: "ASUS ROG Pugio" }, mouse_errore: null, scheda: { firmware: "AULA3-6K75-0206", fissi: 8, rgb: 2, argb: 2, rgb_separati: true, chipset: 3 }, scheda_errore: null };
        case "keyboard_get": return structuredClone(demoKb);
        case "keyboard_save": demoKb = structuredClone(a.config); return;
        case "keyboard_status": return { tastiera: { nome: "ASUS TUF Gaming K7", layout: 208, firmware: "01.00.53" }, errore: null, conflitto: true };
        case "keyboard_import": return { 0: "#ff0000", 133: "#00ff00", 140: "#00ff00", 141: "#00ff00", 149: "#00ff00" };
        case "keyboard_boot_color": case "keyboard_asus_service": return;
        case "mode_apply":
          await new Promise((r) => setTimeout(r, 600));
          demoModes.attiva = a.mode;
          if (a.mode === "gioco") { demoProfile.gpu_locked = false; demoProfile.gpu_mhz = 0; }
          return a.mode === "gioco" ? "Modalità gioco attiva: Hindsight chiuso, modello scaricato, server di Studio chiuso, GPU di nuovo automatica. VRAM liberata 21.4 GB (ora in uso 0.9 GB)."
            : `Modalità IA attiva: ${demoModes.ia_modello.split("/").pop()} (${demoModes.ia_preset || "impostazioni di Studio"}) caricato, Hindsight pronto.`;
      }
    },
    async listen(ev, fn) {
      if (ev === "hindsight-fase") demoHsFase = fn;
      if (ev !== "sample") return;
      tickFn = () => fn({ payload: sample() });
      timer = setInterval(tickFn, interval);
      tickFn();
    },
  };
})();
