// Regolazioni > Luci: mouse e scheda madre. Come per la tastiera ogni modifica va subito
// sui dispositivi e si salva da sola; le zone senza colore non vengono toccate.
const LUCI_ZONES = ["Logo", "Rotella", "Base"];
const LUCI_MOUSE_FX = { fisso: "Fisso", respiro: "Respiro", ciclo: "Ciclo di colori", onda: "Onda arcobaleno", reattivo: "Reattivo ai clic", cometa: "Cometa" };
const LUCI_BOARD_FX = { "": "Non gestire", fisso: "Fisso", respiro: "Respiro", lampeggio: "Lampeggio", ciclo: "Ciclo di colori", arcobaleno: "Arcobaleno", inseguimento: "Inseguimento", onda: "Onda", scorrimento: "Bande in movimento", rimbalzo: "Rimbalzo", riempimento: "Riempimento", stelle: "Cielo stellato", fuoco: "Fuoco", temperatura: "Temperatura della CPU", spento: "Spento" };
const LUCI_NO_COLOR = new Set(["", "spento", "ciclo", "arcobaleno", "onda"]);
// Senza colori scelti questi effetti usano i propri.
const LUCI_OWN = { ciclo: "Arcobaleno", arcobaleno: "Arcobaleno", onda: "Arcobaleno", fuoco: "Fiamme", temperatura: "Blu, verde, rosso" };
const LUCI_APP_ONLY = new Set(["scorrimento", "rimbalzo", "riempimento", "stelle", "fuoco", "temperatura"]);
const LUCI_MAX_COLORS = 8;
const LUCI_PALETTES = {
  Neon: ["#ff00c8", "#7a00ff", "#00c8ff"],
  Tramonto: ["#ff2a00", "#ff7a00", "#ff0060", "#7000a0"],
  Oceano: ["#0010ff", "#0080ff", "#00ffd0"],
  Foresta: ["#00ff20", "#60ff00", "#00a060"],
  Ghiaccio: ["#ffffff", "#60c0ff", "#0040ff"],
  Lava: ["#ff0000", "#ff5000", "#ffb000"],
  "Bianco e rosso": ["#ffffff", "#ff0000"],
};
/** Preset scelto dall'utente o tavolozza pronta con questi stessi colori. */
const luciPreset = (list) => luciCfg.preset?.find((p) => p.colori.join() === list.join());
const luciPalette = (list) => Object.keys(LUCI_PALETTES).find((k) => LUCI_PALETTES[k].join() === list.join());
/** Colori mostrati per un canale: quelli scelti, o l'unico. */
const luciColors = (c) => (c.colori?.length > 1 ? c.colori : [c.colore || "#ffffff"]);
// 0 = la decide la scheda madre; le altre le calcola l'app.
const RAM_FX = { fisso: "Fisso", respiro: "Respiro", lampeggio: "Lampeggio", ciclo: "Ciclo di colori", arcobaleno: "Arcobaleno", inseguimento: "Inseguimento", spento: "Spento" };
const LUCI_SPEEDS = ["Standard", "Molto lenta", "Lenta", "Media", "Veloce", "Molto veloce"];
let luciCfg = null, luciStat = null, luciSaving = false, luciDirty = false;
let ramStat = null, ramAsk = false, ramBusy = false, ramError = "";

const luciOptions = (fx, cur) => Object.entries(fx).map(([k, v]) => `<option value="${k}" ${k === cur ? "selected" : ""}>${v}</option>`).join("");

function luciSection() {
  return `<section class="card" id="sec-mouse"><div class="card-head"><h2>Mouse</h2><span class="kb-stat" id="mouse-stat"></span></div>
      <div class="unavail-note" id="mouse-note" hidden></div>
      <label class="chk"><input type="checkbox" id="mouse-on"> Gestisci le luci del mouse con quest'app</label>
      <div id="mouse-body"></div>
    </section>
    <section class="card" id="sec-board"><div class="card-head"><h2>Luci del PC</h2><span class="kb-stat" id="board-stat"></span></div>
      <div class="unavail-note" id="board-note" hidden></div>
      <label class="chk"><input type="checkbox" id="board-on"> Gestisci le luci della scheda madre con quest'app</label>
      <div id="board-body"></div>
      <div class="prof-msg" id="luci-msg"></div>
      <p class="help">Comprende le luci della scheda madre e quello che è collegato ai suoi connettori RGB (strisce, waterblock, ventole).
        Per capire cosa c'è su un connettore, dagli un colore e guarda cosa cambia. Poi clicca il nome del connettore per rinominarlo. I connettori su "Non gestire" non vengono toccati.
        Con <b>+</b> aggiungi fino a 8 colori: l'effetto usa quelli, e con "Fisso" ogni colore va a un gruppo di LED. "Lunghezza" dice dopo quanti LED il disegno si ripete: regolala guardando le ventole.
        <b>Salva preset</b> dà un nome ai colori scelti: restano nel menu Colori di tutte le luci, in ogni profilo.
        Con un colore solo e la velocità "Standard" l'effetto lo esegue la scheda madre; negli altri casi lo calcola l'app, che deve restare aperta (va bene anche ridotta a icona).
        Quando l'app smette di gestire le luci, resta l'ultimo effetto fino al riavvio del PC.</p>
    </section>
    <section class="card" id="sec-ram"><div class="card-head"><h2>RAM</h2><span class="kb-stat" id="ram-stat"></span></div>
      <label class="chk"><input type="checkbox" id="ram-on"> Gestisci le luci delle RAM con quest'app</label>
      <div class="unavail-note" id="ram-ask" hidden>
        <p><b>Prima di attivarle, leggi qui.</b> Le luci delle RAM usano lo stesso canale dei dati di configurazione dei moduli. Con altri programmi è capitato che quei dati si rovinassero
          e il PC non si avviasse più. Quest'app non scrive mai in quei dati, ne salva una copia e controlla che dopo l'attivazione siano identici, ma il rischio non è zero.</p>
        <p>Chiudi prima gli altri programmi che leggono o colorano le RAM (Armoury Crate, OpenRGB, CPU-Z...).</p>
        <div class="row-btns"><button class="primary" id="ram-yes">Ho capito, attiva</button><button id="ram-no">Annulla</button></div>
      </div>
      <div id="ram-body"></div>
      <div class="prof-msg" id="ram-msg"></div>
      <p class="help">Funziona con le RAM DDR4 con controller ENE (per esempio G.Skill Trident Z RGB) su schede madri AMD Ryzen. Tutti i moduli con le luci ricevono gli stessi colori.
        Gli effetti li eseguono i moduli. I colori non restano nella loro memoria: l'app li rimanda all'avvio e dopo una sospensione.
        Le copie dei dati dei moduli sono in <b>%ProgramData%\\MonitoringCraftTool\\copia-ram</b>.</p>
    </section>`;
}

function initLuci() {
  $("mouse-on").addEventListener("change", (e) => { luciCfg.mouse.gestito = e.target.checked; luciCommit(); });
  $("board-on").addEventListener("change", (e) => { luciCfg.scheda.gestita = e.target.checked; luciCommit(); });
  // Trascinando nel selettore del colore o su un cursore non si ridisegna: si perderebbe la presa.
  $("mouse-body").addEventListener("input", (e) => {
    const m = luciCfg.mouse, z = e.target.dataset.zone;
    if (z != null) { m.colori[z] = e.target.value; e.target.closest("label").classList.remove("unset"); }
    else if (e.target.id === "mouse-lum") m.luminosita = +e.target.value;
    else if (e.target.id === "mouse-vel") m.velocita = +e.target.value;
    else return;
    luciSave();
  });
  $("mouse-body").addEventListener("change", (e) => {
    if (e.target.id === "mouse-fx") { luciCfg.mouse.effetto = e.target.value; luciCommit(); }
  });
  $("board-body").addEventListener("input", (e) => {
    const s = luciCfg.scheda, id = e.target.dataset.color;
    if (id) {
      const c = (s.canali[id] ??= { effetto: "fisso", colore: "" }), i = +(e.target.dataset.i ?? 0);
      if (c.colori?.length > 1) c.colori[i] = e.target.value;
      if (i === 0) c.colore = e.target.value;
    } else if (e.target.dataset.len) s.canali[e.target.dataset.len].lunghezza = +e.target.value;
    else if (e.target.id === "board-lum") s.luminosita = +e.target.value;
    else return;
    luciSave();
  });
  $("board-body").addEventListener("change", (e) => {
    const s = luciCfg.scheda, named = e.target.dataset.name, id = e.target.dataset.fx;
    if (named) {
      const v = e.target.value.trim();
      s.nomi ??= {};
      if (v) s.nomi[named] = v; else delete s.nomi[named];
      return luciCommit();
    }
    if (e.target.dataset.inv) { s.canali[e.target.dataset.inv].inverso = e.target.checked; return luciSave(); }
    if (e.target.dataset.pal) {
      const c = s.canali[e.target.dataset.pal], v = e.target.value, list = luciColors(c);
      const p = v.startsWith("m:") ? luciCfg.preset[+v.slice(2)].colori : LUCI_PALETTES[v.slice(2)];
      // I colori scelti a mano e mai salvati non si perdono: diventano un preset.
      if (list.length > 1 && !luciPreset(list) && !luciPalette(list)) luciKeep(luciNewName(), list);
      if (p) { c.colori = p.length > 1 ? [...p] : []; c.colore = p[0]; } else c.colori = [];
      return luciCommit();
    }
    if (e.target.dataset.vel) { s.canali[e.target.dataset.vel].velocita = +e.target.value; return luciCommit(); }
    if (!id) return;
    if (!e.target.value) { delete s.canali[id]; if (id === "scheda" && !luciStat?.scheda?.rgb_separati) delete s.canali.rgb; }
    else s.canali[id] = { velocita: 0, colori: [], lunghezza: 0, inverso: false, colore: "#ffffff", ...s.canali[id], effetto: e.target.value };
    luciCommit();
  });
  $("board-body").addEventListener("click", (e) => {
    const { add, del, keep, drop } = e.target.dataset;
    if (keep) return luciAskName(e.target);
    if (drop) {
      const gone = luciPreset(luciColors(luciCfg.scheda.canali[drop]));
      luciCfg.preset = luciCfg.preset.filter((p) => p !== gone);
      return luciCommit();
    }
    const c = luciCfg.scheda.canali[add ?? del];
    if (!c) return;
    const list = [...luciColors(c)];
    if (add) list.push(LUCI_OWN[c.effetto] && !c.colori?.length ? "#0040ff" : "#ffffff"); else list.pop();
    c.colori = list.length > 1 ? list : [];
    c.colore = list[0];
    luciCommit();
  });
  $("ram-on").addEventListener("change", (e) => {
    ramError = "";
    ramAsk = e.target.checked;
    if (!ramAsk) { luciCfg.ram.gestita = false; luciSave(); }
    renderRam();
  });
  $("ram-no").addEventListener("click", () => { ramAsk = false; renderRam(); });
  $("ram-yes").addEventListener("click", ramActivate);
  $("ram-body").addEventListener("input", (e) => {
    const r = luciCfg.ram, i = e.target.dataset.led;
    if (e.target.id === "ram-color") {
      r.colori = r.colori.map(() => e.target.value);
      document.querySelectorAll("#ram-body [data-led]").forEach((x) => { x.value = e.target.value; });
    } else if (i) r.colori[i] = e.target.value;
    else if (e.target.id === "ram-lum") r.luminosita = +e.target.value;
    else return;
    luciSave();
  });
  $("ram-body").addEventListener("change", (e) => {
    if (e.target.id === "ram-fx") luciCfg.ram.effetto = e.target.value;
    else if (e.target.id === "ram-vel") luciCfg.ram.velocita = +e.target.value;
    else return;
    renderRam();
    luciSave();
  });
  if (luciCfg) renderLuci();
}

// ----- preset di colori
function luciNewName() {
  let n = 1; while (luciCfg.preset?.some((p) => p.nome === `Miei colori ${n}`)) n++;
  return `Miei colori ${n}`;
}
/** Salva un preset; con un nome gia' usato ne aggiorna i colori. */
function luciKeep(nome, colori) {
  const old = (luciCfg.preset ??= []).find((p) => p.nome === nome);
  if (old) old.colori = [...colori]; else luciCfg.preset.push({ nome, colori: [...colori] });
}
function luciAskName(button) {
  const id = button.dataset.keep, inp = document.createElement("input");
  inp.type = "text"; inp.className = "fan-name"; inp.maxLength = 40; inp.value = luciNewName();
  inp.title = "Invio per salvare, Esc per annullare. Con il nome di un preset che c'è già ne cambi i colori.";
  button.replaceWith(inp); inp.focus(); inp.select();
  inp.addEventListener("keydown", (e) => {
    if (e.key === "Escape") return renderLuci();
    const nome = inp.value.trim();
    if (e.key !== "Enter" || !nome) return;
    luciKeep(nome, luciColors(luciCfg.scheda.canali[id]));
    luciCommit();
  });
}

// ----- profili: il nome attivo sta con la tastiera, qui le altre luci. Che cosa e' gestito
// dall'app e i nomi dei connettori restano gli stessi in tutti i profili.
/** Copia le luci di adesso nel profilo. */
function luciStore(nome) {
  if (luciCfg && nome) (luciCfg.profili ??= {})[nome] = structuredClone({ mouse: luciCfg.mouse, scheda: luciCfg.scheda, ram: luciCfg.ram });
}
/** Un profilo creato prima che comprendesse queste luci tiene quelle di adesso. */
function luciSwitch(from, to) {
  if (!luciCfg || from === to) return;
  luciStore(from);
  const p = structuredClone(luciCfg.profili[to]);
  if (p) {
    luciCfg.mouse = { ...p.mouse, gestito: luciCfg.mouse.gestito };
    luciCfg.scheda = { ...p.scheda, gestita: luciCfg.scheda.gestita, nomi: luciCfg.scheda.nomi };
    luciCfg.ram = { ...p.ram, gestita: luciCfg.ram.gestita };
  }
  luciCommit();
}
function luciForget(nome) { if (luciCfg?.profili) { delete luciCfg.profili[nome]; luciSave(); } }
/** Le luci del profilo attivo le riscrive ogni salvataggio, con il nome nuovo. */
const luciRename = luciForget;

/** Prima attivazione: si salva solo se l'app ha controllato che i dati dei moduli non sono cambiati. */
async function ramActivate() {
  ramAsk = false; ramBusy = true; ramError = "";
  renderRam();
  try {
    await api.invoke("ram_activate", { config: { ...luciCfg.ram, gestita: true } });
    luciCfg.ram.gestita = true;
    luciSave();
  } catch (e) { ramError = String(e); }
  ramBusy = false;
  ramStat = await api.invoke("ram_status").catch(() => null);
  renderRam();
}

function renderRam() {
  if (!$("sec-ram") || !luciCfg?.ram) return;
  const r = luciCfg.ram, noColor = LUCI_NO_COLOR.has(r.effetto), bad = ramError || (r.gestita && ramStat?.ok === false ? ramStat.msg : "");
  $("ram-stat").textContent = r.gestita && ramStat?.ok ? ramStat.msg : "";
  $("ram-on").checked = r.gestita || ramAsk || ramBusy;
  $("ram-on").disabled = ramBusy;
  $("ram-ask").hidden = !ramAsk;
  $("ram-body").inert = !r.gestita;
  $("ram-body").classList.toggle("kb-off", !r.gestita);
  $("ram-msg").className = `prof-msg${bad ? " bad" : ""}`;
  $("ram-msg").textContent = ramBusy ? "Copio e controllo i dati dei moduli, qualche secondo..." : bad ? `Luci delle RAM non applicate: ${bad}` : "";
  $("ram-body").innerHTML = `<div class="kb-tools luci-row">
      <label>Effetto <select id="ram-fx">${luciOptions(RAM_FX, r.effetto)}</select></label>
      ${noColor ? "" : `<label>Colore <input type="color" id="ram-color" value="${r.colori[0]}"></label>`}
      ${!noColor ? `<label>Per LED ${r.colori.map((c, i) => `<input type="color" data-led="${i}" value="${c}" title="LED ${i + 1}">`).join("")}</label>` : ""}
      ${["fisso", "spento"].includes(r.effetto) ? "" : `<label>Velocità <select id="ram-vel">${LUCI_SPEEDS.slice(1).map((v, i) => `<option value="${i + 1}" ${i + 1 === r.velocita ? "selected" : ""}>${v}</option>`).join("")}</select></label>`}
      ${noColor ? "" : `<label>Luminosità <input type="range" id="ram-lum" min="0" max="100" step="5" value="${r.luminosita}"></label>`}
    </div>`;
}

/** Legge configurazione e dispositivi collegati (chiamata mentre la scheda Luci e' aperta). */
async function luciRefresh() {
  lightsRefresh();
  luciCfg ??= await api.invoke("luci_get").catch(() => null);
  const before = JSON.stringify(luciStat);
  luciStat = await api.invoke("luci_status").catch((e) => ({ mouse_errore: String(e), scheda_errore: String(e) }));
  const ram = JSON.stringify(ramStat);
  ramStat = await api.invoke("ram_status").catch(() => null);
  if (ram !== JSON.stringify(ramStat)) renderRam();
  if (luciCfg && (before !== JSON.stringify(luciStat) || !$("mouse-body")?.childElementCount)) renderLuci();
}
function luciLoaded(cfg) { luciCfg = cfg; renderLuci(); }

function renderLuci() {
  if (!$("sec-mouse") || !luciCfg) return;
  renderRam();
  const m = luciCfg.mouse, s = luciCfg.scheda, mouse = luciStat?.mouse, board = luciStat?.scheda;
  const head = (id, dev, on, err, text, none) => {
    $(`${id}-stat`).textContent = text;
    $(`${id}-note`).hidden = !luciStat || (!!dev && !err);
    $(`${id}-note`).textContent = err ?? none;
    $(`${id}-on`).checked = on;
    $(`${id}-on`).disabled = !dev && !on;
    $(`${id}-body`).inert = !on;
    $(`${id}-body`).classList.toggle("kb-off", !on);
  };
  head("mouse", mouse, m.gestito, luciStat?.mouse_errore, mouse?.nome ?? "", "Mouse non trovato. Funziona con l'ASUS ROG Pugio collegato via USB.");
  head("board", board, s.gestita, luciStat?.scheda_errore, board?.firmware ? `controller ${board.firmware}` : "", "Controller luci non trovato. Funziona con le schede madri ASUS con controller AURA USB (in genere dalla serie X570 in poi).");

  const noColor = m.effetto === "ciclo" || m.effetto === "onda";
  $("mouse-body").innerHTML = `<div class="kb-tools luci-row">
      <label>Effetto <select id="mouse-fx">${luciOptions(LUCI_MOUSE_FX, m.effetto)}</select></label>
      ${noColor ? "" : LUCI_ZONES.slice(0, m.effetto === "cometa" ? 1 : 3).map((z, i) => `<label class="${m.colori[i] ? "" : "unset"}">${m.effetto === "cometa" ? "Colore" : z} <input type="color" data-zone="${i}" value="${m.colori[i] || "#ffffff"}"></label>`).join("")}
      <label>Luminosità <input type="range" id="mouse-lum" min="0" max="100" step="25" value="${m.luminosita}"></label>
      ${m.effetto === "onda" ? `<label>Velocità <input type="range" id="mouse-vel" min="0" max="100" step="10" value="${m.velocita}"></label>` : ""}
    </div>`;

  const row = (id, name, sub, none) => {
    const c = s.canali[id];
    return `<div class="kb-tools luci-row"><span class="luci-name">${id === "scheda" || id === "chipset" ? name : `<input type="text" data-name="${id}" maxlength="40" value="${esc(s.nomi?.[id] ?? "")}" placeholder="${name}" title="Clicca per dare un nome">`}<small>${s.nomi?.[id] ? name : sub}</small></span>
      <label>Effetto <select data-fx="${id}">${luciOptions(none ? { ...LUCI_BOARD_FX, "": none } : LUCI_BOARD_FX, c?.effetto ?? "")}</select></label>
      ${palette(id, c)}
      ${["", "fisso", "spento", "temperatura"].includes(c?.effetto ?? "") ? "" : `<label>Velocità <select data-vel="${id}">${LUCI_SPEEDS.map((v, i) => i === 0 && (LUCI_APP_ONLY.has(c.effetto) || c.colori?.length > 1) ? "" : `<option value="${i}" ${i === speed(c) ? "selected" : ""}>${v}</option>`).join("")}</select></label>`}
      ${pattern(id, c)}</div>`;
  };
  // Un effetto calcolato dall'app senza velocita' scelta va a quella media.
  const speed = (c) => c.velocita || (LUCI_APP_ONLY.has(c.effetto) || c.colori?.length > 1 ? 3 : 0);
  const palette = (id, c) => {
    if (!c || !c.effetto || c.effetto === "spento") return "";
    const list = luciColors(c), many = c.colori?.length > 1, own = LUCI_OWN[c.effetto], mine = luciPreset(list), name = mine ? null : luciPalette(list), loose = many && !mine && !name;
    return `<label>Colori <select data-pal="${id}">
        <option value="">${own ?? "Uno"}</option>${loose ? `<option value="p:" selected>Non salvati (${list.length})</option>` : ""}
        ${luciCfg.preset?.length ? `<optgroup label="I miei preset">${luciCfg.preset.map((p, i) => `<option value="m:${i}" ${many && p === mine ? "selected" : ""}>${esc(p.nome)}</option>`).join("")}</optgroup>` : ""}
        <optgroup label="Pronti">${Object.keys(LUCI_PALETTES).map((k) => `<option value="p:${k}" ${many && k === name ? "selected" : ""}>${k}</option>`).join("")}</optgroup></select></label>
      <span class="luci-colors">${own && !many ? "" : list.map((h, i) => `<input type="color" data-color="${id}" data-i="${i}" value="${h}" title="Colore ${i + 1}">`).join("")}
        ${list.length < LUCI_MAX_COLORS ? `<button data-add="${id}" title="Aggiungi un colore">+</button>` : ""}${many ? `<button data-del="${id}" title="Togli l'ultimo colore">−</button>` : ""}
        ${loose ? `<button class="wide" data-keep="${id}">Salva preset</button>` : ""}${many && mine ? `<button class="wide" data-drop="${id}" title="I colori di questa luce restano">Elimina preset</button>` : ""}</span>`;
  };
  // Lunghezza e verso contano solo dove il disegno si vede lungo la fila di LED.
  const pattern = (id, c) => {
    if (!c || ["", "spento", "respiro", "lampeggio", "ciclo", "stelle", "fuoco", "temperatura"].includes(c.effetto) || (c.effetto === "fisso" && !(c.colori?.length > 1))) return "";
    return `${id.startsWith("argb") ? `<label title="LED dopo cui il disegno si ripete">Lunghezza <input type="range" data-len="${id}" min="4" max="60" step="1" value="${c.lunghezza || 16}"></label>` : ""}
      <label><input type="checkbox" data-inv="${id}" ${c.inverso ? "checked" : ""}> Al contrario</label>`;
  };
  const fixed = s.canali.scheda;
  $("board-body").innerHTML = !board ? "" : [
    board.fissi ? row("scheda", "Scheda madre", `${board.fissi - board.rgb - (board.chipset ?? 0)} luci integrate`) : "",
    board.chipset ? row("chipset", "Chipset", `${board.chipset} luci integrate`, "Come la scheda madre") : "",
    board.rgb_separati ? row("rgb", "Connettori RGB a 12 V", "strisce non indirizzabili")
      : board.rgb && fixed && !LUCI_NO_COLOR.has(fixed.effetto)
      ? `<div class="kb-tools luci-row"><span class="luci-name">Connettori RGB a 12 V<small>stesso effetto della scheda madre</small></span>
          <label>Colore <input type="color" data-color="rgb" value="${s.canali.rgb?.colore || fixed.colore || "#ffffff"}"></label></div>` : "",
    ...Array.from({ length: board.argb }, (_, i) => row(`argb${i + 1}`, `Connettore ARGB ${i + 1}`, "strisce, waterblock o ventole")),
    `<div class="kb-tools luci-row"><label>Luminosità dei colori <input type="range" id="board-lum" min="0" max="100" step="5" value="${s.luminosita}"></label></div>`,
  ].join("");
}

function luciCommit() { renderLuci(); luciSave(); }
/** Un salvataggio alla volta: l'ultimo stato vince sempre. */
async function luciSave() {
  luciStore(kbCfg?.attivo);
  luciDirty = true;
  if (luciSaving) return;
  luciSaving = true;
  while (luciDirty) {
    luciDirty = false;
    try { await api.invoke("luci_save", { config: luciCfg }); $("luci-msg").textContent = ""; }
    catch (e) { const m = $("luci-msg"); if (m) { m.className = "prof-msg bad"; m.textContent = `Luci non salvate: ${e}`; } }
    await new Promise((r) => setTimeout(r, 120));
  }
  luciSaving = false;
}

// ------------------------------------------------------------------ tutte le luci con un pulsante
// Nella dashboard e' un riquadro come gli altri, con un nome riservato al posto del sensore.
const LIGHTS_PIN = "@luci";
const POWER_SVG = `<svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M8 1.8v5.4M4.6 3.9a5.4 5.4 0 1 0 6.8 0"/></svg>`;
let lights = null, lightsSaving = false, lightsDirty = false, lightsError = "";

const lightsPinned = () => pins.some((p) => p.id === LIGHTS_PIN);

/** Luminosità ed esclusione: nel riquadro grande e in Regolazioni. */
const lightsControls = () => `<label class="lights-dim"><span>Luminosità</span><input type="range" class="lights-lum" min="5" max="100" step="5"><b class="lights-lum-v"></b></label>
    <label class="chk" title="Tastiera e mouse restano come sono: non si spengono e non cambiano luminosità"><input type="checkbox" class="lights-escl"> Escludi tastiera e mouse</label>`;

function lightsTile(p, i) {
  return controlTile(p, i, "lights", "Luci del PC", `<span class="lights-state"></span>`, "Riquadro grande, con luminosità ed esclusione di tastiera e mouse",
    `<button class="lights-btn"></button>${p.chart ? lightsControls() : ""}`, true);
}

function lightsShow() {
  const off = !!lights?.spente, none = lights && !lights.gestite, all = (sel, fn) => document.querySelectorAll(sel).forEach(fn);
  all(".lights-btn", (b) => {
    b.innerHTML = `${POWER_SVG}<span>${off ? "Riaccendi" : "Spegni tutto"}</span>`;
    b.disabled = !lights || (none && !off);
    b.classList.toggle("off", off);
  });
  const on = lights?.luminosita < 100 ? `Accese al ${lights.luminosita}%` : "Accese";
  all(".lights-state", (el) => {
    el.textContent = lightsError || (none ? (lights.escludi ? "Nessun'altra luce da comandare" : "Attivale in Regolazioni > Luci") : off ? "Spente" : lights ? on : "");
    el.title = el.textContent;
  });
  all(".lights-lum", (el) => { el.disabled = !lights; el.value = lights?.luminosita ?? 100; });
  all(".lights-lum-v", (el) => { el.textContent = lights ? `${lights.luminosita}%` : ""; });
  all(".lights-escl", (el) => { el.disabled = !lights; el.checked = !!lights?.escludi; });
  const note = $("lights-note"), pin = $("lights-pin");
  if (note) note.hidden = !off;
  if (pin) { pin.textContent = lightsPinned() ? "★" : "☆"; pin.classList.toggle("on", lightsPinned()); }
}

// Mentre si salva vale quello che ha scelto l'utente: lo stato che arriva puo' essere gia' superato.
function lightsLoaded(state) { if (!lightsSaving) { lights = state; lightsShow(); } }

async function lightsRefresh() {
  lightsShow();
  const state = await api.invoke("luci_master_get").catch(() => null);
  if (state) lightsLoaded(state);
}

/** Cambia il comando unico. Trascinando il cursore si manda solo l'ultimo valore. */
async function lightsSet(change) {
  if (!lights) return;
  lights = { ...lights, ...change }; lightsError = ""; lightsDirty = true;
  lightsShow();
  if (lightsSaving) return;
  lightsSaving = true;
  let state = null;
  while (lightsDirty) {
    lightsDirty = false;
    const { spente, luminosita, escludi } = lights;
    try { state = await api.invoke("luci_master_set", { stato: { spente, luminosita, escludi } }); lightsError = ""; }
    catch (e) { state = null; lightsError = String(e); }
  }
  lightsSaving = false;
  if (state) lightsLoaded(state); else lightsRefresh();
}
const lightsToggle = () => lightsSet({ spente: !lights?.spente });
document.addEventListener("input", (e) => {
  if (e.target.matches?.(".lights-lum")) lightsSet({ luminosita: +e.target.value });
  if (e.target.matches?.(".lights-escl")) lightsSet({ escludi: e.target.checked });
});
