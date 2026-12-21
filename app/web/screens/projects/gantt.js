// The Gantt chart (docs/design/projects.md, Scheduling): a project's issues
// on a time line, sub-issues under their parent, follows drawn as
// connectors. Dragging an automatic bar sets its "not before", its end its
// duration; a manual bar moves its own dates; a bar dragged before what it
// follows snaps back and says why. Loops set aside and cross-team lateness
// ("Blocked, now late") are shown, to accept or dismiss. The dates are the
// app's, computed from what this device holds
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail, toast } from "../../app.js";
import { ask, x, again, bar, loading, crossNote } from "./extras.js";
import { span, ruler, toDays, fromDays } from "./timeline.js";

const ROW = 36;

// the project shown: the one asked for, else the first with the chart on
function projectOf(p) {
  const m = x.meta(p.team);
  return p.project ?? m?.projects.find((q) => m.projectExtras?.[q.id]?.gantt)?.id ?? m?.projects[0]?.id;
}

export async function load(p) {
  const project = projectOf(p);
  return project ? ask({ do: "gantt", project }) : { none: true };
}

export function draw(p, ans) {
  const m = x.meta(p.team);
  const project = projectOf(p);
  const pick = el("label", { className: "pj-select" }, el("span", { text: "Project" }),
    el("select", { ariaLabel: "Project", onchange: (e) => x.moveTo({ ...p, project: e.target.value }) },
      ...(m?.projects ?? []).map((q) => el("option", { value: q.id, text: q.name, selected: q.id === project }))));
  const box = el("div", { className: "pj-listwrap pj-gantt" }, bar(`${m?.name ?? ""} · Gantt`, pick, el("span", { className: "pj-gap" }),
    ans && !ans.none && ans.extras?.gantt ? el("c-button", { label: "Add dependency", variant: "secondary", size: "small", onclick: () => addFollows(p, ans) }) : null));
  if (!ans) { box.append(loading()); return box; }
  if (ans.none) { box.append(el("div", { className: "pj-none", text: "No projects yet" })); return box; }
  if (!ans.extras?.gantt) {
    box.append(el("div", { className: "pj-first" }, el("h2", { text: "The Gantt chart is off for this project" }),
      el("c-button", { label: "Turn it on", onclick: async () => {
        try { await ask({ do: "setExtras", project, extras: { ...ans.extras, gantt: true } }); } catch (e) { fail(e); }
        await x.reloadMeta(p.team);
        again(p);
      } })));
    return box;
  }
  const keyOf = new Map(ans.rows.map((r) => [r.id, r.key]));
  const late = new Set([...ans.warnings.map((w) => w.issue), ...ans.cross.filter((c) => !c.hidden).map((c) => c.issue)]);
  const notes = el("div", { className: "pj-gt-notes" },
    ...ans.warnings.map((w) => el("p", { className: "pj-note bad", text: `${keyOf.get(w.issue) ?? ""} starts ${w.days} working day${w.days === 1 ? "" : "s"} before what it follows finishes` })),
    ...ans.cross.map((c) => crossNote(c, c.issue, () => again(p), `${keyOf.get(c.issue) ?? ""}: `)),
    ...ans.relations.filter((r) => r.aside).map((r) => el("p", { className: "pj-note bad", text: `${keyOf.get(r.from) ?? ""} follows ${keyOf.get(r.to) ?? ""}: this dependency makes a loop and is set aside` })));
  box.append(el("div", { className: "pj-legend" },
    el("span", { className: "pj-key auto", text: "Automatic: follows what it depends on" }), el("span", { className: "pj-key manual", text: "Manual dates" }),
    el("span", { className: "pj-key late", text: "Late or too early" }), el("span", { className: "pj-key span", text: "Spans its sub-issues" }),
    el("span", { className: "pj-hint", text: "Drag a bar to set “not before”, its end to set the length. Weekends and holidays are skipped." })),
  notes, chart(ans.rows, ans.relations, ans.today, {
    open: (r) => x.openIssue(r.id),
    place: (r) => send(p, r, { notBefore: ans.today }),
    move: (r, start, finish) => send(p, r, r.mode === "manual" ? { start, finish } : { notBefore: start }, { start, finish }),
    resize: (r, finish) => send(p, r, r.mode === "manual" ? { finish } : { finishDay: finish }, { finish }),
  }, { late }));
  return box;
}

// painted where it was let go, saved behind; snapped back with why
async function send(p, r, change, paint) {
  if (paint) { Object.assign(r, paint); x.redraw(p); }
  try {
    const res = await ask({ do: "schedule", id: r.id, ...change });
    if (res.snapped) toast(res.reason);
  } catch (e) { fail(e); }
  again(p);
}

function addFollows(p, ans) {
  const opts = () => ans.rows.map((r) => el("option", { value: r.id, text: `${r.key} ${r.title}` }));
  const from = el("select", { ariaLabel: "This issue" }, ...opts());
  const to = el("select", { ariaLabel: "Follows" }, ...opts());
  const lag = el("input", { type: "number", value: "0", min: "-365", max: "365", ariaLabel: "Lag in working days" });
  const pp = popup({ title: "Add dependency", className: "small",
    body: el("div", { className: "pj-form" }, from, el("span", { className: "pj-hint", text: "starts after" }), to, el("label", { className: "pj-date" }, el("span", { text: "Lag in working days" }), lag)),
    foot: el("c-button", { label: "Add", onclick: async () => {
      try { await ask({ do: "relate", kind: "follows", from: from.value, to: to.value, lag: Number(lag.value) || 0 }); pp.close(); } catch (e) { fail(e); }
      again(p);
// rows of bars in the flow (each placed by its left margin, as the roadmap's
// time line), over a month ruler, today a background line; the follows
// connectors on one canvas in the flow under the rows, the rows pulled up
// over it, so nothing is positioned outside its box
export function chart(rows, relations, today, on, { px = 18, late = new Set() } = {}) {
  if (!rows.length) return el("div", { className: "pj-none", text: "No issues in this project yet" });
  const [lo, hi0] = span(rows.map((r) => ({ start: r.start, end: r.finish })), today);
  const hi = Math.min(hi0, lo + 400);
  const width = (hi - lo + 1) * px;
  const height = rows.length * ROW;
  const names = el("div", { className: "pj-tl-names pj-gt-names" });
  const lines = el("div", { className: "pj-gt-rows", style: `margin-top:-${height}px` });
  const y = new Map();
  rows.forEach((r, n) => {
    y.set(r.id, n * ROW + ROW / 2);
    names.append(el("button", { type: "button", className: `pj-tl-name pj-gt-name${r.spans ? " parent" : ""}`, title: `${r.key} ${r.title}`, style: `padding-left:${16 + (r.depth ?? 0) * 18}px`, onclick: () => on.open(r) },
      el("span", { className: "key", text: r.key }), el("span", { className: "t", text: r.title })));
    const row = el("div", { className: "pj-tl-row" });
    if (r.start && r.finish) {
      const s = toDays(r.start);
      const e = Math.max(s, toDays(r.finish));
      const tone = r.spans ? "span" : r.mode === "manual" ? "manual" : "auto";
      const b = el("div", { className: `pj-tl-bar pj-gt-bar g-${tone}${late.has(r.id) ? " late" : ""}${r.kind === "completed" ? " done" : ""}`, role: "button", tabIndex: 0,
        ariaLabel: `${r.key} ${r.title}, ${r.start} to ${r.finish}`, title: `${r.key} ${r.title}, ${r.start} to ${r.finish}`, dataset: { id: r.id },
        style: `margin-left:${(s - lo) * px}px;width:${(e - s + 1) * px}px`, onkeydown: (k) => { if (k.key === "Enter") on.open(r); } },
      el("span", { className: "label", text: r.spans ? "" : r.key }), r.spans ? null : el("span", { className: "pj-edge" }));
      if (r.spans) b.addEventListener("click", () => on.open(r));
      else drag(b, r, lo, px, on);
      row.append(b);
    } else {
      row.append(el("button", { type: "button", className: "pj-tl-place", style: `margin-left:${(toDays(today) - lo) * px}px`, text: "Set a start", onclick: () => on.place(r) }));
    }
    lines.append(row);
  });
  const canvas = el("canvas", { className: "pj-gt-lines", ariaHidden: "true", style: `width:${width}px;height:${height}px` });
  const byId = new Map(rows.map((r) => [r.id, r]));
  const paint = () => {
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    const g = canvas.getContext("2d");
    if (!g) return;
    g.scale(dpr, dpr);
    const cs = getComputedStyle(document.documentElement);
    const quiet = cs.getPropertyValue("--ink-off").trim() || "#9AA6B4";
    const bad = cs.getPropertyValue("--danger").trim() || "#C0392B";
    for (const rel of relations) {
      const a = byId.get(rel.to);
      const b = byId.get(rel.from);
      if (!a?.finish || !b?.start) continue;
      const x1 = (toDays(a.finish) - lo + 1) * px;
      const y1 = y.get(a.id);
      const x2 = (toDays(b.start) - lo) * px;
      const y2 = y.get(b.id);
      g.strokeStyle = rel.aside ? bad : quiet;
      g.fillStyle = g.strokeStyle;
      g.lineWidth = 1.5;
      g.setLineDash(rel.aside ? [4, 3] : []);
      const bend = x1 + 6;
      g.beginPath();
      g.moveTo(x1, y1);
      g.lineTo(bend, y1);
      if (x2 - 6 >= bend) g.lineTo(bend, y2);
      else {
        // the follower starts before the end: round by the gap between rows
        const mid = y1 + (y2 > y1 ? ROW / 2 : -ROW / 2);
        g.lineTo(bend, mid);
        g.lineTo(x2 - 8, mid);
        g.lineTo(x2 - 8, y2);
      }
      g.lineTo(x2 - 1, y2);
      g.stroke();
      g.setLineDash([]);
      g.beginPath();
      g.moveTo(x2, y2);
      g.lineTo(x2 - 6, y2 - 4);
      g.lineTo(x2 - 6, y2 + 4);
      g.closePath();
      g.fill();
    }
  };
  requestAnimationFrame(paint);
  const body = el("div", { className: "pj-tl-body pj-gt-body", style: `width:${width}px;--today:${(toDays(today) - lo) * px}px` }, ruler(lo, hi, px), canvas, lines);
  const scroller = el("div", { className: "pj-tl-scroll" }, body);
  queueMicrotask(() => {
    const first = rows.map((r) => r.start).filter(Boolean).sort()[0];
    scroller.scrollLeft = Math.max(0, ((first ? Math.min(toDays(first), toDays(today)) : toDays(today)) - lo) * px - 60);
  });
  return el("div", { className: "pj-tl pj-gt" }, names, scroller);
}

function drag(b, r, lo, px, on) {
  b.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const edge = e.target.classList.contains("pj-edge");
    const s0 = toDays(r.start);
    const e0 = toDays(r.finish);
    const x0 = e.clientX;
    let moved = 0;
    try { b.setPointerCapture(e.pointerId); } catch { /* a pointer the browser no longer tracks */ }
    b.classList.add("dragging");
    const onmove = (m) => {
      moved = Math.round((m.clientX - x0) / px);
      const s = edge ? s0 : s0 + moved;
      const en = Math.max(s, e0 + moved);
      b.style.marginLeft = `${Math.max(0, s - lo) * px}px`;
      b.style.width = `${Math.max(1, en - s + 1) * px}px`;
    };
    const onup = () => {
      b.removeEventListener("pointermove", onmove);
      b.removeEventListener("pointerup", onup);
      b.classList.remove("dragging");
      if (!moved) { on.open(r); return; }
      if (edge) on.resize(r, fromDays(Math.max(s0, e0 + moved)));
      else on.move(r, fromDays(s0 + moved), fromDays(e0 + moved));
    };
    b.addEventListener("pointermove", onmove);
    b.addEventListener("pointerup", onup);
  });
}
