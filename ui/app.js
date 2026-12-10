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
const store = {
  get(k, d) { try { const v = localStorage.getItem(k); return v == null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) { localStorage.setItem(k, JSON.stringify(v)); },
};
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
let logSel = store.get("mct-logsel", { mode: "dashboard", ids: [], every: 1 });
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
  storage: '<path d="M4 4h16v16H4z"/><circle cx="12" cy="12" r="4"/><path d="M12 12h.01"/>',
  network: '<path d="M2 9a15 15 0 0 1 20 0M5 13a10 10 0 0 1 14 0M8.5 16.5a5 5 0 0 1 7 0M12 20h.01"/>',
  llm: '<path d="M12 3l2.5 5.5L20 11l-5.5 2.5L12 19l-2.5-5.5L4 11l5.5-2.5z"/>',
  other: '<circle cx="5" cy="12" r="1.5"/><circle cx="12" cy="12" r="1.5"/><circle cx="19" cy="12" r="1.5"/>',
  log: '<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3" fill="currentColor"/>',
};
const TABS = [
  { id: "dashboard", label: "Dashboard" },
  { id: "cpu", label: "CPU", kind: "cpu" },
  { id: "gpu", label: "GPU", kind: "gpu" },
  { id: "memory", label: "Memoria", kind: "memory" },
  { id: "motherboard", label: "Scheda madre", kind: "motherboard" },
  { id: "storage", label: "Archiviazione", kind: "storage" },
  { id: "network", label: "Rete", kind: "network" },
  { id: "llm", label: "LLM", kind: "llm" },
  { id: "other", label: "Altro", kind: "other", hideEmpty: true },
  { sep: true },
  { id: "log", label: "Registrazione" },
];

const CATEGORIES = [
  ["Temperature", "Temperature"], ["Voltage", "Tensioni"], ["Clock", "Frequenze"], ["Load", "Carico"],
  ["Power", "Consumi"], ["Current", "Correnti"], ["Fan", "Ventole"], ["Control", "Controllo ventole"],
  ["Frequency", "Frequenze (Hz)"], ["Throughput", "Velocità di trasferimento"], ["Data", "Dati e memoria"],
  ["SmallData", "Dati e memoria (MB)"], ["Level", "Livelli (usura, batteria)"], ["Factor", "Altri valori"],
  ["Energy", "Energia"], ["Timing", "Tempi"], ["Flow", "Flusso"], ["Noise", "Rumore"],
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
  return new Set([...pins.map((p) => p.id), ...expanded]);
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
    buildNav();
    renderView();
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
  if (lhmChanged && TABS.find((t) => t.id === activeTab)?.kind) renderView();
  appendSample(s);
  updateView();
  renderSources(s.sources);
  updateRecBadge(s.log);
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
function renderView() {
  cells = new Map();
  charts = [];
  const tab = TABS.find((t) => t.id === activeTab) ?? TABS[0];
  $("tab-title").textContent = tab.label;
  if (tab.id === "dashboard") renderDashboard();
  else if (tab.id === "log") renderLog();
  else renderKind(tab.kind);
  ensureSeries([...watchedIds()]).then(updateView);
  updateView();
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
  for (const h of hws) html += hwCard(h);
  if (kind === "cpu") html += `<div class="card"><div class="card-head"><h2>Processi più attivi</h2><span class="src">aggiornati ogni 2 secondi</span></div><table class="procs" id="procs"></table></div>`;
  view.innerHTML = html;
  bindSensorTables();
  if (kind === "llm") renderLlm();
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
  const pinBtn = e.target.closest("button.pin");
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
  else pins.push({ id, chart: true });
  store.set("mct-pins", pins);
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
      · <b>LM Studio</b> su <code>${ep("LM Studio")}</code> (scheda Developer → avvia il server)</div>`;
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
      const m = metaById.get(p.id), h = m && hwById.get(m.hw);
      return `<div class="tile" draggable="true" data-i="${i}" data-id="${esc(p.id)}">
        <div class="th"><div class="names"><div class="name" title="${esc(m?.name ?? p.id)}">${esc(m?.name ?? "Sensore non disponibile")}</div>
          <div class="hwname">${esc(h ? `${h.name} · ${CAT_LABEL.get(m.category) ?? m.category}` : "non rilevato in questo momento")}</div></div>
          <div class="acts"><button class="icon t-chart ${p.chart ? "on" : ""}" title="Grafico sì/no">${CHART_SVG}</button><button class="icon t-del" title="Togli dalla dashboard">✕</button></div></div>
        <div class="big"></div><div class="mm"></div>
        ${p.chart ? `<div class="chart"><canvas></canvas></div>` : ""}</div>`;
    }).join("") + `</div>`;
  }
  view.innerHTML = html;
  view.querySelectorAll(".tile").forEach((t) => {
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
  tiles.addEventListener("click", (e) => {
    const tile = e.target.closest(".tile");
    if (!tile) return;
    const i = Number(tile.dataset.i);
    if (e.target.closest(".t-del")) { pins.splice(i, 1); }
    else if (e.target.closest(".t-chart")) { pins[i].chart = !pins[i].chart; }
    else return;
    store.set("mct-pins", pins);
    buildNav();
    renderView();
  });
  let from = null;
  tiles.addEventListener("dragstart", (e) => { const t = e.target.closest(".tile"); from = Number(t.dataset.i); t.classList.add("dragging"); });
  tiles.addEventListener("dragend", (e) => { e.target.closest(".tile")?.classList.remove("dragging"); });
  tiles.addEventListener("dragover", (e) => {
    e.preventDefault();
    tiles.querySelectorAll(".over").forEach((x) => x.classList.remove("over"));
    e.target.closest(".tile")?.classList.add("over");
  });
  tiles.addEventListener("drop", (e) => {
    e.preventDefault();
    const t = e.target.closest(".tile");
    if (!t || from == null) return;
    const to = Number(t.dataset.i);
    const [p] = pins.splice(from, 1);
    pins.splice(to, 0, p);
    store.set("mct-pins", pins);
    renderView();
  });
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
    find("storage", "Temperature", /./),
    find("network", "Throughput", /download/i),
  ].filter(Boolean);
  pins = [...new Set(ids)].map((id) => ({ id, chart: true }));
  store.set("mct-pins", pins);
  buildNav();
  renderView();
}

// ----- registrazione
function logIds() {
  if (logSel.mode === "dashboard") return pins.map((p) => p.id).filter((id) => idx.has(id));
  if (logSel.mode === "all") return catalog.sensors.map((s) => s.id);
  return logSel.ids.filter((id) => idx.has(id));
}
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
    <section class="card"><div class="card-head"><h2>Sensori da registrare</h2><span class="spacer"></span><span class="src" id="log-count"></span></div>
      <div class="radio">
        <label><input type="radio" name="lm" value="dashboard" ${logSel.mode === "dashboard" ? "checked" : ""} ${active ? "disabled" : ""}> Quelli della dashboard (${pins.length})</label>
        <label><input type="radio" name="lm" value="all" ${logSel.mode === "all" ? "checked" : ""} ${active ? "disabled" : ""}> Tutti i sensori (${catalog.sensors.length})</label>
        <label><input type="radio" name="lm" value="custom" ${logSel.mode === "custom" ? "checked" : ""} ${active ? "disabled" : ""}> Scelta personalizzata</label>
      </div>
      <div id="picker-box"></div>
    </section></div>`;
  view.querySelectorAll('input[name="lm"]').forEach((r) => r.addEventListener("change", () => {
    logSel.mode = r.value; store.set("mct-logsel", logSel); renderLog(); updateLogStatus();
  }));
  $("log-every").addEventListener("change", (e) => { logSel.every = Number(e.target.value); store.set("mct-logsel", logSel); });
  $("log-open").addEventListener("click", () => api.invoke("open_log_folder").catch((e) => ($("log-err").textContent = e)));
  $("log-toggle").addEventListener("click", toggleLog);
  if (logSel.mode === "custom") renderPicker(active);
  $("log-count").textContent = `${logIds().length} selezionati`;
  updateLogStatus();
}

function renderPicker(disabled) {
  const sel = new Set(logSel.ids);
  let html = `<input type="search" id="pick-q" placeholder="Cerca un sensore…"><div class="picker" id="picker">`;
  for (const t of TABS.filter((t) => t.kind)) {
    for (const h of hwOfKind(t.kind)) {
      html += `<div class="ph" data-hw="${esc(h.id)}"><input type="checkbox" class="pick-hw" ${disabled ? "disabled" : ""}> ${esc(t.label)} · ${esc(h.name)}</div>`;
      for (const s of sensorsOf(h.id)) {
        html += `<label data-q="${esc((h.name + " " + s.name + " " + (CAT_LABEL.get(s.category) ?? "")).toLowerCase())}"><input type="checkbox" value="${esc(s.id)}" ${sel.has(s.id) ? "checked" : ""} ${disabled ? "disabled" : ""}>${esc(s.name)}<span>${esc(CAT_LABEL.get(s.category) ?? s.category)}</span></label>`;
      }
    }
  }
  $("picker-box").innerHTML = html + `</div>`;
  const picker = $("picker");
  picker.addEventListener("change", (e) => {
    if (e.target.classList.contains("pick-hw")) {
      const hw = e.target.closest(".ph").dataset.hw;
      for (const s of sensorsOf(hw)) e.target.checked ? sel.add(s.id) : sel.delete(s.id);
      picker.querySelectorAll("label input").forEach((c) => (c.checked = sel.has(c.value)));
    } else if (e.target.value) {
      e.target.checked ? sel.add(e.target.value) : sel.delete(e.target.value);
    }
    logSel.ids = [...sel];
    store.set("mct-logsel", logSel);
    $("log-count").textContent = `${logIds().length} selezionati`;
  });
  $("pick-q").addEventListener("input", (e) => {
    const q = e.target.value.toLowerCase().trim();
    picker.querySelectorAll("label").forEach((l) => (l.hidden = q && !l.dataset.q.includes(q)));
  });
}

async function toggleLog() {
  $("log-err").textContent = "";
  try {
    if (last?.log?.active) {
      await api.invoke("stop_log");
    } else {
      const ids = logIds();
      if (!ids.length) { $("log-err").textContent = "Scegli almeno un sensore da registrare."; return; }
      await api.invoke("start_log", { ids, every: logSel.every });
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

// ------------------------------------------------------------------ grafici (canvas)
function niceStep(range, ticks) {
  const raw = range / ticks, mag = 10 ** Math.floor(Math.log10(raw));
  const n = raw / mag;
  return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10) * mag;
}

/** Etichetta dell'asse: decimali in base al passo della griglia. */
function fmtTick(v, unit, step) {
  if (unit === "B/s") { const h = human(v, true); return `${h.num} ${h.unit}`; }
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

(async function start() {
  const info = await api.invoke("system_info");
  $("sysline").textContent = `${info.hostname} · ${info.os} · ${info.cpu_model} (${info.cores_physical ?? "?"} core / ${info.cores_logical} thread) · RAM ${fmtS(info.ram_total / 1024 ** 3, "GB")}`;
  await api.invoke("set_interval", { ms: intervalMs });
  buildNav();
  renderView();
  api.listen("sample", (ev) => onSample(ev.payload));
})();
