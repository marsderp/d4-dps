// D4 DPS main window. Plain JS, no build step; talks to the Rust side via
// window.__TAURI__ (withGlobalTauri).
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const el = (tag, attrs = {}, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) e.setAttribute(k, v === true ? "" : v);
  }
  for (const c of kids.flat()) if (c != null) e.append(c.nodeType ? c : String(c));
  return e;
};
const SVG = "http://www.w3.org/2000/svg";
const svg = (tag, attrs = {}) => {
  const e = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  return e;
};

// ---------- formatting ----------
const SUF = ["", "K", "M", "B", "T", "Q", "Qi", "Sx", "Sp"];
function fmt(x, d = 2) {
  if (!isFinite(x) || x <= 0) return "0";
  if (x >= 1e27) return x.toExponential(2).replace("+", "");
  let i = 0;
  while (x >= 1000 && i < SUF.length - 1) { x /= 1000; i++; }
  return (i === 0 ? Math.round(x).toString() : x.toFixed(d)) + SUF[i];
}
const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
const when = (ms) => new Date(ms).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const CLASS = { 1: "", 2: "crit", 3: "vuln", 4: "white" };

// Nice axis ticks for 0..max.
function ticks(max, n = 3) {
  if (!(max > 0)) return [0];
  const raw = max / n, p = Math.pow(10, Math.floor(Math.log10(raw)));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw);
  const out = [];
  for (let v = 0; v <= max + step * 0.01; v += step) out.push(v);
  if (out[out.length - 1] < max) out.push(out[out.length - 1] + step);
  return out;
}

// Line chart. series: [{points:[[x,y]], color}], fmtY for labels.
function chart(node, W, H, series, { fmtY = fmt, fmtX = clock, xMax, yMax, refLine } = {}) {
  node.replaceChildren();
  const L = 48, R = 10, Tp = 10, B = 26;
  const xm = xMax ?? Math.max(1, ...series.flatMap((s) => s.points.map((p) => p[0])));
  const ymRaw = yMax ?? Math.max(0, ...series.flatMap((s) => s.points.map((p) => p[1])));
  const yt = ticks(ymRaw || 1);
  const ym = yt[yt.length - 1] || 1;
  const X = (x) => L + (x / xm) * (W - L - R);
  const Y = (y) => H - B - (y / ym) * (H - B - Tp);
  for (const v of yt) {
    node.append(svg("line", { x1: L, x2: W - R, y1: Y(v), y2: Y(v), stroke: "#2A2D35" }));
    const t = svg("text", { x: L - 6, y: Y(v) + 4, fill: "#A3A7B0", "font-size": 11, "text-anchor": "end" });
    t.textContent = fmtY(v);
    node.append(t);
  }
  for (let i = 0; i <= 4; i++) {
    const x = (xm * i) / 4;
    const t = svg("text", { x: X(x), y: H - 8, fill: "#A3A7B0", "font-size": 11, "text-anchor": i === 0 ? "start" : i === 4 ? "end" : "middle" });
    t.textContent = fmtX(x);
    node.append(t);
  }
  if (refLine != null) node.append(svg("line", { x1: L, x2: W - R, y1: Y(refLine), y2: Y(refLine), stroke: "#A3A7B0", "stroke-dasharray": "4 4" }));
  for (const s of series) {
    if (!s.points.length) continue;
    const d = s.points.map((p, i) => `${i ? "L" : "M"}${X(p[0]).toFixed(1)},${Y(Math.min(p[1], ym)).toFixed(1)}`).join(" ");
    node.append(svg("path", { d, fill: "none", stroke: s.color, "stroke-width": 2, "vector-effect": "non-scaling-stroke" }));
  }
}

// ---------- navigation ----------
let view = "live";
function show(v) {
  view = v;
  document.querySelectorAll("nav button").forEach((b) => {
    if (b.dataset.view === v) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  });
  document.querySelectorAll(".view").forEach((s) => s.classList.toggle("active", s.id === "view-" + v));
  if (v === "sessions") loadSessions();
  if (v === "compare") loadCompare();
  if (v === "records") loadRecords();
  if (v === "settings") renderSettings();
}
document.querySelectorAll("nav button").forEach((b) => b.addEventListener("click", () => show(b.dataset.view)));
$("hide").addEventListener("click", () => T.window.getCurrentWindow().hide());

// ---------- live ----------
let settings = null, defaults = null, lastSaved = null;
function renderLive(l) {
  $("dps").textContent = fmt(l.rollingDps);
  $("avg").textContent = fmt(l.fightAvgDps);
  $("total").textContent = l.fightTotal || fmt(l.fightTotalF);
  $("secs").textContent = `${l.fightSecs.toFixed(1)} s`;
  $("hits").textContent = l.fightHits;
  $("rate").textContent = `${l.fightSecs > 0 ? (l.fightHits / l.fightSecs).toFixed(1) : 0} per s`;
  $("biggest").textContent = fmt(l.biggestHit);
  $("record").textContent = l.recordHit > 0 ? `Record: ${fmt(l.recordHit)}` : "Record: none";
  $("peak").textContent = fmt(l.peakDps);
  $("cap-dot").className = "dot " + (l.capturing ? "on" : "off");
  $("cap-text").textContent = l.capturing ? "Capturing" : (l.status || "Not capturing");
  const a = $("activity");
  a.hidden = !l.activity;
  a.textContent = l.activity || "";
  a.className = "chip act";
  $("diag").textContent = `${l.source} · ${l.width}×${l.height} · ${l.frameMs.toFixed(1)} ms per frame${l.status && l.capturing ? " · " + l.status : ""}`;
  const r = $("recent");
  r.replaceChildren(...(l.recent.length ? l.recent.slice(0, 9).map((h) =>
    el("div", { class: "row" },
      el("span", { class: `num c${h.class}`, style: "font-size:15px;font-weight:600" }, h.text),
      el("span", { class: "muted", style: "font-size:12px" }, `${CLASS[h.class] ? CLASS[h.class] + " · " : ""}${h.agoS.toFixed(1)}s ago`)))
    : [el("div", { class: "muted", style: "padding:8px 0" }, "No hits yet")]));
  chart($("spark"), 570, 190, [{ points: l.spark.map((y, i) => [i, y]), color: "#F2A33A" }],
    { xMax: 59, fmtX: (x) => (x >= 59 ? "now" : `-${Math.round(59 - x)}s`) });
  if (l.notice) flash(l.notice);
  if (l.lastSavedId && l.lastSavedId !== lastSaved) {
    if (lastSaved !== null) flash("Fight saved");
    lastSaved = l.lastSavedId;
    if (view === "sessions") loadSessions();
  }
}
let flashTimer;
function flash(msg) {
  $("notice").textContent = msg;
  clearTimeout(flashTimer);
  flashTimer = setTimeout(() => ($("notice").textContent = ""), 6000);
}
$("end").addEventListener("click", () => invoke("end_fight"));
$("reset").addEventListener("click", () => invoke("reset_fight"));
T.event.listen("live", (e) => renderLive(e.payload));
invoke("get_live").then(renderLive);

// ---------- sessions ----------
let sessions = [], selected = null, detailMetric = "dps";
async function loadSessions() {
  const [rows] = await invoke("list_sessions", { limit: 500 });
  sessions = rows;
  const list = $("session-list");
  if (!rows.length) {
    list.replaceChildren(el("div", { class: "empty" }, "No sessions yet"));
    $("session-detail").replaceChildren(el("div", { class: "panel empty" }, "No sessions yet. Fights are saved when they end."));
    return;
  }
  if (!rows.some((r) => r.id === selected)) selected = rows[0].id;
  list.replaceChildren(...rows.map((r) => el("div", {
      class: "item" + (r.id === selected ? " sel" : ""), role: "option", tabindex: 0, "aria-selected": r.id === selected,
      onclick: () => { selected = r.id; loadSessions(); },
      onkeydown: (e) => { if (e.key === "Enter") { selected = r.id; loadSessions(); } },
    },
    el("span", { class: "t" }, r.label || "Other"), el("span", { class: "num", style: "font-weight:600" }, fmt(r.avgDps) + " DPS"),
    el("span", { class: "d" }, `${when(r.startedAtMs)} · ${clock(r.durationS)}${flags(r) ? " · " + flags(r) : ""}`), el("span", { class: "d num" }, r.total))));
  loadDetail(selected);
}
async function loadDetail(id) {
  const d = await invoke("get_session", { id });
  const box = $("session-detail");
  if (!d) return box.replaceChildren(el("div", { class: "panel empty" }, "Session not found"));
  const s = d.session;
  const name = el("input", { value: s.label || "Other", "aria-label": "Session name", maxlength: 60 });
  const save = () => invoke("rename_session", { id, label: name.value }).then(() => { const r = sessions.find((x) => x.id === id); if (r) r.label = name.value; });
  name.addEventListener("change", save);
  name.addEventListener("keydown", (e) => e.key === "Enter" && name.blur());
  let armed = false;
  const del = el("button", { class: "btn small danger" }, "Delete");
  del.addEventListener("click", async () => {
    if (!armed) { armed = true; del.textContent = "Click again to delete"; setTimeout(() => { armed = false; del.textContent = "Delete"; }, 3000); return; }
    await invoke("delete_session", { id }); selected = null; loadSessions();
  });
  const cmp = el("button", { class: "btn small", onclick: () => { cmpA = id; show("compare"); } }, "Compare…");
  const seg = el("div", { class: "seg", role: "group", "aria-label": "Chart" },
    ...[["dps", "DPS over time"], ["cumulative", "Total damage"]].map(([k, t]) =>
      el("button", { "aria-pressed": detailMetric === k, onclick: () => { detailMetric = k; loadDetail(id); } }, t)));
  const chartSvg = svg("svg", { width: "100%", height: 240, viewBox: "0 0 640 240", preserveAspectRatio: "none", role: "img", "aria-label": "Session chart" });
  chart(chartSvg, 640, 240, [{ points: d.timeline.map((p) => [p.tS, p[detailMetric]]), color: "#F2A33A" }]);
  box.replaceChildren(
    el("div", { class: "titlerow" }, name, cmp, del),
    el("div", { class: "muted", style: "font-size:12px;margin-top:-10px;padding-left:6px" }, `${when(s.startedAtMs)} · ${clock(s.durationS)}`),
    ...[notes(s)].filter(Boolean),
    el("div", { class: "grid4" },
      stat("Total damage", s.total, `${s.hits} hits`),
      stat("Average DPS", fmt(s.avgDps), clock(s.durationS)),
      stat("Peak DPS", fmt(s.peakDps), "rolling window"),
      stat("Biggest hit", s.biggestHit, "")),
    el("div", { class: "panel" }, el("div", { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:8px" }, el("h2", { style: "margin:0" }, "Timeline"), seg), chartSvg));
}
// Informational flags; nothing is removed from totals.
const flags = (s) => [s.outlier && "outlier hit", s.overflowHits > 0 && "overflow seen"].filter(Boolean).join(" · ");
function notes(s) {
  const out = [];
  if (s.outlier) out.push(`The biggest hit (${s.biggestHit}) is more than 100× the typical hit. It is counted; keep it in mind when comparing.`);
  if (s.overflowHits > 0) out.push(`The game showed ${s.overflowHits} overflowed number${s.overflowHits > 1 ? "s" : ""} (like -9,223,372,036,854,775,808). Not counted.`);
  return out.length ? el("div", { class: "panel", style: "border-color:var(--accent);font-size:13px" }, ...out.map((t) => el("div", {}, t))) : null;
}
const stat = (k, v, s) => el("div", { class: "stat" }, el("div", { class: "k" }, k), el("div", { class: "v" }, v), el("div", { class: "s" }, s));

// ---------- compare ----------
let cmpA = null, cmpB = null, cmpMetric = "dps", cmpMode = "abs";
async function loadCompare() {
  const [rows] = await invoke("list_sessions", { limit: 500 });
  sessions = rows;
  const opts = (sel) => rows.map((r) => el("option", { value: r.id, selected: r.id === sel }, `${r.label || "Other"} · ${when(r.startedAtMs)} · ${fmt(r.avgDps)} DPS`));
  if (rows.length < 2) {
    $("cmp-a").replaceChildren(...opts(null)); $("cmp-b").replaceChildren(...opts(null));
    $("cmp-chart").replaceChildren(); $("cmp-table").replaceChildren(el("tr", {}, el("td", { class: "muted" }, "Save at least two sessions to compare them.")));
    return;
  }
  if (!rows.some((r) => r.id === cmpA)) cmpA = rows[1].id;
  if (!rows.some((r) => r.id === cmpB) || cmpB === cmpA) cmpB = rows.find((r) => r.id !== cmpA).id;
  $("cmp-a").replaceChildren(...opts(cmpA));
  $("cmp-b").replaceChildren(...opts(cmpB));
  const [a, b] = await Promise.all([invoke("get_session", { id: cmpA }), invoke("get_session", { id: cmpB })]);
  if (!a || !b) return;
  const pa = a.timeline.map((p) => [p.tS, p[cmpMetric]]);
  const pb = b.timeline.map((p) => [p.tS, p[cmpMetric]]);
  const what = cmpMetric === "dps" ? "Rolling DPS" : "Total damage";
  if (cmpMode === "abs") {
    $("cmp-title").textContent = `${what} · aligned at first hit`;
    chart($("cmp-chart"), 960, 280, [{ points: pa, color: "#F2A33A" }, { points: pb, color: "#5AA9E6" }]);
  } else {
    // B / A at each second both sessions cover.
    const ma = new Map(pa);
    const rel = pb.filter(([t]) => ma.get(t) > 0).map(([t, y]) => [t, (y / ma.get(t)) * 100]);
    $("cmp-title").textContent = `${what} · B as % of A (dashed line = 100%)`;
    chart($("cmp-chart"), 960, 280, [{ points: rel, color: "#5AA9E6" }],
      { fmtY: (v) => `${Math.round(v)}%`, yMax: Math.max(110, ...rel.map((p) => p[1])), refLine: 100 });
  }
  const A = a.session, B = b.session;
  const row = (k, va, vb, f) => {
    const d = va > 0 ? ((vb - va) / va) * 100 : 0;
    return el("tr", {}, el("td", {}, k), el("td", { class: "num" }, f(va)), el("td", { class: "num" }, f(vb)),
      el("td", { class: "num " + (d > 0.05 ? "up" : d < -0.05 ? "down" : "") }, va > 0 ? `${d > 0 ? "+" : ""}${d.toFixed(1)}%` : "–"));
  };
  $("cmp-table").replaceChildren(
    el("tr", {}, el("th", {}, ""), el("th", {}, el("span", { class: "sw", style: "background:var(--accent)" }), "A"), el("th", {}, el("span", { class: "sw", style: "background:var(--blue)" }), "B"), el("th", {}, "B vs A")),
    row("Average DPS", A.avgDps, B.avgDps, fmt),
    row("Peak DPS", A.peakDps, B.peakDps, fmt),
    row("Total damage", A.totalF, B.totalF, fmt),
    row("Biggest hit", A.biggestHitF, B.biggestHitF, fmt),
    row("Hits", A.hits, B.hits, (x) => String(x)),
    row("Duration", A.durationS, B.durationS, clock),
    ...(flags(A) || flags(B) ? [el("tr", {}, el("td", {}, "Notes"), el("td", { class: "muted" }, flags(A) || "–"), el("td", { class: "muted" }, flags(B) || "–"), el("td", {}, ""))] : []));
}
$("cmp-a").addEventListener("change", (e) => { cmpA = Number(e.target.value); loadCompare(); });
$("cmp-b").addEventListener("change", (e) => { cmpB = Number(e.target.value); loadCompare(); });
document.querySelectorAll("[data-metric]").forEach((b) => b.addEventListener("click", () => {
  cmpMetric = b.dataset.metric;
  document.querySelectorAll("[data-metric]").forEach((x) => x.setAttribute("aria-pressed", x === b));
  loadCompare();
}));
document.querySelectorAll("[data-mode]").forEach((b) => b.addEventListener("click", () => {
  cmpMode = b.dataset.mode;
  document.querySelectorAll("[data-mode]").forEach((x) => x.setAttribute("aria-pressed", x === b));
  loadCompare();
}));

// ---------- records ----------
async function loadRecords() {
  const r = await invoke("get_records");
  const card = (k, row, val) => row
    ? el("div", { class: "stat", style: "cursor:pointer", onclick: () => { selected = row.id; show("sessions"); } }, el("div", { class: "k" }, k), el("div", { class: "v" }, val(row)), el("div", { class: "s" }, `${row.label || "Other"} · ${when(row.startedAtMs)}`))
    : stat(k, "–", "no sessions yet");
  $("rec-cards").replaceChildren(
    card("Highest hit", r.highestHit, (s) => s.biggestHit),
    card("Peak DPS", r.peakDps, (s) => fmt(s.peakDps)),
    card("Best average DPS", r.bestAvgDps, (s) => fmt(s.avgDps)),
    card("Most damage", r.mostDamage, (s) => s.total));
  $("rec-top").replaceChildren(el("tr", {}, el("th", {}, "#"), el("th", {}, "Hit"), el("th", {}, "Session"), el("th", {}, "When")),
    ...r.topHits.map((h, i) => el("tr", {}, el("td", {}, i + 1), el("td", { class: "num" }, h.value), el("td", {}, h.label || "Other"), el("td", { class: "muted" }, when(h.startedAtMs)))));
  $("rec-life").replaceChildren(
    ...[["Sessions", r.sessions], ["Time in combat", clock(r.combatS)], ["Total damage", r.totalDamage], ["Hits", r.hits]]
      .map(([k, v]) => el("tr", {}, el("td", {}, k), el("td", { class: "num" }, v))));
}

// ---------- settings ----------
// [key, label, help, kind, extra]
const SETTINGS = [
  ["Capture", [
    ["monitor", "Monitor", "Index of the screen Diablo IV runs on (0 = primary).", "int", { min: 0, max: 8 }],
    ["uiScale", "Game UI scale", "Match Diablo IV's UI scale setting. Number size is measured from screen height, so any resolution or aspect ratio works.", "pct", { min: 50, max: 200 }],
    ["fullNumbers", "Game shows full damage numbers", "Turn on if Diablo IV shows numbers like 104,676,656 instead of 104.6M. Totals are then exact.", "bool"],
    ["countWhite", "Count white numbers", "White numbers may not be your damage. Off by default.", "bool"],
  ]],
  ["Sessions", [
    ["sessionIdleS", "End fight after", "Seconds without hits before a fight ends. Pit, Tower and Echoing Hatred runs stay one session until you leave.", "sec", { min: 2, max: 120 }],
    ["rollingWindowS", "Rolling DPS window", "Seconds of damage averaged for the live DPS number.", "sec", { min: 1, max: 30 }],
    ["minSessionS", "Shortest saved fight", "Fights shorter than this are not saved.", "sec", { min: 0, max: 60 }],
  ]],
  ["Overlay", [
    ["overlayEnabled", "Show in-game overlay", "Shown only while Diablo IV is focused. Needs borderless windowed mode.", "bool"],
    ["overlayPosition", "Position", "Top left keeps it clear of the minimap.", "select", { options: [["top-left", "Top left"], ["top-center", "Top center"], ["top-right", "Top right"], ["bottom-left", "Bottom left"], ["bottom-right", "Bottom right"]] }],
    ["overlayHideIdle", "Hide when not fighting", "Shows on the first hit and hides when the fight ends.", "bool"],
    ["overlayOpacity", "Background opacity", "", "range", { min: 0, max: 1, step: 0.02 }],
  ]],
  ["Hotkeys", [
    ["hotkeyToggle", "Show or hide this window", "Click, then press a key combination. Backspace clears it.", "hotkey"],
    ["hotkeyEndFight", "End fight and save", "", "hotkey"],
  ]],
  ["App", [
    ["openOnStartup", "Open on startup", "", "bool"],
    ["startMinimized", "Start in the tray", "When opened on startup.", "bool"],
    ["closeToTray", "Close button hides to tray", "Exit from the tray menu.", "bool"],
    ["minimizeToTray", "Minimize to tray", "", "bool"],
    ["checkUpdates", "Check for updates automatically", "Hourly.", "bool"],
  ]],
];
const LABEL = Object.fromEntries(SETTINGS.flatMap(([, rows]) => rows.map((r) => [r[0], r])));
const show_ = (k, v) => {
  const [, , , kind, x] = LABEL[k];
  if (kind === "bool") return v ? "on" : "off";
  if (kind === "pct") return `${Math.round(v * 100)}%`;
  if (kind === "sec") return `${v} s`;
  if (kind === "range") return `${Math.round(v * 100)}%`;
  if (kind === "select") return (x.options.find((o) => o[0] === v) || [v, v])[1];
  return v === "" ? "none" : String(v);
};
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
let saveTimer, settingsMsg = "";
function setSetting(k, v) {
  settings[k] = v;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(async () => {
    try { await invoke("set_settings", { settings }); settingsMsg = ""; }
    catch (e) { settingsMsg = String(e); }
    renderSettings();
  }, 250);
  updateResetIcons();
}
function updateResetIcons() {
  document.querySelectorAll(".reset[data-key]").forEach((b) => b.classList.toggle("show", !same(settings[b.dataset.key], defaults[b.dataset.key])));
  const any = Object.keys(LABEL).some((k) => !same(settings[k], defaults[k]));
  const all = $("reset-all");
  if (all) all.disabled = !any;
}
function control(k) {
  const [, label, , kind, x = {}] = LABEL[k];
  const v = settings[k];
  if (kind === "bool") {
    const i = el("input", { type: "checkbox", "aria-label": label, checked: v });
    i.addEventListener("change", () => setSetting(k, i.checked));
    return el("label", { class: "toggle" }, i, el("span"));
  }
  if (kind === "select") {
    const s = el("select", { "aria-label": label }, ...x.options.map(([val, t]) => el("option", { value: val, selected: val === v }, t)));
    s.addEventListener("change", () => setSetting(k, s.value));
    return s;
  }
  if (kind === "range") {
    const r = el("input", { type: "range", min: x.min, max: x.max, step: x.step, value: v, "aria-label": label });
    r.addEventListener("input", () => setSetting(k, Number(r.value)));
    return r;
  }
  if (kind === "hotkey") {
    const b = el("input", { type: "text", class: "hk", readonly: true, value: v || "none", "aria-label": label });
    b.addEventListener("focus", () => { b.classList.add("rec"); b.value = "Press keys…"; });
    b.addEventListener("blur", () => { b.classList.remove("rec"); b.value = settings[k] || "none"; });
    b.addEventListener("keydown", (e) => {
      e.preventDefault();
      if (e.key === "Escape") return b.blur();
      if (e.key === "Backspace" || e.key === "Delete") { setSetting(k, ""); return b.blur(); }
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
      const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
      setSetting(k, [...mods, e.code.replace(/^Key|^Digit/, "")].join("+"));
      b.blur();
    });
    return b;
  }
  const scale = kind === "pct" ? 100 : 1;
  const n = el("input", { type: "number", min: x.min, max: x.max, step: kind === "int" ? 1 : kind === "pct" ? 5 : 0.5, value: Math.round(v * scale * 100) / 100, "aria-label": label });
  n.addEventListener("change", () => {
    let val = Number(n.value);
    if (!isFinite(val)) return;
    val = Math.min(x.max ?? val, Math.max(x.min ?? val, val));
    setSetting(k, kind === "int" ? Math.round(val) : val / scale);
  });
  return n;
}
function renderSettings() {
  if (!settings || !defaults) return;
  const root = $("settings");
  const groups = SETTINGS.map(([title, rows]) => el("div", { class: "panel" }, el("h2", {}, title),
    ...rows.map(([k, label, help]) => el("div", { class: "srow" },
      el("div", {}, el("div", { class: "lbl" }, label), help ? el("div", { class: "help" }, help) : null),
      control(k),
      el("button", { class: "reset", "data-key": k, "data-tip": `Reset to default (${show_(k, defaults[k])})`, "aria-label": `Reset ${label} to default`,
        onclick: () => { setSetting(k, structuredClone(defaults[k])); renderSettings(); } },
        resetIcon())))));
  // Activities
  const teachName = el("input", { type: "text", placeholder: "e.g. Pit", "aria-label": "Activity name", maxlength: 40 });
  const teachMsg = el("div", { class: "help" });
  const teachBtn = el("button", { class: "btn small", onclick: async () => {
    try { await invoke("teach_activity", { name: teachName.value }); teachMsg.textContent = "Saving the marker from the next screen capture…"; teachMsg.className = "ok"; }
    catch (e) { teachMsg.textContent = String(e); teachMsg.className = "err"; }
  } }, "Teach");
  const act = el("div", { class: "panel" }, el("h2", {}, "Activities"),
    el("div", { class: "srow", style: "grid-template-columns:1fr 240px 64px" },
      el("div", {}, el("div", { class: "lbl" }, "Teach this activity"),
        el("div", { class: "help" }, "Pit, Tower, Echoing Hatred and the training grounds are built in and are found at any resolution. If one is missed, open it in game with the tracker visible and teach it here."), teachMsg),
      teachName, teachBtn));
  // Updates
  const upMsg = el("div", { class: "help", role: "status" });
  const upBtn = el("button", { class: "btn small" }, "Check for updates now");
  upBtn.addEventListener("click", () => checkUpdates(upBtn, upMsg));
  const ver = el("span", { class: "muted" });
  invoke("app_version").then((v) => (ver.textContent = `Version ${v}`));
  const upd = el("div", { class: "panel" }, el("h2", {}, "Updates"),
    el("div", { class: "srow", style: "grid-template-columns:1fr auto" }, el("div", {}, ver, upMsg), upBtn));
  // Reset all (two clicks, no dialog)
  let armed = false;
  const all = el("button", { id: "reset-all", class: "btn danger" }, "Reset all to defaults");
  all.addEventListener("click", async () => {
    if (!armed) { armed = true; all.textContent = "Click again to reset all"; setTimeout(() => { armed = false; all.textContent = "Reset all to defaults"; }, 3000); return; }
    settings = structuredClone(defaults);
    await invoke("set_settings", { settings }).catch((e) => (settingsMsg = String(e)));
    renderSettings();
  });
  root.replaceChildren(...groups, act, upd,
    el("div", { class: "footer-actions" }, el("span", { class: settingsMsg ? "err" : "muted", role: "status" }, settingsMsg || "Changes save automatically."), all));
  updateResetIcons();
  pendingUpdateUi = { upBtn, upMsg };
}
function resetIcon() {
  const s = svg("svg", { width: 16, height: 16, viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", "stroke-width": 2, "stroke-linecap": "round", "stroke-linejoin": "round", "aria-hidden": "true" });
  s.append(svg("path", { d: "M3 12a9 9 0 1 0 3-6.7" }), svg("path", { d: "M3 4v5h5" }));
  return s;
}

// ---------- updates ----------
let pendingUpdateUi = null, foundUpdate = null;
async function checkUpdates(btn, msg) {
  if (foundUpdate) return installUpdate(btn, msg);
  btn.disabled = true; msg.className = "help"; msg.textContent = "Checking…";
  try {
    const u = await invoke("update_check");
    if (u) { foundUpdate = u; msg.textContent = `Version ${u.version} is available (you have ${u.current}).`; btn.textContent = "Install and restart"; }
    else msg.textContent = "You have the latest version.";
  } catch (e) { msg.className = "err"; msg.textContent = String(e); }
  btn.disabled = false;
}
async function installUpdate(btn, msg) {
  btn.disabled = true; msg.textContent = "Downloading…";
  try { await invoke("update_install"); }
  catch (e) { msg.className = "err"; msg.textContent = String(e); btn.disabled = false; foundUpdate = null; btn.textContent = "Check for updates now"; }
}
T.event.listen("update-progress", (e) => {
  const { done, total } = e.payload;
  if (pendingUpdateUi) pendingUpdateUi.upMsg.textContent = total ? `Downloading… ${Math.round((done / total) * 100)}%` : `Downloading… ${(done / 1e6).toFixed(1)} MB`;
});
T.event.listen("update-available", (e) => { foundUpdate = e.payload; flash(`Update ${e.payload.version} is available. Install it from Settings.`); });
T.event.listen("check-updates", () => {
  show("settings");
  if (pendingUpdateUi) checkUpdates(pendingUpdateUi.upBtn, pendingUpdateUi.upMsg);
});
T.event.listen("settings-changed", (e) => { settings = e.payload; applySettingsText(); });

function applySettingsText() {
  $("hide-key").textContent = settings.hotkeyToggle || "no hotkey";
  $("win-s").textContent = settings.rollingWindowS;
  $("idle-note").textContent = `Ends after ${settings.sessionIdleS} s without hits`;
}

Promise.all([invoke("get_settings"), invoke("get_default_settings")]).then(([s, d]) => {
  settings = s; defaults = d;
  applySettingsText();
  if (view === "settings") renderSettings();
});
