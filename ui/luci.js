// Regolazioni > Luci: mouse e scheda madre. Come per la tastiera ogni modifica va subito
// sui dispositivi e si salva da sola; le zone senza colore non vengono toccate.
const LUCI_ZONES = ["Logo", "Rotella", "Base"];
const LUCI_MOUSE_FX = { fisso: "Fisso", respiro: "Respiro", ciclo: "Ciclo di colori", onda: "Onda arcobaleno", reattivo: "Reattivo ai clic", cometa: "Cometa" };
const LUCI_BOARD_FX = { "": "Non gestire", fisso: "Fisso", respiro: "Respiro", lampeggio: "Lampeggio", ciclo: "Ciclo di colori", arcobaleno: "Arcobaleno", inseguimento: "Inseguimento", onda: "Onda arcobaleno", spento: "Spento" };
const LUCI_NO_COLOR = new Set(["", "spento", "ciclo", "arcobaleno", "onda"]);
// 0 = la decide la scheda madre; le altre le calcola l'app.
const LUCI_SPEEDS = ["Standard", "Molto lenta", "Lenta", "Media", "Veloce", "Molto veloce"];
let luciCfg = null, luciStat = null, luciSaving = false, luciDirty = false;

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
        Con la velocità "Standard" l'effetto lo esegue la scheda madre; con le altre lo calcola l'app, che deve restare aperta (va bene anche ridotta a icona).
        Quando l'app smette di gestire le luci, resta l'ultimo effetto fino al riavvio del PC.</p>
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
    if (id) (s.canali[id] ??= { effetto: "fisso", colore: "" }).colore = e.target.value;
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
    if (e.target.dataset.vel) { s.canali[e.target.dataset.vel].velocita = +e.target.value; return luciCommit(); }
    if (!id) return;
    if (!e.target.value) { delete s.canali[id]; if (id === "scheda" && !luciStat?.scheda?.rgb_separati) delete s.canali.rgb; }
    else s.canali[id] = { velocita: 0, colore: "#ffffff", ...s.canali[id], effetto: e.target.value };
    luciCommit();
  });
  if (luciCfg) renderLuci();
}

/** Legge configurazione e dispositivi collegati (chiamata mentre la scheda Luci e' aperta). */
async function luciRefresh() {
  luciCfg ??= await api.invoke("luci_get").catch(() => null);
  const before = JSON.stringify(luciStat);
  luciStat = await api.invoke("luci_status").catch((e) => ({ mouse_errore: String(e), scheda_errore: String(e) }));
  if (luciCfg && (before !== JSON.stringify(luciStat) || !$("mouse-body")?.childElementCount)) renderLuci();
}
function luciLoaded(cfg) { luciCfg = cfg; renderLuci(); }

function renderLuci() {
  if (!$("sec-mouse") || !luciCfg) return;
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
      ${LUCI_NO_COLOR.has(c?.effetto ?? "") ? "" : `<label>Colore <input type="color" data-color="${id}" value="${c.colore || "#ffffff"}"></label>`}
      ${["", "fisso", "spento"].includes(c?.effetto ?? "") ? "" : `<label>Velocità <select data-vel="${id}">${LUCI_SPEEDS.map((v, i) => `<option value="${i}" ${i === (c.velocita ?? 0) ? "selected" : ""}>${v}</option>`).join("")}</select></label>`}</div>`;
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
