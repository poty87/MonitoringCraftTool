// MonitoringCraftTool - interfaccia
// Il backend Rust invia un evento "sample" a ogni giro con i valori di tutti i sensori.
// L'elenco dei sensori (catalogo) si richiede solo quando cambia (campo rev).

const api = window.__TAURI__
  ? { invoke: (c, a) => window.__TAURI__.core.invoke(c, a), listen: (e, f) => window.__TAURI__.event.listen(e, f) }
  : window.DemoBackend;

const $ = (id) => document.getElementById(id);
const view = $("view");
const MAX_POINTS = 3600;

// ------------------------------------------------------------------ stato
const SETTINGS_KEYS = ["mct-pins", "mct-range", "mct-expanded", "mct-closed", "mct-tab", "mct-logsel", "mct-interval", "mct-theme", "mct-autoupdate"];
let saveTimer = null;
const store = {
  get(k, d) { try { const v = localStorage.getItem(k); return v == null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) {
    localStorage.setItem(k, JSON.stringify(v));
    clearTimeout(saveTimer);
    saveTimer = setTimeout(saveSettings, 1000); // salvataggio su file (con backup) dopo 1 s
  },
};
function settingsJson() {
  const o = {};
  for (const k of SETTINGS_KEYS) { const v = localStorage.getItem(k); if (v != null) o[k] = JSON.parse(v); }
  return JSON.stringify(o, null, 2);
}
function saveSettings() {
  return api.invoke("settings_save", { json: settingsJson() }).catch((e) => console.error("Salvataggio impostazioni:", e));
}
/** Applica impostazioni lette da file (avvio, ripristino, importazione). */
function applySettings(obj, save) {
  for (const k of SETTINGS_KEYS) if (k in obj) localStorage.setItem(k, JSON.stringify(obj[k]));
  pins = store.get("mct-pins", []);
  dashRange = store.get("mct-range", 300);
  expanded = new Set(store.get("mct-expanded", []));
  closedGroups = new Set(store.get("mct-closed", []));
  activeTab = store.get("mct-tab", "dashboard");
  logSel = store.get("mct-logsel", { every: 1 });
  intervalMs = store.get("mct-interval", 1000);
  const th = store.get("mct-theme", null);
  if (th) document.documentElement.dataset.theme = th;
  $("interval").value = String(intervalMs);
  api.invoke("set_interval", { ms: intervalMs });
  if (save) saveSettings();
  syncAlarms();
  buildNav();
  renderView();
}
let catalog = { rev: -1, hardware: [], sensors: [] };
let idx = new Map();      // id sensore -> posizione nei valori
let metaById = new Map(); // id sensore -> descrizione
let hwById = new Map();
let last = null;          // ultimo campione
let loadingCatalog = false;
const series = new Map(); // id -> { t: [], v: [] }
let pins = store.get("mct-pins", []);                 // [{ id, chart }]
let dashRange = store.get("mct-range", 300);           // secondi mostrati nei grafici
let expanded = new Set(store.get("mct-expanded", []));
let closedGroups = new Set(store.get("mct-closed", []));
let activeTab = store.get("mct-tab", "dashboard");
let logSel = store.get("mct-logsel", { every: 1 });
let intervalMs = store.get("mct-interval", 1000);
let cells = new Map();    // id -> { val, min, max } celle da aggiornare
let charts = [];          // grafici visibili: { canvas, id }
let logError = null;
let logFolder = null;

// ------------------------------------------------------------------ schede
const ICONS = {
  dashboard: '<path d="M3 3h8v8H3zM13 3h8v5h-8zM13 10h8v11h-8zM3 13h8v8H3z"/>',
  cpu: '<path d="M7 7h10v10H7zM9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3"/>',
  gpu: '<path d="M2 6h20v11H2zM6 17v3M18 17v3"/><circle cx="9" cy="11.5" r="2.5"/><circle cx="16" cy="11.5" r="2.5"/>',
  memory: '<path d="M3 7h18v9H3zM7 16v3M11 16v3M15 16v3M7 10v3M11 10v3M15 10v3"/>',
  motherboard: '<path d="M3 3h18v18H3zM7 7h5v5H7zM15 7h2M15 11h2M7 16h10"/>',
  psu: '<path d="M3 5h18v14H3zM17 9h.01M17 12h.01M17 15h.01"/><circle cx="9.5" cy="12" r="4"/><path d="M10 9.5 8.5 12h2L9 14.5"/>',
  storage: '<path d="M4 4h16v16H4z"/><circle cx="12" cy="12" r="4"/><path d="M12 12h.01"/>',
  network: '<path d="M2 9a15 15 0 0 1 20 0M5 13a10 10 0 0 1 14 0M8.5 16.5a5 5 0 0 1 7 0M12 20h.01"/>',
  llm: '<path d="M12 3l2.5 5.5L20 11l-5.5 2.5L12 19l-2.5-5.5L4 11l5.5-2.5z"/>',
  other: '<circle cx="5" cy="12" r="1.5"/><circle cx="12" cy="12" r="1.5"/><circle cx="19" cy="12" r="1.5"/>',
  log: '<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3" fill="currentColor"/>',
  profiles: '<path d="M13 2 4 14h7l-1 8 9-12h-7z"/>',
  settings: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M4.9 19.1 7 17M17 7l2.1-2.1"/>',
};
const TABS = [
  { id: "dashboard", label: "Dashboard" },
  { id: "cpu", label: "CPU", kind: "cpu" },
  { id: "gpu", label: "GPU", kind: "gpu" },
  { id: "memory", label: "Memoria", kind: "memory" },
  { id: "motherboard", label: "Scheda madre", kind: "motherboard" },
  { id: "psu", label: "Alimentatore", kind: "psu", hideEmpty: true },
  { id: "storage", label: "Archiviazione", kind: "storage" },
  { id: "network", label: "Rete", kind: "network" },
  { id: "llm", label: "LLM", kind: "llm" },
  { id: "other", label: "Altro", kind: "other", hideEmpty: true },
  { sep: true },
  { id: "profiles", label: "Regolazioni" },
  { id: "log", label: "Registrazione" },
  { id: "settings", label: "Impostazioni" },
];

const CATEGORIES = [
  ["Temperature", "Temperature"], ["Voltage", "Tensioni"], ["Clock", "Frequenze"], ["Load", "Carico"],
  ["Power", "Consumi"], ["Current", "Correnti"], ["Fan", "Ventole"], ["Control", "Controllo ventole"],
  ["Frequency", "Frequenze (Hz)"], ["Throughput", "Velocità di trasferimento"], ["Data", "Dati e memoria"],
  ["SmallData", "Dati e memoria (MB)"], ["Level", "Livelli (usura, batteria)"], ["Factor", "Altri valori"],
  ["Energy", "Energia"], ["Timing", "Tempi"], ["Flow", "Flusso"], ["Noise", "Rumore"], ["TimeSpan", "Tempo di funzionamento"],
];
const CAT_ORDER = new Map(CATEGORIES.map(([k], i) => [k, i]));
const CAT_LABEL = new Map(CATEGORIES);

// ------------------------------------------------------------------ formati
const nf = (v, d) => v.toLocaleString("it-IT", { minimumFractionDigits: d, maximumFractionDigits: d });
function human(bytes, perSec) {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (Math.abs(bytes) >= 1024 && i < u.length - 1) { bytes /= 1024; i++; }
  return { num: nf(bytes, i === 0 ? 0 : 1), unit: u[i] + (perSec ? "/s" : "") };
}
/** Restituisce { num, unit } pronti da mostrare. */
function fmt(v, unit) {
  if (v == null || !Number.isFinite(v)) return { num: "–", unit: "" };
  switch (unit) {
    case "B/s": return human(v, true);
    case "GB": return v >= 1024 ? { num: nf(v / 1024, 2), unit: "TB" } : { num: nf(v, v >= 100 ? 1 : 2), unit };
    case "MB": return v >= 10240 ? { num: nf(v / 1024, 1), unit: "GB" } : { num: nf(v, 0), unit };
    case "s": return { num: v >= 86400 ? `${nf(Math.floor(v / 86400), 0)} g ${fmtDuration(v % 86400).slice(0, 5)}` : fmtDuration(v), unit: "" };
    case "V": return { num: nf(v, 3), unit };
    case "A": return { num: nf(v, 2), unit };
    case "%": case "°C": case "W": case "token/s": return { num: nf(v, 1), unit };
    case "MHz": case "RPM": case "token": case "Hz": return { num: nf(v, 0), unit };
    default: return { num: nf(v, Number.isInteger(v) ? 0 : 2), unit };
  }
}
const fmtS = (v, unit) => { const f = fmt(v, unit); return f.unit ? `${f.num} ${f.unit}` : f.num; };
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
function fmtDuration(sec) {
  sec = Math.max(0, Math.floor(sec));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}
function statusBadge(meta, v) {
  if (!meta || meta.category !== "Temperature" || v == null) return "";
  if (v >= 90) return '<span class="status crit"><svg viewBox="0 0 10 10"><rect width="10" height="10" rx="1" fill="currentColor"/></svg>Critica</span>';
  if (v >= 80) return '<span class="status warn"><svg viewBox="0 0 10 10"><path d="M5 0 10 10H0z" fill="currentColor"/></svg>Alta</span>';
  return "";
}

// ------------------------------------------------------------------ dati
const valueOf = (id) => { const i = idx.get(id); return last && i != null && last.rev === catalog.rev ? last.values[i] : null; };
const minOf = (id) => { const i = idx.get(id); return last && i != null && last.rev === catalog.rev ? last.mins[i] : null; };
const maxOf = (id) => { const i = idx.get(id); return last && i != null && last.rev === catalog.rev ? last.maxs[i] : null; };
const sensorsOf = (hwId) => catalog.sensors.filter((s) => s.hw === hwId);
const hwOfKind = (kind) => catalog.hardware.filter((h) => h.kind === kind && catalog.sensors.some((s) => s.hw === h.id));

function watchedIds() {
  return new Set([...pins.map((p) => p.id).filter((id) => !isControlPin(id)), ...expanded]);
}
async function ensureSeries(ids) {
  const missing = ids.filter((id) => !series.has(id));
  if (!missing.length) return;
  for (const id of missing) series.set(id, { t: [], v: [] });
  const h = await api.invoke("history", { ids: missing, last: MAX_POINTS });
  for (const id of missing) {
    const v = h.series[id];
    if (v) series.set(id, { t: h.t.slice(), v: v.slice() });
  }
}
function appendSample(s) {
  for (const id of watchedIds()) {
    const ser = series.get(id);
    if (!ser) continue;
    ser.t.push(s.t);
    ser.v.push(valueOf(id));
    if (ser.t.length > MAX_POINTS) { ser.t.shift(); ser.v.shift(); }
  }
}

async function refreshCatalog() {
  loadingCatalog = true;
  try {
    catalog = await api.invoke("catalog");
    idx = new Map(catalog.sensors.map((s, i) => [s.id, i]));
    metaById = new Map(catalog.sensors.map((s) => [s.id, s]));
    hwById = new Map(catalog.hardware.map((h) => [h.id, h]));
    syncAlarms();   // etichette delle notifiche con i nomi dei sensori
    buildNav();
    refreshView();  // ricostruisce la vista solo se i sensori che mostra sono cambiati
  } finally {
    loadingCatalog = false;
  }
}

async function onSample(s) {
  if (s.rev !== catalog.rev) {
    if (!loadingCatalog) await refreshCatalog();
    if (s.rev !== catalog.rev) return;
  }
  const lhmOk = (x) => x?.sources?.find((q) => q.name === "LibreHardwareMonitor")?.ok;
  const lhmChanged = last && lhmOk(last) !== lhmOk(s);
  last = s;
  logError = s.log_error;
  if (lhmChanged || pendingRender) refreshView();
  appendSample(s);
  updateView();
  updateAlarms(s.alarms);
  renderSources(s.sources);
  updateRecBadge(s.log);
  updateFansLive(s);
}

// ------------------------------------------------------------------ barra laterale
function buildNav() {
  const nav = $("tabs");
  nav.innerHTML = TABS.map((t) => {
    if (t.sep) return "<hr>";
    const n = t.kind ? hwOfKind(t.kind).reduce((a, h) => a + sensorsOf(h.id).length, 0) : null;
    if (t.hideEmpty && !n) return "";
    const count = t.id === "dashboard" ? pins.length : n;
    return `<button data-tab="${t.id}" class="${t.id === activeTab ? "active" : ""}">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICONS[t.id]}</svg>
      ${t.label}${count != null ? `<span class="count">${count || ""}</span>` : ""}</button>`;
  }).join("");
}
$("tabs").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-tab]");
  if (!b) return;
  setTab(b.dataset.tab);
});
function setTab(id) {
  activeTab = id;
  store.set("mct-tab", id);
  buildNav();
  renderView();
  view.scrollTop = 0;
}

function renderSources(list) {
  $("sources").innerHTML = list.map((s) => `<div title="${esc(s.note)}"><i class="${s.ok ? "ok" : ""}"></i>${esc(s.name)}</div>`).join("");
}

// ------------------------------------------------------------------ viste
// Il catalogo dei sensori cambia spesso (un modello LLM che inizia a rispondere, un sensore che
// per un attimo non da' valore...). Ricostruire la vista a ogni cambio chiudeva menu e finestre
// aperti: ora la vista si ricostruisce solo se cambia quello che mostra, e mai mentre la si usa.
let renderedSig = null, pendingRender = false;
function viewSig() {
  const tab = TABS.find((t) => t.id === activeTab) ?? TABS[0];
  const sens = (m) => m ? `${m.id}|${m.name}|${m.category}|${m.unit}` : "";
  if (tab.id === "dashboard") return JSON.stringify(pins.map((p) => { const m = metaById.get(p.id); return [sens(m), m && hwById.get(m.hw)?.name]; }));
  if (tab.kind) {
    const lhmOk = !!last?.sources?.find((s) => s.name === "LibreHardwareMonitor")?.ok;
    return JSON.stringify([lhmOk, hwOfKind(tab.kind).map((h) => [h.id, h.name, sensorsOf(h.id).map(sens)])]);
  }
  return "";  // registrazione, profili, impostazioni: non dipendono dall'elenco dei sensori
}
/** L'utente sta usando la vista: un campo o un menu a tendina attivo, un menu del riquadro aperto. */
function userBusy() {
  const a = document.activeElement;
  if (a && a !== document.body && view.contains(a) && a.matches("input, select, textarea")) return true;
  return colorOpen >= 0 || alarmOpen >= 0 || !!view.querySelector(".tile.dragging");
}
function refreshView() {
  const tab = TABS.find((t) => t.id === activeTab) ?? TABS[0];
  if (userBusy()) { pendingRender = true; return; }
  pendingRender = false;
  if (tab.id === "log") { const c = $("log-count"); if (c) c.textContent = `${catalog.sensors.length} sensori`; return; }
  if (tab.id === "profiles") { refreshFanEditor(); return; }
  if (viewSig() === renderedSig) return;
  const y = view.scrollTop;
  renderView();
  view.scrollTop = y;
}
let netCells = [];          // celle del riepilogo schede di rete: { el, id }
function renderView() {
  cells = new Map();
  netCells = [];
  charts = [];
  const tab = TABS.find((t) => t.id === activeTab) ?? TABS[0];
  $("tab-title").textContent = tab.label;
  if (tab.id === "dashboard") renderDashboard();
  else if (tab.id === "log") renderLog();
  else if (tab.id === "settings") renderSettings();
  else if (tab.id === "profiles") renderProfiles();
  else renderKind(tab.kind);
  ensureSeries([...watchedIds()]).then(updateView);
  updateView();
  renderedSig = viewSig();
  pendingRender = false;
}

function updateView() {
  if (!last) return;
  for (const [id, c] of cells) {
    const v = valueOf(id), meta = metaById.get(id);
    const unit = meta?.unit;
    if (c.val) c.val.innerHTML = statusBadge(meta, v) + esc(fmtS(v, unit));
    if (c.big) { const f = fmt(v, unit); c.big.innerHTML = `${esc(f.num)}<small>${esc(f.unit)}</small>`; }
    if (c.min) c.min.textContent = fmtS(minOf(id), unit);
    if (c.max) c.max.textContent = fmtS(maxOf(id), unit);
    if (c.mm) c.mm.innerHTML = `min ${esc(fmtS(minOf(id), unit))} · max ${esc(fmtS(maxOf(id), unit))}${statusBadge(meta, v) ? " · " + statusBadge(meta, v) : ""}`;
  }
  for (const c of netCells) c.el.textContent = fmtS(valueOf(c.id), metaById.get(c.id)?.unit);
  for (const c of charts) drawChart(c.canvas, c.id);
  if (activeTab === "log") updateLogStatus();
  if (activeTab === "cpu") updateProcs();
  if (activeTab === "llm") updateLlm();
}

// ----- componenti (CPU, GPU, ...)
const KIND_HELP = {
  cpu: "Per tensioni, temperature e frequenze per core serve LibreHardwareMonitor.",
  gpu: "Le GPU NVIDIA sono lette dal driver. Per GPU AMD o Intel serve LibreHardwareMonitor.",
  motherboard: "Tensioni, ventole e temperature della scheda madre arrivano da LibreHardwareMonitor.",
  storage: "Temperature, usura e dati scritti degli SSD arrivano da LibreHardwareMonitor.",
  memory: "Tensioni e temperature dei moduli RAM arrivano da LibreHardwareMonitor (se supportati).",
};
function lhmHelp() {
  setTimeout(fillLhmHelp, 0);
  return `<div class="card help" id="lhm-help"><b>LibreHardwareMonitor non è attivo.</b> È il componente che legge tensioni, temperature, ventole e consumi.
    <div id="lhm-body">Controllo…</div></div>`;
}
async function fillLhmHelp() {
  const box = $("lhm-body");
  if (!box) return;
  let info;
  try { info = await api.invoke("lhm_info"); } catch { info = { supported: false }; }
  if (!info.supported) {
    box.innerHTML = `Avvia LibreHardwareMonitor come amministratore e attiva <code>Options → Remote Web Server → Run</code> (porta 8085).`;
    return;
  }
  box.innerHTML = `<p>${info.installed
      ? "È installato ma non risponde. Avvialo: se Windows lo chiede, conferma i permessi di amministratore."
      : "Non è installato. Posso scaricarlo e configurarlo io: Windows chiederà i permessi di amministratore una sola volta, poi partirà da solo a ogni accesso."}</p>
    <div class="row-btns">
      ${info.installed ? '<button class="primary" id="lhm-start">Avvia LibreHardwareMonitor</button><button id="lhm-install">Reinstalla</button>'
                       : '<button class="primary" id="lhm-install">Scarica e installa LibreHardwareMonitor</button>'}
    </div>
    ${info.log_tail?.length ? `<details style="margin-top:8px"><summary>Registro dell'installazione</summary><pre style="white-space:pre-wrap;font-size:11px">${esc(info.log_tail.join("\n"))}</pre></details>` : ""}
    <div class="err" id="lhm-err"></div>`;
  const run = (cmd) => api.invoke(cmd).then(() => {
    $("lhm-err").style.color = "var(--text-secondary)";
    $("lhm-err").textContent = "In corso… la pagina si aggiorna da sola appena i sensori sono disponibili.";
    setTimeout(fillLhmHelp, 15000);
  }).catch((e) => ($("lhm-err").textContent = String(e)));
  $("lhm-start")?.addEventListener("click", () => run("lhm_start"));
  $("lhm-install")?.addEventListener("click", () => run("lhm_install"));
}

function renderKind(kind) {
  const lhmOk = last?.sources?.find((s) => s.name === "LibreHardwareMonitor")?.ok;
  let html = "";
  if (kind === "llm") html += `<div id="llm-runtimes"></div>`;
  const hws = hwOfKind(kind);
  if (!lhmOk && KIND_HELP[kind]) html += lhmHelp();
  if (!hws.length && kind !== "llm") html += `<div class="empty">Nessun sensore disponibile per questa categoria.<br>${KIND_HELP[kind] ?? ""}</div>`;
  if (kind === "network" && hws.length) html += networkView(hws);
  else for (const h of hws) html += hwCard(h);
  if (kind === "psu" && hws.length) html += `<div class="card" id="psu-info" hidden></div>`;
  if (kind === "cpu") html += `<div class="card"><div class="card-head"><h2>Processi più attivi</h2><span class="src">aggiornati ogni 2 secondi</span></div><table class="procs" id="procs"></table></div>`;
  view.innerHTML = html;
  bindSensorTables();
  if (kind === "llm") renderLlm();
  if (kind === "psu") fillPsuInfo();
}

// ----- alimentatore: impostazioni lette via USB quando si apre la scheda (al massimo una volta al minuto,
// perche' LibreHardwareMonitor interroga lo stesso dispositivo)
let psuInfo = null, psuInfoAt = 0;
async function fillPsuInfo() {
  if (Date.now() - psuInfoAt > 60000) {
    psuInfoAt = Date.now();
    psuInfo = await api.invoke("psu_info").catch(() => null);
  }
  const box = $("psu-info");
  if (!box || !psuInfo) return;
  const say = (v, yes, no) => (v == null ? "non letto" : v ? yes : no);
  box.innerHTML = `<div class="card-head"><h2>Impostazioni dell'alimentatore</h2><span class="src">lette via USB</span></div>
    <table class="procs"><tr><td>Protezione della +12 V</td><td>${say(psuInfo.single_rail, "linea unica (single rail)", "linee divise (multi rail)")}</td></tr>
    <tr><td>Ventola</td><td>${say(psuInfo.fan_auto, "automatica", "velocità fissa")}</td></tr></table>`;
  box.hidden = false;
}

// ----- rete: in evidenza download/upload delle schede fisiche, le altre raggruppate in fondo
let netPhysical = null;   // nomi delle schede fisiche secondo Windows (null = non ancora letti)
const VIRTUAL_NIC = /virtual|vethernet|hyper-v|loopback|miniport|bluetooth|\btap\b|tap-|vpn|wireguard|tailscale|zerotier|vmware|virtualbox|teredo|isatap|npcap|filter|kernel debug|wi-fi direct|pseudo|docker|wsl/i;
function isPhysicalNic(h) {
  const n = h.name.toLowerCase();
  if (netPhysical && netPhysical.length) return netPhysical.some((a) => a.name.toLowerCase() === n || a.description.toLowerCase() === n);
  return !VIRTUAL_NIC.test(h.name);
}
function nicSpeeds(h) {
  const list = sensorsOf(h.id).filter((s) => s.category === "Throughput");
  return { down: list.find((s) => /download|ricez|receiv|\bin\b/i.test(s.name)), up: list.find((s) => /upload|invi|sent|\bout\b/i.test(s.name)) };
}
function networkView(hws) {
  if (netPhysical === null) {
    netPhysical = [];
    api.invoke("net_adapters").then((list) => { netPhysical = list; if (activeTab === "network") renderView(); }).catch(() => {});
  }
  const phys = hws.filter(isPhysicalNic), other = hws.filter((h) => !isPhysicalNic(h));
  const pinBtn = (s) => s ? `<button class="icon pin ${pins.some((p) => p.id === s.id) ? "on" : ""}" data-pin="${esc(s.id)}" title="Aggiungi/togli dalla dashboard">${pins.some((p) => p.id === s.id) ? "★" : "☆"}</button>` : "";
  let html = `<section class="card"><div class="card-head"><h2>Velocità delle schede di rete</h2><span class="src">schede fisiche del PC</span></div>
    <table class="procs nic"><tr><th>Scheda</th><th>↓ Download</th><th></th><th>↑ Upload</th><th></th></tr>`;
  for (const h of phys) {
    const { down, up } = nicSpeeds(h);
    html += `<tr><td>${esc(h.name)}</td><td class="num" data-net="${esc(down?.id ?? "")}">–</td><td>${pinBtn(down)}</td><td class="num" data-net="${esc(up?.id ?? "")}">–</td><td>${pinBtn(up)}</td></tr>`;
  }
  if (!phys.length) html += `<tr><td colspan="5">Nessuna scheda fisica trovata.</td></tr>`;
  html += `</table></section>`;
  for (const h of phys) html += hwCard(h);
  if (other.length) {
    html += `<details class="card others"><summary>Schede virtuali e di sistema <span class="n">${other.length}</span></summary>`;
    for (const h of other) html += hwCard(h);
    html += `</details>`;
  }
  setTimeout(() => {
    view.querySelectorAll("[data-net]").forEach((el) => el.dataset.net && netCells.push({ el, id: el.dataset.net }));
    updateView();
  }, 0);
  return html;
}

function hwCard(h) {
  const list = sensorsOf(h.id);
  const groups = new Map();
  for (const s of list) (groups.get(s.category) ?? groups.set(s.category, []).get(s.category)).push(s);
  const cats = [...groups.keys()].sort((a, b) => (CAT_ORDER.get(a) ?? 99) - (CAT_ORDER.get(b) ?? 99));
  let html = `<section class="card"><div class="card-head"><h2>${esc(h.name)}</h2><span class="src">${esc(h.source)} · ${list.length} sensori</span></div>`;
  for (const cat of cats) {
    const key = `${h.id}|${cat}`;
    const rows = groups.get(cat);
    html += `<details class="group" data-key="${esc(key)}" ${closedGroups.has(key) ? "" : "open"}>
      <summary>${esc(CAT_LABEL.get(cat) ?? cat)} <span class="n">${rows.length}</span></summary>
      <table class="sensors"><colgroup><col><col class="c-val"><col class="c-mm"><col class="c-mm"><col class="c-act"></colgroup>
      <tr><th>Sensore</th><th>Valore</th><th>Min</th><th>Max</th><th></th></tr>`;
    for (const s of rows) {
      const pinned = pins.some((p) => p.id === s.id);
      html += `<tr class="row" data-id="${esc(s.id)}"><td title="${esc(s.name)}">${esc(s.name)}</td>
        <td class="val"></td><td class="mm min"></td><td class="mm max"></td>
        <td class="act"><button class="icon chart-btn ${expanded.has(s.id) ? "on" : ""}" title="Mostra il grafico">${CHART_SVG}</button><button class="icon pin ${pinned ? "on" : ""}" title="${pinned ? "Togli dalla dashboard" : "Aggiungi alla dashboard"}">${pinned ? "★" : "☆"}</button></td></tr>`;
      if (expanded.has(s.id)) html += `<tr class="chartrow" data-for="${esc(s.id)}"><td colspan="5"><div class="rowchart"><canvas></canvas></div></td></tr>`;
    }
    html += `</table></details>`;
  }
  return html + `</section>`;
}
const CHART_SVG = '<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M1 12l4-5 3 3 3-6 4 5"/></svg>';

function bindSensorTables() {
  view.querySelectorAll("tr.row").forEach((tr) => {
    const id = tr.dataset.id;
    cells.set(id, { val: tr.querySelector(".val"), min: tr.querySelector(".min"), max: tr.querySelector(".max") });
  });
  view.querySelectorAll("tr.chartrow").forEach((tr) => charts.push({ canvas: tr.querySelector("canvas"), id: tr.dataset.for }));
  view.querySelectorAll("details.group").forEach((d) => d.addEventListener("toggle", () => {
    d.open ? closedGroups.delete(d.dataset.key) : closedGroups.add(d.dataset.key);
    store.set("mct-closed", [...closedGroups]);
  }));
}

view.addEventListener("click", (e) => {
  const quick = e.target.closest("button[data-pin]");
  if (quick) {
    togglePin(quick.dataset.pin);
    const y = view.scrollTop;
    renderView();
    view.scrollTop = y;
    return;
  }
  const pinBtn = e.target.closest("tr.row button.pin");
  const chartBtn = e.target.closest("button.chart-btn");
  if (pinBtn || chartBtn) {
    const id = e.target.closest("tr.row").dataset.id;
    if (pinBtn) togglePin(id);
    else {
      expanded.has(id) ? expanded.delete(id) : expanded.add(id);
      store.set("mct-expanded", [...expanded]);
    }
    const y = view.scrollTop;
    renderView();
    view.scrollTop = y;
  }
});

function togglePin(id) {
  const i = pins.findIndex((p) => p.id === id);
  if (i >= 0) pins.splice(i, 1);
  else pins.push(id === LIGHTS_PIN ? { id } : { id, chart: true });
  savePins();
  buildNav();
}

// ----- processi (scheda CPU)
function updateProcs() {
  const t = $("procs");
  if (!t || !last) return;
  t.innerHTML = `<tr><th>Processo</th><th class="num">PID</th><th class="num">CPU</th><th class="num">Memoria</th></tr>` +
    last.processes.map((p) => `<tr><td>${esc(p.name)}</td><td class="num">${p.pid}</td><td class="num">${nf(p.cpu, 1)}%</td><td class="num">${esc(fmtS(p.mem / 1048576, "MB"))}</td></tr>`).join("");
}

// ----- LLM
let llmSig = "";
function renderLlm() { llmSig = ""; updateLlm(); }
function updateLlm() {
  const box = $("llm-runtimes");
  if (!box || !last) return;
  const rts = last.llm.runtimes;
  const sig = JSON.stringify(rts.map((r) => [r.online, r.models.map((m) => [m.name, m.vram, m.context]), r.request]));
  if (sig === llmSig) return;
  llmSig = sig;
  const online = rts.filter((r) => r.online);
  const ep = (n) => esc(rts.find((r) => r.name.startsWith(n))?.endpoint ?? "");
  if (!online.length) {
    box.innerHTML = `<div class="card help"><b>Nessun runtime LLM rilevato.</b> L'app controlla ogni 2 secondi:<br>
      · <b>llama.cpp</b>: trova da sola ogni <code>llama-server</code> in esecuzione e la sua porta, compresi quelli avviati da Unsloth Studio e da altri programmi.
        Avvialo con <code>--metrics</code> per avere anche token del prompt e velocità di lettura.<br>
      · <b>Ollama</b> su <code>${ep("Ollama")}</code> (basta che Ollama sia aperto)<br>
      · <b>LM Studio</b> su <code>${ep("LM Studio")}</code> (scheda Developer → avvia il server)<br>
      · <b>Strata</b>: trova da sola il suo server, anche quello che Unsloth Studio avvia su una porta a caso, e ne legge la chiave.</div>`;
    return;
  }
  const GB = 1024 ** 3;
  box.innerHTML = online.map((r) => `<section class="card"><div class="card-head"><h2>${esc(r.name)}</h2>
      <span class="src">${esc(r.endpoint)}${r.version ? " · versione " + esc(r.version) : ""}${r.processes.length ? " · " + esc(r.processes.join(", ")) : ""}</span></div>
      ${r.request ? requestBlock(r.request) : ""}
      ${r.models.length ? `<div class="models">${r.models.map((m) => `<div class="model"><div class="mname">${esc(m.name)}</div><div class="kv">
        ${m.params ? `<span>Parametri</span><b>${esc(m.params)}</b>` : ""}
        ${m.quant ? `<span>Quantizzazione</span><b>${esc(m.quant)}</b>` : ""}
        ${m.family ? `<span>Architettura</span><b>${esc(m.family)}</b>` : ""}
        ${m.size != null ? `<span>Dimensione</span><b>${esc(fmtS(m.size / GB, "GB"))}</b>` : ""}
        ${m.vram != null ? `<span>In VRAM</span><b>${esc(fmtS(m.vram / GB, "GB"))}${m.size ? ` (${nf((m.vram / m.size) * 100, 0)}%)` : ""}</b>` : ""}
        ${m.context != null ? `<span>Contesto massimo</span><b>${esc(fmtS(m.context, "token"))}</b>` : ""}
        ${m.expires ? `<span>Scarica alle</span><b>${esc(new Date(m.expires).toLocaleTimeString("it-IT"))}</b>` : ""}
      </div></div>`).join("")}</div>` : `<p class="help">Nessun modello caricato in questo momento.</p>`}
    </section>`).join("");
}

/** Contesto, prompt e generazione dell'ultima richiesta (llama.cpp). */
function requestBlock(q) {
  const tok = (v) => (v == null ? "–" : nf(v, 0));
  const tps = (v) => (v == null ? "–" : nf(v, 1));
  const pct = q.context_used != null && q.context_max ? (q.context_used / q.context_max) * 100 : null;
  return `<div class="req">
    <div class="req-row"><span class="req-l">Contesto</span>
      <div class="bar"><span style="width:${pct == null ? 0 : Math.max(pct, 0.5).toFixed(2)}%"></span></div>
      <b>${tok(q.context_used)} / ${tok(q.context_max)} token${pct == null ? "" : ` (${nf(pct, 0)}%)`}</b></div>
    <div class="req-row"><span class="req-l">Prompt</span><b>${tok(q.prompt_tokens)} token · letti a ${tps(q.prompt_tps)} tok/s</b></div>
    <div class="req-row"><span class="req-l">Scritti</span><b>${tok(q.gen_tokens)} token · media ${tps(q.gen_tps)} tok/s</b>
      ${q.processing ? '<span class="live">in corso</span>' : ""}</div>
    ${q.source === "slots" ? `<p class="help">Token del prompt e velocità di lettura sono disponibili se <code>llama-server</code> viene avviato con <code>--metrics</code>.</p>` : ""}
  </div>`;
}

// ----- dashboard
// Colori tenui dei riquadri: di base dipendono dal componente (CPU, GPU...), ma ogni
// riquadro puo' averne uno scelto a mano. Sono mescolati allo sfondo al 12-14%,
// quindi testo bianco e grafici restano ben leggibili.
const TILE_COLORS = [
  ["blu", "#4a8fd9"], ["verde", "#3fae6a"], ["viola", "#9b72d6"], ["arancio", "#d0873a"],
  ["giallo", "#c9a227"], ["turchese", "#2fb0ae"], ["rosa", "#d46a9a"], ["rosso", "#d25555"],
  ["indaco", "#6670d8"], ["ciano", "#36a9d6"], ["lime", "#8fb83a"], ["smeraldo", "#2e9e83"],
  ["ambra", "#d9a03a"], ["terracotta", "#c46a48"], ["magenta", "#c25bc2"], ["lavanda", "#a08fd8"],
  ["oliva", "#9a9a45"], ["grigio blu", "#7a8fa8"],
];
const KIND_COLOR = { cpu: "#4a8fd9", gpu: "#3fae6a", memory: "#9b72d6", motherboard: "#d0873a", psu: "#8fb83a", storage: "#c9a227", network: "#2fb0ae", llm: "#d46a9a" };
function tileColor(p, hw) {
  if (p.color === "none") return null;
  if (p.color) return p.color;
  return hw ? KIND_COLOR[hw.kind] ?? null : null;
}
function colorMenu(p) {
  const cur = p.color ?? "auto";
  return `<div class="cmenu" role="menu">
    <button class="sw auto ${cur === "auto" ? "on" : ""}" data-c="auto" title="Automatico (in base al componente)">A</button>
    ${TILE_COLORS.map(([n, c]) => `<button class="sw ${cur === c ? "on" : ""}" data-c="${c}" title="${n}" style="--sw:${c}"></button>`).join("")}
    <button class="sw none ${cur === "none" ? "on" : ""}" data-c="none" title="Nessun colore">∅</button></div>`;
}
let colorOpen = -1;
let alarmOpen = -1;

// ----- allarmi: le regole stanno nei riquadri della dashboard (pins[i].alarm) e vengono
// controllate dal programma anche con la finestra nascosta; qui solo modifica e visualizzazione.
const BELL_SVG = '<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 11V7a4 4 0 0 1 8 0v4l1.5 1.5h-11z"/><path d="M6.5 14a1.6 1.6 0 0 0 3 0"/></svg>';
let alarmStatus = new Map();   // id -> { active, snoozed_until, since }
let alarmKey = "";
function savePins() {
  store.set("mct-pins", pins);
  syncAlarms();
}
/** Unita' in cui si scrive la soglia: le velocita' si inseriscono in MB/s. */
function alarmUnit(meta) {
  if (meta?.unit === "B/s") return { unit: "MB/s", f: 1024 * 1024 };
  return { unit: meta?.unit ?? "", f: 1 };
}
function alarmText(p) {
  const m = metaById.get(p.id), u = alarmUnit(m);
  return `${(p.alarm.value / u.f).toLocaleString("it-IT", { maximumFractionDigits: 3 })} ${u.unit}`.trim();
}
function syncAlarms() {
  const rules = pins.filter((p) => p.alarm?.on).map((p) => {
    const m = metaById.get(p.id), h = m && hwById.get(m.hw);
    return { id: p.id, op: p.alarm.op, value: p.alarm.value, label: m ? `${h ? h.name + " - " : ""}${m.name}` : p.id, value_text: alarmText(p) };
  });
  api.invoke("alarms_set", { rules }).catch((e) => console.error("Allarmi:", e));
}
function alarmMenu(p) {
  const m = metaById.get(p.id), u = alarmUnit(m);
  const cur = valueOf(p.id);
  const val = p.alarm ? p.alarm.value / u.f : Number.isFinite(cur) ? Math.round((cur / u.f) * 10) / 10 : "";
  return `<div class="amenu"><div class="amenu-t">Allarme quando il valore è</div>
    <div class="amenu-row"><select class="a-op"><option value=">" ${p.alarm?.op !== "<" ? "selected" : ""}>sopra o uguale a</option><option value="<" ${p.alarm?.op === "<" ? "selected" : ""}>sotto o uguale a</option></select>
    <input class="a-val" type="number" step="any" value="${esc(val)}"><span class="u">${esc(u.unit)}</span></div>
    <div class="amenu-row"><button class="primary a-save">${p.alarm ? "Salva" : "Attiva"}</button>${p.alarm ? '<button class="a-off">Rimuovi</button>' : ""}<button class="a-close">Annulla</button></div></div>`;
}
function updateAlarms(list) {
  alarmStatus = new Map((list ?? []).map((a) => [a.id, a]));
  document.querySelectorAll(".tile[data-id]").forEach((t) => {
    const a = alarmStatus.get(t.dataset.id);
    t.classList.toggle("alarming", !!a?.active && !a.snoozed_until);
    t.classList.toggle("snoozed", !!a?.active && !!a.snoozed_until);
  });
  const active = [...alarmStatus.values()].filter((a) => a.active);
  const bar = $("alarm-bar");
  const key = JSON.stringify(active.map((a) => [a.id, a.snoozed_until]));
  if (key !== alarmKey) {
    alarmKey = key;
    bar.hidden = !active.length;
    const hm = (ms) => new Date(ms).toLocaleTimeString("it-IT", { hour: "2-digit", minute: "2-digit" });
    bar.innerHTML = active.map((a) => {
      const p = pins.find((q) => q.id === a.id), m = metaById.get(a.id), h = m && hwById.get(m.hw);
      const thr = p?.alarm ? `${p.alarm.op === "<" ? "≤" : "≥"} ${alarmText(p)}` : "";
      return `<div class="al ${a.snoozed_until ? "snz" : ""}"><span class="ic">⚠</span>
        <span class="tx"><b>${esc(m?.name ?? a.id)}</b> <span class="hw">${esc(h?.name ?? "")}</span> · <span class="v" data-al="${esc(a.id)}"></span> (soglia ${esc(thr)})</span>
        ${a.snoozed_until ? `<span class="st">posticipato fino alle ${hm(a.snoozed_until)}</span>` : `<button data-snooze="${esc(a.id)}" data-min="15">Posticipa 15 min</button><button data-snooze="${esc(a.id)}" data-min="60">1 ora</button>`}</div>`;
    }).join("") + (active.filter((a) => !a.snoozed_until).length > 1 ? `<div class="al all"><button data-snooze="" data-min="15">Posticipa tutti (15 min)</button></div>` : "");
  }
  bar.querySelectorAll("[data-al]").forEach((el) => (el.textContent = fmtS(valueOf(el.dataset.al), metaById.get(el.dataset.al)?.unit)));
}
$("alarm-bar").addEventListener("click", async (e) => {
  const b = e.target.closest("button[data-snooze]");
  if (!b) return;
  await api.invoke("alarm_snooze", { id: b.dataset.snooze || null, minutes: Number(b.dataset.min) });
});
// segnale acustico nell'app finche' c'e' un allarme non posticipato (oltre alla notifica di Windows)
let audioCtx = null;
document.addEventListener("pointerdown", () => { audioCtx ??= new (window.AudioContext || window.webkitAudioContext)(); audioCtx.resume?.(); }, { capture: true });
setInterval(() => {
  const ringing = [...alarmStatus.values()].some((a) => a.active && !a.snoozed_until);
  if (!ringing || document.visibilityState !== "visible") return;
  try {
    audioCtx ??= new (window.AudioContext || window.webkitAudioContext)();
    for (const [dt, f] of [[0, 880], [0.3, 660]]) {
      const o = audioCtx.createOscillator(), g = audioCtx.createGain();
      o.frequency.value = f;
      g.gain.setValueAtTime(0.0001, audioCtx.currentTime + dt);
      g.gain.exponentialRampToValueAtTime(0.25, audioCtx.currentTime + dt + 0.02);
      g.gain.exponentialRampToValueAtTime(0.0001, audioCtx.currentTime + dt + 0.25);
      o.connect(g).connect(audioCtx.destination);
      o.start(audioCtx.currentTime + dt);
      o.stop(audioCtx.currentTime + dt + 0.3);
    }
  } catch { /* audio non disponibile */ }
}, 3000);
function renderDashboard() {
  const ranges = [[60, "1 min"], [300, "5 min"], [900, "15 min"], [3600, "1 ora"]];
  let html = `<div class="toolbar">Grafici: <span class="seg" id="ranges">${ranges.map(([s, l]) => `<button data-r="${s}" class="${s === dashRange ? "on" : ""}">${l}</button>`).join("")}</span>
    <span class="spacer"></span>
    ${pins.length ? `<span>Trascina i riquadri per riordinarli</span>` : ""}
    <button id="reset-mm" title="Azzera minimi e massimi di tutti i sensori">Azzera min/max</button></div>`;
  if (!pins.length) {
    html += `<div class="card empty"><b>La dashboard è vuota.</b><br>Apri una scheda (CPU, GPU, Scheda madre…) e premi ☆ accanto ai sensori che vuoi vedere qui.<br><br>
      <button class="primary" id="suggest">Aggiungi una selezione consigliata</button></div>`;
  } else {
    html += `<div class="tiles" id="tiles">` + pins.map((p, i) => {
      if (p.id === LIGHTS_PIN) return lightsTile(p, i);
      if (p.id === MODE_PIN) return modeTile(p, i);
      if (p.id === FAN_PIN) return fanTile(p, i);
      const m = metaById.get(p.id), h = m && hwById.get(m.hw);
      const col = tileColor(p, h);
      return `<div class="tile${p.chart ? " wide" : ""}${col ? " tinted" : ""}${colorOpen === i || alarmOpen === i ? " menu-open" : ""}${alarmStatus.get(p.id)?.active ? (alarmStatus.get(p.id).snoozed_until ? " snoozed" : " alarming") : ""}" data-i="${i}" data-id="${esc(p.id)}"${col ? ` style="--tint:${col}"` : ""}>
        <div class="th"><div class="names"><div class="name" title="${esc(m?.name ?? p.id)}">${esc(m?.name ?? "Sensore non disponibile")}</div>
          <div class="hwname">${esc(h ? `${h.name} · ${CAT_LABEL.get(m.category) ?? m.category}` : "non rilevato in questo momento")}</div></div>
          <div class="acts"><button class="icon t-alarm ${p.alarm?.on ? "on" : ""}" title="${p.alarm?.on ? `Allarme ${p.alarm.op === "<" ? "≤" : "≥"} ${esc(alarmText(p))}` : "Imposta un allarme"}">${BELL_SVG}</button><button class="icon t-color" title="Colore del riquadro"><span class="dot"></span></button><button class="icon t-chart ${p.chart ? "on" : ""}" title="Grafico sì/no">${CHART_SVG}</button><button class="icon t-del" title="Togli dalla dashboard">✕</button></div></div>
        ${colorOpen === i ? colorMenu(p) : ""}${alarmOpen === i ? alarmMenu(p) : ""}
        <div class="big"></div><div class="mm"></div>
        ${p.chart ? `<div class="chart"><canvas></canvas></div>` : ""}</div>`;
    }).join("") + `</div>`;
  }
  view.innerHTML = html;
  view.querySelectorAll(".tile:not(.lights, .mode, .fans)").forEach((t) => {
    cells.set(t.dataset.id, { big: t.querySelector(".big"), mm: t.querySelector(".mm") });
    const c = t.querySelector("canvas");
    if (c) charts.push({ canvas: c, id: t.dataset.id });
  });
  $("ranges").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-r]");
    if (!b) return;
    dashRange = Number(b.dataset.r);
    store.set("mct-range", dashRange);
    renderView();
  });
  $("reset-mm").addEventListener("click", () => api.invoke("reset_minmax"));
  $("suggest")?.addEventListener("click", suggestPins);
  bindTiles();
}

function bindTiles() {
  const tiles = $("tiles");
  if (!tiles) return;
  if (tiles.querySelector(".lights")) lightsRefresh();
  if (tiles.querySelector(".mode")) modeTileInit(tiles);
  if (tiles.querySelector(".fans")) fanTileInit(tiles);
  tiles.addEventListener("click", (e) => {
    const tile = e.target.closest(".tile");
    if (!tile) return;
    const i = Number(tile.dataset.i);
    if (e.target.closest(".lights-btn")) { lightsToggle(); return; }
    if (e.target.closest(".mode-switch")) { modeToggle(); return; }
    if (e.target.closest(".fan-next")) { fanNext(); return; }
    if (e.target.closest(".mode-load")) { runMode("ia"); return; }
    const sw = e.target.closest(".sw");
    if (e.target.closest(".t-color")) { colorOpen = colorOpen === i ? -1 : i; alarmOpen = -1; renderView(); return; }
    if (e.target.closest(".t-alarm")) { alarmOpen = alarmOpen === i ? -1 : i; colorOpen = -1; renderView(); return; }
    if (e.target.closest(".a-close")) { alarmOpen = -1; renderView(); return; }
    if (e.target.closest(".a-off")) { delete pins[i].alarm; alarmOpen = -1; savePins(); renderView(); return; }
    if (e.target.closest(".a-save")) {
      const u = alarmUnit(metaById.get(pins[i].id));
      const v = Number(String(tile.querySelector(".a-val").value).replace(",", "."));
      if (!Number.isFinite(v)) { tile.querySelector(".a-val").focus(); return; }
      pins[i].alarm = { op: tile.querySelector(".a-op").value, value: v * u.f, on: true };
      alarmOpen = -1;
      savePins();
      renderView();
      return;
    }
    if (sw) {
      if (sw.dataset.c === "auto") delete pins[i].color; else pins[i].color = sw.dataset.c;
      colorOpen = -1;
    }
    else if (e.target.closest(".t-del")) { pins.splice(i, 1); colorOpen = -1; }
    else if (e.target.closest(".t-chart")) { pins[i].chart = !pins[i].chart; }
    else return;
    savePins();
    buildNav();
    renderView();
  });
  // Riordino col mouse (eventi pointer, non il drag&drop HTML che dentro la finestra di
  // Windows viene intercettato): si afferra l'intestazione del riquadro e lo si rilascia su un altro.
  let drag = null;
  tiles.addEventListener("pointerdown", (e) => {
    const head = e.target.closest(".th");
    if (!head || e.button !== 0 || e.target.closest("button")) return;
    const t = head.closest(".tile");
    drag = { from: Number(t.dataset.i), tile: t, x: e.clientX, y: e.clientY, active: false };
    head.setPointerCapture(e.pointerId);
  });
  tiles.addEventListener("pointermove", (e) => {
    if (!drag) return;
    if (!drag.active) {
      if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 6) return;
      drag.active = true;
      drag.tile.classList.add("dragging");
      document.body.classList.add("dragging-tile");
    }
    tiles.querySelectorAll(".over").forEach((x) => x.classList.remove("over"));
    const over = document.elementFromPoint(e.clientX, e.clientY)?.closest(".tile");
    if (over && over !== drag.tile) over.classList.add("over");
  });
  const endDrag = (e, cancel) => {
    if (!drag) return;
    const d = drag;
    drag = null;
    document.body.classList.remove("dragging-tile");
    d.tile.classList.remove("dragging");
    tiles.querySelectorAll(".over").forEach((x) => x.classList.remove("over"));
    if (!d.active || cancel) return;
    const over = document.elementFromPoint(e.clientX, e.clientY)?.closest(".tile");
    if (!over || over === d.tile) return;
    const to = Number(over.dataset.i);
    const [p] = pins.splice(d.from, 1);
    pins.splice(to, 0, p);
    savePins();
    renderView();
  };
  tiles.addEventListener("pointerup", (e) => endDrag(e, false));
  tiles.addEventListener("pointercancel", (e) => endDrag(e, true));
}

/** Sceglie alcuni sensori utili da mettere subito in dashboard. */
function suggestPins() {
  const find = (kind, cat, re) => {
    const hws = new Set(hwOfKind(kind).map((h) => h.id));
    return catalog.sensors.find((s) => hws.has(s.hw) && s.category === cat && re.test(s.name))?.id;
  };
  const ids = [
    find("cpu", "Load", /total/i),
    find("cpu", "Temperature", /package|tctl|tdie|core max|core average/i) ?? find("cpu", "Temperature", /./),
    find("cpu", "Power", /package/i),
    find("cpu", "Clock", /core #1$|^cpu$/i) ?? find("cpu", "Clock", /^(?!bus)/i),
    find("memory", "Load", /./),
    find("gpu", "Load", /core/i),
    find("gpu", "Temperature", /core|hot/i),
    find("gpu", "Power", /package|total|board/i),
    find("gpu", "SmallData", /used/i) ?? find("gpu", "Load", /memory$/i),
    find("motherboard", "Voltage", /vcore/i),
    find("psu", "Power", /totale/i),
    find("storage", "Temperature", /./),
    find("network", "Throughput", /download/i),
  ].filter(Boolean);
  pins = [...new Set(ids)].map((id) => ({ id, chart: true }));
  savePins();
  buildNav();
  renderView();
}

// ----- registrazione
function renderLog() {
  const active = last?.log?.active;
  view.innerHTML = `<div class="recgrid">
    <section class="card"><div class="card-head"><h2>Stato</h2></div>
      <div class="stat" id="logstat"></div>
      <div class="row-btns">
        <button id="log-toggle" class="${active ? "danger" : "primary"}">${active ? "Ferma registrazione" : "Avvia registrazione"}</button>
        <label class="ctl">Scrivi una riga
          <select id="log-every" ${active ? "disabled" : ""}>
            ${[[1, "a ogni campione"], [2, "ogni 2 campioni"], [5, "ogni 5 campioni"], [10, "ogni 10 campioni"], [60, "ogni 60 campioni"]].map(([v, l]) => `<option value="${v}" ${v === logSel.every ? "selected" : ""}>${l}</option>`).join("")}
          </select></label>
        <button id="log-open">Apri cartella</button>
      </div>
      <div class="err" id="log-err"></div>
      <p class="help">Il file è un CSV (separatore <code>;</code>, virgola decimale) che si apre con Excel.
        Ogni riga viene scritta su disco subito e il file viene forzato sul disco ogni 5 secondi: se il PC si blocca
        o va in schermata blu, il file resta leggibile e si perdono al massimo gli ultimi secondi.
        Lo storico dei grafici in memoria copre l'ultima ora anche senza registrazione.</p>
    </section>
    <section class="card"><div class="card-head"><h2>Cosa viene registrato</h2><span class="spacer"></span><span class="src" id="log-count">${catalog.sensors.length} sensori</span></div>
      <p class="help">Vengono registrati <b>sempre tutti i sensori</b> di tutte le schede, non solo quelli della dashboard,
        più i processi che in quel momento usano più CPU. Se durante la registrazione compaiono nuovi sensori
        (per esempio carichi un modello LLM) la registrazione prosegue in un nuovo file <code>_parte2</code> che li comprende.</p>
      <p class="help">Accanto a ogni CSV c'è un file <code>_info.txt</code> con il modello di PC, l'hardware rilevato e la descrizione
        di ogni colonna. Per far analizzare un problema a Claude basta allegare entrambi i file.</p>
    </section></div>`;
  $("log-every").addEventListener("change", (e) => { logSel.every = Number(e.target.value); store.set("mct-logsel", logSel); });
  $("log-open").addEventListener("click", () => api.invoke("open_log_folder").catch((e) => ($("log-err").textContent = e)));
  $("log-toggle").addEventListener("click", toggleLog);
  updateLogStatus();
}

async function toggleLog() {
  $("log-err").textContent = "";
  try {
    if (last?.log?.active) {
      await api.invoke("stop_log");
    } else {
      await api.invoke("start_log", { every: logSel.every });
    }
  } catch (e) {
    $("log-err").textContent = String(e);
    return;
  }
  setTimeout(renderLog, intervalMs + 100);
}

function updateLogStatus() {
  const box = $("logstat");
  if (!box || !last) return;
  const l = last.log;
  box.innerHTML = l.active
    ? `<span>Stato</span><b style="color:var(--rec)">● In registrazione</b>
       <span>File</span><b>${esc(l.path)}</b>
       <span>Avviata</span><b>${esc(l.started)}</b>
       <span>Righe scritte</span><b>${l.rows.toLocaleString("it-IT")}</b>
       <span>Dimensione</span><b>${esc((({ num, unit }) => `${num} ${unit}`)(human(l.bytes)))}</b>
       <span>Sensori</span><b>${l.columns}</b>`
    : `<span>Stato</span><b>Ferma</b><span>Cartella</span><b id="logdir"></b>`;
  if (!l.active) {
    const show = (d) => { const el = $("logdir"); if (el) el.textContent = d; };
    logFolder ? show(logFolder) : api.invoke("log_folder").then((d) => { logFolder = d; show(d); });
  }
  if (logError) $("log-err").textContent = logError;
  const toggle = $("log-toggle");
  if (toggle && toggle.classList.contains("danger") !== l.active) renderLog();
}

let recStart = null;
function updateRecBadge(l) {
  const b = $("rec-badge");
  b.hidden = !l.active;
  if (l.active) {
    recStart ??= Date.now() - l.rows * intervalMs;
    b.textContent = `REC ${fmtDuration((Date.now() - recStart) / 1000)}`;
  } else recStart = null;
}
$("rec-badge").addEventListener("click", () => setTab("log"));

// ----- impostazioni: aggiornamenti e backup
let update = { state: "idle", info: null, error: null, progress: null };

async function checkUpdate(silent) {
  update = { ...update, state: "checking", error: null };
  if (activeTab === "settings") renderUpdateBox();
  try {
    update.info = await api.invoke("check_update");
    update.state = update.info.available ? "available" : "uptodate";
  } catch (e) {
    update.state = "error";
    update.error = String(e);
    if (silent) console.warn("Controllo aggiornamenti:", e);
  }
  $("upd-badge").hidden = update.state !== "available";
  if (update.state === "available") $("upd-badge").textContent = `Aggiornamento ${update.info.version}`;
  if (activeTab === "settings") renderUpdateBox();
}

async function installUpdate() {
  update.state = "installing";
  update.progress = null;
  renderUpdateBox();
  try {
    await api.invoke("install_update"); // al termine l'app si riavvia da sola
  } catch (e) {
    update.state = "error";
    update.error = String(e);
    renderUpdateBox();
  }
}

function renderUpdateBox() {
  const box = $("upd-box");
  if (!box) return;
  const i = update.info;
  const auto = store.get("mct-autoupdate", true);
  let status = "";
  switch (update.state) {
    case "checking": status = "Controllo in corso…"; break;
    case "uptodate": status = `<span style="color:var(--good)">●</span> Hai l'ultima versione.`; break;
    case "available": status = `<b>È disponibile la versione ${esc(i.version)}.</b>${i.notes ? `<p class="help">${esc(i.notes)}</p>` : ""}`; break;
    case "installing": {
      const p = update.progress;
      status = p?.total ? `Scaricamento ${nf((p.downloaded / p.total) * 100, 0)}%… poi l'app si riavvia.` : "Scaricamento e installazione…";
      break;
    }
    case "error": status = `<span class="err">Controllo non riuscito: ${esc(update.error)}</span>`; break;
    default: status = "Non ancora controllato.";
  }
  box.innerHTML = `<div class="stat"><span>Versione installata</span><b id="app-ver">${esc(i?.current ?? appVersion ?? "")}</b><span>Stato</span><b>${status}</b></div>
    <div class="row-btns">
      <button id="upd-check" ${update.state === "checking" || update.state === "installing" ? "disabled" : ""}>Controlla ora</button>
      ${update.state === "available" ? '<button class="primary" id="upd-install">Aggiorna ora</button>' : ""}
      <label class="ctl"><input type="checkbox" id="upd-auto" ${auto ? "checked" : ""}> Controlla all'avvio</label>
    </div>
    <p class="help">Gli aggiornamenti arrivano dalle release del repository GitHub del progetto e sono firmati:
      l'app installa solo pacchetti firmati con la chiave del progetto. Le impostazioni e la dashboard restano invariate.</p>`;
  $("upd-check").addEventListener("click", () => checkUpdate(false));
  $("upd-install")?.addEventListener("click", installUpdate);
  $("upd-auto").addEventListener("change", (e) => store.set("mct-autoupdate", e.target.checked));
}

function renderSettings() {
  view.innerHTML = `<section class="card"><div class="card-head"><h2>Avvio</h2></div>
      <label class="chk"><input type="checkbox" id="autostart"> Avvia con il computer</label>
      <p class="help">Se attivo, MonitoringCraftTool parte all'accesso a Windows ridotto a icona nella barra di sistema
        (vicino all'orologio) e chiudendo la finestra resta lì: per uscire usa <b>Esci</b> dal menu dell'icona.
        Se disattivo, non parte da solo e si chiude con la X.
        In entrambi i casi LibreHardwareMonitor si avvia insieme al programma e si chiude quando esci.</p>
      <div class="err" id="as-msg"></div>
    </section>
    <section class="card"><div class="card-head"><h2>Aggiornamenti</h2></div><div id="upd-box"></div></section>
    <section class="card"><div class="card-head"><h2>Backup delle impostazioni</h2></div>
      <p class="help">Ogni backup contiene tutto: dashboard con sensori, colori e allarmi, registrazione, tema, profili della GPU,
        profili delle ventole, luci di tastiera, mouse, PC e RAM, modalità gioco/IA con il modello scelto. Ogni 10 minuti, se qualcosa è cambiato, l'app tiene
        una copia (le ultime 5). Puoi ripristinarne una, oppure esportare tutto su file e importarlo su un altro PC.
        <b>Prima di formattare</b> esporta su file e copialo su una chiavetta o su un altro disco: le copie automatiche stanno sul disco del PC.
        Dopo un ripristino il profilo GPU attivo si riapplica con un clic sul suo bottone in Regolazioni.
        Il file esportato ricorda anche "Avvia con il computer"; ripristinando una copia dalla lista resta com'è.</p>
      <div class="row-btns" style="margin-bottom:12px">
        <button id="bk-now">Crea un backup adesso</button>
        <button id="bk-export">Esporta su file</button>
        <button id="bk-import">Importa da file</button>
        <input type="file" id="bk-file" accept=".json,application/json" hidden>
      </div>
      <div class="err" id="bk-msg"></div>
      <table class="procs" id="bk-list"></table>
    </section>`;
  renderUpdateBox();
  loadBackups();
  const as = $("autostart");
  api.invoke("autostart_get").then((v) => (as.checked = v)).catch(() => (as.disabled = true));
  as.addEventListener("change", async () => {
    $("as-msg").textContent = "";
    try { as.checked = await api.invoke("autostart_set", { enabled: as.checked }); }
    catch (e) { as.checked = !as.checked; $("as-msg").textContent = String(e); }
  });
  const msg = (t, ok) => { const m = $("bk-msg"); m.style.color = ok ? "var(--good)" : "var(--critical)"; m.textContent = t; };
  $("bk-now").addEventListener("click", async () => {
    try { await saveSettings(); await api.invoke("backup_now"); msg("Backup creato.", true); loadBackups(); } catch (e) { msg(String(e)); }
  });
  $("bk-export").addEventListener("click", async () => {
    try { const o = JSON.parse(settingsJson());
      o["mct-autostart"] = await api.invoke("autostart_get").catch(() => undefined);
      const p = await api.invoke("settings_export", { json: JSON.stringify(o, null, 2) }); msg(`Esportato in ${p}`, true); } catch (e) { msg(String(e)); }
  });
  $("bk-import").addEventListener("click", () => $("bk-file").click());
  $("bk-file").addEventListener("change", async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    try {
      const text = await f.text(), obj = JSON.parse(text);
      if (!SETTINGS_KEYS.some((k) => k in obj)) throw new Error("Il file non contiene una configurazione di MonitoringCraftTool");
      await api.invoke("backup_now");
      const files = await restoreFiles(text);
      if (typeof obj["mct-autostart"] === "boolean") await api.invoke("autostart_set", { enabled: obj["mct-autostart"] }).catch(() => {});
      applySettings(obj, true);
      setTab("settings");
      msg(`Importato: ${(obj["mct-pins"] ?? []).length} sensori in dashboard${files}.`, true);
    } catch (err) { msg(String(err.message ?? err)); }
  });
}

// ------------------------------------------------------------------ regolazioni (overclock, raffreddamento, IA locale)
const REG_TABS = [
  { id: "oc", label: "Overclock GPU", sections: ["sec-gp", "sec-vf", "sec-gpu"] },
  { id: "cool", label: "Raffreddamento", sections: ["sec-fans"] },
  { id: "ia", label: "IA locale", sections: ["sec-modes", "sec-hs", "sec-forget"] },
  { id: "kb", label: "Luci", sections: ["sec-lprof", "sec-kb", "sec-mouse", "sec-board", "sec-ram"] },
];
let regTab = localStorage.getItem("mct-reg-tab") || "oc";
// Divide la pagina in schede: ogni scheda mostra solo le sue sezioni, nell'ordine indicato.
function buildRegTabs() {
  const bar = document.createElement("div");
  bar.className = "reg-tabs";
  bar.innerHTML = REG_TABS.map((t) => `<button data-reg="${t.id}">${t.label}</button>`).join("");
  view.prepend(bar);
  for (const t of REG_TABS) for (const id of t.sections) { const el = $(id); if (el) { el.dataset.regGroup = t.id; view.appendChild(el); } }
  bar.querySelectorAll("[data-reg]").forEach((b) => b.addEventListener("click", () => { regTab = b.dataset.reg; localStorage.setItem("mct-reg-tab", regTab); showRegTab(); }));
  if (!REG_TABS.some((t) => t.id === regTab)) regTab = "oc";
  showRegTab();
}
function showRegTab() {
  view.querySelectorAll(".reg-tabs [data-reg]").forEach((b) => b.classList.toggle("on", b.dataset.reg === regTab));
  view.querySelectorAll("[data-reg-group]").forEach((el) => el.classList.toggle("reg-off", el.dataset.regGroup !== regTab));
  if (regTab === "oc") drawVf();
  if (regTab === "kb") kbRefresh();
  if (regTab === "ia" && modeState) refreshIaModels(false);
  if (regTab === "ia" && !mcLoaded && window.mcLoad && sysCaps?.hindsight !== false) window.mcLoad();
}

// ------------------------------------------------------------------ profili d'uso
// Nella dashboard la modalità d'uso è un riquadro con un nome riservato, come le luci.
const MODE_PIN = "@modalita";
const FAN_PIN = "@ventole";
const isControlPin = (id) => [LIGHTS_PIN, MODE_PIN, FAN_PIN].includes(id);
let modeMsg = null, modeReload = false, modeReadAt = 0;
const modeRunning = () => ["ia", "gioco"].find((m) => m === (modeBusy ?? modeState?.running));

/** Applica la modalità gioco o IA, da Regolazioni o dalla dashboard. */
async function runMode(mode) {
  if (modeBusy || modeState?.running) return;
  modeBusy = mode; profMsg = null; modeMsg = null; modeReload = false;
  modeMsgShow(); updateProfiles();
  try { modeMsg = { t: await api.invoke("mode_apply", { mode }), ok: true }; }
  catch (e) { modeMsg = { t: String(e), ok: false }; }
  modeBusy = null;
  modeMsgShow();
  await loadProfiles();
  await refreshIaModels(false);
}
function modeMsgShow() {
  const m = $("mode-msg"); if (!m) return;
  m.className = "prof-msg" + (modeMsg ? modeMsg.ok ? " ok" : " bad" : "");
  m.textContent = modeMsg?.t ?? "";
}
/** Stella accanto al titolo di una sezione, per mettere il suo riquadro nella dashboard. */
function initPinStar(btn, id) {
  const show = () => { const on = pins.some((p) => p.id === id); btn.textContent = on ? "★" : "☆"; btn.classList.toggle("on", on); };
  btn.addEventListener("click", () => { togglePin(id); show(); });
  show();
}

/** Riquadro di comando: intestazione comune a modalità d'uso e ventole; `body` è il contenuto. */
function controlTile(p, i, cls, name, sub, bigHint, body, always = false) {
  const col = tileColor(p, null);
  return `<div class="tile ${cls}${p.chart ? " wide" : ""}${col ? " tinted" : ""}${colorOpen === i ? " menu-open" : ""}" data-i="${i}" data-id="${p.id}"${col ? ` style="--tint:${col}"` : ""}>
    <div class="th"><div class="names"><div class="name">${name}</div>${p.chart || always ? `<div class="hwname">${sub}</div>` : ""}</div>
      <div class="acts"><button class="icon t-color" title="Colore del riquadro"><span class="dot"></span></button><button class="icon t-chart ${p.chart ? "on" : ""}" title="${p.chart ? "Riquadro piccolo" : bigHint}">${p.chart ? "⤡" : "⤢"}</button><button class="icon t-del" title="Togli dalla dashboard">✕</button></div></div>
    ${colorOpen === i ? colorMenu(p) : ""}
    ${body}</div>`;
}
function modeTile(p, i) {
  return controlTile(p, i, "mode", "Modalità IA", "Se la spegni passi alla modalità gioco", "Riquadro grande, con la scelta del modello", `
    <button class="mode-switch" role="switch"><span class="knob"></span><span class="lbl"></span></button>
    ${p.chart ? `<label class="mode-pick">Modello <select class="mode-sel"></select></label><button class="mode-load" hidden>Carica questo modello</button><div class="mode-note"></div>` : ""}`);
}
function modeTileShow() {
  const tile = document.querySelector(".tile.mode"); if (!tile) return;
  const run = modeRunning(), on = iaLoaded.length > 0;
  const noAi = sysCaps && !(sysCaps.studio || sysCaps.ollama || sysCaps.lmstudio);
  const sw = tile.querySelector(".mode-switch");
  const shown = run ? run === "ia" : on;
  sw.classList.toggle("on", shown);
  sw.classList.toggle("busy", !!run);
  sw.setAttribute("aria-checked", String(shown));
  sw.disabled = !!run || !!modeBusy || !modeState || !!noAi;
  sw.querySelector(".lbl").textContent = run === "ia" ? "Accendo…" : run ? "Spengo…" : on ? "Accesa" : "Spenta";
  sw.title = noAi ? "Serve Unsloth Studio, Ollama o LM Studio" : (run && modeState?.fase) || modeMsg?.t || (on ? "Passa alla modalità gioco" : "Accendi la modalità IA");
  const sel = tile.querySelector(".mode-sel"); if (!sel || !modeState) return;
  if (document.activeElement !== sel) { const o = iaOptions(); sel.innerHTML = o.html; sel.value = o.cur; }
  sel.disabled = !!run || !!noAi;
  tile.querySelector(".mode-load").hidden = !(modeReload && on && !run);
  const n = tile.querySelector(".mode-note");
  n.className = "mode-note" + (!run && modeMsg && !modeMsg.ok ? " bad" : "");
  n.textContent = noAi ? "Serve Unsloth Studio, Ollama o LM Studio." : run ? modeState.fase ?? "" : modeMsg?.t ?? (on ? `Caricato: ${iaLoaded.map(modelName).join(", ")}` : "");
  n.title = n.textContent;
}
/** Legge quali modelli sono caricati, al massimo una volta al minuto. */
async function modeTileRead() {
  if (Date.now() - modeReadAt < 60000 || modeRunning() || !document.querySelector(".tile.mode") || document.visibilityState !== "visible") return;
  modeReadAt = Date.now();
  const l = await api.invoke("modes_loaded").catch(() => null);
  if (!l || modeRunning()) return;
  // Caricati o scaricati fuori dall'app: l'ultimo messaggio non vale più.
  if (l.join() !== iaLoaded.join()) modeMsg = null;
  iaLoaded = l;
  modeTileShow();
}
setInterval(modeTileRead, 15000);
/** Collega la tendina e legge lo stato. */
async function modeTileInit(tiles) {
  tiles.querySelector(".mode-sel")?.addEventListener("change", async (e) => {
    const sel = e.target;
    try { await chooseIa(sel.value); modeReload = true; modeMsg = null; }
    catch (err) { modeMsg = { t: String(err), ok: false }; }
    sel.blur();
    modeTileShow();
  });
  modeTileShow();
  if (!sysCaps || !modeState) {
    [sysCaps, modeState] = await Promise.all([api.invoke("system_caps").catch(() => null), api.invoke("modes_get").catch(() => modeState)]);
    modeTileShow();
  }
  modeTileRead();
}
function modeToggle() {
  if (!iaLoaded.length && !modeState?.ia_modello) { modeMsg = { t: "Scegli prima il modello.", ok: false }; modeTileShow(); return; }
  runMode(iaLoaded.length ? "gioco" : "ia");
}
let profState = null, modeState = null, modeBusy = null, profMsg = null;
async function loadProfiles() {
  [profState, modeState] = await Promise.all([api.invoke("profiles_state").catch(() => null), api.invoke("modes_get").catch(() => null)]);
  if (activeTab === "profiles") updateProfiles();
}
function renderProfiles() {
  view.innerHTML = `<section class="card" id="sec-nocaps" hidden><div class="card-head"><h2>Su questo PC</h2></div><div class="help" id="caps-info"></div></section>
    <section class="card" id="sec-modes"><div class="card-head"><h2>Modalità d'uso</h2><button class="icon" id="mode-pin" title="Aggiungi/togli dalla dashboard"></button></div>
      <div class="modes">
        <button class="mode-btn" data-mode="gioco"><b>Modalità gioco</b><span>Scarica il modello LLM e libera la VRAM; la GPU torna alle frequenze automatiche.</span></button>
        <button class="mode-btn" data-mode="ia"><b>Modalità IA</b><span id="ia-sub">Accende Unsloth Studio e Hindsight e carica il modello scelto qui sotto.</span></button>
      </div>
      <div class="prof-msg" id="mode-fase"></div>
      <div class="prof-msg" id="mode-msg"></div>
      <div class="ia-pick">
        <label>Modello della modalità IA <select id="ia-pick"></select></label>
        <button id="ia-refresh">Aggiorna l'elenco</button>
        <button id="ia-import">Importa le configurazioni di local-llm</button>
      </div>
      <div class="help" id="ia-info"></div>
      <div class="prof-msg" id="ia-msg"></div>
      <p class="help">La modalità IA accende, se è spento, il programma del modello scelto (Unsloth Studio senza finestra, Ollama o il server di LM Studio)
        e carica il modello; intanto avvia Hindsight, se è installato. È attiva quando sono pronti tutti e due; se Hindsight non parte, il modello resta attivo. Un modello di Unsloth Studio usa le impostazioni salvate nel suo ingranaggio; una configurazione
        (importata da profiles.json di local-llm) aggiunge le sue: quantizzazione, contesto, cache KV, argomenti di llama.cpp. Se è caricato un altro modello chiede prima di sostituirlo.
        Se nell'ingranaggio di Studio il motore è <b>Strata</b> (o la configurazione ha <code>"engine": "strata"</code>), il modello viene caricato con Strata:
        valgono variante e contesto, le opzioni di llama.cpp vengono lasciate da parte.
        Una configurazione con la sezione <code>external</code> parte con <code>local_llm.py load --profile</code>, che libera Studio e avvia Strata a parte.
        La modalità gioco chiude Hindsight (i lavori interrotti riprendono da soli al prossimo avvio), scarica i modelli da tutti i programmi (chiede se non è quello della modalità IA),
        chiude il server di Studio senza finestra (non l'app di Studio, se è aperta), ferma Strata se è rimasto acceso e riporta la GPU in automatico.</p>
    </section>
    <section class="card" id="sec-hs"><div class="card-head"><h2>Aggiornamento di Hindsight</h2></div>
      <div id="hs-stato"></div>
      <div class="row-btns" style="margin-top:10px"><button id="hs-check">Controlla se c'è una versione nuova</button>
        <button class="primary" id="hs-install" hidden></button><button id="hs-novita" hidden>Novità della versione</button></div>
      <div class="prof-msg" id="hs-msg"></div>
      <p class="help">Il controllo chiede a pypi.org l'ultima versione pubblicata, solo quando premi il pulsante. L'installazione chiude Hindsight con <code>ferma.ps1</code>
        (se ha lavori in corso chiede prima), copia il database dei ricordi e il programma, installa la versione nuova e la avvia per provarla. Se non si installa o non parte, rimette tutto com'era.
        Serve spazio libero per la copia, di solito meno di 2 GB: alla fine resta solo quella del database. Intanto Hermes e Claude non possono leggere né salvare ricordi.</p>
    </section>
    <section class="card" id="sec-forget"><div class="card-head"><h2>Dimentica chat</h2></div>
      <p class="help">Le chat di Hermes e di Claude salvate in Hindsight, dalla più recente. Scegli quelle da far dimenticare:
        vengono cancellate insieme ai ricordi che Hindsight ne aveva estratto. Clicca una riga per leggerne il testo.</p>
      <div class="row-btns"><input type="search" id="mc-q" placeholder="Cerca nei ricordi, es. scheda video"><button id="mc-search">Cerca</button></div>
      <div class="row-btns"><button id="mc-load">Carica le chat</button><button id="mc-start" hidden>Avvia Hindsight</button>
        <button id="mc-forget" disabled>Dimentica le chat selezionate</button></div>
      <div class="prof-msg" id="mc-msg"></div>
      <div class="mc-list"><table class="procs" id="mc-table"></table></div>
      <pre class="mc-preview" id="mc-preview" hidden></pre>
    </section>
    <section class="card" id="sec-gpu"><div class="card-head"><h2>GPU a frequenze fisse</h2></div>
      <div class="gpu-lock">
        <button class="mode-btn" id="gpu-btn"><b>GPU a frequenze fisse</b><span id="gpu-sub"></span></button>
        <div class="gpu-fields">
          <label>Core <input type="number" id="gpu-core" min="300" max="4000" step="15" placeholder="curva"> MHz</label>
          <label>Memorie <input type="number" id="gpu-mem" min="300" max="15000" step="1" placeholder="massimo"> MHz</label>
          <button id="gpu-save">Salva valori</button>
        </div>
      </div>
      <label class="chk"><input type="checkbox" id="gpu-auto"> Automatico: frequenze fisse solo mentre un LLM lavora</label>
      <p class="help">Con l'automatico attivo l'app blocca le frequenze appena un llama-server (Unsloth Studio, PCA, DCR...) o Strata
        inizia a elaborare una richiesta o a usare la GPU, e le sblocca 20 secondi dopo che ha finito. Non tocca un blocco messo a mano.</p>
      <p class="help">Durante la generazione dei token il driver NVIDIA tiene la GPU in risparmio energetico (core e memorie bassi):
        bloccando le frequenze la scrittura con llama.cpp è circa il 30% più veloce. A vuoto però la scheda consuma molto di più,
        quindi va sbloccata quando l'LLM non lavora. Il blocco
        sparisce al riavvio di Windows e viene tolto da solo se MonitoringCraftTool si chiude o va in crash.
        <b>Lasciando vuoto il campo Core il blocco segue il profilo di Afterburner attivo</b>: il driver si ferma al punto più alto
        della sua curva tensione/frequenza (con il Profilo 1 circa 1965 MHz, con i profili a 850–875 mV circa 1845).
        Scrivi un valore solo se vuoi una frequenza più bassa di quella del profilo.</p>
      <div class="prof-msg" id="gpu-msg"></div>
    </section>
    <section class="card" id="sec-fans"><div class="card-head"><h2>Ventole</h2><button class="icon" id="fan-pin" title="Aggiungi/togli dalla dashboard"></button></div>
      <div class="fan-btns" id="fan-btns"></div>
      <div class="prof-msg bad" id="fan-err"></div>
      <div class="fan-edit-head">
        <label>Modifica il profilo <select id="fan-prof"></select></label>
        <button id="fan-new">Nuovo profilo</button>
        <button id="fan-ren">Rinomina</button>
        <button id="fan-del">Elimina</button>
      </div>
      <div id="fan-list"></div>
      <div class="row-btns" style="margin-top:12px"><button class="primary" id="fan-save">Salva il profilo</button></div>
      <div class="prof-msg" id="fan-msg"></div>
      <p class="help">Le ventole sono quelle che LibreHardwareMonitor sa comandare (scheda madre e GPU). Per ognuna scegli la temperatura
        che la guida e i punti della curva: sotto il primo punto resta al primo valore, sopra l'ultimo all'ultimo; quando la temperatura
        scende rallenta piano (2% al secondo). Le ventole non spuntate restano al BIOS. Se la temperatura scelta sparisce, la ventola va al 100%.
        Chiudendo l'app tutte le ventole tornano al BIOS. <b>Disattiva il controllo ventole di Armoury Crate (Fan Xpert)</b>,
        altrimenti i due programmi si contendono le ventole.</p>
    </section>
    <section class="card" id="sec-gp"><div class="card-head"><h2>Profili della GPU</h2></div>
      <div class="fan-btns" id="gp-btns"></div>
      <div class="row-btns"><button id="gp-new">Nuovo profilo…</button><button id="gp-edit">Modifica un profilo…</button>
        <button id="gp-import">Importa i profili da Afterburner</button><button id="gp-del">Elimina un profilo…</button></div>
      <div class="prof-msg" id="gp-msg"></div>
      <div class="gp-editor" id="gp-editor" hidden>
        <h3 id="gp-ed-title">Nuovo profilo</h3>
        <div class="gp-grid">
          <label>Nome <input type="text" id="gp-name" maxlength="40"></label>
          <label>Frequenza massima <input type="number" id="gp-mhz" min="600" max="2400" step="15"> MHz</label>
          <label>raggiunta a <select id="gp-mv"></select></label>
          <label>Memorie <input type="number" id="gp-mem" min="-1000" max="1500" step="50"> MHz</label>
          <label>Limite di potenza <input type="number" id="gp-pl" min="40" max="115" step="1"> %</label>
        </div>
        <details class="gp-adv"><summary>Avanzate</summary>
          <div class="gp-grid">
            <label>Core Clock sotto il punto <input type="number" id="gp-low" min="-1000" max="600" step="15" placeholder="auto"> MHz</label>
          </div>
          <p class="help">È lo slider <i>Core Clock</i> di Afterburner: di quanto si sposta la curva sotto la tensione scelta, prima di alzare il punto.
            −300 (predefinito, come nei tuoi profili) tiene basse le frequenze a tensioni basse: è l'undervolt classico.
            Vuoto (<i>auto</i>) sposta tutta la curva di quanto serve per arrivare al massimo, quindi anche sotto il punto la GPU va più veloce.</p>
        </details>
        <p class="help">Come l'undervolt di Afterburner: alla tensione scelta la GPU raggiunge la frequenza massima e da lì in su la curva resta piatta,
          quindi non supera mai quella tensione. Sotto quella tensione la curva è quella di fabbrica abbassata di 300 MHz, come in Afterburner
          (si cambia in <i>Avanzate</i>). La curva nuova compare in verde nel grafico qui sotto. Le memorie sono uno scostamento come in Afterburner (+600 = +600 MHz).</p>
        <div class="row-btns"><button class="primary" id="gp-save">Salva</button><button id="gp-save-apply">Salva e applica</button><button id="gp-cancel">Annulla</button></div>
        <div class="prof-msg" id="gp-ed-msg"></div>
      </div>
      <p class="help">Ogni profilo applica la curva tensione/frequenza, il limite di potenza e lo scostamento delle memorie. Puoi crearli qui
        o importarli da Afterburner. Dopo la scrittura l'app rilegge la curva e, se non coincide, rimette quella di fabbrica. All'avvio di Windows l'app riapplica
        l'ultimo profilo scelto: <b>tieni Afterburner chiuso o disinstallalo</b>, altrimenti all'avvio applica il suo.</p>
    </section>
    <section class="card" id="sec-vf"><div class="card-head"><h2>Curva tensione/frequenza della GPU</h2></div>
      <div class="row-btns"><button id="vf-read">Leggi la curva dal driver</button>
        <label>Confronta con <select id="vf-ab"></select></label></div>
      <canvas id="vf-chart" class="vf-chart" width="900" height="320"></canvas>
      <div class="help" id="vf-info"></div>
      <p class="help">Il grafico confronta la curva attiva nel driver con quella di un profilo: i tuoi profili, la curva di fabbrica o quelli trovati in Afterburner.</p>
    </section>
    ${kbSection()}${luciSection()}`;
  buildRegTabs();
  const say = (id, t, ok) => { const m = $(id); m.className = "prof-msg " + (ok ? "ok" : "bad"); m.textContent = t; };
  view.querySelectorAll("[data-mode]").forEach((b) => b.addEventListener("click", async () => {
    await runMode(b.dataset.mode);
  }));
  initPinStar($("mode-pin"), MODE_PIN);
  initPinStar($("fan-pin"), FAN_PIN);
  modeMsgShow();
  $("gpu-btn").addEventListener("click", async () => {
    if (modeBusy) return;
    modeBusy = "gpu"; updateProfiles();
    try { profState = await api.invoke("profiles_run", { action: profState?.gpu_locked ? "GpuAuto" : "GpuFissa" }); say("gpu-msg", profState.last_result, true); }
    catch (e) { say("gpu-msg", String(e), false); }
    modeBusy = null;
    await loadProfiles();
  });
  $("gpu-auto").addEventListener("change", async (e) => {
    try { modeState = await api.invoke("modes_set_gpu_auto", { enabled: e.target.checked }); say("gpu-msg", e.target.checked ? "Blocco automatico attivo." : "Blocco automatico spento.", true); }
    catch (err) { e.target.checked = !e.target.checked; say("gpu-msg", String(err), false); }
  });
  $("gpu-save").addEventListener("click", async () => {
    const n = (id) => { const v = parseInt($(id).value, 10); return Number.isFinite(v) && v > 0 ? v : null; };
    try { await api.invoke("profiles_set_gpu", { core: n("gpu-core"), mem: n("gpu-mem") }); say("gpu-msg", "Valori salvati: valgono dal prossimo blocco.", true); }
    catch (e) { say("gpu-msg", String(e), false); }
  });
  $("ia-pick").addEventListener("change", async (e) => {
    try { await chooseIa(e.target.value); say("ia-msg", "Scelta salvata: la usa la prossima modalità IA.", true); renderIaPick(); }
    catch (err) { say("ia-msg", String(err), false); renderIaPick(); }
  });
  $("ia-refresh").addEventListener("click", () => refreshIaModels(true));
  $("ia-import").addEventListener("click", async () => {
    try { modeState = await api.invoke("modes_import", { path: null }); say("ia-msg", `Configurazioni importate: ${modeState.preset.length}.`, true); renderIaPick(); }
    catch (err) { say("ia-msg", String(err), false); }
  });
  refreshIaModels(false);
  applyCaps();
  updateProfiles(true);
  loadProfiles().then(() => updateProfiles(true));
  initFans();
  initVf();
  initGpuProfiles();
  initHindsight();
  initForget();
  initKeyboard();
  initLuci();
}

// ------------------------------------------------------------------ profili GPU
let gpCfg = { attivo: "", profili: [] }, gpBusy = false;
async function initGpuProfiles() {
  gpCfg = await api.invoke("gpu_profiles_get").catch(() => gpCfg);
  renderGpuProfiles();
  const say = (t, ok) => { const m = $("gp-msg"); if (m) { m.className = "prof-msg " + (ok ? "ok" : "bad"); m.textContent = t; } };
  $("gp-import").addEventListener("click", async () => {
    try { gpCfg = await api.invoke("gpu_profiles_import"); renderGpuProfiles(); say(`Importati ${gpCfg.profili.length} profili.`, true); }
    catch (e) { say(String(e), false); }
  });
  $("gp-del").addEventListener("click", () => {
    const box = $("gp-btns");
    box.classList.toggle("deleting");
    say(box.classList.contains("deleting") ? "Clicca il profilo da eliminare (di nuovo il bottone per annullare)." : "", true);
  });
  window.gpSay = say;
  initGpEditor();
}

// ----- aggiornamento di Hindsight
// Lo stato sta fuori dalla pagina: l'installazione dura qualche minuto e intanto si può cambiare scheda.
let hs = { installata: "", fase: null, info: null, busy: false, msg: "", cls: "" };
function renderHindsight() {
  if (!$("hs-stato")) return;
  const i = hs.info, off = sysCaps?.hindsight === false, lavora = hs.busy || !!hs.fase;
  $("hs-stato").innerHTML = `Versione installata: <b>${esc(hs.installata || "non trovata")}</b>` +
    (i ? ` · ultima pubblicata: <b>${esc(i.ultima)}</b>${i.data ? ` (${esc(i.data.split("-").reverse().join("/"))})` : ""}` : "");
  $("hs-check").disabled = off || lavora;
  $("hs-install").hidden = !i?.nuova;
  $("hs-install").disabled = off || lavora;
  $("hs-install").textContent = i?.nuova ? `Installa la ${i.ultima}` : "";
  $("hs-novita").hidden = !i?.nuova;
  const m = $("hs-msg");
  m.className = "prof-msg " + (hs.fase ? "" : hs.cls);
  m.textContent = hs.fase ?? hs.msg;
}
async function loadHindsight() {
  const s = await api.invoke("hindsight_state").catch(() => null);
  if (s) { hs.installata = s.installata; hs.fase = s.fase; }
  renderHindsight();
}
function initHindsight() {
  const run = async (testo, f) => {
    hs.busy = true; hs.msg = testo; hs.cls = ""; renderHindsight();
    try { hs.msg = await f(); hs.cls = "ok"; } catch (e) { hs.msg = String(e); hs.cls = "bad"; }
    hs.busy = false; hs.fase = null;
    await loadHindsight();
  };
  $("hs-check").addEventListener("click", () => run("Controllo…", async () => {
    hs.info = null;
    hs.info = await api.invoke("hindsight_check");
    return hs.info.nuova ? `È uscita la ${hs.info.ultima}.` : "Hai già l'ultima versione.";
  }));
  $("hs-install").addEventListener("click", () => run("Preparo l'aggiornamento…", async () => {
    const m = await api.invoke("hindsight_update", { version: hs.info.ultima });
    const s = await api.invoke("hindsight_state").catch(() => null);
    if (s?.installata === hs.info.ultima) hs.info = { ...hs.info, nuova: false };
    return m;
  }));
  $("hs-novita").addEventListener("click", () => {
    if (window.__TAURI__) api.invoke("open_donation", { target: "hindsight" }).catch(() => {});
    else window.open("https://github.com/vectorize-io/hindsight/releases", "_blank", "noopener");
  });
  loadHindsight();
}

// ----- dimentica chat (Hindsight)
let mcChats = [], mcFound = null, mcSel = new Set(), mcShown = "", mcLoaded = false;
function initForget() {
  const msg = (t, cls) => { const m = $("mc-msg"); m.className = "prof-msg " + (cls ?? ""); m.innerHTML = t; };
  const render = () => {
    const t = $("mc-table");
    // Con una ricerca si vedono solo le chat trovate, dalla più pertinente, con il ricordo che corrisponde.
    const rows = mcFound ? mcFound.flatMap((f) => { const c = mcChats.find((x) => x.ids.includes(f.id)); return c ? [{ ...c, trovato: f.testo }] : []; }) : mcChats;
    t.innerHTML = rows.length
      ? `<tr><th></th><th>Ultimo salvataggio</th><th>Da</th><th>Prima domanda</th><th class="num">Ricordi</th></tr>` + rows.map((c) =>
        `<tr data-k="${esc(c.key)}" class="${mcShown === c.key ? "sel" : ""}"><td><input type="checkbox" ${mcSel.has(c.key) ? "checked" : ""}></td>
          <td>${esc(c.quando)}</td><td>${esc(c.da)}</td>
          <td class="mc-q">${esc(c.primo.length > 110 ? c.primo.slice(0, 109) + "…" : c.primo)}${c.trovato ? `<div class="help">${esc(c.trovato)}</div>` : ""}</td><td class="num">${c.ricordi}</td></tr>`).join("")
      : "";
    t.querySelectorAll("tr[data-k]").forEach((r) => r.addEventListener("click", (e) => {
      const k = r.dataset.k;
      if (e.target.type === "checkbox") { e.target.checked ? mcSel.add(k) : mcSel.delete(k); }
      else { mcShown = k; const c = mcChats.find((x) => x.key === k); const p = $("mc-preview"); p.hidden = !c; p.textContent = c ? c.testo : ""; }
      updateForget();
      render();
    }));
  };
  const updateForget = () => {
    const b = $("mc-forget"); b.disabled = !mcSel.size; b.dataset.armed = ""; b.classList.remove("primary");
    b.textContent = mcSel.size ? `Dimentica ${mcSel.size} chat` : "Dimentica le chat selezionate";
  };
  const load = async () => {
    msg("Leggo le chat da Hindsight…");
    $("mc-load").disabled = true;
    try {
      mcLoaded = true; mcFound = null; $("mc-q").value = "";
      mcChats = await api.invoke("memchat_list");
      const keys = new Set(mcChats.map((c) => c.key));
      mcSel = new Set([...mcSel].filter((k) => keys.has(k)));
      $("mc-start").hidden = true;
      msg(mcChats.length ? `${mcChats.length} chat salvate.` : "Nessuna chat salvata.", "ok");
    } catch (e) {
      mcChats = [];
      $("mc-start").hidden = !String(e).includes("spento");
      msg(esc(String(e)), "bad");
    } finally { $("mc-load").disabled = false; render(); }
  };
  $("mc-load").addEventListener("click", load);
  const search = async () => {
    const q = $("mc-q").value.trim();
    if (!q) { mcFound = null; msg(mcChats.length ? `${mcChats.length} chat salvate.` : "", "ok"); return render(); }
    msg("Cerco nei ricordi…"); $("mc-search").disabled = true;
    try {
      const found = await api.invoke("memchat_search", { query: q });
      mcFound = found.filter((f) => mcChats.some((c) => c.ids.includes(f.id)));
      // Restano selezionate solo le chat visibili: non si cancella nulla che non si vede.
      const seen = new Set(mcChats.filter((c) => mcFound.some((f) => c.ids.includes(f.id))).map((c) => c.key));
      mcSel = new Set([...mcSel].filter((k) => seen.has(k)));
      updateForget();
      msg(mcFound.length ? `${mcFound.length} chat trovate. Svuota la ricerca per rivederle tutte.` : "Nessuna chat trovata.", "ok");
    } catch (e) { msg(esc(String(e)), "bad"); }
    finally { $("mc-search").disabled = false; render(); }
  };
  $("mc-search").addEventListener("click", search);
  $("mc-q").addEventListener("search", search);
  $("mc-start").addEventListener("click", async () => {
    msg("Avvio Hindsight…"); $("mc-start").disabled = true;
    try { await api.invoke("hindsight_start"); await load(); } catch (e) { msg(esc(String(e)), "bad"); }
    finally { $("mc-start").disabled = false; }
  });
  $("mc-forget").addEventListener("click", async () => {
    const b = $("mc-forget"), sel = mcChats.filter((c) => mcSel.has(c.key));
    if (!sel.length) return;
    if (b.dataset.armed !== "1") {
      const ric = sel.reduce((a, c) => a + c.ricordi, 0);
      b.dataset.armed = "1"; b.classList.add("primary"); b.textContent = "Conferma: non si può annullare";
      msg(`Faccio dimenticare ${sel.length} chat e i ${ric} ricordi estratti da lì. Premi di nuovo per confermare.`, "bad");
      return;
    }
    b.disabled = true; msg("Cancello…");
    try {
      const r = await api.invoke("memchat_forget", { ids: sel.flatMap((c) => c.ids) });
      mcSel.clear(); mcShown = ""; $("mc-preview").hidden = true;
      b.dataset.armed = ""; b.classList.remove("primary"); b.textContent = "Dimentica le chat selezionate";
      await load();
      msg([`Fatto: ${r.cancellati} documenti cancellati.`,
        r.lavori ? `Hindsight ha ancora ${r.lavori} lavori in corso: se una di queste chat era tra quelle in lettura può ricomparire. Quando ha finito, ricarica l'elenco e controlla.` : "",
        r.errori.length ? `Errori: ${esc(r.errori.slice(0, 3).join(" · "))}` : "",
        "Da sapere: se la chat è ancora aperta, il prossimo messaggio viene salvato di nuovo, quindi chiudila. Se lo stesso fatto è stato detto in un'altra chat, Hindsight lo ricorda da lì. Hermes e Claude hanno anche le loro note personali: se in quella chat hanno scritto lì qualcosa, chiedi a loro di toglierlo.",
      ].filter(Boolean).join("<br>"), r.errori.length ? "bad" : "ok");
    } catch (e) { msg(esc(String(e)), "bad"); b.disabled = false; }
  });
  mcLoaded = false;
  window.mcLoad = load;
  if (regTab === "ia" && sysCaps?.hindsight !== false) load();
}

// ----- editor dei profili GPU (curva a undervolt, memorie, limite di potenza)
let gpEdit = null, vfPreview = [];
function gpLow() { const v = parseInt($("gp-low")?.value, 10); return Number.isFinite(v) ? v : NaN; }
// Curva di fabbrica: con un profilo attivo il driver riporta la curva effettiva (appiattita),
// quindi la base si prende da quella salvata a scostamenti zero.
function baseCurve() {
  if (vfInfo?.factory?.length) return vfInfo.factory.map(([uv, khz]) => ({ mv: uv / 1000, base: khz / 1000 }));
  const pts = vfInfo?.curve?.points ?? [];
  if (pts.length && pts.every((p) => p.delta_raw === 0)) return pts.map((p) => ({ mv: p.uv / 1000, base: p.khz / 1000 }));
  return [];
}
function buildCurve(F, V, low) {
  const base = baseCurve(); if (!base.length) return null;
  let at = base.find((p) => Math.abs(p.mv - V) < 1) ?? base.reduce((a, b) => (Math.abs(b.mv - V) < Math.abs(a.mv - V) ? b : a));
  // "auto": tutta la curva spostata per arrivare al massimo; un numero: quello scostamento sotto
  // la tensione scelta (come i profili di Afterburner con -300 e il punto alzato).
  const shift = Number.isFinite(low) ? low : F - at.base;
  return base.map((p) => {
    const f = p.mv < at.mv ? Math.min(p.base + shift, F) : F;
    return [p.mv, Math.max(-1000, Math.min(600, Math.round(f - p.base)))];
  });
}
function gpPreview() {
  const F = +$("gp-mhz").value, V = +$("gp-mv").value;
  const pts = F > 0 && V > 0 ? buildCurve(F, V, gpLow()) : null;
  const base = baseCurve();
  // Il driver rende la curva non decrescente: si mostra la curva effettiva.
  let run = 0;
  vfPreview = pts ? pts.map(([mv, off], i) => { run = Math.max(run, base[i].base + off); return [mv, run]; }) : [];
  const m = $("gp-ed-msg");
  const reach = vfPreview.find((q) => Math.abs(q[0] - V) < 1);
  if (pts && reach && reach[1] < F - 1) { m.className = "prof-msg bad"; m.textContent = `A ${V} mV si arriva al massimo a ${Math.round(reach[1])} MHz: il driver accetta al massimo +600 MHz rispetto alla curva di fabbrica. Scegli una tensione più alta o una frequenza più bassa.`; }
  else if (m.classList.contains("bad")) m.textContent = "";
  drawVf();
}
async function openGpEditor(prof) {
  const ed = $("gp-editor");
  if (!baseCurve().length) {
    // Prima volta: l'app legge da sola la curva di fabbrica (per un attimo, poi rimette il profilo attivo).
    window.gpSay?.("Leggo la curva di fabbrica della GPU…", true);
    try {
      const factory = await api.invoke("gpu_factory_curve");
      vfInfo = { ...(vfInfo ?? { nvml: {}, ab_profiles: [] }), factory };
      fillVfSelect();
      window.gpSay?.("", true);
    } catch (e) { window.gpSay?.(`Curva di fabbrica non disponibile: ${e}`, false); return; }
  }
  gpEdit = prof ? prof.nome : "";
  $("gp-ed-title").textContent = prof ? `Modifica ${prof.nome}` : "Nuovo profilo";
  $("gp-name").value = prof ? prof.nome : `Profilo ${(gpCfg.profili.length + 1)}`;
  $("gp-mv").innerHTML = baseCurve().filter((p) => p.mv >= 700 && p.mv <= 1100).map((p) => `<option value="${p.mv}">${p.mv.toFixed(p.mv % 1 ? 2 : 0)} mV</option>`).join("");
  const near = (v) => [...$("gp-mv").options].reduce((a, o) => (Math.abs(+o.value - v) < Math.abs(+a.value - v) ? o : a), $("gp-mv").options[0]);
  const mv = prof?.max_mv || 875, mhz = prof?.max_mhz || 1845;
  $("gp-mv").value = near(mv).value;
  $("gp-mhz").value = Math.round(mhz);
  $("gp-mem").value = prof?.mem_offset ?? 0;
  // Scostamento sotto la tensione: quello del profilo di partenza (il primo punto), se ne ha uno costante.
  const lows = (prof?.punti ?? []).filter(([mv]) => mv < (prof?.max_mv ?? 0) - 1).map(([, o]) => o);
  // Profilo nuovo: -300 come Afterburner. Profilo esistente: il suo valore, vuoto (auto) se non è costante.
  $("gp-low").value = !prof ? -300 : lows.length && lows.every((o) => o === lows[0]) ? lows[0] : "";
  $("gp-pl").value = prof?.power_limit ?? 100;
  ed.hidden = false; $("gp-ed-msg").textContent = "";
  gpPreview();
  ed.scrollIntoView({ behavior: "smooth", block: "nearest" });
}
function initGpEditor() {
  $("gp-new").addEventListener("click", () => openGpEditor(null));
  $("gp-edit").addEventListener("click", () => {
    const box = $("gp-btns");
    box.classList.toggle("editing");
    window.gpSay?.(box.classList.contains("editing") ? "Clicca il profilo da modificare." : "", true);
  });
  for (const id of ["gp-mhz", "gp-mv", "gp-low"]) $(id).addEventListener("input", gpPreview);
  $("gp-cancel").addEventListener("click", () => { $("gp-editor").hidden = true; vfPreview = []; drawVf(); });
  const save = async (apply) => {
    const m = $("gp-ed-msg");
    const F = +$("gp-mhz").value, V = +$("gp-mv").value, pts = buildCurve(F, V, gpLow());
    if (!pts) { m.className = "prof-msg bad"; m.textContent = "Curva del driver non disponibile."; return; }
    const int = (id) => { const v = parseInt($(id).value, 10); return Number.isFinite(v) ? v : null; };
    const profilo = { nome: $("gp-name").value.trim(), punti: pts, power_limit: int("gp-pl"), mem_offset: int("gp-mem"), max_mhz: F, max_mv: V };
    try {
      gpCfg = await api.invoke("gpu_profile_save", { profilo, vecchio: gpEdit || null });
      renderGpuProfiles();
      m.className = "prof-msg ok"; m.textContent = `${profilo.nome} salvato.`;
      gpEdit = profilo.nome;
      if (apply) {
        m.textContent = `Applico ${profilo.nome}…`;
        m.textContent = await api.invoke("gpu_profile_apply", { nome: profilo.nome });
        gpCfg = await api.invoke("gpu_profiles_get").catch(() => gpCfg);
        renderGpuProfiles(); vfPreview = []; readVf();
      }
    } catch (e) { m.className = "prof-msg bad"; m.textContent = String(e); }
  };
  $("gp-save").addEventListener("click", () => save(false));
  $("gp-save-apply").addEventListener("click", () => save(true));
}
function renderGpuProfiles() {
  if (vfInfo) { fillVfSelect(); drawVf(); }
  const box = $("gp-btns"); if (!box) return;
  const items = [{ nome: "", label: "Curva di fabbrica", sub: "" }, ...gpCfg.profili.map((p) => ({ nome: p.nome, label: p.nome,
    sub: `${Math.round(p.max_mhz)} MHz a ${Math.round(p.max_mv)} mV${p.power_limit ? ` · PL ${p.power_limit}%` : ""}${p.mem_offset ? ` · mem ${p.mem_offset > 0 ? "+" : ""}${p.mem_offset}` : ""}` }))];
  box.innerHTML = items.map((i) => `<button class="mode-btn small ${gpCfg.attivo === i.nome ? "on" : ""}" data-gp="${esc(i.nome)}"><b>${esc(i.label)}</b>${i.sub ? `<span>${esc(i.sub)}</span>` : ""}</button>`).join("")
    + (gpCfg.profili.length ? "" : `<p class="help">Nessun profilo: premi <b>Importa i profili da Afterburner</b>.</p>`);
  box.querySelectorAll("[data-gp]").forEach((b) => b.addEventListener("click", async () => {
    if (gpBusy) return;
    const nome = b.dataset.gp;
    if (box.classList.contains("editing")) {
      box.classList.remove("editing"); window.gpSay?.("", true);
      const prof = gpCfg.profili.find((p) => p.nome === nome);
      if (prof) openGpEditor(prof);
      return;
    }
    if (box.classList.contains("deleting")) {
      if (!nome) return;
      gpCfg = await api.invoke("gpu_profiles_delete", { nome }); box.classList.remove("deleting"); renderGpuProfiles(); window.gpSay?.(`${nome} eliminato.`, true); return;
    }
    gpBusy = true; b.classList.add("busy"); box.querySelectorAll("button").forEach((x) => (x.disabled = true));
    try { window.gpSay?.(await api.invoke("gpu_profile_apply", { nome }), true); }
    catch (e) { window.gpSay?.(String(e), false); }
    gpBusy = false;
    gpCfg = await api.invoke("gpu_profiles_get").catch(() => gpCfg);
    renderGpuProfiles();
    readVf();
  }));
}

// ------------------------------------------------------------------ ventole
let fanCfg = { attivo: "", profili: [] }, fanEdit = null;
// Profili presenti su disco e nomi di quelli con modifiche non ancora salvate.
let fanSaved = [], fanDirty = new Set(), fanLoaded = false, fanErr = "";
const DEFAULT_POINTS = [[30, 25], [50, 35], [65, 55], [75, 80], [85, 100]];
function fanControls() { return (catalog.sensors ?? []).filter((m) => m.category === "Control"); }
function tempSensors() { return (catalog.sensors ?? []).filter((m) => m.category === "Temperature"); }
function sensorLabel(m) { const h = hwById.get(m.hw); return `${h ? h.name + " · " : ""}${m.name}`; }
/** Configurazione arrivata dall'app: sostituisce quella in memoria tranne i profili che si stanno modificando. */
function fansLoaded(cfg) {
  const old = fanCfg;
  fanCfg = cfg; fanLoaded = true;
  fanSaved = cfg.profili.map((p) => p.nome);
  for (const nome of fanDirty) {
    const mine = old.profili.find((p) => p.nome === nome), i = cfg.profili.findIndex((p) => p.nome === nome);
    if (!mine) continue;
    if (i >= 0) cfg.profili[i] = mine; else cfg.profili.push(mine);
  }
  renderFanButtons();
  // Il profilo in modifica non c'è più: se ne sceglie un altro, altrimenti i pulsanti non avrebbero effetto.
  if (!cfg.profili.some((p) => p.nome === fanEdit)) { fanEdit = cfg.attivo || cfg.profili[0]?.nome || null; renderFanEditor(); }
  fanTileShow();
}
async function fanActivate(nome) {
  try { fansLoaded(await api.invoke("fans_activate", { name: nome })); fanErr = ""; }
  catch (e) { fanErr = String(e); if ($("fan-err")) $("fan-err").textContent = fanErr; fanTileShow(); }
}
const fanLabel = (nome) => nome || "Automatiche (BIOS)";
function fanTile(p, i) {
  return controlTile(p, i, "fans", "Ventole", "Profilo attivo", "Riquadro grande, con la scelta del profilo", p.chart
    ? `<label class="mode-pick">Profilo <select class="fan-sel"></select></label><div class="mode-note bad fan-tile-err" hidden></div><div class="fan-tile-list"></div>`
    : `<button class="fan-next"></button>`);
}
function fanTileShow() {
  const tile = document.querySelector(".tile.fans"); if (!tile) return;
  const names = ["", ...fanSaved], next = tile.querySelector(".fan-next"), sel = tile.querySelector(".fan-sel");
  if (next) {
    next.textContent = fanLabel(fanCfg.attivo);
    next.disabled = !fanLoaded || names.length < 2;
    next.classList.toggle("bad", !!fanErr);
    next.title = fanErr || (names.length < 2 ? "Crea un profilo in Regolazioni > Raffreddamento" : `Passa a: ${fanLabel(names[(names.indexOf(fanCfg.attivo) + 1) % names.length])}`);
  }
  if (sel) {
    if (document.activeElement !== sel) {
      sel.innerHTML = names.map((n) => `<option value="${esc(n)}">${esc(fanLabel(n))}</option>`).join("");
      sel.value = fanCfg.attivo;
    }
    sel.disabled = !fanLoaded;
    const err = tile.querySelector(".fan-tile-err");
    err.hidden = !fanErr; err.textContent = fanErr;
  }
}
/** Velocità attuali nel riquadro grande, aggiornate a ogni lettura. */
function fanTileLive(s) {
  if (fanErr !== (s.fan_error ?? "")) { fanErr = s.fan_error ?? ""; fanTileShow(); }
  const list = document.querySelector(".fan-tile-list"); if (!list) return;
  list.innerHTML = fanControls().map((m) => {
    const v = valueOf(m.id), st = (s.fans ?? []).find((f) => f.id === m.id);
    return `<div><span>${esc(m.name)}</span><b>${Number.isFinite(v) ? Math.round(v) + "%" : "–"}</b><small>${st?.temp != null ? `${st.temp.toFixed(0)} °C` : ""}</small></div>`;
  }).join("");
}
function fanNext() {
  const names = ["", ...fanSaved];
  fanActivate(names[(names.indexOf(fanCfg.attivo) + 1) % names.length]);
}
async function fanTileInit(tiles) {
  tiles.querySelector(".fan-sel")?.addEventListener("change", (e) => { const v = e.target.value; e.target.blur(); fanActivate(v); });
  fanTileShow();
  if (!fanLoaded) { const c = await api.invoke("fans_get").catch(() => null); if (c) fansLoaded(c); }
}
async function initFans() {
  fanDirty.clear();
  fansLoaded(await api.invoke("fans_get").catch(() => ({ attivo: "", profili: [] })));
  renderFanButtons(); renderFanEditor();
  const say = (t, ok) => { const m = $("fan-msg"); m.className = "prof-msg " + (ok ? "ok" : "bad"); m.textContent = t; };
  const saveAll = async () => { const c = await api.invoke("fans_save", { config: fanCfg }); fanDirty.clear(); fansLoaded(c); };
  const renaming = () => $("fan-prof").parentElement.querySelector("input");
  $("fan-prof").addEventListener("change", (e) => { renaming()?.remove(); fanEdit = e.target.value; renderFanEditor(); });
  // Il nome si salva subito, da solo: le modifiche alle curve non ancora salvate restano da salvare.
  const rename = async (inp) => {
    const v = inp.value.trim(), prima = fanEdit;
    const p = fanCfg.profili.find((q) => q.nome === prima);
    if (!p || v === prima) { inp.remove(); say("", true); return; }
    if (!v || fanCfg.profili.some((q) => q !== p && q.nome === v)) { say("Nome vuoto o già usato.", false); return; }
    const set = (da, a) => { p.nome = a; fanEdit = a; if (fanDirty.delete(da)) fanDirty.add(a); };
    inp.remove(); set(prima, v);
    try {
      const disco = await api.invoke("fans_get"), q = disco.profili.find((x) => x.nome === prima);
      if (q) q.nome = v; else disco.profili.push({ nome: v, ventole: {} });
      if (disco.attivo === prima) disco.attivo = v;
      fansLoaded(await api.invoke("fans_save", { config: disco }));
      say(fanDirty.has(v) ? "Rinominato. Le modifiche alle ventole sono ancora da salvare." : "Rinominato.", true);
    } catch (e) { set(v, prima); say(`Nome non cambiato: ${e}`, false); }
    renderFanEditor();
  };
  $("fan-new").addEventListener("click", () => {
    let n = 1; while (fanCfg.profili.some((p) => p.nome === `Profilo ${n}`)) n++;
    renaming()?.remove();
    fanCfg.profili.push({ nome: `Profilo ${n}`, ventole: {} }); fanDirty.add(`Profilo ${n}`);
    fanEdit = `Profilo ${n}`; renderFanEditor(); say("Nuovo profilo: scegli le ventole e salva.", true);
  });
  $("fan-ren").addEventListener("click", () => {
    const p = fanCfg.profili.find((q) => q.nome === fanEdit); if (!p) return;
    if (renaming()) { rename(renaming()); return; }
    const inp = document.createElement("input"); inp.type = "text"; inp.value = p.nome; inp.className = "fan-name";
    $("fan-prof").parentElement.appendChild(inp); inp.focus(); inp.select();
    say("Scrivi il nome nuovo, poi Invio o di nuovo Rinomina.", true);
    inp.addEventListener("keydown", (e) => {
      if (e.key === "Enter") rename(inp);
      if (e.key === "Escape") { inp.remove(); say("", true); }
    });
  });
  $("fan-del").addEventListener("click", async () => {
    if (!fanEdit) return;
    renaming()?.remove();
    fanCfg.profili = fanCfg.profili.filter((p) => p.nome !== fanEdit);
    if (fanCfg.attivo === fanEdit) fanCfg.attivo = "";
    try { await saveAll(); fanEdit = fanCfg.profili[0]?.nome ?? null; renderFanEditor(); say("Profilo eliminato.", true); }
    catch (e) { say(String(e), false); }
  });
  $("fan-save").addEventListener("click", async () => {
    try { await saveAll(); renderFanEditor(); say(fanCfg.attivo === fanEdit ? "Salvato e applicato." : "Salvato. Premi il bottone del profilo per attivarlo.", true); }
    catch (e) { say(String(e), false); }
  });
}
// Elenco ventole ricostruito solo se cambiano le ventole o le temperature disponibili.
let fanSig = "";
function refreshFanEditor() {
  const sig = JSON.stringify([fanControls().map((m) => m.id), tempSensors().map((m) => m.id)]);
  if (sig !== fanSig) renderFanEditor();
}
function renderFanButtons() {
  const box = $("fan-btns"); if (!box) return;
  const items = [{ nome: "", label: "Automatiche (BIOS)" }, ...fanSaved.map((nome) => ({ nome, label: nome }))];
  box.innerHTML = items.map((i) => `<button class="mode-btn small ${fanCfg.attivo === i.nome ? "on" : ""}" data-fan="${esc(i.nome)}"><b>${esc(i.label)}</b></button>`).join("");
  box.querySelectorAll("[data-fan]").forEach((b) => b.addEventListener("click", () => fanActivate(b.dataset.fan)));
}
function renderFanEditor() {
  const sel = $("fan-prof"); if (!sel) return;
  sel.innerHTML = fanCfg.profili.map((p) => `<option ${p.nome === fanEdit ? "selected" : ""}>${esc(p.nome)}</option>`).join("") || "<option disabled selected>nessun profilo</option>";
  fanSig = JSON.stringify([fanControls().map((m) => m.id), tempSensors().map((m) => m.id)]);
  const prof = fanCfg.profili.find((p) => p.nome === fanEdit);
  const list = $("fan-list");
  ["fan-ren", "fan-del", "fan-save"].forEach((id) => ($(id).disabled = !prof));
  if (!prof) { list.innerHTML = `<p class="help">Crea un profilo con <b>Nuovo profilo</b>.</p>`; return; }
  const ctrls = fanControls();
  if (!ctrls.length) { list.innerHTML = `<p class="help">Nessuna ventola controllabile: serve LibreHardwareMonitor attivo e una scheda madre/GPU supportata.</p>`; return; }
  const temps = tempSensors();
  list.innerHTML = ctrls.map((c) => {
    const cur = prof.ventole[c.id];
    const pts = cur?.punti?.length ? cur.punti : DEFAULT_POINTS;
    const guess = cur?.sensore ?? (temps.find((t) => t.hw === c.hw) ?? temps.find((t) => /cpu|core|package|tctl/i.test(t.name)) ?? temps[0])?.id;
    return `<div class="fan-row ${cur ? "" : "off"}" data-ctrl="${esc(c.id)}">
      <div class="fan-top">
        <label class="chk"><input type="checkbox" class="fan-on" ${cur ? "checked" : ""}> ${esc(sensorLabel(c))}</label>
        <span class="fan-now" data-now="${esc(c.id)}"></span>
      </div>
      <div class="fan-body">
        <label>Guidata da <select class="fan-src">${temps.map((t) => `<option value="${esc(t.id)}" ${t.id === guess ? "selected" : ""}>${esc(sensorLabel(t))}</option>`).join("")}</select></label>
        <div class="fan-pts">${pts.map((p, i) => `<span><input type="number" class="pt-t" data-i="${i}" value="${p[0]}" min="0" max="110">°C
          <input type="number" class="pt-v" data-i="${i}" value="${p[1]}" min="15" max="100">%</span>`).join("")}</div>
        <svg class="fan-svg" viewBox="0 0 300 120" data-svg="${esc(c.id)}"></svg>
      </div>
    </div>`;
  }).join("");
  const sync = (row) => {
    const id = row.dataset.ctrl;
    // Il profilo si cerca ogni volta: la configurazione può essere stata riletta nel frattempo.
    const prof = fanCfg.profili.find((p) => p.nome === fanEdit); if (!prof) return;
    fanDirty.add(prof.nome);
    if (!row.querySelector(".fan-on").checked) { delete prof.ventole[id]; row.classList.add("off"); return; }
    row.classList.remove("off");
    const ts = [...row.querySelectorAll(".pt-t")].map((x) => +x.value), vs = [...row.querySelectorAll(".pt-v")].map((x) => +x.value);
    prof.ventole[id] = { sensore: row.querySelector(".fan-src").value, punti: ts.map((t, i) => [t, Math.max(15, Math.min(100, vs[i]))]).sort((a, b) => a[0] - b[0]) };
    drawFanCurve(id);
  };
  list.querySelectorAll(".fan-row").forEach((row) => {
    row.addEventListener("input", () => sync(row));
    row.addEventListener("change", () => sync(row));
    drawFanCurve(row.dataset.ctrl);
  });
}
function fanInterp(pts, t) {
  const p = [...pts].sort((a, b) => a[0] - b[0]);
  if (!p.length) return 100;
  if (t <= p[0][0]) return Math.max(15, p[0][1]);
  if (t >= p[p.length - 1][0]) return Math.max(15, p[p.length - 1][1]);
  for (let i = 0; i < p.length - 1; i++) if (t <= p[i + 1][0]) return Math.max(15, p[i][1] + (p[i + 1][1] - p[i][1]) * (t - p[i][0]) / (p[i + 1][0] - p[i][0] || 1));
  return 100;
}
function drawFanCurve(id) {
  const svg = document.querySelector(`svg[data-svg="${CSS.escape(id)}"]`); if (!svg) return;
  const row = svg.closest(".fan-row");
  const ts = [...row.querySelectorAll(".pt-t")].map((x) => +x.value), vs = [...row.querySelectorAll(".pt-v")].map((x) => +x.value);
  const pts = ts.map((t, i) => [t, vs[i]]).sort((a, b) => a[0] - b[0]);
  const X = (t) => 20 + (Math.max(20, Math.min(100, t)) - 20) / 80 * 270, Y = (v) => 110 - v;
  const line = [[20, pts[0]?.[1] ?? 100], ...pts, [100, pts[pts.length - 1]?.[1] ?? 100]].map((p) => `${X(p[0]).toFixed(1)},${Y(Math.max(15, p[1])).toFixed(1)}`).join(" ");
  const src = row.querySelector(".fan-src").value, t = valueOf(src);
  const mark = Number.isFinite(t) ? `<circle cx="${X(t)}" cy="${Y(fanInterp(pts, t))}" r="4" class="fan-dot"/>` : "";
  svg.innerHTML = `<line x1="20" y1="110" x2="290" y2="110" class="ax"/><line x1="20" y1="10" x2="20" y2="110" class="ax"/>
    <text x="22" y="119" class="tk">20°</text><text x="140" y="119" class="tk">60°</text><text x="270" y="119" class="tk">100°</text>
    <text x="2" y="14" class="tk">100%</text><polyline points="${line}" class="fan-line"/>${pts.map((p) => `<circle cx="${X(p[0])}" cy="${Y(p[1])}" r="2.5" class="fan-pt"/>`).join("")}${mark}`;
}
function updateFansLive(s) {
  fanTileLive(s);
  if (activeTab !== "profiles" || !$("fan-list")) return;
  $("fan-err").textContent = s.fan_error ?? "";
  for (const el of document.querySelectorAll("[data-now]")) {
    const id = el.dataset.now, v = valueOf(id), st = (s.fans ?? []).find((f) => f.id === id);
    el.textContent = `ora ${Number.isFinite(v) ? Math.round(v) + "%" : "–"}${st ? ` · obiettivo ${Math.round(st.target)}%${st.temp != null ? ` a ${st.temp.toFixed(0)}°C` : ""}` : ""}`;
    drawFanCurve(id);
  }
}

// ------------------------------------------------------------------ curva GPU
let vfInfo = null, vfPicked = false;
function initVf() {
  $("vf-read").addEventListener("click", readVf);
  $("vf-ab").addEventListener("change", () => { vfPicked = true; drawVf(); });
  if (vfInfo) { fillVfSelect(); drawVf(); } else readVf();
}
async function readVf() {
  $("vf-info").textContent = "Lettura in corso…";
  vfInfo = await api.invoke("gpu_curve_info").catch((e) => ({ curve_error: String(e), nvml: {}, ab_profiles: [] }));
  fillVfSelect(); drawVf();
}
// Menu "Confronta con": i profili dell'app (curva effettiva = fabbrica + scostamenti, resa non
// decrescente come fa il driver), la curva di fabbrica e i profili trovati in Afterburner.
function fillVfSelect() {
  const sel = $("vf-ab"); if (!sel) return;
  const prev = sel.value;
  const abName = (n) => n === "Startup" ? "profilo all'avvio" : n === "Defaults" ? "curva di fabbrica" : n.replace("Profile", "Profilo ");
  const info = (mhz, mv, pl) => `${Math.round(mhz)} MHz a ${Math.round(mv)} mV${pl ? `, PL ${pl}%` : ""}`;
  const app = baseCurve().length ? gpCfg.profili.map((p) => `<option value="p:${esc(p.nome)}">${esc(p.nome)} (${info(p.max_mhz, p.max_mv, p.power_limit)})</option>`) : [];
  const abs = (vfInfo?.ab_profiles ?? []).map((p, i) => `<option value="a:${i}">${esc(abName(p.name))} (${info(p.max_mhz, p.max_mv, p.power_limit)})</option>`);
  sel.innerHTML = `<option value="">nessun profilo</option>`
    + (app.length ? `<optgroup label="Profili dell'app">${baseCurve().length ? `<option value="f">Curva di fabbrica</option>` : ""}${app.join("")}</optgroup>` : "")
    + (abs.length ? `<optgroup label="Afterburner">${abs.join("")}</optgroup>` : "");
  const has = (v) => [...sel.options].some((o) => o.value === v);
  const startup = (vfInfo?.ab_profiles ?? []).findIndex((p) => p.name === "Startup");
  sel.value = vfPicked && has(prev) ? prev : gpCfg.attivo && has(`p:${gpCfg.attivo}`) ? `p:${gpCfg.attivo}` : startup >= 0 ? `a:${startup}` : "";
}
function vfCompare() {
  const v = $("vf-ab")?.value ?? "";
  if (v.startsWith("a:")) {
    const ab = vfInfo?.ab_profiles?.[+v.slice(2)]; if (!ab) return null;
    return { label: "Afterburner", pts: ab.points.map((p) => [p.mv, p.base + p.offset]), mhz: ab.max_mhz, mv: ab.max_mv, mem: ab.mem_offset, pl: ab.power_limit };
  }
  const base = baseCurve(); if (!base.length) return null;
  if (v === "f") return { label: "Curva di fabbrica", pts: base.map((p) => [p.mv, p.base]), mem: 0, pl: 100 };
  if (!v.startsWith("p:")) return null;
  const prof = gpCfg.profili.find((p) => p.nome === v.slice(2)); if (!prof) return null;
  let run = 0;
  const pts = base.map((b) => {
    const o = prof.punti.find(([mv]) => Math.abs(mv - b.mv) < 1)?.[1] ?? 0;
    run = Math.max(run, b.base + o); return [b.mv, run];
  });
  return { label: prof.nome, pts, mhz: prof.max_mhz, mv: prof.max_mv, mem: prof.mem_offset, pl: prof.power_limit };
}
function drawVf() {
  const cv = $("vf-chart"); if (!cv || !vfInfo) return;
  const ctx = cv.getContext("2d"), W = cv.width, H = cv.height, css = getComputedStyle(document.body);
  const col = (v, d) => css.getPropertyValue(v).trim() || d;
  ctx.clearRect(0, 0, W, H);
  const cur = (vfInfo.curve?.points ?? []).map((p) => [p.uv / 1000, p.khz / 1000]);
  const ab = vfCompare();
  const abPts = ab ? ab.pts : [];
  const all = [...cur, ...abPts];
  const x0 = 700, x1 = 1100, y0 = 0, y1 = Math.max(2200, ...all.map((p) => p[1] + 50));
  const L = 50, R = W - 10, T = 10, B = H - 30;
  const X = (v) => L + (v - x0) / (x1 - x0) * (R - L), Y = (f) => B - (f - y0) / (y1 - y0) * (B - T);
  ctx.strokeStyle = col("--border", "#444"); ctx.fillStyle = col("--text-secondary", "#999"); ctx.font = "12px sans-serif"; ctx.lineWidth = 1;
  for (let v = 700; v <= 1100; v += 50) { ctx.beginPath(); ctx.moveTo(X(v), T); ctx.lineTo(X(v), B); ctx.stroke(); ctx.fillText(`${v} mV`, X(v) - 18, H - 10); }
  for (let f = 0; f <= y1; f += 250) { ctx.beginPath(); ctx.moveTo(L, Y(f)); ctx.lineTo(R, Y(f)); ctx.stroke(); ctx.fillText(`${f}`, 4, Y(f) + 4); }
  const plot = (pts, color, w) => { const p = pts.filter((q) => q[0] >= x0 && q[0] <= x1); if (!p.length) return; ctx.strokeStyle = color; ctx.lineWidth = w; ctx.beginPath(); p.forEach((q, i) => (i ? ctx.lineTo(X(q[0]), Y(q[1])) : ctx.moveTo(X(q[0]), Y(q[1])))); ctx.stroke(); };
  plot(abPts, col("--warning", "#e0a000"), 2);
  plot(cur, col("--accent", "#3b82f6"), 2.5);
  plot(vfPreview, col("--success", "#22c55e"), 2.5);
  const n = vfInfo.nvml ?? {}, c = vfInfo.curve;
  let maxCur = null; for (const p of cur) if (!maxCur || p[1] > maxCur[1] + 0.5) maxCur = p;
  $("vf-info").innerHTML = [
    c ? `<b style="color:${col("--accent", "#3b82f6")}">Driver</b> (${esc(c.gpu)}): ${c.points.length} punti, massimo ${maxCur ? `${Math.round(maxCur[1])} MHz a ${Math.round(maxCur[0])} mV` : "–"}.`
      : `Curva dal driver non leggibile: ${esc(vfInfo.curve_error ?? "?")}`,
    ab ? `<b style="color:${col("--warning", "#e0a000")}">${esc(ab.label)}</b>: ${ab.mhz ? `massimo ${Math.round(ab.mhz)} MHz a ${Math.round(ab.mv)} mV, ` : ""}memorie ${(ab.mem ?? 0) >= 0 ? "+" : ""}${ab.mem ?? 0} MHz, limite di potenza ${ab.pl ?? "–"}%.` : "",
    `Regolazioni NVML: core ${n.gpc_offset_mhz ?? "–"} MHz, memorie ${n.mem_offset_mhz ?? "–"} MHz, limite di potenza ${n.power_limit_w ?? "–"} W (fabbrica ${n.power_default_w ?? "–"} W, da ${n.power_min_w ?? "–"} a ${n.power_max_w ?? "–"} W)${n.error ? ` · ${esc(n.error)}` : ""}.`,
    vfPreview.length ? `<b style="color:${col("--success", "#22c55e")}">Profilo in modifica</b>: massimo ${$("gp-mhz")?.value} MHz a ${$("gp-mv")?.value} mV.` : "",
    vfInfo.dump ? `Copia dei dati: <code>${esc(vfInfo.dump)}</code>` : "",
  ].filter(Boolean).join("<br>");
}
function updateProfiles(fillInputs) {
  modeTileShow();
  if (activeTab !== "profiles" || !$("gpu-btn")) return;
  const busy = modeBusy ?? modeState?.running;
  view.querySelectorAll("[data-mode]").forEach((b) => {
    const m = b.dataset.mode;
    // Lo stato segue la realtà: IA se un modello è caricato, gioco solo se l'hai avviata e non c'è un modello.
    // Durante l'avvio la modalità IA non è ancora attiva: mancano il modello o Hindsight.
    const eff = busy === "ia" ? "" : iaLoaded.length ? "ia" : modeState?.attiva === "gioco" ? "gioco" : "";
    b.classList.toggle("on", eff === m);
    b.classList.toggle("busy", busy === m);
    b.disabled = !!busy;
  });
  const g = $("gpu-btn");
  g.classList.toggle("on", !!profState?.gpu_locked);
  g.classList.toggle("busy", busy === "gpu");
  g.disabled = !!busy;
  $("gpu-auto").checked = !!modeState?.gpu_auto;
  $("gpu-sub").textContent = profState?.gpu_locked && profState.follows_curve
    ? "Attiva: al massimo della curva del profilo di Afterburner. Clic per tornare in automatico."
    : profState?.gpu_locked
    ? `Attiva: core ${profState.gpu_mhz} MHz, memorie ${profState.mem_mhz} MHz. Clic per tornare in automatico.`
    : "Spenta: la GPU regola da sola le frequenze. Clic per bloccarle.";
  if (fillInputs) {
    const [c, m] = (profState?.gpu_target ?? "").split(",");
    $("gpu-core").value = +c > 0 ? c : "";
    $("gpu-mem").value = +m > 0 ? m : "";
  }
  const f = $("mode-fase");
  f.className = "prof-msg";
  f.textContent = modeState?.running && modeState?.fase ? modeState.fase : "";
  renderIaPick();
  view.querySelectorAll(".card.unavailable button, .card.unavailable input, .card.unavailable select").forEach((el) => (el.disabled = true));
}

let iaLoaded = [], sysCaps = null;
// Mostra solo le sezioni che hanno senso su questo PC e spiega cosa manca.
async function applyCaps() {
  if (!sysCaps) sysCaps = await api.invoke("system_caps").catch(() => null);
  if (!sysCaps || activeTab !== "profiles" || !$("sec-modes")) return;
  const c = sysCaps, ai = c.studio || c.ollama || c.lmstudio;
  // Le funzioni restano visibili ma spente, con la spiegazione di cosa serve per attivarle.
  const off = (id, why) => {
    const sec = $(id); if (!sec) return;
    sec.classList.toggle("unavailable", !!why);
    sec.querySelector(".unavail-note")?.remove();
    sec.querySelectorAll("button, input, select").forEach((el) => { if (why) el.disabled = true; });
    if (why) sec.querySelector(".card-head").insertAdjacentHTML("afterend", `<div class="unavail-note">${why}</div>`);
  };
  off("sec-modes", ai ? "" : "Per usare le modalità serve un programma per i modelli locali: <b>Unsloth Studio</b>, <b>Ollama</b> o <b>LM Studio</b>. Installane uno e riapri l'app: le modalità si attivano da sole.");
  const nv = c.nvidia ? "" : "Disponibile solo con schede video <b>NVIDIA</b>.";
  for (const id of ["sec-gpu", "sec-gp", "sec-vf"]) off(id, nv);
  off("sec-forget", c.hindsight ? "" : "Serve <b>Hindsight</b> installato in locale (cartella hindsight nella cartella utente): qui si cancellano le chat che ha salvato.");
  off("sec-hs", c.hindsight ? "" : "Serve <b>Hindsight</b> installato in locale (cartella hindsight nella cartella utente): da qui si aggiorna alla versione nuova.");
  if (c.nvidia && !c.afterburner) { $("gp-import").disabled = true; $("gp-import").title = "MSI Afterburner non è installato o non ha profili salvati"; }
  if (!modeState?.preset_file) $("ia-import").hidden = true;
  $("sec-nocaps").hidden = true;
}
/// Rilegge da Studio modelli installati e caricati (silenzioso se Studio e' spento).
async function refreshIaModels(loud) {
  const m = $("ia-msg");
  try {
    const r = await api.invoke("modes_models");
    iaLoaded = r.loaded ?? [];
    modeState = { ...modeState, ...r };
    // Prima volta: se local-llm ha le sue configurazioni, si importano da sole.
    if (!(modeState.preset ?? []).length && modeState.preset_file) {
      modeState = await api.invoke("modes_import", { path: null }).catch(() => modeState);
    }
    if (loud && m) { m.className = "prof-msg ok"; m.textContent = `Modelli installati in Unsloth Studio: ${(modeState.modelli ?? []).length}.`; }
  } catch (e) {
    iaLoaded = [];
    if (!(modeState?.preset ?? []).length && modeState?.preset_file) modeState = await api.invoke("modes_import", { path: null }).catch(() => modeState);
    if (loud && m) { m.className = "prof-msg bad"; m.textContent = String(e); }
  }
  renderIaPick();
  updateProfiles(false);
}
const ENGINE = { studio: "Unsloth Studio", ollama: "Ollama", lmstudio: "LM Studio", strata: "Strata" };
const eng = (m) => m || "studio";
const modelName = (id) => (modeState?.modelli ?? []).find((x) => x.path === id || x.model_id === id)?.nome ?? id;
/** Salva il modello della modalità IA dal valore scelto in una tendina. */
async function chooseIa(v) {
  const rest = v.slice(2), cut = rest.indexOf(":");
  const arg = v.startsWith("p:") ? { preset: rest, model: null, engine: null } : { preset: null, engine: rest.slice(0, cut), model: rest.slice(cut + 1) };
  modeState = await api.invoke("modes_set_ia", arg);
}
function renderIaPick() {
  const sel = $("ia-pick"); if (!sel || !modeState) return;
  const { html, cur } = iaOptions();
  if (document.activeElement !== sel) { sel.innerHTML = html; sel.value = cur; }
  const curEng = eng(modeState.ia_motore);
  const p = (modeState.preset ?? []).find((x) => x.nome === modeState.ia_preset), models = modeState.modelli ?? [];
  const o = modeState.ia_opzioni ?? {};
  // Motore di Studio: "engine" della configurazione, altrimenti quello dell'ingranaggio (repo:variante).
  const motori = modeState.studio_motori ?? {}, mid = String(modeState.ia_modello).toLowerCase();
  const savedEng = Object.entries(motori).find(([k]) => o.gguf_variant ? k.toLowerCase() === `${mid}:${String(o.gguf_variant).toLowerCase()}` : k.toLowerCase().startsWith(`${mid}:`))?.[1];
  const studioEng = curEng === "studio" ? String(o.engine || savedEng || "").toLowerCase() : "";
  const managed = studioEng && studioEng !== "auto";
  const opts = p?.external ? "avviato da local_llm.py, fuori da Unsloth Studio" : [managed ? `motore ${studioEng === "strata" ? "Strata" : studioEng}` : "", o.gguf_variant,
    o.max_seq_length ? `contesto ${Math.round(o.max_seq_length / 1024)}k` : "", !managed && o.cache_type_kv ? `KV ${o.cache_type_kv}` : "",
    !managed && o.n_parallel ? `${o.n_parallel} corsie` : "", !managed && (o.llama_extra_args ?? []).length ? `llama.cpp: ${o.llama_extra_args.join(" ")}` : ""].filter(Boolean).join(" · ");
  $("ia-info").innerHTML = [
    iaLoaded.length ? `Caricato ora in Studio: <b>${esc(iaLoaded.map(modelName).join(", "))}</b>` : "",
    cur ? `Sceglierà: <b>${esc(modeState.ia_preset ? modeState.ia_preset + " · " + modelName(modeState.ia_modello) : modelName(modeState.ia_modello))}</b> in ${ENGINE[curEng]}${opts ? ` — ${esc(opts)}` : curEng === "studio" ? " — impostazioni salvate in Studio" : ""}` : "",
    p?.nota ? `<details><summary>Note della configurazione</summary>${esc(p.nota)}</details>` : "",
    !models.length ? "Elenco dei modelli vuoto: con Unsloth Studio, Ollama o LM Studio acceso premi <b>Aggiorna l'elenco</b>." : "",
  ].filter(Boolean).join("<br>");
  const sub = $("ia-sub");
  if (sub) sub.textContent = cur ? `Carica ${modeState.ia_preset || modelName(modeState.ia_modello)} in ${ENGINE[curEng]}; accende quello che serve.` : "Scegli qui sotto il modello da caricare.";
}
/** Voci della tendina dei modelli e valore scelto (Regolazioni e riquadro della dashboard). */
function iaOptions() {
  const presets = modeState.preset ?? [], models = modeState.modelli ?? [];
  const curEng = eng(modeState.ia_motore);
  const cur = modeState.ia_preset ? "p:" + modeState.ia_preset : modeState.ia_modello ? `m:${curEng}:${modeState.ia_modello}` : "";
  let html = cur ? "" : `<option value="" selected>— scegli —</option>`;
  const values = [];
  if (presets.length) html += `<optgroup label="Configurazioni (local-llm)">` + presets.map((p) => {
    values.push("p:" + p.nome);
    return `<option value="p:${esc(p.nome)}">${esc(p.nome)} · ${esc(p.external ? "Strata, fuori da Studio" : modelName(p.modello))}</option>`; }).join("") + `</optgroup>`;
  for (const e of Object.keys(ENGINE)) {
    const list = models.filter((x) => eng(x.motore) === e);
    if (!list.length) continue;
    html += `<optgroup label="${ENGINE[e]}${e === "studio" ? " (impostazioni salvate in Studio)" : ""}">` + list.map((x) => {
      const v = `m:${e}:${x.path}`; values.push(v);
      return `<option value="${esc(v)}">${esc(x.nome)}${x.formato && x.formato !== e ? ` (${esc(x.formato)})` : ""}</option>`; }).join("") + `</optgroup>`;
  }
  if (cur && !values.includes(cur))
    html = `<option value="${esc(cur)}">${esc(modeState.ia_preset || modeState.ia_modello)}</option>` + html;
  return { html, cur };
}

// Profili GPU, ventole e modalita' salvati nel backup (assenti nei backup precedenti alla 0.10.3).
async function restoreFiles(text) {
  const done = await api.invoke("backup_restore_files", { json: text });
  gpCfg = await api.invoke("gpu_profiles_get").catch(() => gpCfg);
  const names = { "gpu-profili.json": "profili GPU", "ventole.json": "ventole", "tastiera.json": "tastiera", "luci.json": "luci di mouse, PC e RAM", "profili.json": "modalità e IA locale" };
  return done.length ? `, ${done.map((f) => names[f] ?? f).join(", ")}` : "";
}
async function loadBackups() {
  const t = $("bk-list");
  if (!t) return;
  const list = await api.invoke("backups_list");
  t.innerHTML = list.length
    ? `<tr><th>Backup</th><th class="num">Sensori in dashboard</th><th></th></tr>` +
      list.map((b) => `<tr><td>${esc(b.date)}</td><td class="num">${b.pins}</td>
        <td class="num"><button class="bk-restore" data-name="${esc(b.name)}">Ripristina</button></td></tr>`).join("")
    : `<tr><td class="help">Ancora nessun backup: il primo viene creato alla prossima modifica della dashboard.</td></tr>`;
  t.querySelectorAll(".bk-restore").forEach((b) => b.addEventListener("click", async () => {
    if (b.dataset.armed !== "1") { b.dataset.armed = "1"; b.textContent = "Conferma ripristino"; b.classList.add("primary"); return; }
    try {
      const text = await api.invoke("backup_read", { name: b.dataset.name }), obj = JSON.parse(text);
      await api.invoke("backup_now");
      await restoreFiles(text);
      applySettings(obj, true);
      setTab("dashboard");
    } catch (e) { const m = $("bk-msg"); if (m) m.textContent = String(e); }
  }));
}

// ------------------------------------------------------------------ grafici (canvas)
function niceStep(range, ticks) {
  const raw = range / ticks, mag = 10 ** Math.floor(Math.log10(raw));
  const n = raw / mag;
  return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10) * mag;
}

/** Etichetta dell'asse: decimali in base al passo della griglia. */
function fmtTick(v, unit, step) {
  if (unit === "B/s") { const h = human(v, true); return `${h.num} ${h.unit}`; }
  if (unit === "s") return fmt(v, unit).num;
  const d = Math.min(3, Math.max(0, -Math.floor(Math.log10(step) + 1e-9)));
  const n = nf(Math.abs(v) < step / 1e6 ? 0 : v, d);
  return unit ? `${n} ${unit}` : n;
}

function drawChart(canvas, id) {
  const meta = metaById.get(id);
  const ser = series.get(id);
  const W = canvas.clientWidth, H = canvas.clientHeight;
  if (!W || !H) return;
  const dpr = window.devicePixelRatio || 1;
  if (canvas.width !== W * dpr || canvas.height !== H * dpr) { canvas.width = W * dpr; canvas.height = H * dpr; }
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, W, H);
  const css = getComputedStyle(document.body);
  const cLine = css.getPropertyValue("--series-1").trim(), cGrid = css.getPropertyValue("--grid").trim();
  const cText = css.getPropertyValue("--text-secondary").trim(), cSurf = css.getPropertyValue("--surface-1").trim();
  const unit = meta?.unit ?? "";
  const now = last?.t ?? Date.now(), t0 = now - dashRange * 1000;

  const pts = [];
  if (ser) for (let i = 0; i < ser.t.length; i++) if (ser.t[i] >= t0) pts.push([ser.t[i], ser.v[i]]);
  const vals = pts.map((p) => p[1]).filter((v) => v != null);
  let lo, hi;
  if (unit === "%") { lo = 0; hi = 100; }
  else if (vals.length) {
    lo = Math.min(...vals); hi = Math.max(...vals);
    if (hi - lo < 1e-9) { const d = Math.abs(hi) * 0.05 || 1; lo -= d; hi += d; }
    const pad = (hi - lo) * 0.1; lo -= pad; hi += pad;
    if (lo < 0 && Math.min(...vals) >= 0) lo = 0;
  } else { lo = 0; hi = 1; }
  const step = niceStep(hi - lo, 3);
  lo = Math.floor(lo / step) * step; hi = Math.ceil(hi / step) * step;

  ctx.font = "11px Segoe UI, system-ui, sans-serif";
  const labels = [];
  for (let v = lo; v <= hi + step / 2; v += step) labels.push([v, fmtTick(v, unit, step)]);
  const padL = Math.min(90, Math.max(...labels.map(([, l]) => ctx.measureText(l).width)) + 8);
  const padR = 6, padT = 6, padB = 16;
  const iw = W - padL - padR, ih = H - padT - padB;
  const x = (t) => padL + ((t - t0) / (now - t0)) * iw;
  const y = (v) => padT + ih - ((v - lo) / (hi - lo)) * ih;

  ctx.strokeStyle = cGrid; ctx.lineWidth = 1; ctx.fillStyle = cText; ctx.textAlign = "right"; ctx.textBaseline = "middle";
  for (const [v, l] of labels) {
    const yy = Math.round(y(v)) + 0.5;
    ctx.beginPath(); ctx.moveTo(padL, yy); ctx.lineTo(padL + iw, yy); ctx.stroke();
    ctx.fillText(l, padL - 6, yy);
  }
  ctx.textBaseline = "alphabetic"; ctx.textAlign = "left";
  const rl = dashRange >= 3600 ? `-${dashRange / 3600} h` : dashRange >= 60 ? `-${dashRange / 60} min` : `-${dashRange} s`;
  ctx.fillText(rl, padL, H - 2);
  ctx.textAlign = "right"; ctx.fillText("ora", padL + iw, H - 2);

  ctx.strokeStyle = cLine; ctx.lineWidth = 2; ctx.lineJoin = "round"; ctx.lineCap = "round";
  ctx.beginPath();
  let pen = false;
  for (const [t, v] of pts) {
    if (v == null) { pen = false; continue; }
    pen ? ctx.lineTo(x(t), y(v)) : ctx.moveTo(x(t), y(v));
    pen = true;
  }
  ctx.stroke();

  // mirino al passaggio del mouse
  const hx = canvas._hoverX;
  if (hx != null && pts.length) {
    const tHover = t0 + ((hx - padL) / iw) * (now - t0);
    let best = null;
    for (const p of pts) if (p[1] != null && (!best || Math.abs(p[0] - tHover) < Math.abs(best[0] - tHover))) best = p;
    if (best) {
      const bx = x(best[0]), by = y(best[1]);
      ctx.strokeStyle = cText; ctx.lineWidth = 1; ctx.setLineDash([3, 3]);
      ctx.beginPath(); ctx.moveTo(bx, padT); ctx.lineTo(bx, padT + ih); ctx.stroke(); ctx.setLineDash([]);
      ctx.fillStyle = cLine; ctx.strokeStyle = cSurf; ctx.lineWidth = 2;
      ctx.beginPath(); ctx.arc(bx, by, 4, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
      const tip = $("tooltip");
      tip.innerHTML = `${new Date(best[0]).toLocaleTimeString("it-IT")}<br><b>${esc(fmtS(best[1], unit))}</b>`;
      tip.hidden = false;
      const r = canvas.getBoundingClientRect();
      tip.style.left = `${Math.min(r.left + bx + 12, window.innerWidth - tip.offsetWidth - 8)}px`;
      tip.style.top = `${r.top + by - 40}px`;
    }
  }
  if (!canvas._bound) {
    canvas._bound = true;
    canvas.addEventListener("mousemove", (e) => { canvas._hoverX = e.clientX - canvas.getBoundingClientRect().left; drawChart(canvas, id); });
    canvas.addEventListener("mouseleave", () => { canvas._hoverX = null; $("tooltip").hidden = true; drawChart(canvas, id); });
  }
}

// ------------------------------------------------------------------ controlli e avvio
const themeSaved = store.get("mct-theme", null);
if (themeSaved) document.documentElement.dataset.theme = themeSaved;
// Link di donazione: si aprono nel browser predefinito, mai dentro la finestra dell'app.
const DONATE_URLS = { coffee: "https://buymeacoffee.com/poty87", paypal: "https://paypal.me/poty87" };
document.querySelectorAll("[data-donate]").forEach((b) => b.addEventListener("click", () => {
  const t = b.dataset.donate;
  if (window.__TAURI__) api.invoke("open_donation", { target: t }).catch(() => {});
  else window.open(DONATE_URLS[t], "_blank", "noopener");
}));

$("theme").addEventListener("click", () => {
  const next = document.documentElement.dataset.theme === "light" ? "dark" : "light";
  document.documentElement.dataset.theme = next;
  store.set("mct-theme", next);
  updateView();
});
$("interval").value = String(intervalMs);
$("interval").addEventListener("change", (e) => {
  intervalMs = Number(e.target.value);
  store.set("mct-interval", intervalMs);
  api.invoke("set_interval", { ms: intervalMs });
});
window.addEventListener("resize", () => charts.forEach((c) => drawChart(c.canvas, c.id)));

let appVersion = null;
$("upd-badge").addEventListener("click", () => setTab("settings"));

(async function start() {
  // impostazioni salvate su file (piu' affidabili del solo archivio del browser)
  try {
    const saved = await api.invoke("settings_load");
    if (saved) applySettings(JSON.parse(saved), false);
    else saveSettings();
  } catch (e) { console.error("Caricamento impostazioni:", e); }
  appVersion = await api.invoke("app_version").catch(() => null);
  api.listen("update-progress", (ev) => { update.progress = ev.payload; renderUpdateBox(); });
  if (store.get("mct-autoupdate", true)) setTimeout(() => checkUpdate(true), 4000);
  const info = await api.invoke("system_info");
  $("sysline").textContent = `${info.hostname} · ${info.os} · ${info.cpu_model} (${info.cores_physical ?? "?"} core / ${info.cores_logical} thread) · RAM ${fmtS(info.ram_total / 1024 ** 3, "GB")}`;
  await api.invoke("set_interval", { ms: intervalMs });
  buildNav();
  renderView();
  api.listen("sample", (ev) => onSample(ev.payload));
  api.listen("profiles", (ev) => { profState = ev.payload; updateProfiles(); });
  api.listen("modes", (ev) => {
    const was = modeState?.running;
    modeState = ev.payload; updateProfiles();
    // Finita una modalità avviata dalla tray: si rilegge cosa è caricato.
    if (was && !modeState.running && !modeBusy) refreshIaModels(false);
  });
  api.listen("hindsight-fase", (ev) => { hs.fase = ev.payload; if (hs.fase) renderHindsight(); else loadHindsight(); });
  api.listen("gpu-profiles", (ev) => { gpCfg = ev.payload; renderGpuProfiles(); });
  api.listen("luci", (ev) => luciLoaded(ev.payload));
  api.listen("luci-comando", (ev) => lightsLoaded(ev.payload));
  api.listen("keyboard", (ev) => kbLoaded(ev.payload));
  api.listen("fans", (ev) => fansLoaded(ev.payload));
})();
