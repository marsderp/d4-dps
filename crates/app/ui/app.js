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
// Exact totals and hits come as digit strings (u128). Show them short like
// everything else; the exact value is in the tooltip.
const big = (v) => {
  const raw = String(v ?? "").replace(/,/g, "");
  return /^\d+$/.test(raw) ? fmt(Number(raw)) : String(v ?? "");
};
const bigEl = (v, attrs = {}) => el("span", { ...attrs, title: String(v ?? "") }, big(v));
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
// lines: [{x, label, color, row, dash}] vertical markers, labeled at the top.
// bands: [{fromS, toS}] shaded stretches. strip: phase spans drawn on the baseline.
// bars: series are drawn as thin bars instead of lines.
function chart(node, W, H, series, { fmtY = fmt, fmtX = clock, xMax, yMax, refLine, lines = [], bands = [], strip = [], bars = false, hover } = {}) {
  node.replaceChildren();
  const L = 54, R = 10, Tp = 10, B = 26;
  const xm = xMax ?? Math.max(1, ...series.flatMap((s) => s.points.map((p) => p[0])));
  const ymRaw = yMax ?? Math.max(0, ...series.flatMap((s) => s.points.map((p) => p[1])));
  const yt = ticks(ymRaw || 1);
  const ym = yt[yt.length - 1] || 1;
  const X = (x) => L + (x / xm) * (W - L - R);
  const Y = (y) => H - B - (y / ym) * (H - B - Tp);
  for (const b of bands) node.append(svg("rect", { x: X(b.fromS), y: Tp, width: Math.max(0, X(Math.min(b.toS, xm)) - X(b.fromS)), height: H - B - Tp, fill: "#E5484D", opacity: 0.1 }));
  for (const v of yt) {
    // No data yet: only the zero line, not made-up "1, 1" labels.
    if (!(ymRaw > 0) && v > 0) continue;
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
    if (bars) {
      for (const p of s.points) node.append(svg("line", { x1: X(p[0]), x2: X(p[0]), y1: Y(0), y2: Y(Math.min(p[1], ym)), stroke: s.color, "stroke-width": 3 }));
      continue;
    }
    const d = s.points.map((p, i) => `${i ? "L" : "M"}${X(p[0]).toFixed(1)},${Y(Math.min(p[1], ym)).toFixed(1)}`).join(" ");
    node.append(svg("path", { d, fill: "none", stroke: s.color, "stroke-width": 2, "vector-effect": "non-scaling-stroke" }));
  }
  for (const p of strip) node.append(svg("rect", { x: X(p.fromS), y: H - B, width: Math.max(1, X(Math.min(p.toS, xm)) - X(p.fromS) - 1), height: 5, fill: PHASES[p.phase].color }));
  // Lines first, so none crosses a label. Labels go right of their line, or
  // left of it near the edge.
  for (const l of lines) {
    const x = X(Math.min(l.x, xm));
    if (l.x > 0) node.append(svg("line", { x1: x, x2: x, y1: Tp, y2: H - B, stroke: l.color, "stroke-width": 1.5, ...(l.dash ? { "stroke-dasharray": "3 4" } : {}) }));
  }
  for (const l of lines) {
    const x = X(Math.min(l.x, xm)), y = Tp + 11 + 14 * (l.row || 0);
    const w = l.label.length * 6.5 + 8;
    const left = x + w > W - R;
    const t = svg("text", { x: left ? x - 4 : x + 4, y, fill: "#ECEAE6", "font-size": 11, "text-anchor": left ? "end" : "start", stroke: "#17191E", "stroke-width": 3, "paint-order": "stroke" });
    t.textContent = l.label;
    node.append(t);
  }
  node.onpointermove = node.onpointerleave = null;
  if (hover) crosshair(node, W, { L, R, Tp, B, H, xm, X }, hover);
}
// Vertical hairline and a tooltip; hover(seconds) returns [[value, label]].
function crosshair(node, W, { L, R, Tp, B, H, xm, X }, hover) {
  const line = svg("line", { y1: Tp, y2: H - B, stroke: "#A3A7B0", visibility: "hidden" });
  node.append(line);
  const tip = $("tip");
  node.onpointermove = (e) => {
    const box = node.getBoundingClientRect();
    const u = ((e.clientX - box.left) / box.width) * W;
    const s = Math.round(((u - L) / (W - L - R)) * xm);
    if (s < 0 || s > xm) return node.onpointerleave();
    line.setAttribute("x1", X(s));
    line.setAttribute("x2", X(s));
    line.setAttribute("visibility", "visible");
    tip.replaceChildren(...hover(s).map(([v, k]) => el("div", {}, el("b", { class: "num" }, v), el("span", { class: "muted" }, " " + k))));
    tip.hidden = false;
    const tx = e.clientX + 14;
    tip.style.left = (tx + tip.offsetWidth > innerWidth - 8 ? e.clientX - 14 - tip.offsetWidth : tx) + "px";
    tip.style.top = Math.max(8, e.clientY - tip.offsetHeight - 10) + "px";
  };
  node.onpointerleave = () => { line.setAttribute("visibility", "hidden"); tip.hidden = true; };
}

// ---------- what happened during a session ----------
const PHASES = {
  fight: { name: "Fighting", color: "#B9782A" },
  walk: { name: "Walking", color: "#7F8693" },
  load: { name: "Loading", color: "#3A3F49" },
  dead: { name: "Dead", color: "#8E3238" },
};
const DEATH = "#E5484D", EVENT = "#7F8693";
// Damage taken is measured in life bars: 1 = all of your maximum life.
const pct = (x) => (x > 0 && x < 0.01 ? "<1%" : `${Math.round(x * 100)}%`);
const phaseTime = (d, phase) => d.spans.filter((s) => s.phase === phase).reduce((n, s) => n + s.toS - s.fromS, 0);
const floorAt = (d, t) => d.floors.findLast((f) => f.fromS <= t);
// Vertical markers for a session. With `tag` ("A"/"B"), for the compare chart.
function eventLines(d, tag, color, row = 0) {
  const name = (t) => (tag ? `${tag} ${t}` : t);
  return [
    ...d.floors.filter((f) => !tag || f.fromS > 0).map((f) => ({ x: f.fromS, label: name(`Floor ${f.floor}`), color: color || EVENT, dash: true, row })),
    ...d.bosses.map((b) => ({ x: b.fromS, label: name("Boss"), color: color || DEATH, dash: true, row: row + 1 })),
    ...d.deaths.map((x) => ({ x, label: name("✕ Death"), color: color || DEATH, row: row + 2 })),
  ];
}
const sessionMarks = (d) => ({
  lines: eventLines(d),
  bands: d.bosses,
  strip: d.spans,
});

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
  if (v === "records") loadRecords();
  if (v === "settings") renderSettings();
}
document.querySelectorAll("nav button").forEach((b) => b.addEventListener("click", () => show(b.dataset.view)));
$("hide").addEventListener("click", () => T.window.getCurrentWindow().hide());

// ---------- live ----------
let settings = null, defaults = null, lastSaved = null;
// "Current": the fight in progress, or else the most recent saved session.
let last = null, lastDrawn = null;
async function refreshLast() {
  try {
    const [rows] = await invoke("list_sessions", { limit: 1 });
    last = rows.length ? await invoke("get_session", { id: rows[0].id }) : null;
  } catch { last = null; }
  lastDrawn = null;
}
function renderLast(l) {
  const s = last.session;
  $("hero-k").textContent = `Last run · ${s.label || "Other"} · ${when(s.startedAtMs)}`;
  $("dps").textContent = fmt(s.avgDps);
  $("avg-k").textContent = "Average DPS over";
  $("avg").textContent = clock(s.durationS);
  $("idle-note").hidden = true;
  $("open-last").hidden = false;
  $("total-k").textContent = "Total";
  $("total").textContent = big(s.total);
  $("total").title = s.total;
  $("secs").textContent = clock(s.durationS);
  $("hits").textContent = s.hits;
  $("rate").textContent = `${s.durationS > 0 ? (s.hits / s.durationS).toFixed(1) : 0} per s`;
  $("biggest").textContent = big(s.biggestHit);
  $("record").textContent = l.recordHit > 0 ? `Record: ${fmt(l.recordHit)}` : "Record: none";
  $("peak").textContent = fmt(s.peakDps);
  $("peak-s").textContent = "this run";
  if (lastDrawn !== s.id) {
    lastDrawn = s.id;
    $("chart-k").textContent = "DPS over the run";
    chart($("spark"), 570, 190, [{ points: last.timeline.map((p) => [p.tS, p.dps]), color: "#F2A33A" }], sessionMarks(last.details));
  }
  vitalsNote(s.lifeTaken, s.deaths);
}
function vitalsNote(taken, deaths) {
  $("vitals").hidden = taken == null;
  if (taken != null) $("vitals").textContent = `Took ${pct(taken)} of life · ${deaths} death${deaths === 1 ? "" : "s"}`;
}
$("open-last").addEventListener("click", () => { if (last) openSession(last.session.id); });
function openSession(id) { selected = id; cmpB = null; show("sessions"); }
function renderLive(l) {
  if (!l.inFight && last) renderLast(l);
  else renderNow(l);
  renderCommon(l);
}
function renderNow(l) {
  $("hero-k").textContent = `DPS · rolling ${settings ? settings.rollingWindowS : 5} s`;
  $("avg-k").textContent = "Fight average";
  $("idle-note").hidden = false;
  $("open-last").hidden = true;
  $("total-k").textContent = "Fight total";
  $("peak-s").textContent = "this fight";
  $("chart-k").textContent = "Rolling DPS";
  lastDrawn = null;
  vitalsNote(l.lifeTaken, l.deaths);
  $("dps").textContent = fmt(l.rollingDps);
  $("avg").textContent = fmt(l.fightAvgDps);
  $("total").textContent = l.fightTotal ? big(l.fightTotal) : fmt(l.fightTotalF);
  $("total").title = l.fightTotal || "";
  $("secs").textContent = `${l.fightSecs.toFixed(1)} s`;
  $("hits").textContent = l.fightHits;
  $("rate").textContent = `${l.fightSecs > 0 ? (l.fightHits / l.fightSecs).toFixed(1) : 0} per s`;
  $("biggest").textContent = fmt(l.biggestHit);
  $("record").textContent = l.recordHit > 0 ? `Record: ${fmt(l.recordHit)}` : "Record: none";
  $("peak").textContent = fmt(l.peakDps);
  chart($("spark"), 570, 190, [{ points: l.spark.map((y, i) => [i, y]), color: "#F2A33A" }],
    { xMax: 59, fmtX: (x) => (x >= 59 ? "now" : `-${Math.round(59 - x)}s`) });
}
function renderCommon(l) {
  $("cap-dot").className = "dot " + (l.capturing ? "on" : "off");
  $("cap-text").textContent = l.capturing ? "Capturing" : (l.status || "Not capturing");
  const a = $("activity");
  a.hidden = !l.activity;
  a.textContent = l.activity ? l.activity + (l.floor ? ` · Floor ${l.floor}` : "") : "";
  a.className = "chip act";
  $("diag").textContent = `${l.source} · ${l.width}×${l.height} · ${l.frameMs.toFixed(1)} ms per frame${l.status && l.capturing ? " · " + l.status : ""}`;
  const r = $("recent");
  r.replaceChildren(...(l.recent.length ? l.recent.slice(0, 9).map((h) =>
    el("div", { class: "row" },
      el("span", { class: `num c${h.class}`, style: "font-size:15px;font-weight:600" }, h.text),
      el("span", { class: "muted", style: "font-size:12px" }, `${CLASS[h.class] ? CLASS[h.class] + " · " : ""}${h.agoS.toFixed(1)}s ago`)))
    : [el("div", { class: "muted", style: "padding:8px 0" }, "No hits yet")]));
  if (l.notice) flash(l.notice);
  if (l.lastSavedId && l.lastSavedId !== lastSaved) {
    if (lastSaved !== null) flash("Fight saved");
    lastSaved = l.lastSavedId;
    refreshLast();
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
refreshLast().then(() => invoke("get_live")).then(renderLive);
// The toggle hotkey pressed while the overlay shows a run's summary.
T.event.listen("open-session", (e) => openSession(e.payload));

// ---------- sessions (and compare) ----------
// Click a session to see it; "Compare" on another shows A (open) vs B in
// the same pane. Checkboxes select sessions for deleting.
let sessions = [], selected = null, cmpB = null;
const checked = new Set();
let detailMetric = "dps", cmpMode = "abs";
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
  if (cmpB === selected || !rows.some((r) => r.id === cmpB)) cmpB = null;
  for (const id of [...checked]) if (!rows.some((r) => r.id === id)) checked.delete(id);
  const pick = (id) => { selected = id; if (cmpB === id) cmpB = null; loadSessions(); };
  // Toolbar: select all, delete the ticked sessions (two clicks, no dialog).
  const all = el("input", { type: "checkbox", "aria-label": "Select all sessions", checked: checked.size === rows.length });
  all.indeterminate = checked.size > 0 && checked.size < rows.length;
  all.addEventListener("change", () => { if (all.checked) rows.forEach((r) => checked.add(r.id)); else checked.clear(); loadSessions(); });
  let armed = false;
  const del = el("button", { class: "btn small danger", disabled: checked.size === 0 }, checked.size ? `Delete ${checked.size}` : "Delete");
  del.addEventListener("click", async () => {
    if (!armed) { armed = true; del.textContent = `Click again to delete ${checked.size}`; setTimeout(() => { armed = false; del.textContent = `Delete ${checked.size}`; }, 3000); return; }
    for (const id of checked) await invoke("delete_session", { id });
    if (checked.has(selected)) selected = null;
    if (checked.has(cmpB)) cmpB = null;
    checked.clear();
    refreshLast();
    loadSessions();
  });
  list.replaceChildren(
    el("div", { class: "listbar" }, el("label", { class: "selall" }, all, checked.size ? `${checked.size} selected` : "Select all"), del),
    ...rows.map((r) => {
      const isA = r.id === selected, isB = r.id === cmpB;
      const box = el("input", { type: "checkbox", class: "pick", checked: checked.has(r.id), "aria-label": `Select ${r.label || "Other"}`,
        onclick: (e) => e.stopPropagation(),
        onchange: (e) => { if (e.target.checked) checked.add(r.id); else checked.delete(r.id); loadSessions(); } });
      const cmp = isA
        ? (cmpB ? el("span", { class: "ab a", title: "Compared as A" }, "A") : null)
        : el("button", { class: "btn small cmp" + (isB ? " on" : ""), "aria-pressed": String(isB),
            title: isB ? "Stop comparing" : "Compare with the open session",
            onclick: (e) => { e.stopPropagation(); cmpB = isB ? null : r.id; loadSessions(); } },
            isB ? el("span", { class: "ab b" }, "B") : null, isB ? "Comparing" : "Compare");
      return el("div", {
          class: "item" + (isA ? " sel" : "") + (isB ? " selb" : ""), role: "option", tabindex: 0, "aria-selected": String(isA),
          onclick: () => pick(r.id),
          onkeydown: (e) => { if (e.key === "Enter") pick(r.id); },
        },
        box,
        el("span", { class: "t" }, r.label || "Other"), el("span", { class: "num", style: "font-weight:600" }, fmt(r.avgDps) + " DPS"),
        el("span", { class: "d" }, `${when(r.startedAtMs)} · ${clock(r.durationS)}${r.deaths > 0 ? ` · ${r.deaths} death${r.deaths > 1 ? "s" : ""}` : ""}${flags(r) ? " · " + flags(r) : ""}`), bigEl(r.total, { class: "d num" }),
        el("span", { class: "acts" }, cmp));
    }));
  try {
    if (cmpB) await loadCompare(selected, cmpB);
    else await loadDetail(selected);
  } catch (e) {
    $("session-detail").replaceChildren(el("div", { class: "panel empty" }, `Could not load this session: ${e}`));
  }
}
const metricSeg = (cur, set) => el("div", { class: "seg", role: "group", "aria-label": "Chart" },
  ...[["dps", "DPS over time"], ["cumulative", "Total damage"]].map(([k, t]) =>
    el("button", { "aria-pressed": String(cur === k), onclick: () => { set(k); loadSessions(); } }, t)));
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
    await invoke("delete_session", { id }); selected = null; refreshLast(); loadSessions();
  });
  const chartSvg = svg("svg", { width: "100%", height: 240, viewBox: "0 0 640 240", preserveAspectRatio: "none", role: "img", "aria-label": "Session chart" });
  const x = d.details;
  const at = new Map(d.timeline.map((p) => [p.tS, p]));
  chart(chartSvg, 640, 240, [{ points: d.timeline.map((p) => [p.tS, p[detailMetric]]), color: "#F2A33A" }], {
    ...sessionMarks(x),
    hover: (t) => {
      const p = at.get(t), sp = x.spans.find((q) => t >= q.fromS && t < q.toS), f = floorAt(x, t);
      return [[clock(t), [f && `Floor ${f.floor}`, sp && PHASES[sp.phase].name, x.bosses.some((b) => t >= b.fromS && t <= b.toS) && "Boss"].filter(Boolean).join(" · ")],
        ...(p ? [[fmt(p.dps), "DPS"], [fmt(p.cumulative), "total damage"]] : [])];
    },
  });
  box.replaceChildren(
    el("div", { class: "titlerow" }, name, del),
    el("div", { class: "muted", style: "font-size:12px;margin-top:-10px;padding-left:6px" }, `${when(s.startedAtMs)} · ${clock(s.durationS)}${x.tier ? ` · Tier ${x.tier}` : ""}`),
    ...[notes(s)].filter(Boolean),
    el("div", { class: "grid4" },
      stat("Total damage", bigEl(s.total), `${s.hits} hits`),
      stat("Average DPS", fmt(s.avgDps), clock(s.durationS)),
      stat("Peak DPS", fmt(s.peakDps), "rolling window"),
      stat("Biggest hit", bigEl(s.biggestHit), "")),
    el("div", { class: "panel" }, el("div", { class: "panelhead" }, el("h2", { style: "margin:0" }, "Timeline"), metricSeg(detailMetric, (k) => (detailMetric = k))), chartSvg, phaseLegend(x)),
    ...runPanels(d));
}
const phaseLegend = (x) => x.spans.length
  ? el("div", { class: "phases" }, ...Object.entries(PHASES).filter(([k]) => k !== "dead" || phaseTime(x, k) > 0).map(([k, p]) => el("span", {}, el("i", { style: `background:${p.color}` }), `${p.name} `, el("b", { class: "num" }, clock(phaseTime(x, k))))))
  : null;
// Deaths, damage taken and boss fights, and the floors for Pit and Tower.
function runPanels(d) {
  const s = d.session, x = d.details, out = [];
  const barrier = x.taken.reduce((n, t) => n + t.barrier, 0);
  const worst = x.taken.reduce((m, t) => (t.life > (m ? m.life : 0) ? t : m), null);
  const walk = phaseTime(x, "walk");
  if (x.vitals || x.spans.length) {
    out.push(el("div", { class: "grid4" },
      ...(x.vitals ? [
        stat("Deaths", x.deaths.length, x.deaths.length ? "at " + x.deaths.slice(0, 3).map(clock).join(", ") + (x.deaths.length > 3 ? "…" : "") : "none"),
        stat("Damage taken", pct(s.lifeTaken), `of max life${barrier > 0 ? `, + ${pct(barrier)} on barrier` : ""}`),
        stat("Worst burst taken", worst ? pct(worst.life) : "–", worst ? `of max life, at ${clock(worst.tS)}` : "no life lost")] : []),
      ...(x.spans.length ? [stat("Walking", clock(walk), `${pct(walk / s.durationS)} of the run`)] : [])));
  }
  if (x.floors.length || x.bosses.length) {
    const upTo = (t) => { const p = d.timeline.findLast((q) => q.tS <= t); return p ? p.cumulative : 0; };
    const line = (name, from, to, dmg, w) => el("tr", {}, el("td", {}, name), el("td", { class: "num" }, clock(to - from)), el("td", { class: "num" }, fmt(dmg)), el("td", { class: "num" }, fmt(to > from ? dmg / (to - from) : 0)), x.spans.length ? el("td", { class: "num" }, clock(w)) : null);
    const walked = (from, to) => x.spans.filter((p) => p.phase === "walk").reduce((n, p) => n + Math.max(0, Math.min(p.toS, to) - Math.max(p.fromS, from)), 0);
    out.push(el("div", { class: "panel" }, el("h2", {}, x.floors.length ? "Floors" : "Boss fights"), el("table", {},
      el("tr", {}, ...["", "Time", "Damage", "Average DPS", ...(x.spans.length ? ["Walking"] : [])].map((h) => el("th", {}, h))),
      ...x.floors.map((f) => line(`Floor ${f.floor}`, f.fromS, f.toS, f.damage, f.walkS)),
      ...x.bosses.map((b, i) => line(x.bosses.length > 1 ? `Boss fight ${i + 1}` : "Boss fight", b.fromS, b.toS, (b.toS >= s.durationS ? s.totalF : upTo(b.toS)) - (b.fromS > 0 ? upTo(b.fromS) : 0), walked(b.fromS, b.toS))))));
  }
  if (x.vitals && (x.taken.length || x.deaths.length)) {
    const c = svg("svg", { width: "100%", height: 130, viewBox: "0 0 640 130", preserveAspectRatio: "none", role: "img", "aria-label": "Life lost over time" });
    chart(c, 640, 130, [{ points: x.taken.filter((t) => t.life > 0).map((t) => [t.tS, t.life]), color: DEATH }],
      { bars: true, fmtY: pct, xMax: Math.max(1, s.durationS), lines: x.deaths.map((t) => ({ x: t, label: "✕ Death", color: DEATH })) });
    const rows = [...x.taken.map((t) => [t.tS, t]), ...x.deaths.map((t) => [t, null])].sort((a, b) => a[0] - b[0]);
    out.push(el("div", { class: "panel" }, el("h2", {}, "Damage taken"),
      el("div", { class: "muted", style: "font-size:12px;margin-bottom:8px" }, "Read from the life globe as a share of your maximum life, since the game shows no numbers for it."),
      x.taken.some((t) => t.life > 0) ? c : null,
      el("div", { class: "log" }, el("table", {},
        el("tr", {}, ...["Time", "Life lost", "Barrier lost", "Life left"].map((h) => el("th", {}, h))),
        ...rows.map(([t, r]) => r
          ? el("tr", {}, el("td", { class: "num" }, clock(t)), el("td", { class: "num" }, r.life > 0 ? pct(r.life) : "–"), el("td", { class: "num" }, r.barrier > 0 ? pct(r.barrier) : "–"), el("td", { class: "num" }, pct(r.left)))
          : el("tr", { class: "death" }, el("td", { class: "num" }, clock(t)), el("td", { colspan: 3 }, "✕ Death")))))));
  }
  return out;
}
// Informational flags; nothing is removed from totals.
const flags = (s) => [s.outlier && "outlier hit", s.overflowHits > 0 && "overflow seen"].filter(Boolean).join(" · ");
function notes(s) {
  const out = [];
  if (s.outlier) out.push(`The biggest hit (${big(s.biggestHit)}) is more than 100× the typical hit. It is counted; keep it in mind when comparing.`);
  if (s.overflowHits > 0) out.push(`The game showed ${s.overflowHits} overflowed number${s.overflowHits > 1 ? "s" : ""} (like -9,223,372,036,854,775,808). Not counted.`);
  return out.length ? el("div", { class: "panel", style: "border-color:var(--accent);font-size:13px" }, ...out.map((t) => el("div", {}, t))) : null;
}
const stat = (k, v, s) => el("div", { class: "stat" }, el("div", { class: "k" }, k), el("div", { class: "v" }, v), el("div", { class: "s" }, s));

async function loadCompare(idA, idB) {
  const [a, b] = await Promise.all([invoke("get_session", { id: idA }), invoke("get_session", { id: idB })]);
  const box = $("session-detail");
  if (!a || !b) return box.replaceChildren(el("div", { class: "panel empty" }, "Session not found"));
  const A = a.session, B = b.session;
  const pa = a.timeline.map((p) => [p.tS, p[detailMetric]]);
  const pb = b.timeline.map((p) => [p.tS, p[detailMetric]]);
  const what = detailMetric === "dps" ? "Rolling DPS" : "Total damage";
  const chartSvg = svg("svg", { width: "100%", height: 260, viewBox: "0 0 640 260", preserveAspectRatio: "none", role: "img", "aria-label": "Comparison chart" });
  let title;
  if (cmpMode === "abs") {
    title = `${what} · aligned at first hit`;
    chart(chartSvg, 640, 260, [{ points: pa, color: "#F2A33A" }, { points: pb, color: "#5AA9E6" }],
      { lines: [...eventLines(a.details, "A", "#F2A33A"), ...eventLines(b.details, "B", "#5AA9E6", 3)] });
  } else {
    // B / A at each second both sessions cover.
    const ma = new Map(pa);
    const rel = pb.filter(([t]) => ma.get(t) > 0).map(([t, y]) => [t, (y / ma.get(t)) * 100]);
    title = `${what} · B as % of A (dashed line = 100%)`;
    chart(chartSvg, 640, 260, [{ points: rel, color: "#5AA9E6" }],
      { fmtY: (v) => `${Math.round(v)}%`, yMax: Math.max(110, ...rel.map((p) => p[1])), refLine: 100 });
  }
  const modeSeg = el("div", { class: "seg", role: "group", "aria-label": "Scale" },
    ...[["abs", "Absolute"], ["rel", "B as % of A"]].map(([k, t]) =>
      el("button", { "aria-pressed": String(cmpMode === k), onclick: () => { cmpMode = k; loadSessions(); } }, t)));
  // `less`: a lower number is the better one.
  const row = (k, va, vb, f, less) => {
    const d = va > 0 ? ((vb - va) / va) * 100 : 0;
    return el("tr", {}, el("td", {}, k), el("td", { class: "num" }, f(va)), el("td", { class: "num" }, f(vb)),
      el("td", { class: "num " + (Math.abs(d) <= 0.05 ? "" : d > 0 === !less ? "up" : "down") }, va > 0 ? `${d > 0 ? "+" : ""}${d.toFixed(1)}%` : "–"));
  };
  const who = (s, color, tag) => el("div", { class: "who" }, el("span", { class: "sw", style: `background:${color}` }), el("b", {}, tag + " "),
    `${s.label || "Other"} · ${when(s.startedAtMs)} · ${clock(s.durationS)}`);
  box.replaceChildren(
    el("div", { class: "titlerow" }, el("h1", { class: "cmp-h" }, "Compare"),
      el("button", { class: "btn small", onclick: () => { cmpB = null; loadSessions(); } }, "Done comparing")),
    el("div", { class: "whos" }, who(A, "var(--accent)", "A"), who(B, "var(--blue)", "B")),
    el("div", { class: "panel" },
      el("div", { class: "panelhead" }, el("h2", { style: "margin:0" }, title),
        el("div", { style: "display:flex;gap:8px" }, metricSeg(detailMetric, (k) => (detailMetric = k)), modeSeg)),
      chartSvg),
    el("div", { class: "panel" }, el("table", {},
      el("tr", {}, el("th", {}, ""), el("th", {}, el("span", { class: "sw", style: "background:var(--accent)" }), "A"), el("th", {}, el("span", { class: "sw", style: "background:var(--blue)" }), "B"), el("th", {}, "B vs A")),
      row("Average DPS", A.avgDps, B.avgDps, fmt),
      row("Peak DPS", A.peakDps, B.peakDps, fmt),
      row("Total damage", A.totalF, B.totalF, fmt),
      row("Biggest hit", A.biggestHitF, B.biggestHitF, fmt),
      row("Hits", A.hits, B.hits, (x) => String(x)),
      row("Duration", A.durationS, B.durationS, clock),
      ...(a.details.spans.length && b.details.spans.length ? [row("Walking", phaseTime(a.details, "walk"), phaseTime(b.details, "walk"), clock, true)] : []),
      ...(A.deaths != null && B.deaths != null ? [
        row("Deaths", A.deaths, B.deaths, String, true),
        row("Damage taken (of max life)", A.lifeTaken, B.lifeTaken, pct, true)] : []),
      ...(flags(A) || flags(B) ? [el("tr", {}, el("td", {}, "Notes"), el("td", { class: "muted" }, flags(A) || "–"), el("td", { class: "muted" }, flags(B) || "–"), el("td", {}, ""))] : []))));
}

// ---------- records ----------
async function loadRecords() {
  const r = await invoke("get_records");
  const card = (k, row, val) => row
    ? el("div", { class: "stat", style: "cursor:pointer", title: "Open this session", onclick: () => openSession(row.id) }, el("div", { class: "k" }, k), el("div", { class: "v" }, val(row)), el("div", { class: "s" }, `${row.label || "Other"} · ${when(row.startedAtMs)}`))
    : stat(k, "–", "no sessions yet");
  $("rec-cards").replaceChildren(
    card("Highest hit", r.highestHit, (s) => bigEl(s.biggestHit)),
    card("Peak DPS", r.peakDps, (s) => fmt(s.peakDps)),
    card("Best average DPS", r.bestAvgDps, (s) => fmt(s.avgDps)),
    card("Most damage", r.mostDamage, (s) => bigEl(s.total)));
  $("rec-top").replaceChildren(el("tr", {}, el("th", {}, "#"), el("th", {}, "Hit"), el("th", {}, "Session"), el("th", {}, "When")),
    ...r.topHits.map((h, i) => el("tr", { style: "cursor:pointer", title: "Open this session", onclick: () => openSession(h.sessionId) }, el("td", {}, i + 1), el("td", { class: "num" }, bigEl(h.value)), el("td", {}, h.label || "Other"), el("td", { class: "muted" }, when(h.startedAtMs)))));
  $("rec-life").replaceChildren(
    ...[["Sessions", r.sessions], ["Time in combat", clock(r.combatS)], ["Total damage", bigEl(r.totalDamage)], ["Hits", r.hits]]
      .map(([k, v]) => el("tr", {}, el("td", {}, k), el("td", { class: "num" }, v))));
}

// ---------- settings ----------
// [key, label, help, kind, extra]
const SETTINGS = [
  ["Capture", [
    ["monitorAuto", "Follow Diablo IV", "Capture the screen the game is on, and switch when you move it.", "bool"],
    ["monitor", "Screen", "Click a screen to always capture that one. Numbers match Windows display settings.", "monitor"],
    ["uiScale", "Game UI scale", "Match Diablo IV's UI scale setting. Number size is measured from screen height, so any resolution or aspect ratio works.", "pct", { min: 50, max: 200 }],
    ["fullNumbers", "Game shows full damage numbers", "Turn on if Diablo IV shows numbers like 104,676,656 instead of 104.6M. Totals are then exact.", "bool"],
    ["countWhite", "Count white numbers", "White numbers can be your biggest hits. Turn off if numbers that aren't yours get counted.", "bool"],
  ]],
  ["Sessions", [
    ["sessionIdleS", "End fight after", "Seconds without hits before a fight ends. Pit, Tower, Nightmare Dungeon, Echoing Hatred and Helltide stay one session until cleared or left. A boss fight can pause for up to a minute.", "sec", { min: 2, max: 120 }],
    ["rollingWindowS", "Rolling DPS window", "Seconds of damage averaged for the live DPS number.", "sec", { min: 1, max: 30 }],
    ["minSessionS", "Shortest saved fight", "Fights shorter than this are not saved.", "sec", { min: 0, max: 60 }],
  ]],
  ["Overlay", [
    ["overlayEnabled", "Show in-game overlay", "Shown only while Diablo IV is focused. Needs borderless windowed mode.", "bool"],
    ["overlayPosition", "Position", "Top left keeps it clear of the minimap.", "select", { options: [["top-left", "Top left"], ["top-center", "Top center"], ["top-right", "Top right"], ["bottom-left", "Bottom left"], ["bottom-right", "Bottom right"]] }],
    ["overlayHideIdle", "Hide when not fighting", "Shows on the first hit and hides when the fight ends.", "bool"],
    ["overlayKeepSummary", "Keep last run summary", "After a fight, show its average DPS and a DPS sparkline until the next fight. Press the show-window hotkey to review it.", "bool"],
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
  ["Troubleshooting", [
    ["hitSnapshots", "Save hit snapshots", "Saves the screen crop and value of each counted hit to the hit_snapshots folder next to sessions.db (up to 400 per app start). Use it to find what caused a wrong hit, then turn it off.", "bool"],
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
  if (kind === "monitor") return "first screen";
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
  if (kind === "monitor") return monitorPicker();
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
// Never leaves the page blank: settings not loaded yet are fetched again,
// and a section that fails to draw shows its error instead.
function renderSettings() {
  const root = $("settings");
  if (!settings || !defaults) {
    root.replaceChildren(el("div", { class: "panel empty" }, "Loading settings…"));
    loadSettings();
    return;
  }
  try {
    drawSettings(root);
  } catch (e) {
    console.error("settings view", e);
    root.replaceChildren(el("div", { class: "panel" }, el("div", { class: "err" }, `Settings could not be shown: ${e}`),
      el("button", { class: "btn small", style: "margin-top:10px", onclick: () => { settings = null; renderSettings(); } }, "Try again")));
  }
}
function drawSettings(root) {
  const groups = SETTINGS.map(([title, rows]) => el("div", { class: "panel" }, el("h2", {}, title),
    ...rows.map(([k, label, help, kind]) => el("div", { class: "srow" + (kind === "monitor" ? " wide" : "") },
      el("div", {}, el("div", { class: "lbl" }, label), help ? el("div", { class: "help" }, help) : null, kind === "monitor" ? control(k) : null),
      kind === "monitor" ? null : control(k),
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
        el("div", { class: "help" }, "Pit, Tower, Nightmare Dungeons, Echoing Hatred, Helltide and the training grounds are built in and are found at any resolution. If one is missed, open it in game with the tracker visible and teach it here."), teachMsg),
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
// Screens drawn at their real positions and relative sizes, like Windows
// display settings.
function monitorPicker() {
  const box = el("div", { class: "monpick", role: "radiogroup", "aria-label": "Screen to capture" });
  invoke("list_monitors").then((mons) => {
    if (!mons.length) return box.replaceChildren(el("div", { class: "help" }, "No screens found."));
    const W = 520, H = 150, pad = 6;
    const x0 = Math.min(...mons.map((m) => m.x)), y0 = Math.min(...mons.map((m) => m.y));
    const x1 = Math.max(...mons.map((m) => m.x + m.width)), y1 = Math.max(...mons.map((m) => m.y + m.height));
    const k = Math.min((W - 2 * pad) / (x1 - x0), (H - 2 * pad) / (y1 - y0));
    const ox = (W - (x1 - x0) * k) / 2, oy = (H - (y1 - y0) * k) / 2;
    box.style.height = H + "px";
    const auto = settings.monitorAuto;
    box.classList.toggle("auto", auto);
    box.replaceChildren(...mons.map((m) => {
      const on = auto ? m.capturing : settings.monitor === m.index;
      const b = el("button", {
          class: "mon" + (on ? " on" : ""), role: "radio", "aria-checked": String(on),
          title: `Display ${m.display}${m.primary ? " (main)" : ""} · ${m.width}×${m.height}${m.game ? " · Diablo IV is here" : ""}`,
          style: `left:${ox + (m.x - x0) * k + 2}px;top:${oy + (m.y - y0) * k + 2}px;width:${m.width * k - 4}px;height:${m.height * k - 4}px`,
          onclick: () => { settings.monitorAuto = false; setSetting("monitor", m.index); renderSettings(); },
        },
        el("span", { class: "n" }, String(m.display)),
        el("span", { class: "tags" }, m.primary ? el("span", { class: "tag" }, "Main") : null, m.game ? el("span", { class: "tag d4" }, "D4") : null),
        el("span", { class: "res" }, `${m.width}×${m.height}`));
      return b;
    }));
  }).catch((e) => box.replaceChildren(el("div", { class: "err" }, String(e))));
  return box;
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
  $("idle-note").textContent = `Ends after ${settings.sessionIdleS} s without hits`;
}

let settingsLoading = null;
function loadSettings() {
  settingsLoading ??= Promise.all([invoke("get_settings"), invoke("get_default_settings")])
    .then(([s, d]) => {
      settings = s; defaults = d;
      applySettingsText();
      if (view === "settings") renderSettings();
    })
    .catch((e) => {
      console.error("loading settings", e);
      if (view === "settings") $("settings").replaceChildren(el("div", { class: "panel" }, el("div", { class: "err" }, `Settings could not be loaded: ${e}`),
        el("button", { class: "btn small", style: "margin-top:10px", onclick: () => renderSettings() }, "Try again")));
    })
    .finally(() => { settingsLoading = null; });
  return settingsLoading;
}
loadSettings();
