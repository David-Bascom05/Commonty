// Backups (docs/design/device-backups.md): one page from the account menu,
// as Settings is. Every device on the left (computers, phones, old devices,
// Recently deleted), the picked one on the right: back up now with the size
// first, progress, its backups, folders and schedule; a backup browsed and
// files restored from it; a phone's messages read as conversations. Drawn at
// once from what the page and the app hold; the app reads anew behind it and
// says when (commonty-backups), and a running backup says how it goes
// (commonty-backup), never holding the page.
"use strict";

import { el, icon } from "../../kit/dom.js";
import "../../kit/choice.js";
import { invoke, go, toast, fail, here, hasScreen } from "../../app.js";

const ask = (action) => invoke("backups", { action });

// what the app last said, and the page's own place in it
let V = null;
const S = {
  dev: null, tab: "backups", sub: null, panel: null, ask: null, est: null, from: null, starting: null,
  b: { id: null, root: null, names: [], open: new Set(), sel: new Set(), versions: null, q: "", hits: null, note: null, cat: "messages", conv: 0, phone: null },
};
// folders of backups already listed, by backup, root and path: drawn at once again
const listed = new Map();
let page = null;

// sizes and times as the page shows them
export function fmt(b) {
  const a = Math.abs(b ?? 0);
  if (a >= 1e12) return `${(b / 1e12).toFixed(a >= 1e13 ? 0 : 2).replace(/\.?0+$/, "")} TB`;
  if (a >= 1e9) return `${(b / 1e9).toFixed(a >= 1e11 ? 0 : 1)} GB`;
  if (a >= 1e6) return `${(b / 1e6).toFixed(a >= 1e8 ? 0 : 1)} MB`;
  if (a === 0) return "0 KB";
  return `${Math.max(1, Math.round(b / 1e3))} KB`;
}
const speed = (b) => `${b >= 1e9 ? (b / 1e9).toFixed(1) + " GB" : Math.round(b / 1e6) + " MB"}/s`;
export function left(s) {
  const m = Math.round(s / 60);
  if (s < 60) return "Under a minute left";
  if (m < 60) return `About ${m} min left`;
  return `About ${Math.floor(m / 60)} h ${m % 60} min left`;
}
const day = (t) => new Date(t * 1000).toLocaleDateString([], { day: "numeric", month: "short" });
function when(t) {
  const d = new Date(t * 1000);
  const hm = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
  if (d.toDateString() === new Date().toDateString()) return `Today, ${hm}`;
  return `${d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}, ${hm}`;
}
const stamp = (t) => new Date(t * 1000).toLocaleString([], { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
const KIND = { computer: "Computer", folders: "Folders", phone: "Phone" };
const KIND_ICON = { computer: "laptop", folders: "folder", phone: "phone" };

const act = (label, onclick, o = {}) => el("button", { type: "button", className: `act ${o.cls ?? ""}`, title: o.title, ariaLabel: o.title, disabled: Boolean(o.disabled), onclick }, // a small action button sized by the page; c-button is larger
  o.icon ? icon(o.icon) : null, label);
const btn = (label, onclick, o = {}) => el("c-button", { label, variant: o.variant, icon: o.icon, disabled: Boolean(o.disabled), onclick });
const badge = (tone, text) => el("c-badge", { tone, text });
const notice = (tone, text) => el("c-notice", { tone, text });

function devices() { return V?.devices ?? []; }
function device(id) { return devices().find((d) => d.id === id); }
const running = () => V?.job && !V.job.done && !V.job.failed;

// the check column (device-backups.md, Checks)
function checkWords(b) {
  const c = b.check ?? { state: "wait" };
  const how = { full: "Full read-back", added: "New chunks read back", monthly: "Monthly sample", restore: "Restore test" }[c.how] ?? "";
  if (c.state === "ok") return ["green", `Checked ${day(c.when)}`, how];
  if (c.state === "bad") return ["red", "Damaged", `${c.damaged} chunk${c.damaged === 1 ? "" : "s"} lost: the next backup uploads ${c.damaged === 1 ? "it" : "them"} again`];
  if (c.state === "fail") return ["red", "Check failed", `${c.bad} chunk${c.bad === 1 ? "" : "s"} did not match`];
  return ["blue", "Stored", "Not read back yet"];
}

function devStatus(d) {
  const s = el("span", { className: "s" });
  const dot = (cls) => el("span", { className: `dot ${cls}` });
  if (d.here && running()) {
    const j = V.job;
    const pct = j.readTotal ? Math.round((j.read / j.readTotal) * 100) : 0;
    s.append(dot("run"), j.paused || j.powerPaused ? "Paused" : "Backing up", el("span", { className: "data", text: j.phase === 1 ? ` ${pct}%` : "" }));
    return s;
  }
  const list = d.backups ?? [];
  if (!list.length) { s.append(dot(""), "No backups yet"); return s; }
  if (list.some((b) => b.check?.state === "bad")) { s.append(dot("bad"), "One damaged"); return s; }
  const [tone, text] = checkWords(list[0]);
  s.append(dot(tone === "red" ? "bad" : tone === "green" ? "ok" : "wait"), tone === "green" ? text : `${when(list[0].time)}`);
  return s;
}

function devItem(d) {
  return el("button", { type: "button", className: `dev${S.dev === d.id ? " on" : ""}`, dataset: { id: d.id }, onclick: () => pick(d.id) }, // a card, row or tab of this page, not a kit button
    icon(d.kind === "phone" ? "phone" : "laptop"),
    el("span", { className: "w" },
      el("span", { className: "n" }, d.name, d.here ? el("span", { className: "here", text: "This computer" }) : null),
      devStatus(d)));
}

function listPane() {
  const all = devices();
  const groups = [["Computers", all.filter((d) => !d.old && d.kind !== "phone")], ["Phones", all.filter((d) => !d.old && d.kind === "phone")], ["Old devices", all.filter((d) => d.old)]];
  const n = V?.deleted?.length ?? 0;
  return el("aside", { className: "bk-list" },
    el("button", { type: "button", className: "back-link bk-back", onclick: back }, icon("back"), "Back"), // the page's back link, a text link not a button
    ...groups.filter(([, l]) => l.length).flatMap(([t, l]) => [el("span", { className: "group", text: t }), ...l.map(devItem)]),
    V ? null : el("p", { className: "bk-wait", text: "Reading your backups" }),
    el("span", { className: "grow" }), el("span", { className: "rule" }),
    el("button", { type: "button", className: `dev small${S.dev === "deleted" ? " on" : ""}`, onclick: () => pick("deleted") }, // a card, row or tab of this page, not a kit button
      icon("trash"), el("span", { className: "w" }, el("span", { className: "n", text: "Recently deleted" })), el("span", { className: "count", text: n ? String(n) : "" })));
}

function pick(id) {
  Object.assign(S, { dev: id, sub: null, ask: null, tab: "backups", panel: S.dev === id ? S.panel : null });
  draw();
}

// the device's backups table
function backupRow(d, b) {
  const [tone, text, why] = checkWords(b);
  const pinned = Boolean(b.pinned);
  const row = el("div", { className: "br", dataset: { id: b.id } },
    el("span", { className: "when" }, icon(KIND_ICON[b.kind] ?? "laptop"),
      el("span", {}, when(b.time), pinned ? badge("blue", "Kept") : null, el("span", { className: "sub", text: b.how === "scheduled" ? "Scheduled" : "On demand" }))),
    el("span", { className: "kind", text: KIND[b.kind] ?? b.kind }),
    el("span", { className: "r", text: fmt(b.size) }),
    el("span", { className: "r", text: b.frees == null ? "–" : fmt(b.frees) }),
    el("span", { className: "chk" }, el("span", {}, badge(tone, text), b.live ? badge("grey", "Taken live") : null), el("span", { className: "why", text: why })),
    el("span", { className: "acts" },
      d.kind === "phone" || b.roots?.length || b.kind !== "computer" ? act("Browse", () => browse(b.id)) : null,
      act("", () => pin(b, !pinned), { cls: `sq${pinned ? " on" : ""}`, icon: "pin", title: pinned ? "Kept: click to let it be thinned" : "Keep this backup" }),
      act("", () => { S.ask = b.id; draw(); }, { cls: "sq", icon: "trash", title: "Delete" })));
  if (S.ask !== b.id) return [row];
  const frees = b.frees == null ? "It waits 30 days in Recently deleted." : `Frees ${fmt(b.frees)} in 30 days.`;
  return [row, el("div", { className: "ask" }, el("span", { className: "q", text: `Delete ${d.name}, ${when(b.time)}? ${frees}` }),
    act("Cancel", () => { S.ask = null; draw(); }), act("Delete", () => del(b), { cls: "danger" }))];
}

function uploadingRow() {
  const j = V.job;
  const pct = j.readTotal ? Math.round((j.read / j.readTotal) * 100) : 0;
  return el("div", { className: "br" },
    el("span", { className: "when" }, icon("folder"), el("span", {}, "Now", el("span", { className: "sub", text: "On demand" }))),
    el("span", { className: "kind", text: KIND[j.kind] ?? "" }), el("span", { className: "r", text: fmt(j.readTotal) }), el("span", { className: "r", text: "–" }),
    el("span", { className: "chk" }, el("span", {}, badge("blue", "Uploading")), el("span", { className: "why", text: `${pct}% read` })),
    el("span", { className: "acts" }));
}

function backupTable(d) {
  const list = d.backups ?? [];
  const up = d.here && running();
  if (!list.length && !up) return el("div", { className: "card" }, el("p", { className: "empty", text: "No backups yet." }));
  return el("div", { className: "card btable" },
    el("div", { className: "bh" }, el("span", { text: "Taken" }), el("span", { className: "kind", text: "Kind" }), el("span", { className: "r", text: "Size" }),
      el("span", { className: "r", text: "New" }), el("span", { text: "Check" }), el("span")),
    up ? uploadingRow() : null, ...list.flatMap((b) => backupRow(d, b)));
}

async function pin(b, on) {
  b.pinned = on;
  draw();
  try { V = await ask({ do: "pin", id: b.id, on }); draw(); } catch (e) { b.pinned = !on; draw(); fail(e); }
}

async function del(b) {
  S.ask = null;
  for (const d of devices()) d.backups = (d.backups ?? []).filter((x) => x !== b);
  draw();
  try { V = await ask({ do: "delete", id: b.id }); toast("Moved to Recently deleted"); draw(); } catch (e) { fail(e); refresh(); }
}

// the size first (device-backups.md, The size first)
function sizePanel() {
  const z = S.est;
  const head = el("h2", { text: "Back up this computer now" });
  if (!z) return el("div", { className: "panel" }, head, el("div", { className: "figs" }, ...["Used", "Likely stored", "Of your storage", "Left after"].map((k) => el("div", { className: "fig" }, el("span", { className: "k", text: k }), el("span", { className: "v est", text: "…" })))),
    el("div", { className: "row" }, el("span", { className: "eta est", text: "Estimating" }), el("span", { className: "grow" }), btn("Cancel", closePanel, { variant: "secondary" })));
  const short = z.short > 0;
  const pct = (x) => `${Math.max(0, Math.min(100, (x / Math.max(1, z.limit)) * 100)).toFixed(2)}%`;
  const fig = (k, v, cls = "") => el("div", { className: `fig ${cls}` }, el("span", { className: "k", text: k }), el("span", { className: "v", text: v }));
  return el("div", { className: "panel" }, head,
    el("div", { className: "disks" }, ...z.folders.map((f) => el("span", { className: "d" }, icon("check", 16), icon("folder"), el("span", { className: "nm", text: f }), el("span", { className: "what", text: "Folder" })))),
    z.fullDiskAccess ? notice("warn", `${z.unreadable} items could not be read. Give Commonty Full Disk Access in System Settings, Privacy & Security, then try again.`) : null,
    el("div", { className: "figs" }, fig("Used", fmt(z.used)), fig("Likely stored", fmt(z.likely)), fig(`Of your ${fmt(z.limit)}`, fmt(z.takes)),
      fig(short ? "Short by" : "Left after", fmt(short ? z.short : z.leftAfter), short ? "short" : "")),
    el("div", { className: "meter" }, el("span", { className: "a", style: `width:${pct(z.stored)}` }), el("span", { className: `b${short ? " over" : ""}`, style: `width:${short ? `calc(100% - ${pct(z.stored)})` : pct(z.takes)}` })),
    el("div", { className: "meter-key" }, el("span", {}, el("i", { className: "a" }), `Stored now ${fmt(z.stored)}`), el("span", {}, el("i", { className: `b${short ? " over" : ""}` }), "This backup"), el("span", {}, el("i"), "Free")),
    short ? notice("warn", `Not enough room: ${fmt(z.short)} short.`) : null,
    S.starting ? el("div", { className: "ask" }, el("span", { className: "q", text: S.starting }), act("Cancel", () => { S.starting = null; draw(); }), act("Back up anyway", () => start(true), { cls: "save" }))
      : el("div", { className: "row" }, el("span", { className: "grow" }), btn("Change folders", () => { S.tab = "folders"; S.panel = null; draw(); }, { variant: "secondary" }),
        btn("Cancel", closePanel, { variant: "secondary" }), btn("Start", () => start(false), { disabled: short })));
}

function closePanel() { S.panel = null; S.starting = null; draw(); }

// nothing is taken before the member has seen and confirmed which folders:
// with none chosen, "Back up now" asks first and starts nothing
async function sizeFirst() {
  const d = device(S.dev);
  if (d?.here && !(d.folders?.length)) return chooseFirst();
  Object.assign(S, { panel: "size", tab: "backups", est: null, starting: null });
  draw();
  try { S.est = await ask({ do: "estimate" }); } catch (e) { S.panel = null; fail(e); }
  draw();
}

async function chooseFirst() {
  Object.assign(S, { panel: "choose", tab: "backups", est: null, starting: null, pick: new Set(), suggest: null });
  draw();
  try { S.suggest = (await ask({ do: "suggest" })).folders; } catch (e) { S.panel = null; fail(e); }
  draw();
}

async function useChosen() {
  try {
    V = await ask({ do: "chooseFolders", paths: [...S.pick] });
    S.panel = null;
    await sizeFirst();
  } catch (e) { fail(e); }
}

async function otherFolders() {
  await addFolders();
  const d = device(S.dev);
  if (d?.folders?.length) { S.panel = null; await sizeFirst(); }
}

function choosePanel() {
  const list = S.suggest;
  const rows = (list ?? []).map((f) => {
    const box = el("input", { type: "checkbox", ariaLabel: f.path, checked: S.pick.has(f.path), // inline in a row, where c-check/c-field/c-search would add their own label and height
      onchange: (e) => { if (e.target.checked) S.pick.add(f.path); else S.pick.delete(f.path); draw(); } });
    return el("label", { className: "d" }, box, icon("folder"), el("span", { className: "nm", text: f.path }), el("span", { className: "what", text: fmt(f.size) }));
  });
  return el("div", { className: "panel" }, el("h2", { text: "Which folders should be backed up?" }),
    el("p", { className: "sub", text: "Nothing is backed up until you choose. You will see the size before anything starts." }),
    !list ? el("p", { className: "est", text: "Looking at your folders" }) : el("div", { className: "disks" }, ...rows),
    el("div", { className: "row" }, el("span", { className: "grow" }),
      btn("Cancel", closePanel, { variant: "secondary" }),
      btn("Other folders", otherFolders, { variant: "secondary", icon: "plus" }),
      btn("Continue", useChosen, { disabled: !S.pick.size })));
}

async function start(confirm) {
  try {
    const r = await ask({ do: "start", confirm });
    if (r.ask) { S.starting = r.ask; draw(); return; }
    V = r;
    Object.assign(S, { panel: "run", starting: null });
    draw();
  } catch (e) { fail(e); }
}

// a running backup (device-backups.md, While it runs)
function jobInner(j) {
  const reading = 1;
  const f = j.phase < reading ? 0 : j.phase > reading ? 1 : j.readTotal ? j.read / j.readTotal : 0;
  const uf = j.uploadTotal ? Math.min(1, j.uploaded / j.uploadTotal) : j.phase > reading ? 1 : 0;
  const held = j.paused || j.powerPaused;
  const eta = held ? el("span", { className: "eta est", text: j.powerPaused && !j.paused ? "Paused: battery under 20%" : "Paused" })
    : j.left === "estimating" || j.phase !== reading ? el("span", { className: "eta est", text: j.phase > reading ? j.phases[j.phase] : "Estimating" })
    : el("span", { className: "eta", text: left(j.left) });
  const pause = act(j.paused ? "Resume" : "Pause", () => pauseJob(!j.paused), { icon: j.paused ? "play" : "pause" });
  const bar = (lab, of, frac, sp, cls = "") => el("div", { className: `bar ${cls}${held ? " paused" : ""}` },
    el("div", { className: "top" }, el("span", { className: "lab", text: lab }), el("span", { className: "of", text: of })),
    el("div", { className: "track", role: "progressbar", ariaValueNow: String(Math.round(frac * 100)), ariaLabel: lab }, el("div", { className: "fill", style: `width:${(frac * 100).toFixed(1)}%` })),
    el("div", { className: "sp" }, el("span", { text: sp })));
  return [
    el("div", { className: "row" }, el("h2", { text: "Backing up this computer" }), el("span", { className: "grow" }), eta, pause),
    j.resumed ? notice("ok", "This backup went on by itself after you unlocked.") : null,
    el("div", { className: "phases" }, ...j.phases.map((p, i) => el("span", { className: `phase ${i < j.phase ? "done" : i === j.phase ? "now" : ""}`, text: p }))),
    el("div", { className: "bars" },
      bar("Read", `${fmt(j.read)} of ${fmt(j.readTotal)}`, f, j.phase === reading && !held ? speed(j.readSpeed) : "–"),
      bar("Uploaded", `${fmt(j.uploaded)} of ${j.phase === reading ? "~" : ""}${fmt(j.uploadTotal)} new`, uf, j.phase === reading && !held ? speed(j.uploadSpeed) : "–", "up")),
    el("div", { className: "vols" }, el("span", { className: `vol ${j.phase > reading ? "done" : "now"}`, text: `${(j.files ?? 0).toLocaleString()} of ${(j.filesTotal ?? 0).toLocaleString()} files` })),
  ];
}

// only what the read-back did is said: matched, found damage, or did not run
function readNotice(j) {
  const c = j.checked ?? { state: "wait" };
  const base = `Backup done: ${fmt(j.uploadTotal)} new`;
  if (c.state === "ok") return notice("ok", `${base}, read back and matched.`);
  if (c.state === "bad") return notice("warn", `${base}, but ${c.bad} chunk${c.bad === 1 ? "" : "s"} did not match on read-back: the next backup uploads ${c.bad === 1 ? "it" : "them"} again.`);
  return notice("warn", `${base} and stored. Not read back yet: it will be checked later.`);
}

function jobPanel() {
  const j = V.job;
  if (j.failed) {
    return el("div", { className: "panel" }, notice("warn", j.failed === "Stopped" ? "Stopped. What was uploaded is kept: the next backup skips it." : `Stopped: ${j.failed}. What was uploaded is kept.`),
      el("div", { className: "row" }, el("span", { className: "grow" }), btn("Close", dismiss, { variant: "secondary" }), btn("Try again", () => { dismiss(); sizeFirst(); }, { icon: "retry" })));
  }
  if (j.done) {
    const skipped = j.skipped?.length ?? 0;
    return el("div", { className: "panel" }, readNotice(j),
      skipped ? notice("warn", `${skipped} item${skipped === 1 ? "" : "s"} left out: ${j.skipped.slice(0, 3).map((s) => `${s.path} (${s.why})`).join(", ")}${skipped > 3 ? ", …" : ""}`) : null,
      el("div", { className: "row" }, el("span", { className: "grow" }), btn("Browse", () => { dismiss(); browse(j.done); }, { variant: "secondary" }), btn("Close", dismiss, { variant: "secondary" })));
  }
  return el("div", { className: "panel", id: "bk-job" }, ...jobInner(j));
}

async function pauseJob(pause) {
  try { const j = await ask({ do: pause ? "pause" : "resume" }); V.job = j; draw(); } catch (e) { fail(e); }
}

async function dismiss() {
  S.panel = null;
  try { V = await ask({ do: "dismiss" }); } catch { /* a new one started */ }
  draw();
}

function statePanel(d) {
  if (!d.here) return null;
  if (V?.job) return jobPanel();
  if (S.panel === "size") return sizePanel();
  if (S.panel === "choose") return choosePanel();
  return null;
}

// Folders and Schedule
function foldersTab(d) {
  const sizes = new Map((S.est?.folders ?? []).map((f) => [f, null]));
  const list = d.folders?.length ? d.folders : [];
  return [
    el("div", { className: "sect-head" }, el("h2", { className: "sect-title", text: "Folders" }),
      d.here ? el("span", { className: "buttons" }, btn("Add folders", addFolders, { variant: "secondary", icon: "plus" }), btn("Back up now", sizeFirst, { disabled: running() })) : null),
    el("div", { className: "card" }, ...list.map((p) => el("div", { className: "frow chosen" }, icon("check", 16), icon("folder"), el("span", { className: "p", text: p }), el("span", { className: "sz", text: sizes.get(p) ?? "" }),
      d.here ? act("Remove", () => setting(d, { removeFolder: p })) : null)),
    list.length ? null : el("p", { className: "empty", text: d.here ? "No folders yet: nothing is backed up until you choose which folders." : "No folders yet." })),
  ];
}

async function addFolders() {
  try { V = await ask({ do: "addFolders" }); draw(); } catch (e) { fail(e); }
}

async function setting(d, change) {
  try { V = await ask({ do: "settings", device: d.id, change }); draw(); } catch (e) { fail(e); refresh(); }
}

const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

// retention as the engine plans it (core/backup retention.rs), to show what a choice frees
function thinned(keep, list) {
  if (keep.all || !list.length) return [];
  const order = [...list].sort((a, b) => b.time - a.time);
  const kept = order.map(() => false);
  kept[0] = true;
  const checked = order.findIndex((b) => b.check?.how === "full" && b.check?.state === "ok");
  if (checked >= 0) kept[checked] = true;
  order.forEach((b, i) => { if (b.pinned || (b.how === "demand" && keep.onDemand)) kept[i] = true; });
  const counted = order.map((_, i) => i).filter((i) => !(order[i].how === "demand" && keep.onDemand));
  counted.slice(0, keep.newest).forEach((i) => { kept[i] = true; });
  const bucket = (n, key) => { let last = null, taken = 0; for (const i of counted) { if (taken >= n) break; const k = key(order[i].time); if (k !== last) { kept[i] = true; last = k; taken++; } } };
  bucket(keep.weekly, (t) => Math.floor((t / 86400 + 3) / 7));
  bucket(keep.monthly, (t) => { const d = new Date(t * 1000); return d.getUTCFullYear() * 12 + d.getUTCMonth(); });
  return order.filter((_, i) => !kept[i]);
}

function schedTab(d) {
  const phone = d.kind === "phone";
  const s = d.schedule ?? { on: false, freq: "weekly", day: 6, hour: 2 };
  const save = (patch) => setting(d, { schedule: { ...s, ...patch, tzMinutes: -new Date().getTimezoneOffset() } });
  const sel = (label, list, value, onchange) => {
    const x = el("select", { className: "sel", ariaLabel: label }, ...list.map(([v, t]) => el("option", { value: String(v), text: t, selected: v === value }))); // a compact inline list on a schedule line; c-select is a labelled block
    x.addEventListener("change", () => onchange(Number(x.value)));
    return x;
  };
  const toggle = el("c-toggle", { label: phone ? "Back up when charging on Wi-Fi" : "Back up on a schedule" });
  toggle.checked = s.on;
  toggle.addEventListener("change", (e) => save({ on: e.detail }));
  const freq = el("c-choice", { options: [{ value: "weekly", label: "Weekly" }, { value: "daily", label: "Daily" }], value: s.freq });
  freq.addEventListener("change", (e) => save({ freq: e.detail }));
  const hours = Array.from({ length: 24 }, (_, h) => [h, `${String(h).padStart(2, "0")}:00`]);
  const sched = el("div", { className: "panel" },
    el("div", { className: "sw" }, el("span", { className: "lab", text: phone ? "Back up when charging on Wi-Fi" : "Back up on a schedule" }), toggle),
    s.on && !phone ? freq : null,
    s.on && !phone ? el("div", { className: "line" }, ...(s.freq === "weekly"
      ? [el("span", { className: "lab", text: "Every" }), sel("Day", DAYS.map((t, i) => [i, t]), s.day, (v) => save({ day: v })), el("span", { text: "at" })]
      : [el("span", { className: "lab", text: "Every day at" })]), sel("Hour", hours, s.hour, (v) => save({ hour: v }))) : null);

  const kinds = phone ? ["phone"] : d.system === "macos" ? ["folders"] : ["computer", "folders"];
  // opens on the kind this device actually backs up (its newest backup's), each time another device is picked
  if (S.keepDev !== d.id || !kinds.includes(S.keepKind)) {
    const newest = [...(d.backups ?? [])].sort((a, b) => b.time - a.time).find((b) => kinds.includes(b.kind));
    S.keepKind = newest?.kind ?? (kinds.includes("folders") ? "folders" : kinds[0]);
    S.keepDev = d.id;
  }
  const k = d.keep?.[S.keepKind] ?? { all: false, newest: 4, weekly: 0, monthly: 12, onDemand: true };
  const saveKeep = (patch) => setting(d, { keep: [S.keepKind, { ...k, ...patch }] });
  const list = (d.backups ?? []).filter((b) => b.kind === S.keepKind);
  const now = thinned(k, list);
  const kindSel = kinds.length > 1 ? (() => {
    const x = el("select", { className: "sel", ariaLabel: "Kind of backup" }, ...kinds.map((v) => el("option", { value: v, text: `${KIND[v]} backups`, selected: v === S.keepKind }))); // a compact inline list on a schedule line; c-select is a labelled block
    x.addEventListener("change", () => { S.keepKind = x.value; draw(); });
    return x;
  })() : null;
  const mode = el("c-choice", { options: [{ value: "some", label: "Thin out old backups" }, { value: "all", label: "Keep everything" }], value: k.all ? "all" : "some" });
  mode.addEventListener("change", (e) => saveKeep({ all: e.detail === "all" }));
  const num = (key, label, unit) => {
    const x = el("input", { className: "numin", type: "number", min: "0", max: "999", value: String(k[key]), disabled: k.all, ariaLabel: label }); // inline in a row, where c-check/c-field/c-search would add their own label and height
    x.addEventListener("change", () => saveKeep({ [key]: Math.max(0, Math.min(999, Number(x.value) || 0)) }));
    return el("div", { className: `line${k.all ? " off" : ""}` }, el("span", { className: "lab", text: label }), x, unit ? el("span", { text: unit }) : null);
  };
  const frees = now.reduce((a, b) => a + (b.frees ?? 0), 0);
  const effect = now.length ? el("div", { className: "effect frees" }, `Frees `, el("span", { className: "v", text: fmt(frees) }), ` (${now.length} backup${now.length === 1 ? "" : "s"})`)
    : el("div", { className: "effect", text: "No change" });
  const demand = el("c-toggle", { label: "Keep backups taken on demand until deleted" });
  demand.checked = k.onDemand;
  demand.addEventListener("change", (e) => saveKeep({ onDemand: e.detail }));
  const keep = el("div", { className: "panel" },
    el("div", { className: "row" }, el("h2", { text: "Keep" }), el("span", { className: "grow" }), kindSel),
    mode,
    el("div", { className: "cols2" },
      el("div", {}, num("newest", "Newest", ""), num("weekly", "Then one a week for", "weeks"), num("monthly", "Then one a month for", "months")),
      el("div", { className: "keep-side" }, effect, el("div", { className: "sw" }, el("span", { className: "lab", text: "Keep backups taken on demand until deleted" }), demand))));
  return [sched, keep];
}

function deviceView() {
  const d = device(S.dev);
  if (!d) return [el("div", { className: "bk-head" }, el("div", { className: "t" }, el("h1", { text: "Backups" })))];
  const computer = d.kind !== "phone";
  const buttons = [];
  if (d.here) buttons.push(btn(computer ? "Back up this computer now" : "Back up this phone now", sizeFirst, { icon: "upload", disabled: Boolean(running()) || S.panel === "size" }));
  if (computer && d.system !== "macos" && !d.old) buttons.push(btn("Make a restore USB", makeUsb, { variant: "secondary", icon: "usb" }));
  if (d.old && d.backups?.length) buttons.push(btn("Delete all backups", () => { S.ask = "all"; draw(); }, { variant: "secondary", icon: "trash" }));
  const tabList = d.old ? [] : !computer ? [["backups", "Backups"], ["schedule", "Schedule"]]
    : d.system === "macos" || d.here ? [["backups", "Backups"], ["folders", "Folders"], ["schedule", "Schedule"]] : [["backups", "Backups"], ["schedule", "Schedule"]];
  const tab = tabList.some(([k]) => k === S.tab) ? S.tab : "backups";
  const tabs = el("c-tabs", { tabs: tabList.map(([key, label]) => ({ key, label })), active: tab });
  tabs.addEventListener("change", (e) => { S.tab = e.detail; draw(); });
  let body = [];
  if (tab === "backups") body = [statePanel(d), backupTable(d)];
  if (tab === "folders") body = foldersTab(d);
  if (tab === "schedule") body = schedTab(d);
  const all = d.backups ?? [];
  const delAll = S.ask === "all" ? el("div", { className: "card" }, el("div", { className: "ask" },
    el("span", { className: "q", text: `Delete all ${all.length} backups of ${d.name}? They wait 30 days in Recently deleted.` }),
    act("Cancel", () => { S.ask = null; draw(); }), act("Delete all", () => delAll_(d), { cls: "danger" }))) : null;
  return [
    el("div", { className: "bk-head" },
      el("div", { className: "t" }, el("h1", {}, d.name, d.here ? badge("green", "This computer") : null, d.old ? badge("grey", "Removed") : null), el("span", { className: "meta", text: d.meta || (d.kind === "phone" ? "Phone" : "") })),
      el("div", { className: "buttons" }, ...buttons)),
    d.kind === "phone" ? el("p", { className: "honest", text: "Photos, files, contacts, messages, calls and the app list. Apps' own data and settings stay on the phone." }) : null,
    V?.settingsError ? notice("warn", `${V.settingsError}. Nothing was changed; it is tried again by itself.`) : null,
    delAll, tabList.length ? tabs : null, ...body,
  ];
}

function makeUsb() {
  if (hasScreen("restoreUsb")) go("restoreUsb", { from: S.dev });
  else toast("Making a restore USB is not in this version of the app yet");
}

async function delAll_(d) {
  S.ask = null;
  const list = [...(d.backups ?? [])];
  d.backups = [];
  draw();
  try { for (const b of list) V = await ask({ do: "delete", id: b.id }); toast("Moved to Recently deleted"); } catch (e) { fail(e); }
  draw();
}

function deletedView() {
  const list = V?.deleted ?? [];
  const rows = list.map((x) => el("div", { className: "br del" },
    el("span", { className: "when" }, icon("laptop"), el("span", {}, x.name, el("span", { className: "sub", text: when(x.time) }))),
    el("span", { className: "chk" }, badge(x.daysLeft < 10 ? "amber" : "grey", `${x.daysLeft} day${x.daysLeft === 1 ? "" : "s"} left`)),
    el("span", { className: "acts" }, act("Restore", () => undelete(x)))));
  return [
    el("div", { className: "bk-head" }, el("div", { className: "t" }, el("h1", { text: "Recently deleted" }))),
    list.length ? el("div", { className: "card btable deleted" },
      el("div", { className: "bh" }, el("span", { text: "Device" }), el("span", { text: "Left" }), el("span")), ...rows)
      : el("div", { className: "card" }, el("p", { className: "empty", text: "Nothing deleted." })),
  ];
}

async function undelete(x) {
  V.deleted = V.deleted.filter((y) => y !== x);
  draw();
  try { V = await ask({ do: "undelete", id: x.id }); toast("Restored"); draw(); } catch (e) { fail(e); refresh(); }
}

// browsing one backup
function findBackup(id) {
  for (const d of devices()) { const b = (d.backups ?? []).find((x) => x.id === id); if (b) return [d, b]; }
  return [device(S.dev), null];
}

function browse(id) {
  Object.assign(S.b, { id, root: null, names: [], open: new Set(), sel: new Set(), versions: null, q: "", hits: null, note: null, phone: null });
  S.sub = "browse";
  const [d] = findBackup(id);
  if (d) S.dev = d.id;
  draw();
  if (d?.kind === "phone") return loadPhone();
  load(id, null, []);
}

const key = (id, root, names) => JSON.stringify([id, root, names]);

async function load(id, root, names) {
  const k = key(id, root, names);
  try {
    const r = await ask(root === null ? { do: "browse", id } : { do: "browse", id, root, names });
    listed.set(k, r);
    if (root === null && S.b.id === id && S.b.root === null && r.roots?.length) {
      S.b.root = 0;
      S.b.open.add(key(id, 0, []));
      load(id, 0, []);
    }
  } catch (e) { listed.set(k, { error: String(e) }); }
  if (S.sub === "browse") draw();
}

function openDir(root, names) {
  Object.assign(S.b, { root, names, sel: new Set(), versions: null, note: null });
  for (let i = 0; i <= names.length; i++) S.b.open.add(key(S.b.id, root, names.slice(0, i)));
  draw();
  if (!listed.has(key(S.b.id, root, names))) load(S.b.id, root, names);
}

function treePane(id) {
  const roots = listed.get(key(id, null, []))?.roots ?? [];
  const rows = [];
  const walk = (root, names, label, depth) => {
    const on = S.b.root === root && JSON.stringify(S.b.names) === JSON.stringify(names);
    rows.push(el("button", { type: "button", className: `tr${on ? " on" : ""}`, style: `--depth:${depth}`, onclick: () => openDir(root, names) }, icon("folder", 16), el("span", { className: "label", text: label }))); // a card, row or tab of this page, not a kit button
    if (!S.b.open.has(key(id, root, names))) return;
    for (const e of listed.get(key(id, root, names))?.entries ?? []) if (e.dir) walk(root, [...names, e.name], e.name, depth + 1);
  };
  roots.forEach((r) => walk(r.root, [], r.path, 0));
  return el("div", { className: "card tree" }, ...rows);
}

function browseView() {
  const [d, b] = findBackup(S.b.id);
  if (!b) return [el("button", { type: "button", className: "back-link", onclick: () => { S.sub = null; draw(); } }, icon("back"), d?.name ?? "Back")]; // the page's back link, a text link not a button
  if (d.kind === "phone") return phoneBrowse(d, b);
  const [, text] = checkWords(b);
  const search = el("input", { type: "search", placeholder: `Search ${d.name}'s backups`, value: S.b.q, ariaLabel: "Search backups" }); // inline in a row, where c-check/c-field/c-search would add their own label and height
  search.addEventListener("input", () => findAll(search.value));
  const pickB = el("select", { className: "sel", ariaLabel: "Backup" }, ...(d.backups ?? []).map((x) => el("option", { value: x.id, text: `${when(x.time)} · ${KIND[x.kind]}`, selected: x.id === b.id }))); // a compact inline list on a schedule line; c-select is a labelled block
  pickB.addEventListener("change", () => browse(pickB.value));
  const head = [
    el("button", { type: "button", className: "back-link", onclick: () => { S.sub = null; draw(); } }, icon("back"), d.name), // the page's back link, a text link not a button
    el("div", { className: "bk-head" }, el("div", { className: "t" }, el("h1", { text: when(b.time) }), el("span", { className: "meta", text: `${KIND[b.kind]} · ${fmt(b.size)} · ${text}` })),
      el("div", { className: "buttons" }, el("label", { className: "findall" }, icon("search", 16), search), pickB)),
  ];
  if (S.b.q.trim()) return [...head, searchHits()];
  const here = listed.get(key(b.id, S.b.root, S.b.names));
  const crumbs = el("span", { className: "crumbs" }, ...[listed.get(key(b.id, null, []))?.roots?.[S.b.root]?.path ?? "", ...S.b.names].flatMap((p, i) => [i ? el("span", { className: "sep", text: "/" }) : null, el("span", { text: p })]));
  const sel = S.b.sel;
  const restoreHere = d.here;
  const picks = () => [...sel].map((n) => [...S.b.names, n]);
  const bar = S.b.note ? el("div", { className: "fbar" }, notice(S.b.note[0], S.b.note[1]), act("OK", () => { S.b.note = null; draw(); }))
    : sel.size ? el("div", { className: "fbar" }, el("span", { className: "picked", text: `${sel.size} picked` }),
      restoreHere ? act("Restore to where it was", () => restore("origin", picks()), { cls: "save" }) : null,
      act("Save to folder", () => restore("folder", picks())), act("Save to Files", () => restore("files", picks())),
      sel.size === 1 ? act(S.b.versions ? "Hide versions" : "Versions", () => versions(picks()[0]), { icon: "clock" }) : null,
      el("span", { className: "grow" }), act("Clear", () => { S.b.sel = new Set(); S.b.versions = null; draw(); }))
    : el("div", { className: "fbar" }, crumbs);
  const rows = [];
  for (const e of here?.entries ?? []) {
    if (e.dir) {
      // a folder can be ticked for restore as a file is; its name opens it
      const onDir = sel.has(e.name);
      const tick = el("input", { type: "checkbox", checked: onDir, ariaLabel: `${e.name} (folder)`, // inline in a row, where c-check/c-field/c-search would add their own label and height
        onclick: (ev) => { ev.stopPropagation(); if (onDir) sel.delete(e.name); else sel.add(e.name); S.b.versions = null; S.b.note = null; draw(); } });
      rows.push(el("div", { className: `fr${onDir ? " on" : ""}` }, tick,
        el("span", { className: "fn dir", onclick: () => openDir(S.b.root, [...S.b.names, e.name]) }, icon("folder"), el("span", { text: e.name })), el("span", { className: "d" }), el("span", { className: "s" })));
      continue;
    }
    const on = sel.has(e.name);
    rows.push(el("div", { className: `fr${on ? " on" : ""}`, onclick: () => { if (on) sel.delete(e.name); else sel.add(e.name); S.b.versions = null; S.b.note = null; draw(); } },
      el("input", { type: "checkbox", tabIndex: -1, checked: on, ariaLabel: e.name }), el("span", { className: "fn" }, icon("file"), el("span", { text: e.name })), // inline in a row, where c-check/c-field/c-search would add their own label and height
      el("span", { className: "d", text: stamp(e.mtime) }), el("span", { className: "s", text: fmt(e.size) })));
    if (on && S.b.versions && sel.size === 1) rows.push(versionsBlock(e.name, restoreHere));
  }
  const empty = !here ? "Reading this folder" : here.error ? here.error : "Empty folder.";
  return [...head, el("div", { className: "browse" }, treePane(b.id),
    el("div", { className: "card ftab" }, bar, el("div", { className: "fh" }, el("span"), el("span", { text: "Name" }), el("span", { text: "Modified" }), el("span", { text: "Size" })),
      ...(rows.length ? rows : [el("p", { className: "empty", text: empty })])))];
}

async function versions(names) {
  if (S.b.versions) { S.b.versions = null; draw(); return; }
  S.b.versions = { list: null };
  draw();
  try { S.b.versions = { list: (await ask({ do: "versions", id: S.b.id, root: S.b.root, names })).versions }; } catch (e) { S.b.versions = null; fail(e); }
  draw();
}

function versionsBlock(name, restoreHere) {
  const list = S.b.versions?.list;
  return el("div", { className: "fx" }, el("span", { className: "vh", text: `Versions of ${name}` }),
    ...(list ?? []).map((v) => el("div", { className: "vr" }, el("span", { text: `${when(v.time)}${v.id === S.b.id ? " · this backup" : ""}` }), el("span", { className: "r", text: fmt(v.size) }),
      el("span", { className: "acts" }, restoreHere ? act("Restore", () => restore("origin", [[...S.b.names, name]], v)) : null,
        act("Save to folder", () => restore("folder", [[...S.b.names, name]], v)), act("Save to Files", () => restore("files", [[...S.b.names, name]], v))))),
    list ? null : el("span", { className: "vr", text: "Looking through every backup" }));
}

async function restore(to, picks, version) {
  const n = picks.length;
  const words = `${n} ${n === 1 ? "item" : "items"}`;
  S.b.note = ["wait", `Restoring ${words}…`];
  draw();
  try {
    const r = await ask({ do: "restore", id: version?.id ?? S.b.id, root: version?.root ?? S.b.root, picks, to });
    if (r.cancelled) { S.b.note = null; draw(); return; }
    const files = `${r.files} ${r.files === 1 ? "file" : "files"}`;
    const skipped = r.skipped ? ` ${r.skipped} could not be written.` : "";
    S.b.note = [r.skipped ? "warn" : "ok", to === "origin" ? `Restored ${files} to where ${r.files === 1 ? "it was" : "they were"}.${skipped}`
      : to === "files" ? `Saved ${files} to Files, in “Restored”.${skipped}` : `Saved ${files} to ${r.where}.${skipped}`];
    S.b.sel = new Set();
    S.b.versions = null;
  } catch (e) { S.b.note = ["warn", String(e)]; }
  draw();
}

let searchTimer = 0;
function findAll(q) {
  S.b.q = q;
  clearTimeout(searchTimer);
  if (!q.trim()) { S.b.hits = null; draw(); return; }
  searchTimer = setTimeout(async () => {
    const [d] = findBackup(S.b.id);
    try { const r = await ask({ do: "search", device: d.id, q }); if (S.b.q === q) S.b.hits = r.hits; } catch (e) { fail(e); }
    draw();
  }, 300);
  draw();
}

function searchHits() {
  const hits = S.b.hits;
  const times = new Map(devices().flatMap((d) => (d.backups ?? []).map((b) => [b.id, b.time])));
  return el("div", { className: "card hits" },
    el("div", { className: "bhit hh" }, el("span", { text: "Path" }), el("span", { text: "Backup" }), el("span", { className: "s", text: "Size" }), el("span")),
    ...(hits ?? []).map((h) => el("div", { className: "bhit" }, el("span", { className: "p", text: h.path }), el("span", { className: "d", text: when(times.get(h.id) ?? 0) }), el("span", { className: "s", text: fmt(h.size) }),
      act("Open", () => openHit(h)))),
    hits === null ? el("p", { className: "empty", text: "Searching" }) : hits.length ? null : el("p", { className: "empty", text: `Nothing named “${S.b.q}”.` }));
}

function openHit(h) {
  const names = h.names.slice(0, -1);
  Object.assign(S.b, { id: h.id, q: "", hits: null });
  if (!listed.has(key(h.id, null, []))) load(h.id, null, []);
  openDir(h.root, names);
  S.b.sel = new Set([h.names.at(-1)]);
  versions([...names, h.names.at(-1)]);
}

// a phone's backup: categories, messages as conversations
const CATS = [["photos", "Photos", "photos"], ["files", "Files", "folder"], ["contacts", "Contacts", "person"], ["calls", "Call log", "call"], ["messages", "Messages", "chat"], ["apps", "Apps", "apps"]];

async function loadPhone() {
  try { S.b.phone = await ask({ do: "phone", id: S.b.id, cat: S.b.cat }); } catch (e) { S.b.phone = { error: String(e), counts: {}, items: [] }; }
  draw();
}

function phoneBrowse(d, b) {
  const [, text] = checkWords(b);
  const p = S.b.phone;
  const head = [
    el("button", { type: "button", className: "back-link", onclick: () => { S.sub = null; draw(); } }, icon("back"), d.name), // the page's back link, a text link not a button
    el("div", { className: "bk-head" }, el("div", { className: "t" }, el("h1", { text: when(b.time) }), el("span", { className: "meta", text: `${KIND[b.kind]} · ${fmt(b.size)} · ${text}` }))),
  ];
  const count = (k) => { const c = p?.counts?.[k]; return c ? (k === "files" || k === "photos" ? fmt(c.bytes) : (c.files ?? 0).toLocaleString()) : "–"; };
  const cats = el("div", { className: "cats" }, ...CATS.map(([k, l, i]) => el("button", { type: "button", className: `cat${S.b.cat === k ? " on" : ""}`, onclick: () => { S.b.cat = k; S.b.conv = 0; draw(); loadPhone(); } }, // a card, row or tab of this page, not a kit button
    icon(i), el("span", { className: "w" }, el("span", { className: "n", text: l }), el("span", { className: "c", text: count(k) })))));
  const items = p?.items ?? [];
  const line = (ic, name, ...rest) => el("div", { className: "frow" }, icon(ic), el("span", { className: "p person", text: name }), ...rest.map((r) => (typeof r === "string" ? el("span", { className: "sz", text: r }) : r)));
  let body;
  if (!p) body = el("div", { className: "card" }, el("p", { className: "empty", text: "Reading this backup" }));
  else if (p.error) body = notice("warn", p.error);
  else if (S.b.cat === "messages") {
    const conv = items[S.b.conv];
    body = el("div", { className: "card msgs" },
      el("div", { className: "convs" }, ...items.map((c, i) => {
        const last = c.msgs?.at(-1);
        return el("button", { type: "button", className: `conv${i === S.b.conv ? " on" : ""}`, onclick: () => { S.b.conv = i; draw(); } }, // a card, row or tab of this page, not a kit button
          el("span", { className: "top" }, el("span", { className: "who", text: c.who }), el("span", { className: "tm", text: last ? day(last.time) : "" })),
          el("span", { className: "last", text: last ? (last.mms && !last.text ? "Photo" : last.text) : "" }));
      })),
      el("div", { className: "thread" }, ...(conv?.msgs ?? []).flatMap((m, i, all) => {
        const dayLine = i === 0 || day(all[i - 1].time) !== day(m.time) ? el("span", { className: "day", text: new Date(m.time * 1000).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }) }) : null;
        const tm = new Date(m.time * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
        return [dayLine, el("span", { className: `bub${m.me ? " me" : ""}` }, m.mms ? el("span", { className: "img" }) : null, m.text ?? "", el("span", { className: "tm", text: m.mms ? `${tm} · MMS` : tm }))];
      })));
    if (!items.length) body = el("div", { className: "card" }, el("p", { className: "empty", text: "No messages in this backup." }));
  } else if (S.b.cat === "contacts") body = el("div", { className: "card" }, ...items.map((c) => line("person", c.name, c.phone)));
  else if (S.b.cat === "calls") body = el("div", { className: "card" }, ...items.map((c) => line("call", c.who, c.kind ?? "", c.time ? stamp(c.time) : "")));
  else if (S.b.cat === "apps") body = el("div", { className: "card" }, ...items.map((a) => line("apps", a.name, a.version ?? "")));
  else if (S.b.cat === "files") body = el("div", { className: "card" }, ...items.map((f) => el("div", { className: "frow" }, icon("file"), el("span", { className: "p", text: f.names.join("/") }), el("span", { className: "sz", text: stamp(f.mtime) }), el("span", { className: "sz", text: fmt(f.size) }))));
  else body = el("div", { className: "card" }, line("photos", "Photos and videos are in Photos", act("Open Photos", () => go("photos"))));
  if (body.classList?.contains("card") && !body.children.length) body.append(el("p", { className: "empty", text: "Nothing here in this backup." }));
  return [...head, cats, body];
}

// the page: drawn again in place, its scroll kept
function draw() {
  if (!page) return;
  if (!S.dev || (S.dev !== "deleted" && !device(S.dev))) S.dev = devices().find((d) => d.here)?.id ?? devices()[0]?.id ?? S.dev;
  const main = page.querySelector(".bk-main");
  const at = main?.scrollTop ?? 0;
  const focus = document.activeElement?.closest?.(".bk") ? document.activeElement : null;
  const focusLabel = focus?.ariaLabel;
  const sel = focus?.selectionStart;
  const content = S.dev === "deleted" ? deletedView() : S.sub === "browse" ? browseView() : deviceView();
  page.replaceChildren(listPane(), el("section", { className: "bk-main" }, ...content));
  const m = page.querySelector(".bk-main");
  m.scrollTop = at;
  if (focusLabel) {
    const again = [...page.querySelectorAll("input, select")].find((x) => x.ariaLabel === focusLabel);
    if (again) { again.focus(); try { again.setSelectionRange(sel, sel); } catch { /* not text */ } }
  }
}

// the job's panel alone, a second at a time
window.addEventListener("commonty-backup", (e) => {
  if (!V || !page?.isConnected) return;
  const was = V.job;
  V.job = e.detail;
  const box = document.getElementById("bk-job");
  if (box && !e.detail.done && !e.detail.failed && was && !was.done) {
    box.replaceChildren(...jobInner(e.detail));
    const me = page.querySelector(".dev[data-id] .s") && device(V.me);
    const item = me ? page.querySelector(`.dev[data-id="${V.me}"] .s`) : null;
    if (item) item.replaceWith(devStatus(me));
  } else draw();
});

window.addEventListener("commonty-backups", () => { if (page?.isConnected) refresh(); });

async function refresh() {
  try { V = await ask({ do: "view" }); } catch (e) { if (!V) fail(e); return; }
  draw();
}

function back() {
  const from = S.from;
  if (from?.name && from.name !== "backups") go(from.name, from.params ?? {});
  else go("home");
  return true;
}

export const backups = {
  frame: "app",
  service: "Backups",
  search: false,
  render(p) {
    if (p.from) S.from = p.from;
    if (p.device) Object.assign(S, { dev: p.device, sub: null });
    page = el("div", { className: "bk" });
    draw();
    // drawn now from what the page holds; the app's fresh word redraws it
    refresh();
    return page;
  },
  sub: true,
  back() {
    if (S.sub) { S.sub = null; draw(); return true; }
    return back();
  },
  changed() {},
};

export const screens = { backups };
