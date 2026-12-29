// Computers (docs/design/compute.md, Remote computers): the member's own
// Linux machines on the fleet. The list is drawn from the last answer and
// refreshed behind it (the app asks the controller at most once a minute);
// what each is doing now comes from its box every few seconds while a page
// shows it. Game servers are VMs too, but Games shows them, never this page
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { says } from "../../kit/failure.js";
import { LESS_SECURE } from "../../kit/words.js";
import { invoke, go, fail, status, toast, when } from "../../app.js";
import { computerDesktop } from "./desktop.js";
import { computerTerminal } from "./terminal.js";
import { afterPurge, backupLine } from "./backups.js";
import { computerSettings, computersSettings, terminals } from "./settings.js";

// an answer is for the sitting it was asked in: none comes after a lock
let sitting = 0;
export const ask = (action) => new Promise((ok, no) => {
  const asked = sitting;
  const here = (f) => (v) => { if (asked === sitting) f(v); };
  invoke("computers", { action }).then(here(ok), here(no));
});
// the menu's own file is read when a computer is first opened, after its button's
const withMenu = (button, ...menu) => {
  import("../../kit/iconbutton.js").then(() => import("../../kit/menu.js")).then((m) => m.menuButton(button, ...menu)).catch(fail);
  return button;
};
// the last answer, so the page draws at once
export let known = null;
export let room = null;
const IMAGES = [{ id: "nixos", name: "NixOS", base: "nixos" }];
export let images = IMAGES;
// what each computer was doing at the last look, by id, each with when
// (`at`); the ones this device kept stand until its box answers
export const nows = new Map();
// computers whose restart for a larger disk was put off, while the app is open
export const putOff = new Set();
// the looks under way, by id: one at a time each, however slow its box
const looking = new Map();
// the looks while a page is open; none once it is left
let ticker = 0;
// the open form for a new computer reads the room again when the list comes
let onRoom = null;

const WORDS = {
  running: ["Running", "ok"], starting: ["Starting", "wait"], stopping: ["Stopping", "wait"],
  stopped: ["Stopped", "off"], failed: ["Failed", "bad"], trash: ["In Trash", "off"], purging: ["Purging", "wait"],
};
// what this device asked a computer to do, by id, until the controller's
// list shows it done: the page says so at once and all through (a restart
// is stopping, then starting), however long its box takes to answer
const doing = new Map(); // id -> { what, at, answered }
const DOING = { start: "Starting…", stop: "Stopping…", restart: "Restarting…", resize: "Making larger…" };
const could = (what, name) => (what === "resize" ? `make ${name}'s disk larger` : `${what} ${name}`);
// past this, the page stops waiting and says so
const DOING_MOST = 5 * 60_000;
// what went wrong with the last change, by id, shown on its page until the next
const failed = new Map();
export const busy = (c) => ["starting", "stopping", "purging"].includes(c.state) || doing.has(c.id);
export const gone = (c) => ["trash", "purging"].includes(c.state);
export const plural = (n, one) => `${fmt(n)} ${one}${n === 1 ? "" : "s"}`;
export const fmt = (n) => String(Math.round(n * 100) / 100);
export const osName = (c) => images.find((i) => i.base === c.os)?.name ?? { nixos: "NixOS", ubuntu: "Ubuntu", debian: "Debian", fedora: "Fedora" }[c.os] ?? c.os;
export const disk = (c) => (c.system ?? 0) + (c.home ?? 0);
export const sshLine = (c) => `commonty computer ssh ${c.name}`;

function uptime(since) {
  const s = Math.max(0, Date.now() / 1000 - since);
  if (s < 3600) return `${Math.max(1, Math.floor(s / 60))} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} d`;
}

// how old the numbers shown are, said once they are not of now
const AGED = 60;
const SECOND = 2000;
const aged = (c, now) => (c.state === "running" && now?.running && Date.now() / 1000 - now.at >= AGED ? `${uptime(now.at)} ago` : "");

// a share in words: a little is never told as none
function share(n) {
  if (typeof n !== "number" || !Number.isFinite(n)) return "unknown";
  const pct = Math.min(1, Math.max(0, n)) * 100;
  return pct < 1 ? "under 1%" : `${Math.round(pct)}%`;
}

export function pill(c, now) {
  const d = doing.get(c.id);
  if (d) {
    return el("span", { className: "cp-pill wait", role: "status", ariaBusy: "true" },
      el("span", { className: "c-spin", ariaHidden: "true" }), DOING[d.what]);
  }
  const [label, tone] = WORDS[c.state] ?? [c.state, "off"];
  const up = c.state === "running" && now?.since ? ` · ${uptime(now.since)}` : "";
  return el("span", { className: `cp-pill ${tone}`, role: "status" }, el("span", { className: "dot", ariaHidden: "true" }), label + up);
}

// a bar filled to `part` (0 to 1) with what it says beside its label:
// empty and "unknown" while a running computer's is not known, empty and
// silent when it does not run (`part` undefined)
export function bar(label, part, cls = "cp-bar", right = null) {
  const known = typeof part === "number" && Number.isFinite(part);
  const said = part === undefined ? "" : (known && right) || share(part);
  const pct = known ? Math.min(1, Math.max(0, part)) * 100 : 0;
  const fill = el("span");
  fill.style.width = `${pct}%`;
  const track = el("div", { className: "cp-track", role: "meter", ariaLabel: label, ariaValueMin: "0", ariaValueMax: "100", ariaValueText: said || "not running" }, fill);
  if (known) track.ariaValueNow = String(Math.round(pct));
  return el("div", { className: cls },
    el("div", { className: "cp-bar-head" }, el("span", { text: label }), el("span", { className: "mono", text: said })),
    track);
}

export function copyButton(text, label = "Copy") {
  const b = el("button", { type: "button", className: "cp-copy", ariaLabel: `Copy ${text}` }, icon("copy", 14), label ? el("span", { text: label }) : null);
  b.onclick = async (e) => {
    e.stopPropagation();
    try { await navigator.clipboard.writeText(text); } catch { fail("Could not copy"); return; }
    b.classList.add("done");
    const word = b.querySelector("span:not(.icon)");
    if (word) word.textContent = "Copied";
    setTimeout(() => { b.classList.remove("done"); if (word) word.textContent = label; }, 1200);
  };
  return b;
}

// A change asked for: shown at once, then the ask; its failure said on
// the page and in a toast. `draw` draws what changed
export async function change(c, what, draw, more = {}) {
  if (doing.has(c.id)) return;
  failed.delete(c.id);
  const d = { what, at: Date.now(), answered: false };
  doing.set(c.id, d);
  draw();
  try {
    const now = await ask({ do: what, id: c.id, ...more });
    if (doing.get(c.id) !== d) return;
    d.answered = true;
    known = (known ?? []).map((x) => (x.id === c.id ? now : x));
    settle(now);
  } catch (err) {
    if (doing.get(c.id) === d) doing.delete(c.id);
    failed.set(c.id, `Could not ${could(what, c.name)}: ${err}`);
    fail(failed.get(c.id));
  }
  draw();
}

// what the controller says of one with a change under way: done once its
// box has answered every order (a restart is a stop, then a start), failed
// if the box said why, or given up on after DOING_MOST. A failure kept from
// before counts only once the box has answered: an answer clears it
function settle(c) {
  const d = doing.get(c.id);
  if (!d?.answered) return;
  if (!c.pending) {
    doing.delete(c.id);
    const why = d.what === "resize" ? c.notLarger : c.failed;
    if (why) {
      failed.set(c.id, `Could not ${could(d.what, c.name)}: ${why}`);
      fail(failed.get(c.id));
    }
  } else if (Date.now() - d.at > DOING_MOST) {
    doing.delete(c.id);
    failed.set(c.id, `Could not ${could(d.what, c.name)} within ${DOING_MOST / 60_000} minutes: its box may be away`);
    fail(failed.get(c.id));
  }
}

// why the last list did not come, said on the page over the last one kept
let listError = null;

/** Locked, or no account here: the page starts empty */
export function forgetSession() {
  sitting += 1;
  clearInterval(ticker);
  ticker = 0;
  known = null;
  room = null;
  images = IMAGES;
  nows.clear();
  putOff.clear();
  looking.clear();
  doing.clear();
  failed.clear();
  listError = null;
  onRoom = null;
}

function adopt(r) {
  known = r.computers.filter((c) => (c.kind ?? "computer") === "computer");
  room = r.room ?? null;
  if (Array.isArray(r.images) && r.images.length) images = r.images;
  for (const [id, now] of Object.entries(r.nows ?? {})) {
    if (!(nows.get(id)?.at >= now.at)) nows.set(id, now);
  }
  onRoom?.();
}

export async function load() {
  let r;
  try { r = await ask({ do: "list" }); } catch (e) { listError = String(e); onRoom?.(); throw e; }
  listError = r.error ?? null;
  adopt(r);
  for (const id of doing.keys()) {
    const c = known.find((x) => x.id === id);
    if (c) settle(c); else doing.delete(id);
  }
  return known;
}

// A look that fails at once found no connection, as while the app has only
// just started: asked again every moment for a while, not at the page's next
// turn. Any other failure leaves the last look, with its age: the box may be away
const AT_ONCE = 200, AGAIN = 250, FOR = 5000;
export function look(c) {
  if (!looking.has(c.id)) {
    const began = Date.now(), asked = sitting;
    const once = () => {
      const at = Date.now();
      return ask({ do: "now", id: c.id }).then((now) => { nows.set(c.id, now); }, () => {
        if (Date.now() - at >= AT_ONCE || Date.now() - began >= FOR) return null;
        return new Promise((then) => setTimeout(() => { if (asked === sitting) then(once()); }, AGAIN));
      });
    };
    looking.set(c.id, once().finally(() => looking.delete(c.id)));
  }
  return looking.get(c.id);
}

// a running computer's part of a whole, null while not known; undefined for
// one that does not run
export const partOf = (c, p) => (c.state !== "running" ? undefined : p?.used != null && p.total ? p.used / p.total : null);

// `next` in the place of `old` where it says something else: what is the same
// stays, with what is marked in it, and is not read out again
export function put(old, next) {
  if (old.isEqualNode(next)) return old;
  old.replaceWith(next);
  return next;
}

// what of a card its box's word changes
function cardNow(c) {
  const now = nows.get(c.id);
  const live = now?.running ? now : null;
  // both disks, or not known: one alone is not the whole
  const both = live?.system && live.home ? { used: live.system.used + live.home.used, total: live.system.total + live.home.total } : null;
  return {
    pill: pill(c, now),
    spec: el("span", { className: "cp-spec mono", text: [osName(c), c.box && `on ${c.box}`, aged(c, now)].filter(Boolean).join(" · ") }),
    bars: el("div", { className: "cp-bars" },
      bar(`CPU · ${plural(c.cores, "core")}`, c.state === "running" ? live?.cpu ?? null : undefined),
      bar(`Memory · ${fmt(c.memory)} GB`, partOf(c, live?.memory)),
      bar(`Disk · ${fmt(disk(c))} GB`, partOf(c, both))),
  };
}

function card(c) {
  const parts = cardNow(c);
  const open = () => go("computer", { id: c.id });
  return el("article", { className: "cp-card", dataset: { id: c.id }, tabIndex: 0, role: "link", ariaLabel: c.name,
    onclick: (e) => { if (!e.target.closest(".cp-ssh")) open(); },
    onkeydown: (e) => { if (e.key === "Enter" && e.target === e.currentTarget) open(); } },
    el("div", { className: "cp-card-head" },
      el("span", { className: "cp-tile" }, icon("terminal", 22)),
      el("div", { className: "cp-who" },
        el("span", { className: "cp-name", text: c.name }),
        parts.spec),
      parts.pill),
    parts.bars,
    el("div", { className: "cp-ssh" }, el("code", { className: "mono", text: sshLine(c) }), copyButton(sshLine(c), "")));
}

function trashRow(c, again) {
  const row = el("c-row", { icon: "terminal", title: c.name, meta: c.state === "purging" ? "Purging" : `${plural(c.cores, "core")} · ${fmt(c.memory)} GB`,
    action: c.state === "purging" ? "" : "Purge", danger: true, confirm: "Purge? Its disks are erased. Its backups stay.",
    action2: c.state === "purging" ? "" : "Restore" });
  row.onaction = () => ask({ do: "purge", id: c.id }).then(() => { toast(`${c.name} purged`); return again(); }).then(() => afterPurge(c)).catch(fail);
  row.onaction2 = () => ask({ do: "restore", id: c.id }).then(again, fail);
  return row;
}

// Where the image picker goes: a list of {id, name, base}. The shared
// image library's picker takes this place with the same `value`
export function imagePicker(list, value, onchange) {
  const wrap = el("div", { className: "cp-images", role: "radiogroup", ariaLabel: "Image" });
  wrap.value = value ?? list[0]?.id;
  const draw = () => wrap.replaceChildren(...list.map((i) => el("button", { type: "button", role: "radio", className: "cp-image",
    ariaChecked: String(i.id === wrap.value), onclick: () => { wrap.value = i.id; draw(); onchange?.(i.id); } },
  el("span", { className: "cp-image-tile" }, icon("terminal", 16)), el("span", { text: i.name }))));
  draw();
  return wrap;
}

// a slider and a number kept together, any value from min to max in steps
export function amount(label, unit, { min, max, step, value }, onchange) {
  const range = el("c-slider", { bare: true, label, min, max, step, value });
  const num = el("c-field", { bare: true, mono: true, type: "number", min, max, step, value, label: `${label} in ${unit}` });
  const field = el("div", { className: "cp-amount" },
    el("div", { className: "cp-amount-head" }, el("span", { className: "lab", text: label }),
      el("span", { className: "cp-num" }, num, el("span", { className: "unit", text: unit }))),
    range);
  let most = max;
  const fix = (v) => Math.min(most, Math.max(min, Math.round(v / step) * step));
  field.set = (v, quiet) => { const f = fix(v); range.value = f; num.value = String(f); field.value = f; if (!quiet) onchange(); };
  field.limit = (mx) => { most = Math.max(min, Math.floor(mx / step) * step); range.max = most; num.max = most; field.set(Math.min(field.value, most), true); };
  range.addEventListener("input", () => field.set(range.value));
  num.addEventListener("change", () => field.set(Number(num.value) || min));
  field.value = value;
  return field;
}

/** What the form for a new computer starts with: what the person chose in Computers settings */
export function startsWith() {
  const n = status?.settings?.newComputer;
  return n ? { cores: n.cpuMillis / 1000, memory: n.memoryMb / 1024, disk: n.diskGb, image: n.image, where: n.mine ? "mine" : "any" }
    : { cores: 2, memory: 4, disk: 32, image: images[0]?.id, where: "any" };
}

/** A new computer, in a popup over the page; the size of `like`, when given */
export function newComputer(like = null) {
  const from = startsWith();
  if (like) Object.assign(from, { cores: like.cores, memory: like.memory, disk: Math.max(16, Math.round(disk(like))) });
  const name = el("c-field", { className: "cp-newname", label: "Name", mono: true, maxlength: 40, placeholder: "dev", oninput: () => { if (name.error) name.error = null; } });
  const image = imagePicker(images, images.some((i) => i.id === from.image) ? from.image : images[0]?.id, () => fit());
  const cores = amount("Cores", "cores", { min: 0.25, max: 64, step: 0.25, value: from.cores }, () => sum());
  const memory = amount("Memory", "GB", { min: 0.5, max: 512, step: 0.5, value: from.memory }, () => sum());
  const size = amount("Disk", "GB", { min: 16, max: 1024, step: 1, value: from.disk }, () => sum());
  const limit = el("p", { className: "cp-limit mono" });
  const warn = el("p", { className: "cp-warn", text: LESS_SECURE });
  const half = el("p", { className: "note cp-half", text: "My hardware only reserves up to a share of what your boxes have." });
  const where = el("c-choice", { ariaLabel: "Runs on", value: from.where, options: [{ value: "any", label: "Any box" }, { value: "mine", label: "My hardware only" }] });
  where.addEventListener("change", () => fit());
  const desk = el("c-toggle", { label: "Desktop", checked: false });
  const line = el("p", { className: "cp-foot-sum mono" });
  const make = el("button", { type: "button", className: "c-btn primary", text: "Create" });
  let making = false;
  function fit() {
    const r = room?.[image.value]?.[where.value];
    warn.hidden = where.value !== "any";
    half.hidden = where.value !== "mine";
    if (r) {
      cores.limit(r.cores);
      memory.limit(r.memory);
      limit.textContent = `up to ${plural(r.cores, "core")} · ${fmt(r.memory)} GB on ${r.box}`;
    } else if (!known && listError) {
      says(limit, `What your boxes have room for did not come: ${listError}`);
    } else if (!known) {
      limit.textContent = "";
    } else {
      limit.textContent = "No room right now";
    }
    make.disabled = making || !r;
    sum();
  }
  function sum() {
    const img = images.find((i) => i.id === image.value);
    line.textContent = `${img?.name ?? ""} · ${plural(cores.value, "core")} · ${fmt(memory.value)} GB · ${size.value} GB disk`;
  }
  const field = (label, ...kids) => el("div", { className: "cp-field" }, el("span", { className: "lab", text: label }), ...kids);
  const body = el("form", { className: "cp-new", onsubmit: (e) => { e.preventDefault(); create(); } },
    name,
    field("Image", image),
    el("div", { className: "cp-pair" }, cores, memory),
    limit,
    size,
    terminals() ? el("div", { className: "cp-with" }, el("span", {}, el("span", { className: "lab", text: "Desktop" }),
      el("span", { className: "note", text: "Opens in the app, and takes about 1 GB of the disk" })), desk) : null,
    field("Runs on", where, warn, half),
    el("button", { type: "submit", hidden: true }));
  const p = popup({ title: "New computer", className: "cp-pop", body, onclose: () => { onRoom = null; },
    foot: [line, el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), make] });
  async function create() {
    name.error = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(name.value) ? null : "Lowercase letters, digits and dashes, a letter or digit at each end";
    if (name.error) { name.focus(); return; }
    making = make.disabled = true;
    try {
      const c = await ask({ do: "create", name: name.value, image: image.value, cores: cores.value, memory: memory.value, disk: size.value, where: where.value, desktop: desk.checked });
      known = [...(known ?? []), c];
      p.close();
      go("computer", { id: c.id });
    } catch (err) { fail(err); making = make.disabled = false; }
  }
  make.onclick = create;
  onRoom = fit;
  fit();
  name.focus();
}

export const computers = {
  frame: "app",
  service: "Computers",
  search: false,
  render() {
    const page = el("div", { className: "cp-page" });
    const summary = el("p", { className: "cp-sum mono" });
    const grid = el("div", { className: "cp-grid" });
    const trash = el("details", { className: "cp-trash", hidden: true });
    const error = el("c-notice", { tone: "warn", className: "cp-error", hidden: true });
    const said = () => {
      error.hidden = !listError;
      if (listError) error.failure = `${known ? "The list may be out of date" : "The list did not come"}: ${listError}`;
    };
    // each computer's card, kept while its list says the same: the focus and
    // what is under the pointer stay through every look
    const cards = new Map(); // id -> { is, at }
    const cardOf = (c) => {
      const is = JSON.stringify([c, doing.get(c.id)?.what, osName(c)]);
      let had = cards.get(c.id);
      if (had?.is !== is) { had = { is, at: card(c) }; cards.set(c.id, had); }
      return had.at;
    };
    const add = el("button", { type: "button", className: "cp-card cp-add", onclick: () => newComputer() }, icon("plus", 20), "New computer");
    let inTrash = "";
    const draw = (list) => {
      said();
      // a late answer for a page already left
      if (!page.isConnected && page.querySelector(".cp-card")) return;
      const live = list.filter((c) => !gone(c));
      const run = live.filter((c) => c.state === "running");
      summary.textContent = `${run.length} running · ${plural(run.reduce((a, c) => a + c.cores, 0), "core")} · ${fmt(run.reduce((a, c) => a + c.memory, 0))} GB in use`;
      const now = [...live.map(cardOf), add];
      if (now.length !== grid.children.length || now.some((x, i) => x !== grid.children[i])) grid.replaceChildren(...now);
      const out = list.filter(gone);
      // a Purge asked about in its row is still asked about
      const is = JSON.stringify(out);
      if (is === inTrash) return;
      inTrash = is;
      trash.hidden = out.length === 0;
      trash.replaceChildren(el("summary", {}, icon("down", 14), el("span", { text: "Trash" }), el("span", { className: "mono", text: String(out.length) })),
        el("div", { className: "card rows" }, ...out.map((c) => trashRow(c, again))));
    };
    // each card's numbers as its own box answers, never behind another's
    const seen = (id) => {
      const c = known?.find((x) => x.id === id);
      const at = grid.querySelector(`.cp-card[data-id="${CSS.escape(id)}"]`);
      if (!c || !at) return;
      const parts = cardNow(c);
      put(at.querySelector(".cp-pill"), parts.pill);
      put(at.querySelector(".cp-spec"), parts.spec);
      put(at.querySelector(".cp-bars"), parts.bars);
    };
    // a box not asked for a minute has only a moment of the CPU to tell of at
    // first: it is asked again soon, for what the computer did since
    const looks = () => {
      for (const c of known ?? []) {
        if (c.state !== "running") continue;
        const had = nows.get(c.id)?.at ?? 0;
        look(c).then(() => {
          seen(c.id);
          if ((nows.get(c.id)?.at ?? 0) - had >= AGED) setTimeout(() => { if (page.isConnected) look(c).then(() => seen(c.id)); }, SECOND);
        });
      }
    };
    const again = () => load().then((l) => { draw(l); looks(); }).catch(() => { if (known) draw(known); else said(); });
    page.append(
      el("div", { className: "cp-top" },
        el("div", {}, el("h1", { text: "Computers" }), summary),
        el("div", { className: "cp-top-acts" },
          el("c-button", { label: "Computers settings", variant: "secondary", size: "small", onclick: () => go("computersSettings") }),
          el("button", { type: "button", className: "c-btn primary cp-new-btn", onclick: () => newComputer() }, icon("plus", 16), "New computer"))),
      error, grid, trash);
    // drawn at once from what this device has: the last list this run,
    // else the one kept from before; the controller asked behind
    if (known) { draw(known); looks(); } else {
      ask({ do: "known" }).then((r) => { if (r && !known) { adopt(r); draw(known); looks(); } }).catch(() => {});
    }
    again();
    clearInterval(ticker);
    // what runs is looked at again every few seconds; the list each minute
    let n = 0;
    ticker = setInterval(() => {
      if (!page.isConnected) { clearInterval(ticker); return; }
      n += 1;
      if (n % 12 === 0 || (known ?? []).some(busy)) again(); else if (n % 2 === 0) looks();
    }, 5000);
    return page;
  },
  leave() { clearInterval(ticker); },
};

const EVENTS = {
  created: "Created", started: "Started", stopped: "Stopped", rebuilt: "System reset, files kept", resized: "Resized",
  trashed: "Moved to Trash", restored: "Restored from Trash", "box-restarted": "Started again after its box restarted",
  "box-updated": "Restarted after a box update", connected: "Connected from this device", failed: "Failed",
};

function nowPanel(c, now) {
  const live = now?.running ? now : null;
  const gb = (n) => fmt(n / 2 ** 30);
  const meter = (label, p) => bar(label, partOf(c, p), "cp-meter", p?.used != null ? `${gb(p.used)} of ${gb(p.total)} GB` : null);
  const old = aged(c, now);
  return el("section", { className: "cp-now", ariaLabel: "Now" },
    el("h2", { text: "Now" }),
    bar(`CPU · ${plural(c.cores, "core")}`, c.state === "running" ? live?.cpu ?? null : undefined, "cp-meter"),
    meter("Memory", live?.memory),
    meter("System disk", live?.system),
    meter("Home disk", live?.home),
    live && c.state === "running" ? (old ? el("p", { className: "cp-quiet", text: old }) : null) : el("p", { className: "cp-quiet", text: c.state === "running" ? "Waiting for its box" : "Not running" }));
}

function activityPanel(now) {
  const events = now?.events ?? [];
  return el("section", { className: "cp-activity", ariaLabel: "Activity" },
    el("h2", { text: "Activity" }),
    events.length ? el("ol", {}, ...events.map((e) => el("li", { className: e.what === "failed" ? "bad" : "" },
      el("span", { className: "dot", ariaHidden: "true" }),
      el("span", { className: "what", text: e.what === "failed" && e.why ? `Failed: ${e.why}` : (EVENTS[e.what] ?? e.what) }),
      el("time", { className: "mono", text: when(e.at) }))))
      : el("p", { className: "cp-quiet", text: "Nothing yet" }));
}

export const askReset = (c, then) => confirmPopup({ title: "Reset system?", yes: "Reset system", danger: false,
  text: `${c.name} gets a new system disk from its image. Everything in /home stays.`,
  onyes: () => ask({ do: "rebuild", id: c.id }).then(then, (e) => { fail(e); throw e; }) });
export const askDelete = (c) => confirmPopup({ title: `Delete ${c.name}?`, yes: "Delete", text: "It stops and goes to Trash, where it can be restored or purged.",
  onyes: () => ask({ do: "delete", id: c.id }).then(() => go("computers"), (e) => { fail(e); throw e; }) });

// Open terminal: busy while the device finds and starts one (it waits a
// moment to see the terminal did not fail), and what went wrong said. In the
// app where the person chose so, or where there is no terminal to start
function terminalButton(c) {
  const b = el("button", { type: "button", className: "c-btn primary" }, icon("terminal", 16), "Open terminal");
  b.onclick = async () => {
    const here = () => go("computerTerminal", { id: c.id, name: c.name });
    if (status?.settings?.terminalHere) { here(); return; }
    b.disabled = true;
    b.ariaBusy = "true";
    try {
      const { opened } = await ask({ do: "terminal", id: c.id });
      if (!opened && b.isConnected) { here(); return; }
    } catch (err) { fail(`Could not open a terminal: ${err}`); }
    b.disabled = false;
    b.ariaBusy = null;
  };
  return b;
}

export const computer = {
  frame: "app",
  service: "Computers",
  search: false,
  render(p) {
    const root = el("div", { className: "cp-page" });
    let last = null;
    const parts = {};
    const back = () => el("c-button", { className: "cp-back", variant: "secondary", size: "tiny", icon: "back", label: "Computers", onclick: () => go("computers") });
    const draw = (c) => {
      if (!root.isConnected && root.childElementCount) return;
      if (!c) { go("computers"); return; }
      last = c;
      // the same as it is drawn: only its box's word is new, and an open
      // menu stays open
      const is = JSON.stringify([c, doing.get(c.id)?.what, failed.get(c.id), osName(c)]);
      if (parts.is === is) { redrawNow(); return; }
      parts.is = is;
      const now = nows.get(c.id);
      const d = doing.get(c.id);
      // the one asked for busy with a spinner, the others held while it goes
      const act = (label, what, cls = "quiet") => el("button", { type: "button", className: `c-btn ${cls}`, disabled: Boolean(d),
        ariaBusy: d?.what === what ? "true" : undefined, onclick: () => change(c, what, () => draw(known?.find((x) => x.id === c.id) ?? last)) },
      d?.what === what ? el("span", { className: "c-spin", ariaHidden: "true" }) : null, label);
      const on = d ? d.what !== "start" : c.state === "running" || c.state === "starting";
      const actions = gone(c) ? [] : [
        on ? act("Restart", "restart") : null,
        on ? act("Stop", "stop") : act("Start", "start", "primary"),
        el("c-button", { label: "Settings", variant: "secondary", size: "small", onclick: () => go("computerSettings", { id: c.id }) }),
        withMenu(el("c-iconbutton", { className: "cp-more", icon: "more", label: "More" }), [
          { label: "Reset system, keep my files", onpick: () => askReset(c, refresh) },
          { label: "Delete", danger: true, onpick: () => askDelete(c) },
        ], { align: "end" }),
      ];
      parts.pill = pill(c, now);
      parts.backup ??= el("button", { type: "button", className: "cp-backup", hidden: true, onclick: () => go("computerSettings", { id: p.id, tab: "backups" }) });
      parts.now = nowPanel(c, now);
      parts.activity = activityPanel(now);
      root.replaceChildren(el("div", { className: "cp-one" },
        back(),
        el("div", { className: "cp-hero" },
          el("span", { className: "cp-tile big" }, icon("terminal", 40)),
          el("div", { className: "cp-hero-body" },
            el("div", { className: "cp-hero-title" }, el("h1", { text: c.name }), parts.pill),
            el("p", { className: "cp-spec mono", text: `${osName(c)} · ${plural(c.cores, "core")} · ${fmt(c.memory)} GB${c.box ? ` · on ${c.box}` : ""}` }),
            parts.backup,
            c.ours === false ? el("p", { className: "cp-warn", text: LESS_SECURE }) : null,
            failed.has(c.id) ? el("p", { className: "cp-why", role: "alert", text: failed.get(c.id) })
              : c.failed ? el("p", { className: "cp-why", text: c.failed }) : null),
          el("div", { className: "cp-acts" }, ...actions)),
        el("div", { className: "cp-panels" },
          el("section", { className: "cp-connect", ariaLabel: "Connect" },
            el("h2", { text: "Connect" }),
            el("div", { className: "cp-cmd" }, el("code", { className: "mono" }, el("span", { className: "prompt", text: "$ " }), sshLine(c)), copyButton(sshLine(c))),
            el("div", { className: "cp-connect-acts" },
              Object.assign(terminalButton(c), { disabled: c.state !== "running" }),
              terminals() ? el("c-button", { label: "Open desktop", variant: "secondary", disabled: c.state !== "running",
                onclick: () => go("computerDesktop", { id: c.id, name: c.name }) }) : null,
              terminals() ? el("c-button", { label: "Open website or program", variant: "secondary", disabled: c.state !== "running",
                onclick: () => import("./reach.js").then((m) => m.reachPopup(c)).catch(fail) }) : null),
            el("p", { className: "cp-addr mono", text: c.address })),
          parts.now,
          parts.activity)));
    };
    // only what changes is drawn again: an open menu stays open
    const redrawNow = () => {
      const c = last;
      if (!c || !root.isConnected || !parts.now) return;
      const now = nows.get(c.id);
      for (const [k, make] of [["pill", () => pill(c, now)], ["now", () => nowPanel(c, now)], ["activity", () => activityPanel(now)]]) {
        parts[k] = put(parts[k], make());
      }
    };
    const find = (l) => l.find((x) => x.id === p.id);
    // from this device's storage: what does not come leaves the line out
    const backups = () => {
      if (!last || gone(last)) return;
      ask({ do: "saves", id: p.id }).then((v) => {
        parts.backup.hidden = false;
        parts.backup.textContent = backupLine(v);
        parts.backup.classList.toggle("bad", Boolean(v.error));
      }, () => {}); // the Backups page itself says why
    };
    // with nothing kept to show, the page itself says what went wrong
    const refresh = () => load().then((l) => draw(find(l))).catch((e) => {
      if (last) { fail(e); return; }
      import("../../kit/empty.js");
      root.replaceChildren(back(), el("c-empty", { failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: () => { refresh().then(lookNow); } }) }));
    });
    const lookNow = () => { const c = last; if (c && !gone(c)) look(c).then(redrawNow); };
    const c = known && find(known);
    if (c) { draw(c); lookNow(); } else root.append(back());
    refresh().then(lookNow).then(backups);
    clearInterval(ticker);
    let n = 0;
    let told = false;
    ticker = setInterval(() => {
      if (!root.isConnected) { clearInterval(ticker); return; }
      n += 1;
      // while it does not come it is asked for again, and told of once
      if (last && busy(last)) load().then((l) => { told = false; draw(find(l)); }).catch((e) => { if (!told) fail(e); told = true; });
      lookNow();
      if (n % 4 === 0) backups();
    }, 4000);
    return root;
  },
  leave() { clearInterval(ticker); },
};

export const screens = { computers, computer, computerDesktop, computerTerminal, computersSettings, computerSettings };
