// A computer's backups (app/computers/src/kept.rs): the daily ones and those
// asked for, going back to one, and a new computer from one, which is how a
// computer whose box is lost comes back
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import "../../kit/pin.js";
import { says } from "../../kit/failure.js";
import { LESS_SECURE } from "../../kit/words.js";
import { go, fail, moment, size, status, when } from "../../app.js";
import { ask, fmt, known, load, osName, plural } from "./computers.js";

const SHOWN = 30;
const STEPS = { copying: "Copying its disks on its box", saving: "Saving", sending: "Sending it to your storage", stopping: "Stopping it", putting: "Putting the backup back", checking: "Checking it", starting: "Starting it" };
const DOING = { save: "Backing up", back: "Going back", create: "Making it from a backup", delete: "Deleting" };
const FAILED = { save: "The last backup failed", back: "Going back did not work", create: "It did not get its backup" };

// what a first backup cut short left, or one another device is making now
const UNFINISHED = "Of a backup that is not finished";

const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick });
const section = (title, ...kids) => el("section", { className: "sect cp-wide" }, el("h2", { text: title }), ...kids);

/** How far what is under way is, in words */
export function progress(v) {
  if (!v.doing) return "";
  const { what, done, of } = v.step ?? {};
  const step = STEPS[what] ?? DOING[v.doing] ?? "";
  return of ? `${step} · ${Math.min(100, Math.floor((done / of) * 100))}%` : step;
}

/** One line for a computer's own page */
export function backupLine(v) {
  if (v.doing) return `${DOING[v.doing]}…`;
  if (v.error) return FAILED[v.failed] ?? FAILED.save;
  return v.saves.length ? `Backed up ${when(v.saves[0].at)}` : "Not backed up yet";
}

function newFrom(from, s) {
  const name = el("c-field", { className: "cp-newname", label: "Name", mono: true, maxlength: 40, value: from.name, oninput: () => { if (name.error) name.error = null; } });
  const where = el("c-choice", { ariaLabel: "Runs on", value: "any", options: [{ value: "any", label: "Any box" }, { value: "mine", label: "My hardware only" }] });
  const warn = el("p", { className: "cp-warn", text: LESS_SECURE });
  where.addEventListener("change", () => { warn.hidden = where.value !== "any"; });
  const make = el("c-button", { label: "Create", variant: "primary" });
  const create = async () => {
    name.error = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(name.value) ? null : "Lowercase letters, digits and dashes, a letter or digit at each end";
    if (name.error) { name.focus(); return; }
    make.disabled = true;
    try {
      const c = await ask({ do: "createFrom", from: from.id, at: s.at, save: s.save, name: name.value, where: where.value, cores: from.cores, memory: from.memory });
      await load().catch(() => {}); // it is made; the list looks again by itself
      p.close();
      go("computerSettings", { id: c.id, tab: "backups" });
    } catch (e) { fail(e); make.disabled = false; }
  };
  make.addEventListener("click", create);
  const p = popup({ title: "New computer from a backup", className: "cp-pop",
    body: el("form", { className: "cp-new", onsubmit: (e) => { e.preventDefault(); create(); } }, name,
      el("div", { className: "cp-field" }, el("span", { className: "lab", text: "Runs on" }), where, warn),
      el("button", { type: "submit", hidden: true })), // Enter makes it; nobody sees this one
   
    foot: [el("p", { className: "cp-foot-sum mono", text: `${osName(from)} · ${plural(from.cores, "core")} · ${fmt(from.memory)} GB · ${moment(s.at)}` }),
      el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), make] });
  name.focus();
}

// it takes the place of what is on the computer, so the device's PIN is asked
function goBack(c, s, then) {
  const pin = status?.needsPin ? el("c-pin", { label: "Device PIN" }) : null;
  const yes = el("c-button", { label: "Go back", variant: "primary" });
  const run = async () => {
    if (pin && !pin.complete) { pin.focus(); return; }
    yes.disabled = true;
    const typed = pin?.value ?? null;
    if (pin) pin.value = "";
    try { await ask({ do: "goBack", id: c.id, at: s.at, save: s.save, pin: typed }); p.close(); then(); } catch (e) { fail(e); yes.disabled = false; pin?.focus(); }
  };
  yes.addEventListener("click", run);
  const p = popup({ title: `Go back to ${moment(s.at)}?`, className: "small",
    body: el("form", { onsubmit: (e) => { e.preventDefault(); run(); } },
      el("p", { className: "c-popup-text", text: `${c.name} stops, is backed up as it is now, and then gets its disks as they were. /home goes back too.` }), pin,
      el("button", { type: "submit", hidden: true })), // Enter goes back; nobody sees this one
    foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), yes] });
  (pin ?? yes).focus?.();
}

const deleted = (action) => () => ask(action).catch((e) => { fail(e); throw e; });

// one backup: what it alone takes is said, as the others share the rest
const deleteOne = (from, s, then) => ask({ do: "saveSize", id: from.id, at: s.at, save: s.save }).then(({ bytes }) => confirmPopup({
  title: `Delete the backup of ${moment(s.at)}?`, yes: "Delete", safe: true,
  text: `It alone takes ${size(bytes)}. What other backups need stays.`,
  onyes: () => deleted({ do: "deleteSaves", id: from.id, at: s.at, save: s.save })().then(then) }), fail);

/** Every backup of a computer, asked first */
export const deleteAll = (from, count, bytes, then = () => {}) => confirmPopup({ title: `Delete all backups of ${from.name}?`, yes: "Delete all", safe: true,
  text: count ? `${plural(count, "backup")}, ${size(bytes)}. It cannot be brought back without one.` : `${size(bytes)} of a backup that was not finished.`,
  onyes: () => deleted({ do: "deleteSaves", id: from.id })().then(then) });

/** After a purge: its backups stay, and can go too */
export async function afterPurge(c) {
  const { saves, bytes } = await ask({ do: "saves", id: c.id });
  if (bytes) deleteAll(c, saves.length, bytes);
}

// `from`: the computer they are of; `then`: after one is deleted; `back`:
// what going back does, where it can; `open`: { all }, whether every one is shown, kept over a drawing
function list(from, saves, busy, then, back, open = {}) {
  import("../../kit/iconbutton.js").catch(fail); // read when first needed
  const wrap = el("div", { className: "card rows" });
  const draw = (n) => wrap.replaceChildren(...[...saves.slice(0, n).map((s) => el("c-row", { icon: "clock", title: moment(s.at),
    end: el("span", { className: "cp-acts" }, back ? Object.assign(button("Go back", () => back(s)), { disabled: busy }) : null, button("New computer", () => newFrom(from, s)),
      el("c-iconbutton", { icon: "trash", label: "Delete", disabled: busy, onclick: () => deleteOne(from, s, then) })) })),
  saves.length > n ? el("c-row", { title: `${saves.length - n} older`, end: button("Show all", () => { open.all = true; draw(saves.length); }) }) : null].filter(Boolean));
  draw(open.all ? saves.length : SHOWN);
  return wrap;
}

// what they take together, and all of them away
const taken = (from, count, bytes, busy, then) => el("c-row", { icon: "box", title: size(bytes), meta: count ? `${plural(count, "backup")}, kept until you delete them` : UNFINISHED,
  end: Object.assign(button("Delete all", () => deleteAll(from, count, bytes, then), "quiet"), { disabled: busy }) });

/** One computer's Backups, looked at again while something is under way */
export function backupsTab(c) {
  const box = el("div", { className: "tab cp-sects" }, el("div", { className: "empty", text: "Loading…" }));
  let was = "", timer = 0;
  const open = {};
  const from = { id: c.id, name: c.name, os: c.os, cores: c.cores, memory: c.memory };
  const run = async () => {
    clearTimeout(timer);
    let v;
    try { v = await ask({ do: "saves", id: c.id }); } catch (e) {
      was = "";
      box.replaceChildren(el("div", { className: "cp-wide" }, says(el("div", { className: "empty" }), String(e)), button("Try again", run)));
      return;
    }
    const now = JSON.stringify(v);
    if (now !== was) { was = now; draw(v); }
    timer = setTimeout(() => { if (box.isConnected) run(); }, v.doing ? 2000 : 15_000);
  };
  const saveNow = () => ask({ do: "saveNow", id: c.id }).then(run, fail);
  const draw = (v) => {
    const last = v.saves[0];
    const wait = v.doing ? el("span", { className: "cp-pill wait", role: "status" }, el("span", { className: "c-spin", ariaHidden: "true" }), DOING[v.doing]) : button("Back up now", saveNow, "primary");
    box.replaceChildren(...[
      v.error ? el("div", { className: "cp-wide" }, el("c-notice", { tone: "warn", failure: v.error })) : null,
      section("Last backup", el("div", { className: "card rows" }, el("c-row", { icon: "clock", title: last ? moment(last.at) : "None yet",
        meta: progress(v) || "Every day, while Commonty is open on a desktop or laptop", end: wait }),
        v.saves.length || (v.bytes && !v.doing) ? taken(from, v.saves.length, v.bytes, Boolean(v.doing), run) : null)),
      v.saves.length ? section("Backups", list(from, v.saves, Boolean(v.doing), run, (s) => goBack(c, s, run), open)) : null].filter(Boolean));
  };
  run();
  return box;
}

/** Every computer with a backup, those no longer there too */
export function allBackupsTab(of, open) {
  const box = el("div", { className: "tab cp-sects" }, el("div", { className: "empty", text: "Loading…" }));
  const run = async () => {
    try {
      if (!known) await load();
      const v = (await ask({ do: "savesKept" })).computers;
      const one = v.find((x) => x.id === of);
      if (one) {
        const { saves, bytes } = await ask({ do: "saves", id: one.id });
        box.replaceChildren(section(one.name, el("div", { className: "card rows" }, taken(one, saves.length, bytes, false, () => go("computersSettings", { tab: "backups" })))),
          ...(saves.length ? [section("Backups", list(one, saves, false, run, null))] : []));
        return;
      }
      const row = (x) => el("c-row", { icon: "terminal", title: x.name, meta: x.count ? `${plural(x.count, "backup")} · ${size(x.bytes)} · last ${when(x.at)}` : `${UNFINISHED} · ${size(x.bytes)}`, action2: "Open",
        onaction2: () => (x.here ? go("computerSettings", { id: x.id, tab: "backups" }) : open(x.id)) });
      const part = (title, l) => (l.length ? section(title, el("div", { className: "card rows" }, ...l.map(row))) : null);
      box.replaceChildren(...[part("Your computers", v.filter((x) => x.here)), part("No longer here", v.filter((x) => !x.here)),
        v.length ? null : el("div", { className: "empty", text: "No backups yet" })].filter(Boolean));
    } catch (e) {
      box.replaceChildren(el("div", { className: "cp-wide" }, says(el("div", { className: "empty" }), String(e)), button("Try again", run)));
    }
  };
  run();
  return box;
}
