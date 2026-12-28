// Regolazioni > Luci > Tastiera: colori dei singoli tasti sulle tastiere ASUS supportate.
// Ogni modifica va subito sulla tastiera e si salva da sola (il backend rimanda i colori
// ogni pochi secondi, cosi' tornano dopo riavvii, sospensioni e scollegamenti).

// ------------------------------------------------------------------ schema dei tasti
// Ogni riga: [codice del LED, larghezza]; un numero da solo e' uno spazio vuoto.
const KB_LABELS = {
  it: { 1: "\\", 0x61: "'", 0x69: "ì", 0x62: "è", 0x6a: "+", 0x5b: "ò", 0x63: "à", 0x6b: "ù", 0x0c: "<", 0x5c: "-", 0x4d: "AltGr",
        0x03: "Maiusc ⇪", 0x7b: "Invio", 0x80: "Stamp", 0x88: "Bloc Sc", 0x90: "Pausa", 0x81: "Ins", 0x82: "Canc", 0x89: "Inizio", 0x8a: "Fine",
        0x91: "Pag ↑", 0x92: "Pag ↓", 0x99: "Bloc Num", 0xb4: "Invio" },
  uk: { 1: "`", 0x61: "-", 0x69: "=", 0x62: "[", 0x6a: "]", 0x5b: ";", 0x63: "'", 0x6b: "#", 0x0c: "\\", 0x5c: "/", 0x4d: "AltGr" },
  us: { 1: "`", 0x61: "-", 0x69: "=", 0x62: "[", 0x6a: "]", 0x5b: ";", 0x63: "'", 0x7a: "\\", 0x5c: "/", 0x4d: "Alt" },
};
const KB_BASE = { 0: "Esc", 2: "Tab", 3: "Caps", 4: "Shift", 5: "Ctrl", 0x0d: "Win", 0x15: "Alt", 0x35: "", 0x5d: "Fn", 0x65: "Menu", 0x7d: "Ctrl",
  0x79: "⌫", 0x7b: "Enter", 0x7c: "Shift", 0x4c: ",", 0x54: ".",
  0x80: "PrtSc", 0x88: "ScrLk", 0x90: "Pause", 0x81: "Ins", 0x82: "Del", 0x89: "Home", 0x8a: "End", 0x91: "PgUp", 0x92: "PgDn",
  0x85: "←", 0x8c: "↑", 0x8d: "↓", 0x95: "→", 0x99: "Num", 0xa1: "/", 0xa9: "*", 0xb1: "-", 0xb2: "+", 0xb4: "Enter", 0xad: "." };
const seq = (codes, labels) => codes.forEach((c, i) => (KB_BASE[c] = labels[i]));
const KB_F = [0x18, 0x20, 0x28, 0x30, 0x40, 0x48, 0x50, 0x58, 0x60, 0x68, 0x70, 0x78];
const KB_NUM = [0x11, 0x19, 0x21, 0x29, 0x31, 0x39, 0x41, 0x49, 0x51, 0x59];
const KB_Q = [0x12, 0x1a, 0x22, 0x2a, 0x32, 0x3a, 0x42, 0x4a, 0x52, 0x5a];
const KB_A = [0x13, 0x1b, 0x23, 0x2b, 0x33, 0x3b, 0x43, 0x4b, 0x53];
const KB_Z = [0x14, 0x1c, 0x24, 0x2c, 0x34, 0x3c, 0x44];
const KB_PAD = [0x9d, 0x9c, 0xa4, 0xac, 0x9b, 0xa3, 0xab, 0x9a, 0xa2, 0xaa]; // cifre 0-9 del tastierino
seq(KB_F, KB_F.map((_, i) => `F${i + 1}`));
seq(KB_NUM, [..."1234567890"]);
seq(KB_Q, [..."QWERTYUIOP"]); seq(KB_A, [..."ASDFGHJKL"]); seq(KB_Z, [..."ZXCVBNM"]);
seq(KB_PAD, [..."0123456789"]);
const KB_ARROWS = [0x85, 0x8c, 0x8d, 0x95];
const KB_PADALL = [...KB_PAD, 0x99, 0xa1, 0xa9, 0xb1, 0xb2, 0xb4, 0xad];
const KB_GROUPS = [
  ["Tutti", null],
  ["Lettere", [...KB_Q, ...KB_A, ...KB_Z]],
  ["Numeri", KB_NUM],
  ["F1–F12", KB_F],
  ["WASD", [0x1a, 0x13, 0x1b, 0x23]],
  ["Frecce", KB_ARROWS],
  ["Tastierino", KB_PADALL],
  ["Modificatori", [2, 3, 4, 5, 0x0d, 0x15, 0x4d, 0x5d, 0x65, 0x7d, 0x7c]],
];
const KB_W = 22.5, KB_H = 6.25;

/** Tasti dello schema scelto: { code, label, x, y, w, h, iso } in unita' di un tasto. */
function kbKeys(schema) {
  const iso = schema !== "us", labels = { ...KB_BASE, ...KB_LABELS[schema] }, out = [];
  const row = (y, x, items) => {
    for (const it of items) {
      if (typeof it === "number") { x += it; continue; }
      const [code, w = 1, h = 1] = it;
      out.push({ code, label: labels[code] ?? "", x, y, w, h, iso: iso && code === 0x7b });
      x += w;
    }
  };
  const one = (codes) => codes.map((c) => [c]);
  row(0, 0, [[0], 1, ...one(KB_F.slice(0, 4)), 0.5, ...one(KB_F.slice(4, 8)), 0.5, ...one(KB_F.slice(8)), 0.25, [0x80], [0x88], [0x90]]);
  row(1.25, 0, [[1], ...one(KB_NUM), [0x61], [0x69], [0x79, 2], 0.25, [0x81], [0x89], [0x91], 0.25, [0x99], [0xa1], [0xa9], [0xb1]]);
  row(2.25, 0, [[2, 1.5], ...one(KB_Q), [0x62], [0x6a], iso ? [0x7b, 1.5, 2] : [0x7a, 1.5], 0.25, [0x82], [0x8a], [0x92], 0.25, [0x9a], [0xa2], [0xaa], [0xb2, 1, 2]]);
  row(3.25, 0, [[3, 1.75], ...one(KB_A), [0x5b], [0x63], ...(iso ? [[0x6b], 1.25] : [[0x7b, 2.25]]), 3.5, [0x9b], [0xa3], [0xab]]);
  row(4.25, 0, [...(iso ? [[4, 1.25], [0x0c]] : [[4, 2.25]]), ...one(KB_Z), [0x4c], [0x54], [0x5c], [0x7c, 2.75], 1.25, [0x8c], 1.25, [0x9c], [0xa4], [0xac], [0xb4, 1, 2]]);
  row(5.25, 0, [[5, 1.25], [0x0d, 1.25], [0x15, 1.25], [0x35, 6.25], [0x4d, 1.25], [0x5d, 1.25], [0x65, 1.25], [0x7d, 1.25], 0.25, [0x85], [0x8d], [0x95], 0.25, [0x9d, 2], [0xad]]);
  return out;
}

// Effetti eseguiti dalla tastiera stessa.
const KB_FX = { respiro: "Respiro", ciclo: "Ciclo di colori", onda: "Onda", reattivo: "Reattivo (tasti premuti)", increspatura: "Increspatura (tasti premuti)", stelle: "Notte stellata", corrente: "Corrente", pioggia: "Pioggia" };

// ------------------------------------------------------------------ stato
const KB_COLORS = ["#ffffff", "#ff0000", "#ff5000", "#ffb400", "#00ff00", "#00ffc8", "#00a0ff", "#0000ff", "#8c00ff", "#ff00a0", "#000000"];
let kbCfg = null, kbStat = null, kbSel = new Set(), kbUndo = [], kbKeysNow = [], kbLastSave = 0;
let kbSaving = false, kbDirty = false, kbBatch = false;

const kbProf = () => kbCfg?.profili.find((p) => p.nome === kbCfg.attivo);
function kbSchema() {
  if (KB_LABELS[kbCfg?.schema]) return kbCfg.schema;
  const l = kbStat?.tastiera?.layout;
  if (!l || l % 100 === 8) return "it";
  return Math.floor(l / 100) === 2 ? "uk" : "us";
}
// La tastiera non permette di leggere i colori: un tasto senza colore e' "non impostato",
// l'app non gli manda nulla e lo disegna tratteggiato.
function kbNewProfile(nome, from) {
  return { nome, luminosita: from?.luminosita ?? 100, tasti: { ...from?.tasti }, effetto: from?.effetto ? { ...from.effetto } : null };
}
/** Configurazione letta dal disco o ripristinata da un backup. */
function kbLoaded(cfg) {
  kbCfg = cfg; kbUndo = []; kbSel.clear();
  if (!kbCfg.profili.length) kbCfg.profili = [kbNewProfile("Predefinito")];
  if (!kbProf()) kbCfg.attivo = kbCfg.profili[0].nome;
  renderKb();
}

// ------------------------------------------------------------------ interfaccia
function kbSection() {
  return `<section class="card" id="sec-lprof"><div class="card-head"><h2>Profilo delle luci</h2><span class="spacer"></span>
      <button class="lights-btn"></button><button class="icon pin" id="lights-pin" title="Metti o togli il pulsante dalla dashboard">☆</button></div>
      <div class="unavail-note" id="lights-note" hidden>Le luci sono spente: colori ed effetti restano salvati, e le modifiche si vedranno quando le riaccendi.</div>
      <div class="kb-tools luci-row">${lightsControls()}</div>
      <div class="fan-edit-head">
        <label>Profilo <select id="kb-prof"></select></label>
        <button id="kb-new">Nuovo profilo</button><button id="kb-ren">Rinomina</button><button id="kb-del">Elimina</button>
      </div>
      <div class="prof-msg" id="lprof-msg"></div>
      <p class="help">Comprende tastiera, mouse, luci del PC e RAM. Ogni modifica si salva da sola nel profilo scelto. Per tenere le luci di adesso e provarne altre, crea prima un nuovo profilo: parte da una copia.</p>
    </section>
    <section class="card" id="sec-kb"><div class="card-head"><h2>Tastiera</h2><span class="kb-stat" id="kb-stat"></span></div>
    <div class="unavail-note" id="kb-note" hidden></div>
    <label class="chk"><input type="checkbox" id="kb-on"> Gestisci i colori con quest'app</label>
    <div id="kb-body">
      <div class="unavail-note" id="kb-auto" hidden>"Avvia con il computer" è spento: dopo un riavvio i colori tornano solo quando apri l'app. <button id="kb-auto-on">Attivalo</button></div>
      <div class="unavail-note" id="kb-conf" hidden>Il servizio luci di ASUS (<b>LightingService</b>) è attivo: può riscrivere i suoi colori sopra questi e far lampeggiare i tasti. <button id="kb-asus-off">Spegnilo</button>
        <div class="help">Resta spento anche dopo i riavvii e si riaccende da Avanzate. Con il servizio spento si fermano gli effetti Aura di Armoury Crate anche su mouse e scheda madre ASUS.</div></div>
      <div class="row-btns" style="margin-top:12px"><button id="kb-imp">Importa i colori da ASUS</button></div>
      <div class="kb-tools luci-row" id="kb-fx-row">
        <label>Effetto <select id="kb-fx"><option value="">Colori dei singoli tasti</option>${Object.entries(KB_FX).map(([k, v]) => `<option value="${k}">${v}</option>`).join("")}</select></label>
        <label class="chk" data-fx="casuale"><input type="checkbox" id="kb-fx-rnd"> <span id="kb-fx-rnd-l"></span></label>
        <label data-fx="colore">Colore <input type="color" id="kb-fx-c1"></label>
        <label class="chk" data-fx="colore"><input type="checkbox" id="kb-fx-two"> Secondo colore <input type="color" id="kb-fx-c2"></label>
        <label data-fx="direzione">Verso <select id="kb-fx-dir"><option value="destra">Destra</option><option value="sinistra">Sinistra</option><option value="su">Su</option><option value="giu">Giù</option></select></label>
        <label data-fx="velocita">Velocità <input type="range" id="kb-fx-vel" min="0" max="100" step="10"></label>
        <span class="kb-count" data-fx="velocita">I colori dei singoli tasti restano salvati.</span>
      </div>
      <div class="kb-groups" id="kb-groups">${KB_GROUPS.map(([n], i) => `<button data-g="${i}">${n}</button>`).join("")}<button id="kb-none">Deseleziona</button></div>
      <div class="kb-board" id="kb-board"></div>
      <div class="kb-tools">
        <span class="kb-tools" id="kb-pick"><span class="kb-count" id="kb-count"></span>
        <span class="kb-swatches" id="kb-swatches">${KB_COLORS.map((c) => `<button data-c="${c}" style="background:${c}" title="${c === "#000000" ? "Spento" : c}" aria-label="${c === "#000000" ? "Spento" : c}"></button>`).join("")}</span>
        <label>Altro colore <input type="color" id="kb-color" value="#ffffff"></label>
        <button id="kb-clear" title="L'app smette di mandare un colore a questi tasti">Togli il colore</button></span>
        <label>Luminosità <input type="range" id="kb-lum" min="0" max="100" step="5"> <span id="kb-lum-v"></span></label>
        <button id="kb-undo">Annulla</button>
      </div>
      <div class="prof-msg" id="kb-msg"></div>
      <p class="help">Clicca un tasto, oppure trascina un riquadro o usa i bottoni qui sopra per prenderne più di uno (Ctrl + clic aggiunge o toglie), poi scegli il colore.
        I tasti tratteggiati non sono impostati: la tastiera non permette di leggere i suoi colori, quindi l'app non li conosce e non li tocca.
        Ogni modifica va subito sulla tastiera e si salva da sola nel profilo scelto: non serve un tasto Salva. </p>
      <details class="gp-adv"><summary>Avanzate</summary>
        <div class="row-btns"><label>Schema dei tasti <select id="kb-schema"><option value="">Automatico</option><option value="it">Italiano</option><option value="uk">Inglese UK (Invio alto)</option><option value="us">Inglese US (Invio largo)</option></select></label></div>
        <div class="row-btns" style="margin-top:10px" id="kb-asus-row" hidden><button id="kb-asus-on">Riaccendi il servizio luci di ASUS</button></div>
        <div class="row-btns" style="margin-top:10px"><label>Colore all'accensione <input type="color" id="kb-boot-c" value="#ffffff"></label><button id="kb-boot">Salva colore di accensione</button></div>
        <p class="help">È il colore unico che la tastiera mostra da sola finché l'app non è partita. Viene scritto nella sua memoria e
          <b>sostituisce l'effetto salvato lì</b> da Armoury Crate; i colori dei singoli tasti restano salvati nell'app.</p>
      </details>
    </div>
    <p class="help"><b>Spia del tasto Windows accesa?</b> Di solito indica che il tasto Windows è bloccato: premi <b>Fn + Win</b> per sbloccarlo.</p>
  </section>`;
}

async function initKeyboard() {
  $("sec-lprof").querySelector(".lights-btn").addEventListener("click", lightsToggle);
  $("lights-pin").addEventListener("click", () => { togglePin(LIGHTS_PIN); lightsShow(); });
  $("kb-on").addEventListener("change", (e) => { kbCfg.gestita = e.target.checked; kbCommit(); });
  $("kb-auto-on").addEventListener("click", async () => {
    try { await api.invoke("autostart_set", { enabled: true }); } catch (e) { kbSay(String(e), false); }
    kbCheckAutostart();
  });
  $("kb-prof").addEventListener("change", (e) => { kbSwitch(e.target.value); kbCommit(); lprofSay("", true); });
  $("kb-new").addEventListener("click", () => {
    let n = 1; while (kbCfg.profili.some((p) => p.nome === `Profilo ${n}`)) n++;
    kbCfg.profili.push(kbNewProfile(`Profilo ${n}`, kbProf()));
    kbSwitch(`Profilo ${n}`); kbCommit();
    lprofSay("Nuovo profilo, copiato da quello che stavi usando.", true);
  });
  $("kb-asus-off").addEventListener("click", () => kbAsus(false));
  $("kb-asus-on").addEventListener("click", () => kbAsus(true));
  $("kb-imp").addEventListener("click", () => kbImport(false));
  $("kb-ren").addEventListener("click", kbRename);
  $("kb-del").addEventListener("click", () => {
    if (kbCfg.profili.length < 2) { lprofSay("È l'unico profilo: creane un altro prima di eliminarlo.", false); return; }
    const nome = kbCfg.attivo;
    kbCfg.profili = kbCfg.profili.filter((p) => p.nome !== nome);
    kbSwitch(kbCfg.profili[0].nome); luciForget(nome); kbCommit();
    lprofSay(`Profilo "${nome}" eliminato.`, true);
  });
  $("kb-groups").addEventListener("click", (e) => {
    const g = e.target.dataset?.g;
    if (g == null) { if (e.target.id === "kb-none") kbSelect([], false); return; }
    kbSelect(KB_GROUPS[g][1] ?? kbKeysNow.map((k) => k.code), e.ctrlKey || e.shiftKey);
  });
  $("kb-swatches").addEventListener("click", (e) => { const c = e.target.dataset?.c; if (c) { kbPaint(c); kbBatch = false; } });
  // "input" arriva di continuo mentre si trascina nel selettore: un solo passo di Annulla per tutta la scelta.
  $("kb-color").addEventListener("input", (e) => kbPaint(e.target.value));
  $("kb-color").addEventListener("change", () => { kbBatch = false; });
  $("kb-lum").addEventListener("input", (e) => { kbSnapshot(); kbProf().luminosita = +e.target.value; kbCommit(); });
  $("kb-lum").addEventListener("change", () => { kbBatch = false; });
  $("kb-clear").addEventListener("click", () => { kbPaint(null); kbBatch = false; });
  $("kb-undo").addEventListener("click", () => {
    const last = kbUndo.pop(); if (!last) return;
    Object.assign(kbProf(), last); kbCommit();
  });
  $("kb-fx").addEventListener("change", (e) => {
    const p = kbProf(), tipo = e.target.value;
    p.effetto = tipo ? { colore: "#ffffff", colore2: "", casuale: false, velocita: 50, direzione: "destra", ...p.effetto, tipo } : null;
    kbUndo = []; kbCommit();
  });
  $("kb-fx-row").addEventListener("input", (e) => {
    const f = kbProf().effetto; if (!f || e.target.id === "kb-fx") return;
    f.casuale = $("kb-fx-rnd").checked;
    f.colore = $("kb-fx-c1").value;
    f.colore2 = $("kb-fx-two").checked ? $("kb-fx-c2").value : "";
    f.direzione = $("kb-fx-dir").value;
    f.velocita = +$("kb-fx-vel").value;
    renderKbFx(); kbSave();
  });
  $("kb-schema").addEventListener("change", (e) => {
    kbCfg.schema = e.target.value;
    kbSel.clear(); kbCommit();
  });
  $("kb-boot").addEventListener("click", async () => {
    const b = $("kb-boot"); b.disabled = true;
    try { await api.invoke("keyboard_boot_color", { colore: $("kb-boot-c").value }); kbSay("Colore di accensione inviato alla tastiera.", true); }
    catch (e) { kbSay(String(e), false); }
    b.disabled = false;
  });
  kbBoardEvents();
  if (kbCfg) renderKb();
  if (regTab === "kb") kbRefresh();
}
const kbSay = (t, ok, id = "kb-msg") => { const m = $(id); if (m) { m.className = "prof-msg " + (ok ? "ok" : "bad"); m.textContent = t; } };
const lprofSay = (t, ok) => kbSay(t, ok, "lprof-msg");
/** Cambia profilo anche per mouse, scheda madre e RAM. */
function kbSwitch(nome) {
  const from = kbCfg.attivo;
  kbCfg.attivo = nome; kbUndo = [];
  luciSwitch(from, nome);
}

/** Spegne o riaccende LightingService: Windows chiede la conferma da amministratore. */
async function kbAsus(acceso) {
  const b = [$("kb-asus-off"), $("kb-asus-on")];
  b.forEach((x) => (x.disabled = true));
  try {
    await api.invoke("keyboard_asus_service", { acceso });
    kbCfg.asus_spento = !acceso; kbCommit();
    kbSay(acceso ? "Servizio luci di ASUS riacceso." : "Servizio luci di ASUS spento: ora comanda solo quest'app.", true);
  } catch (e) { kbSay(String(e), false); }
  b.forEach((x) => (x.disabled = false));
  kbRefresh();
}

/** Crea (o aggiorna) il profilo con i colori salvati da Aura Creator. La prima volta parte da solo e in silenzio. */
async function kbImport(first) {
  const nome = "Colori ASUS";
  let tasti;
  try { tasti = await api.invoke("keyboard_import"); }
  catch (e) { if (!first) kbSay(String(e), false); return; }
  const old = kbCfg.profili.find((p) => p.nome === nome);
  if (first) kbCfg.profili = [];
  if (old) { old.tasti = tasti; old.effetto = null; } else kbCfg.profili.push({ nome, luminosita: 100, tasti, effetto: null });
  if (first) kbCfg.attivo = nome; else kbSwitch(nome);
  if (first) renderKb(); else kbCommit();
  kbSay(`Colori di ${Object.keys(tasti).length} tasti presi dall'ultimo effetto di Aura Creator.`, true);
}

function kbRename() {
  const p = kbProf(), box = $("kb-prof").parentElement;
  if (box.querySelector("input")) return;
  const inp = document.createElement("input");
  inp.type = "text"; inp.value = p.nome; inp.className = "fan-name"; inp.maxLength = 40; inp.title = "Invio per confermare, Esc per annullare";
  box.appendChild(inp); inp.focus(); inp.select();
  inp.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { inp.remove(); return; }
    if (e.key !== "Enter") return;
    const v = inp.value.trim();
    if (!v || kbCfg.profili.some((q) => q !== p && q.nome === v)) { lprofSay("Nome vuoto o già usato.", false); return; }
    const old = p.nome;
    p.nome = v; kbCfg.attivo = v; luciRename(old); inp.remove(); kbCommit(); lprofSay("Rinominato.", true);
  });
}

// ----- lettura dello stato (alla prima apertura della scheda e poi mentre e' visibile)
let kbTimer = null, kbReading = false;
async function kbRefresh() {
  clearTimeout(kbTimer);
  luciRefresh();
  if (kbReading || !$("sec-kb")) return;
  kbReading = true;
  const [st, cfg] = await Promise.all([
    api.invoke("keyboard_status").catch((e) => ({ tastiera: null, errore: String(e) })),
    kbCfg ? null : api.invoke("keyboard_get").catch(() => ({ gestita: false, attivo: "", schema: "", profili: [] })),
  ]);
  kbReading = false;
  const before = kbSchema();
  kbStat = st;
  if (cfg) {
    const first = !cfg.profili.length;
    kbLoaded(cfg);
    if (first) await kbImport(true);
  }
  else if (kbSchema() !== before) renderKb();
  renderKbStatus();
  kbCheckAutostart();
  if (activeTab === "profiles" && regTab === "kb") kbTimer = setTimeout(() => { if (activeTab === "profiles" && regTab === "kb") kbRefresh(); }, 5000);
}
async function kbCheckAutostart() {
  const on = await api.invoke("autostart_get").catch(() => true);
  const el = $("kb-auto"); if (el) el.hidden = on || !kbCfg?.gestita;
}
function renderKbStatus() {
  const s = $("kb-stat"); if (!s) return;
  const k = kbStat?.tastiera;
  s.textContent = k ? `${k.nome}${k.firmware ? ` · firmware ${k.firmware}` : ""}` : "";
  $("kb-conf").hidden = !kbStat?.conflitto || !kbCfg?.gestita;
  $("kb-asus-row").hidden = !kbCfg?.asus_spento;
  const note = $("kb-note");
  note.hidden = !!k && !kbStat.errore;
  note.textContent = k ? `La tastiera non accetta i colori: ${kbStat?.errore}`
    : `${kbStat?.errore ?? "Tastiera non trovata"}. Funziona con le ASUS TUF Gaming K7 e K3 collegate via USB.`;
  // Senza tastiera non si puo' iniziare, ma chi la gestisce gia' puo' continuare a preparare i colori.
  $("kb-on").disabled = !k && !kbCfg?.gestita;
}

// ----- disegno
function kbTextOn(hex) {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  return r * 0.3 + g * 0.59 + b * 0.11 > 140 ? "#111" : "#eee";
}
function renderKb() {
  const board = $("kb-board"); if (!board || !kbCfg) return;
  const p = kbProf();
  kbKeysNow = kbKeys(kbSchema());
  const pc = (v, tot) => `${(v / tot) * 100}%`;
  board.innerHTML = kbKeysNow.map((k) => `<button class="kb-key${k.iso ? " iso" : ""}" data-k="${k.code}" aria-label="${esc(k.label || "Spazio")}"
    style="left:${pc(k.x, KB_W)};top:${pc(k.y, KB_H)};width:${pc(k.w, KB_W)};height:${pc(k.h, KB_H)}"><span>${esc(k.label)}</span></button>`).join("");
  $("kb-on").checked = kbCfg.gestita;
  $("kb-body").classList.toggle("kb-off", !kbCfg.gestita);
  $("kb-body").inert = !kbCfg.gestita;
  $("kb-prof").innerHTML = kbCfg.profili.map((q) => `<option ${q === p ? "selected" : ""}>${esc(q.nome)}</option>`).join("");
  $("kb-schema").value = kbCfg.schema ?? "";
  $("kb-lum").value = p.luminosita;
  renderKbStatus();
  renderKbFx();
  paintKb();
}
/** Mostra solo le regolazioni che l'effetto scelto usa davvero. */
function renderKbFx() {
  const f = kbProf().effetto, tipo = f?.tipo ?? "", gradient = tipo === "onda" || tipo === "increspatura";
  const show = { velocita: !!f, casuale: !!f && tipo !== "ciclo", colore: !!f && tipo !== "ciclo" && !f.casuale, direzione: tipo === "onda" };
  $("kb-fx-row").querySelectorAll("[data-fx]").forEach((el) => (el.hidden = !show[el.dataset.fx]));
  $("kb-fx").value = tipo;
  $("kb-fx-rnd-l").textContent = gradient ? "Arcobaleno" : "Colori casuali";
  if (f) {
    $("kb-fx-rnd").checked = f.casuale;
    $("kb-fx-c1").value = f.colore;
    $("kb-fx-two").checked = !!f.colore2;
    if (f.colore2) $("kb-fx-c2").value = f.colore2;
    $("kb-fx-c2").disabled = !f.colore2;
    $("kb-fx-dir").value = f.direzione;
    $("kb-fx-vel").value = f.velocita;
  }
  // Con un effetto attivo lo schema dei tasti non serve: resta visibile ma fermo.
  for (const id of ["kb-groups", "kb-board", "kb-pick"]) { $(id).inert = !!f; $(id).classList.toggle("kb-off", !!f); }
}
/** Aggiorna colori e selezione senza ricreare i tasti. */
function paintKb() {
  const p = kbProf(); if (!p || !$("kb-board")) return;
  $("kb-board").querySelectorAll("[data-k]").forEach((el) => {
    const c = p.tasti[el.dataset.k];
    el.classList.toggle("unset", !c);
    el.firstElementChild.style.background = c ?? "";
    el.firstElementChild.style.color = c ? kbTextOn(c) : "";
    el.classList.toggle("sel", kbSel.has(+el.dataset.k));
    el.setAttribute("aria-pressed", kbSel.has(+el.dataset.k));
  });
  const n = kbSel.size;
  $("kb-count").textContent = n === 0 ? "Nessun tasto selezionato" : n === 1 ? "1 tasto selezionato" : `${n} tasti selezionati`;
  $("kb-swatches").querySelectorAll("button").forEach((b) => (b.disabled = !n));
  $("kb-color").disabled = !n;
  if (n) $("kb-color").value = p.tasti[[...kbSel][0]] ?? "#ffffff";
  $("kb-clear").disabled = ![...kbSel].some((c) => p.tasti[c]);
  $("kb-lum-v").textContent = `${p.luminosita}%`;
  $("kb-undo").disabled = !kbUndo.length;
}

// ----- selezione: clic, Ctrl/Maiusc + clic, trascinamento di un riquadro
function kbSelect(codes, add) {
  if (!add) kbSel.clear();
  const known = new Set(kbKeysNow.map((k) => k.code));
  for (const c of codes) if (known.has(c)) kbSel.add(c);
  paintKb();
}
function kbBoardEvents() {
  const board = $("kb-board");
  let start = null, box = null;
  const click = (el, multi) => {
    const c = +el.dataset.k;
    if (multi) { if (!kbSel.delete(c)) kbSel.add(c); paintKb(); } else kbSelect([c], false);
  };
  board.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    start = { x: e.clientX, y: e.clientY, key: e.target.closest("[data-k]"), multi: e.ctrlKey || e.shiftKey };
    board.setPointerCapture(e.pointerId);
  });
  board.addEventListener("pointermove", (e) => {
    if (!start) return;
    if (!box && Math.hypot(e.clientX - start.x, e.clientY - start.y) < 6) return;
    if (!box) { box = document.createElement("div"); box.className = "kb-box"; board.appendChild(box); }
    const r = board.getBoundingClientRect();
    Object.assign(box.style, { left: `${Math.min(e.clientX, start.x) - r.left}px`, top: `${Math.min(e.clientY, start.y) - r.top}px`,
      width: `${Math.abs(e.clientX - start.x)}px`, height: `${Math.abs(e.clientY - start.y)}px` });
  });
  board.addEventListener("pointerup", () => {
    if (!start) return;
    if (box) {
      const b = box.getBoundingClientRect();
      const hit = [...board.querySelectorAll("[data-k]")].filter((el) => {
        const r = el.getBoundingClientRect();
        return r.left < b.right && r.right > b.left && r.top < b.bottom && r.bottom > b.top;
      });
      kbSelect(hit.map((el) => +el.dataset.k), start.multi);
    } else if (start.key) click(start.key, start.multi);
    else if (!start.multi) kbSelect([], false);
    box?.remove(); start = box = null;
  });
  board.addEventListener("pointercancel", () => { box?.remove(); start = box = null; });
  // Invio o Spazio su un tasto dello schema (i clic del mouse sono gia' gestiti sopra).
  board.addEventListener("click", (e) => { const el = e.target.closest("[data-k]"); if (el && e.detail === 0) click(el, e.ctrlKey || e.shiftKey); });
}

// ----- modifiche
function kbSnapshot() {
  if (kbBatch) return;
  kbBatch = true;
  const p = kbProf();
  kbUndo.push({ luminosita: p.luminosita, tasti: { ...p.tasti } });
  if (kbUndo.length > 50) kbUndo.shift();
}
function kbPaint(color) {
  if (!kbSel.size) return;
  kbSnapshot();
  const p = kbProf();
  for (const c of kbSel) { if (color) p.tasti[c] = color; else delete p.tasti[c]; }
  paintKb();
  kbSave();
}
function kbCommit() { renderKb(); kbSave(); }
/** Un salvataggio alla volta, almeno 60 ms fra l'uno e l'altro: l'ultimo stato vince sempre. */
async function kbSave() {
  kbDirty = true;
  if (kbSaving) return;
  kbSaving = true;
  while (kbDirty) {
    const wait = 60 - (Date.now() - kbLastSave);
    if (wait > 0) await new Promise((r) => setTimeout(r, wait));
    kbDirty = false; kbLastSave = Date.now();
    try { await api.invoke("keyboard_save", { config: kbCfg }); }
    catch (e) { kbSay(`Colori non salvati: ${e}`, false); }
  }
  kbSaving = false;
  kbCheckAutostart();
}
