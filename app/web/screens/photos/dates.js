// Correcting when photos were taken, one or many (docs/design/photos.md,
// Dates and places: the spec). One entry, from anywhere:
//   correctDates(ids, { done }): whether anything was changed, once it is closed
// What will change is asked of the device and shown before it does; `done` is
// told after the change and after its undo. Loaded by its first use
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/select.js";
import "../../kit/tabs.js";
import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { adopt } from "../../kit/style.js";
import { invoke, toast, fail } from "../../app.js";
import { forgetMonths, photos, tileUrl } from "./photos.js";
import { full, zone } from "./said.js";

adopt("ph-dates", `
.ph-correct { display: flex; flex-direction: column; gap: 16px; }
.ph-dates-plan { display: flex; flex-direction: column; gap: 10px; min-height: 56px; font-size: var(--t-sm); }
.ph-dates-plan.old { opacity: .5; }
.ph-dates-row { display: flex; align-items: center; gap: 12px; }
.ph-dates-row img { width: 48px; height: 48px; border-radius: var(--r-sm); object-fit: cover; flex: none; }
.ph-dates-row .was { display: block; color: var(--ink-3); text-decoration: line-through; }
.ph-dates-row .to { display: block; font-weight: 600; }
.ph-dates-note { color: var(--ink-3); }
.c-popup-foot .ph-dates-file { margin-right: auto; }
`);

export const ask = (what, ids, change) => invoke("photos", { action: { do: what, ids, change } });
export const counted = (n) => `${n.toLocaleString()} ${n === 1 ? "photo" : "photos"}`;

// what a place's clocks showed at a moment, in minutes from UTC
function offsetAt(name, secs) {
  const at = Math.floor(secs / 60) * 60000, p = {};
  for (const { type, value } of new Intl.DateTimeFormat("en-US", { timeZone: name, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" }).formatToParts(at)) p[type] = Number(value);
  return Math.round((Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute) - at) / 60000);
}
// the world's clocks by their towns, each with its time then
function towns(secs) {
  const names = Intl.supportedValuesOf?.("timeZone") ?? [];
  return names.map((n) => ({ value: n, label: `${n.split("/").pop().replaceAll("_", " ")} (${zone(offsetAt(n, secs))})` })).sort((a, b) => a.label.localeCompare(b.label));
}

async function changed(done) {
  forgetMonths();
  photos.changed?.(["photos"]);
  done?.();
}

// The change made, said with Undo for all of it in one step. `words`: what is
// said before how many; `close(any)`: once it is made, and whether any changed
export async function correct(ids, change, words, { done = null, close }) {
  const r = await ask("datesSet", ids, change);
  close(r.done > 0);
  await changed(done);
  if (r.failed) { fail(r.failed); if (!r.done) return; }
  toast(r.done ? `${words} ${counted(r.done)}` : "Nothing to change", "", r.undo ? async () => {
    try {
      const u = await invoke("photos", { action: { do: "datesUndo", undo: r.undo } });
      await changed(done);
      if (u.kept) toast(`${counted(u.kept)} corrected since stay as they are`);
    } catch (e) { fail(e); }
  } : null);
}

export async function correctDates(ids, { done = null } = {}) {
  let first;
  // nothing moved: as they are now
  try { first = await ask("datesPlan", ids, { shift: 0 }); } catch (e) { fail(e); return false; }
  const many = ids.length > 1, was = first.first.was;
  let way = many ? "first" : "date", plan = null, asked = 0, soon = 0;

  // each way's own words, kept while another is looked at
  const typed = { first: was.sure <= 1 ? was.words : "", date: many ? "" : was.words };
  const field = el("c-field", { label: "", placeholder: "14 June 1974" });
  const zones = el("c-select", { label: "Taken in", options: [{ value: "", label: `As it is (${zone(was.offset)})` }, ...towns(was.taken)], value: "" });
  const tabs = el("c-tabs", { tabs: many ? [{ key: "first", label: "Move together" }, { key: "date", label: "One date" }, { key: "zone", label: "Time zone" }] : [{ key: "date", label: "Date" }, { key: "zone", label: "Time zone" }], active: way });
  const shown = el("div", { className: "ph-dates-plan", ariaLive: "polite" });
  const go = el("c-button", { label: "Change", size: "small", disabled: true, onclick: () => set(change()) });
  const file = first.corrected ? el("c-button", { className: "ph-dates-file", size: "small", variant: "quiet", label: many ? "Back to the files' dates" : "Back to the file's date", onclick: () => set({ fileDate: true }) }) : null;

  const change = () => {
    if (way === "zone") return zones.value ? { zone: offsetAt(zones.value, was.taken) } : null;
    const t = field.value.trim();
    return t && t !== (way === "first" || !many ? was.words : "") ? { [way]: t } : null;
  };
  const row = (r) => {
    const img = el("img", { alt: "", src: tileUrl(r.id) });
    img.onerror = () => img.remove();
    const [a, b] = [full(r.was), full(r.to)];
    return el("div", { className: "ph-dates-row" }, r.tile ? img : null, el("div", {}, a === b ? null : el("span", { className: "was", text: a }), el("span", { className: "to", text: b })));
  };
  const show = (p) => {
    shown.classList.remove("old");
    const note = [];
    if (plan && p.same) note.push(p.same === 1 ? "1 stays as it is" : `${p.same.toLocaleString()} stay as they are`);
    if (way === "zone" && zones.value && offsetAt(zones.value, p.last.was.taken) !== offsetAt(zones.value, was.taken)) note.push("The clocks there changed between the first and the last. All get the first one's time zone");
    shown.replaceChildren(row(p.first), ...(many ? [row(p.last)] : []), ...note.map((t) => el("div", { className: "ph-dates-note", text: t })));
    go.disabled = !plan?.count;
    go.label = many && plan?.count ? `Change ${counted(plan.count)}` : "Change";
  };
  const look = () => {
    clearTimeout(soon);
    const n = ++asked, c = change();
    plan = null;
    go.disabled = true;
    field.error = null;
    if (!c) { show(first); return; }
    shown.classList.add("old");
    soon = setTimeout(() => ask("datesPlan", ids, c).then((p) => { if (n === asked) { plan = p; show(p); } }, (e) => {
      if (n !== asked) return;
      shown.classList.remove("old");
      if (way === "zone") fail(e); else field.error = e;
    }), 150);
  };
  const draw = () => {
    field.hidden = way === "zone";
    zones.hidden = way !== "zone";
    field.label = way === "first" ? "The first was taken" : "Taken";
    field.value = typed[way] ?? "";
    look();
  };
  async function set(c) {
    if (!c) return;
    go.disabled = true;
    if (file) file.disabled = true;
    try {
      await correct(ids, c, "Date changed on", { done, close: (any) => { made = any; p.close(); } });
    } catch (e) { if (file) file.disabled = false; if (way === "zone") fail(e); else field.error = e; go.disabled = !plan?.count; }
  }
  tabs.addEventListener("change", (e) => { if (way !== "zone") typed[way] = field.value; way = e.detail; draw(); });
  field.addEventListener("input", look);
  field.addEventListener("keydown", (e) => { if (e.key === "Enter" && !go.disabled) { e.preventDefault(); go.click(); } });
  zones.addEventListener("change", look);
  let over, made = false;
  const closed = new Promise((r) => { over = r; });
  const p = popup({ title: many ? `Date of ${counted(ids.length)}` : "Date", className: "small", onclose: () => { asked++; clearTimeout(soon); over(made); },
    body: el("div", { className: "ph-correct" }, tabs, field, zones, shown),
    foot: [file, el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => p.close() }), go].filter(Boolean) });
  draw();
  field.focus();
  field.input.select();
  return closed;
}
