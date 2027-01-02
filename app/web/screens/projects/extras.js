// Projects' extras (docs/design/projects.md, Build plan 2): the places they
// add (Gantt, Time and money, Reports, Import), each drawn at once from the
// app's last answer for it and asked again behind, and what they add to an
// issue (custom fields and its schedule in the properties, cross-team and
// loop notes, its hours and the timer). The app computes everything
// (core/projects); money only on a device holding the team's grant
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, toast } from "../../app.js";
import * as gantt from "./gantt.js";
import * as time from "./time.js";
import * as reports from "./reports.js";
import * as importer from "./import.js";
import { act, choice, field, note } from "./parts.js";
import { SYMBOLS, itemsOf, statusMark, symbol } from "./symbols.js";

export const ask = (action) => invoke("projects", { action });
export const { startTimer } = time;
const pages = { gantt, time, reports, import: importer };
export const EXTRA_KINDS = Object.keys(pages);
const answers = new Map(); // place key -> the app's last answer
export let x = null; // what the main page lends: moveTo, meta, picker, openIssue, redraw, refresh, shortDate
// a lock: what was read goes
export function forget() { answers.clear(); importer.forget(); }

export function lend(ctx) { x = ctx; }

const key = (p) => [p.kind, p.team ?? "", p.project ?? "", p.tab ?? "", p.report ?? "", p.id ?? "", p.by ?? "", p.cycle ?? ""].join("|");
export const answer = (p) => answers.get(key(p));
export const keep = (p, ans) => answers.set(key(p), ans);

export async function load(p) {
  answers.set(key(p), await pages[p.kind].load(p));
}

export function draw(p) {
  return pages[p.kind].draw(p, answers.get(key(p)));
}

// asked again behind, drawn again if the person is still there
export async function again(p) {
  try { await load(p); } catch (e) { fail(e); }
  x.redraw(p);
}

// one of these issues, by its status, key and title
export const issueChoice = (label, rows, value) => choice(label, value, rows.length ? rows.map((r) => [r.id, `${r.key} ${r.title}`, () => statusMark(r.kind)]) : [["", "Issue", "issue"]]);

export const csvButton = (onclick) => el("c-iconbutton", { icon: "download", label: "Export CSV", size: "small", onclick });

// a CSV or an export, saved where the person picks
export async function save(action) {
  try {
    const r = await ask({ do: "save", action });
    if (r.saved) toast(`Saved ${r.name}`);
  } catch (e) { fail(e); }
}

// the bar every extras page starts with
// which project or cycle a page is of: a symbol that opens its list. `none`:
// what the page shows where none is chosen
export function chooser(name, m, value, onpick, none = null) {
  const p = SYMBOLS[name], items = itemsOf(p, m).filter((i) => i.value !== null);
  const b = symbol(name, m, value, { p: { ...p, hot: null, word: (t, v) => p.word(t, v) || none || "" }, cls: "pj-chooser", onclick: async () => {
    const { picker } = await import("../../kit/picker.js");
    if (b.isConnected) picker(b, { label: name, items: none ? [{ value: null, label: none, icon: "cycle", key: "0" }, ...items] : items, value, onpick });
  } });
  return b;
}

export function bar(title, ...rest) {
  return el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: title }), ...rest);
}

export function loading() {
  return el("div", { className: "pj-loading", ariaBusy: "true" });
}

// the nav items the extras add under a team
export function navItems(t, navItem) {
  return [
    navItem("Gantt", { kind: "gantt", team: t.id }, { ic: "gantt", sub: true }),
    navItem("Time and money", { kind: "time", team: t.id }, { ic: "clock", sub: true }),
    navItem("Reports", { kind: "reports", team: t.id }, { ic: "chart", sub: true }),
    navItem("Import", { kind: "import", team: t.id }, { ic: "upload", sub: true }),
  ];
}

// ---- on the issue page ----

const MODE_WORD = { automatic: "Automatic", manual: "Manual" };

// the properties the extras add: custom fields, and the schedule where the
// issue's project has the Gantt chart on
export function issueProps(v, prop, ids) {
  const m = v.team;
  const r = v.issue;
  const out = (m.fields ?? []).map((f) => {
    const words = customWords(f, r.custom?.[f.id], m);
    return prop(f.name, words || el("span", { className: "plain", text: "None" }), () => customPick(f, r, ids));
  });
  const e = v.extras;
  if (e?.extras?.gantt) {
    const manual = e.mode === "manual";
    const schedSet = (change) => schedule(r.id, e, change);
    out.push(prop("Schedule", MODE_WORD[e.mode] ?? "Automatic", () => schedSet({ mode: manual ? "automatic" : "manual" })));
    if (manual) {
      out.push(prop("Start", e.start ? x.shortDate(e.start) : "None", () => dateAsk("Start", (d) => schedSet({ start: d }))));
      out.push(prop("Finish", e.finish ? x.shortDate(e.finish) : "None", () => dateAsk("Finish", (d) => schedSet({ finish: d }))));
    } else {
      out.push(prop("Not before", e.notBefore ? x.shortDate(e.notBefore) : "None", () => dateAsk("Not before", (d) => schedSet({ notBefore: d }))));
      out.push(prop("Duration", `${e.duration} working day${e.duration === 1 ? "" : "s"}`, () => durationAsk(e.duration, (n) => schedSet({ duration: n }))));
      if (e.start) out.push(el("div", { className: "pj-prop" }, el("span", { className: "k", text: "Dates" }), el("span", { className: "plain", text: `${x.shortDate(e.start)} to ${x.shortDate(e.finish)}${e.spans ? ", its sub-issues" : ""}` })));
    }
  }
  return out;
}

// the team's own fields of several picked issues: what they agree on, or mixed
export function customProps(m, rows, prop) {
  return (m.fields ?? []).map((f) => {
    const all = new Map(rows.map((r) => [JSON.stringify(r.custom?.[f.id] ?? null), r.custom?.[f.id] ?? null]));
    const mixed = all.size > 1, now = mixed ? undefined : [...all.values()][0];
    const line = prop(f.name, mixed ? "Mixed" : customWords(f, now, m) || el("span", { className: "plain", text: "None" }),
      () => customPick(f, { team: m.id, custom: { [f.id]: now } }, rows.map((r) => r.id)));
    if (mixed) { line.classList.add("mixed"); line.querySelector(".v").title = `${f.name}: mixed: ${[...all.values()].map((v) => customWords(f, v, m) || "none").join(", ")}`; }
    return line;
  });
}

// loops, too-early starts and cross-team lateness, above the description
export function issueNotes(v) {
  const e = v.extras;
  if (!e) return [];
  const out = [];
  if (e.aside?.length) out.push(note("This dependency makes a loop: it is set aside until one side is removed."));
  for (const w of e.warnings ?? []) out.push(note(`Starts ${w.days} working day${w.days === 1 ? "" : "s"} before what it follows finishes.`));
  for (const c of e.cross ?? []) out.push(crossNote(c, v.issue.id, () => x.refresh()));
  return out;
}

// one line of a page of them: a symbol and its words, and what can be done
export const slimNote = (text, bad = true) => el("div", { className: `pj-note pj-slim${bad ? " bad" : ""}`, role: "note" }, icon(bad ? "warn" : "info", 16), el("span", { text }));

export function crossNote(c, issue, after, label = "", slim = false) {
  const answer2 = async (accept) => {
    line.remove();
    try { await ask({ do: accept ? "crossAccept" : "crossDismiss", issue, relation: c.relation }); } catch (err) { fail(err); }
    after();
  };
  const text = `${label}${c.text}${c.by ? `: ${c.by} ${c.byTitle}` : ""}`;
  const line = el("div", { className: "pj-cross" }, slim ? slimNote(text, !c.hidden) : c.hidden ? el("c-notice", { text }) : note(text),
    c.hidden ? null : act("Accept", () => answer2(true), { variant: slim ? "secondary" : "primary" }), c.hidden ? null : act("Dismiss", () => answer2(false)));
  return line;
}

// the issue's hours, the timer and logging, under its relations
export function issueTime(v) {
  const e = v.extras;
  if (!e || !(e.extras?.time || e.time.length)) return null;
  return time.issueSection(v);
}

function customWords(f, v, m) {
  if (v === undefined || v === null || v === "") return "";
  const opt = (id) => f.options.find((o) => o.id === id)?.name ?? "";
  if (f.kind === "select") return opt(v);
  if (f.kind === "multiSelect") return (v ?? []).map(opt).join(", ");
  if (f.kind === "person") return m.people.find((q) => q.account === v)?.name ?? v;
  if (f.kind === "checkbox") return v ? "Yes" : "No";
  if (f.kind === "date") return x.shortDate(v);
  // a link is shown as text: the app checked it is http or https, and the
  // page checks again before it would ever be a link
  if (f.kind === "url") return safeUrl(v) ?? "";
  return String(v);
}

export function safeUrl(v) {
  try {
    const u = new URL(String(v));
    return u.protocol === "https:" || u.protocol === "http:" ? u.href : null;
  } catch { return null; }
}

async function customSend(ids, field, value) {
  x.paintRows(ids, (r) => { r.custom = { ...r.custom, [field]: value }; });
  try { await ask({ do: "setCustom", ids, field, value }); } catch (e) { fail(e); }
  x.refresh();
}

function customPick(f, r, ids) {
  const m = x.meta(r.team);
  if (f.kind === "select" || f.kind === "person") {
    const opts = f.kind === "select" ? f.options.map((o) => ({ value: o.id, label: o.name })) : m.people.filter((q) => q.kind !== "guest").map((q) => ({ value: q.account, label: q.name }));
    x.picker(f.name, [{ value: "", label: "None" }, ...opts], { onpick: (val) => customSend(ids, f.id, val || null) });
    return;
  }
  if (f.kind === "multiSelect") {
    const cur = new Set(r.custom?.[f.id] ?? []);
    x.picker(f.name, f.options.map((o) => ({ value: o.id, label: o.name })), { multi: true, current: [...cur], onpick: (val, on) => { if (on) cur.add(val); else cur.delete(val); customSend(ids, f.id, [...cur]); } });
    return;
  }
  if (f.kind === "checkbox") { customSend(ids, f.id, !r.custom?.[f.id]); return; }
  const type = { number: "number", date: "date", url: "url" }[f.kind] ?? "text";
  x.ask1(f.name, field(f.name, { type, value: r.custom?.[f.id] ?? "", autofocus: true }), (val) => customSend(ids, f.id, val), () => customSend(ids, f.id, null));
}

// painted from what was set; the dates that follow from it are the app's
async function schedule(id, held, change) {
  Object.assign(held, change);
  x.draw();
  try {
    const res = await ask({ do: "schedule", id, ...change });
    if (res.snapped) toast(res.reason);
  } catch (e) { fail(e); }
  x.refresh();
}

function dateAsk(title, then) {
  x.ask1(title, field(title, { type: "date", autofocus: true }), (v) => then(v || null), () => then(null));
}

function durationAsk(n, then) {
  x.ask1("Duration in working days", field("Working days", { type: "number", value: String(n), autofocus: true }), (v) => then(Number(v)));
}
