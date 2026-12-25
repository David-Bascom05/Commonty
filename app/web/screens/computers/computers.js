// Computers (docs/design/compute.md, Remote computers): the member's own
// Linux machines on the fleet. The list is drawn from the last answer and
// refreshed behind it (the app asks the controller at most once a minute);
// what each is doing now comes from its box every few seconds while a page
// shows it. Game servers are VMs too, but Games shows them, never this page
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { LESS_SECURE } from "../../kit/words.js";
import { invoke, go, fail, toast, when } from "../../app.js";

const ask = (action) => invoke("computers", { action });
// the menu's own file is read when a computer is first opened, after its button's
const withMenu = (button, ...menu) => {
  import("../../kit/iconbutton.js").then(() => import("../../kit/menu.js")).then((m) => m.menuButton(button, ...menu)).catch(fail);
  return button;
};
// the last answer, so the page draws at once
let known = null;
let room = null;
let images = [{ id: "nixos", name: "NixOS", base: "nixos" }];
// what each computer was doing at the last look, by id: its box's answer,
// with `error` when the last ask for it failed
const nows = new Map();
// the last figures each one's box gave, by id, each with when: shown, with
// its age, while a newer one is not known
const lasts = new Map();
// the looks while a page is open; none once it is left
let ticker = 0;

const WORDS = {
  running: ["Running", "ok"], starting: ["Starting", "wait"], stopping: ["Stopping", "wait"],
  stopped: ["Stopped", "off"], failed: ["Failed", "bad"], trash: ["In Trash", "off"], purging: ["Purging", "wait"],
};
// what this device asked a computer to do, by id, until the controller's
// list shows it done: the page says so at once and all through (a restart
// is stopping, then starting), however long its box takes to answer
const doing = new Map(); // id -> { what, at, answered }
const DOING = { start: "Starting…", stop: "Stopping…", restart: "Restarting…" };
// past this, the page stops waiting and says so
const DOING_MOST = 5 * 60_000;
// what went wrong with the last change, by id, shown on its page until the next
const failed = new Map();
const busy = (c) => ["starting", "stopping", "purging"].includes(c.state) || doing.has(c.id);
const gone = (c) => ["trash", "purging"].includes(c.state);
const plural = (n, one) => `${fmt(n)} ${one}${n === 1 ? "" : "s"}`;
const fmt = (n) => String(Math.round(n * 100) / 100);
const osName = (c) => images.find((i) => i.base === c.os)?.name ?? (c.os === "nixos" ? "NixOS" : c.os);
const disk = (c) => (c.system ?? 0) + (c.home ?? 0);
const sshLine = (c) => `commonty computer ssh ${c.name}`;

// a computer just made or moved: where it runs is not known yet, asked
// again at each look. Past this long its box has not answered
const PLACING_MOST = 5 * 60_000;
const PLACING = { starting: "Starting", moving: "Moving" };
const placing = (c, now) => (c.state === "running" && now?.placing && Date.now() - now.placingFrom < PLACING_MOST ? PLACING[now.placing] : null);

function uptime(since) {
  const s = Math.max(0, Date.now() / 1000 - since);
  if (s < 3600) return `${Math.max(1, Math.floor(s / 60))} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} d`;
}

function pill(c, now) {
  const d = doing.get(c.id);
  if (d) {
    return el("span", { className: "cp-pill wait", role: "status", ariaBusy: "true" },
      el("span", { className: "c-spin", ariaHidden: "true" }), DOING[d.what]);
  }
  const [label, tone] = placing(c, now) ? [placing(c, now), "wait"] : (WORDS[c.state] ?? [c.state, "off"]);
  const up = c.state === "running" && now?.since ? ` · ${uptime(now.since)}` : "";
  return el("span", { className: `cp-pill ${tone}`, role: "status" }, el("span", { className: "dot", ariaHidden: "true" }), label + up);
}

// a figure as a bar. One that is not known has no bar at all (an empty one
// reads as zero): it says so, why, and the last one known with its age
function bar(label, known, cls = "cp-bar", missing = "") {
  const head = (said) => el("div", { className: "cp-bar-head" }, el("span", { text: label }), el("span", { className: "mono", text: said }));
  if (!known) return el("div", { className: cls }, head("Not available"), el("p", { className: "cp-na", text: missing }));
  const pct = Math.round(Math.min(1, Math.max(0, known.share)) * 100);
  const fill = el("span");
  fill.style.width = `${pct}%`;
  return el("div", { className: cls }, head(known.said ?? `${pct}%`),
    el("div", { className: "cp-track", role: "meter", ariaLabel: label, ariaValueMin: "0", ariaValueMax: "100", ariaValueNow: String(pct) }, fill));
}

const gb = (n) => fmt(n / 2 ** 30);
const ratio = (part) => (typeof part?.used === "number" && part.total > 0
  ? { share: part.used / part.total, said: `${gb(part.used)} of ${gb(part.total)} GB` } : null);
// each figure of a box's answer, or null where it has none
const FIGURES = {
  cpu: (now) => (typeof now.cpu === "number" && Number.isFinite(now.cpu) ? { share: now.cpu } : null),
  memory: (now) => ratio(now.memory),
  system: (now) => ratio(now.system),
  home: (now) => ratio(now.home),
  disk: (now) => (ratio(now.system) && ratio(now.home)
    ? ratio({ used: now.system.used + now.home.used, total: now.system.total + now.home.total }) : null),
};

function remember(id, now) {
  const kept = lasts.get(id) ?? {};
  for (const [name, read] of Object.entries(FIGURES)) {
    const f = read(now);
    if (f) kept[name] = { ...f, at: Date.now() / 1000 };
  }
  lasts.set(id, kept);
}

function ago(at) {
  const s = Math.max(0, Date.now() / 1000 - at);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  return `${Math.floor(s / 3600)} h ago`;
}

// one figure of one computer: what its box says now, else why not
function figure(c, name, label, cls, said = false) {
  const now = nows.get(c.id);
  const on = c.state === "running" && now && !now.error && now.running;
  const known = on ? FIGURES[name](now) : null;
  if (known) return bar(label, said ? known : { share: known.share }, cls);
  let why = "Waiting for its box";
  if (c.state !== "running") why = "Not running";
  else if (now?.error) why = now.error;
  else if (now?.placing) why = placing(c, now) ?? "its box has not answered";
  else if (now) why = now.running ? (now.unknown?.[name === "system" || name === "home" ? "disk" : name] ?? "its box did not say") : "Not running on its box";
  why = why.charAt(0).toUpperCase() + why.slice(1);
  const last = lasts.get(c.id)?.[name];
  const before = last && ` · last ${(said && last.said) || `${Math.round(Math.min(1, last.share) * 100)}%`}, ${ago(last.at)}`;
  return bar(label, null, cls, why + (before ?? ""));
}

// the last hour of one figure, as the box kept it: a column a sample where
// its time is, none where the box has none
function graph(label, points) {
  const end = Math.max(points[points.length - 1].at, Date.now() / 1000);
  const columns = points.filter((p) => typeof p.share === "number" && p.at > end - 3600).map((p) => {
    const column = el("i");
    column.style.left = `${(((p.at - end + 3600) / 3600) * (100 - 100 / 60)).toFixed(2)}%`;
    column.style.height = `${(3 + Math.min(1, Math.max(0, p.share)) * 97).toFixed(1)}%`;
    return column;
  });
  const drawing = el("div", { className: "cp-columns", role: "img", ariaLabel: `${label}, the last hour` }, ...columns);
  return el("div", { className: "cp-graph" }, el("div", { className: "cp-bar-head" }, el("span", { text: label })), drawing);
}

function history(now) {
  const kept = now?.history ?? [];
  const of = (share) => kept.map((p) => ({ at: p.at, share: share(p) }));
  const lines = [["CPU", of((p) => p.cpu)],
    ["Memory", of((p) => (typeof p.memory === "number" && now.memory?.total ? p.memory / now.memory.total : null))]]
    .filter(([, points]) => points.filter((p) => typeof p.share === "number").length > 1);
  if (!lines.length) return null;
  return el("div", { className: "cp-history" }, el("h3", { text: "Last hour" }), ...lines.map(([label, points]) => graph(label, points)));
}

function copyButton(text, label = "Copy") {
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
async function change(c, what, draw) {
  if (doing.has(c.id)) return;
  failed.delete(c.id);
  const d = { what, at: Date.now(), answered: false };
  doing.set(c.id, d);
  draw();
  try {
    const now = await ask({ do: what, id: c.id });
    if (doing.get(c.id) !== d) return;
    d.answered = true;
    known = (known ?? []).map((x) => (x.id === c.id ? now : x));
    settle(now);
  } catch (err) {
    if (doing.get(c.id) === d) doing.delete(c.id);
    failed.set(c.id, `Could not ${what} ${c.name}: ${err}`);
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
    if (c.failed) {
      failed.set(c.id, `Could not ${d.what} ${c.name}: ${c.failed}`);
      fail(failed.get(c.id));
    }
  } else if (Date.now() - d.at > DOING_MOST) {
    doing.delete(c.id);
    failed.set(c.id, `${c.name} did not ${d.what} within ${DOING_MOST / 60_000} minutes: its box may be away`);
    fail(failed.get(c.id));
  }
}

// why the last list did not come, said on the page over the last one kept
let listError = null;

function adopt(r) {
  known = r.computers.filter((c) => (c.kind ?? "computer") === "computer");
  room = r.room ?? null;
  if (Array.isArray(r.images) && r.images.length) images = r.images;
}

async function load() {
  let r;
  try { r = await ask({ do: "list" }); } catch (e) { listError = String(e); throw e; }
  listError = r.error ?? null;
  adopt(r);
  for (const id of doing.keys()) {
    const c = known.find((x) => x.id === id);
    if (c) settle(c); else doing.delete(id);
  }
  return known;
}

async function look(c) {
  try {
    const now = await ask({ do: "now", id: c.id });
    const before = nows.get(c.id);
    nows.set(c.id, now.placing ? { ...now, placingFrom: before?.placingFrom ?? Date.now(), events: before?.events } : now);
    remember(c.id, now);
  } catch (err) {
    nows.set(c.id, { ...nows.get(c.id), error: String(err) });
  }
}

function card(c) {
  const now = nows.get(c.id);
  const open = () => go("computer", { id: c.id });
  return el("article", { className: "cp-card", dataset: { id: c.id }, tabIndex: 0, role: "link", ariaLabel: c.name,
    onclick: (e) => { if (!e.target.closest(".cp-ssh")) open(); },
    onkeydown: (e) => { if (e.key === "Enter" && e.target === e.currentTarget) open(); } },
    el("div", { className: "cp-card-head" },
      el("span", { className: "cp-tile" }, icon("terminal", 22)),
      el("div", { className: "cp-who" },
        el("span", { className: "cp-name", text: c.name }),
        el("span", { className: "cp-spec mono", text: `${osName(c)}${c.box ? ` · on ${c.box}` : ""}` })),
      pill(c, now)),
    el("div", { className: "cp-bars" },
      figure(c, "cpu", `CPU · ${plural(c.cores, "core")}`, "cp-bar"),
      figure(c, "memory", `Memory · ${fmt(c.memory)} GB`, "cp-bar"),
      figure(c, "disk", `Disk · ${fmt(disk(c))} GB`, "cp-bar")),
    el("div", { className: "cp-ssh" }, el("code", { className: "mono", text: sshLine(c) }), copyButton(sshLine(c), "")));
}

function trashRow(c, again) {
  const row = el("c-row", { icon: "terminal", title: c.name, meta: c.state === "purging" ? "Purging" : `${plural(c.cores, "core")} · ${fmt(c.memory)} GB`,
    action: c.state === "purging" ? "" : "Purge", danger: true, confirm: "Purge? Its disks are erased.",
    action2: c.state === "purging" ? "" : "Restore" });
  row.onaction = () => ask({ do: "purge", id: c.id }).then(() => toast(`${c.name} purged`)).then(again, fail);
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
function amount(label, unit, { min, max, step, value }, onchange) {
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

// a new computer, in a popup over the list
function newComputer() {
  const name = el("c-field", { className: "cp-newname", label: "Name", mono: true, maxlength: 40, placeholder: "dev", oninput: () => { if (name.error) name.error = null; } });
  const image = imagePicker(images, images[0]?.id, () => sum());
  const cores = amount("Cores", "cores", { min: 0.25, max: 64, step: 0.25, value: 2 }, () => sum());
  const memory = amount("Memory", "GB", { min: 0.5, max: 512, step: 0.5, value: 4 }, () => sum());
  const size = amount("Disk", "GB", { min: 16, max: 1024, step: 1, value: 32 }, () => sum());
  const limit = el("p", { className: "cp-limit mono" });
  const warn = el("p", { className: "cp-warn", text: LESS_SECURE });
  const where = el("c-choice", { ariaLabel: "Runs on", value: "any", options: [{ value: "any", label: "Any box" }, { value: "mine", label: "My hardware only" }] });
  where.addEventListener("change", () => fit());
  const line = el("p", { className: "cp-foot-sum mono" });
  const make = el("button", { type: "button", className: "c-btn primary", text: "Create" });
  function fit() {
    const r = room?.[where.value];
    warn.hidden = where.value !== "any";
    if (r) {
      cores.limit(r.cores);
      memory.limit(r.memory);
      limit.textContent = `up to ${plural(r.cores, "core")} · ${fmt(r.memory)} GB on ${r.box}`;
    } else {
      limit.textContent = where.value === "mine" ? "None of your boxes has room now" : "No box has room now";
    }
    make.disabled = !r;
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
    field("Runs on", where, warn),
    el("button", { type: "submit", hidden: true }));
  const p = popup({ title: "New computer", className: "cp-pop", body,
    foot: [line, el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), make] });
  async function create() {
    name.error = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(name.value) ? null : "Lowercase letters, digits and dashes, a letter or digit at each end";
    if (name.error) { name.focus(); return; }
    make.disabled = true;
    try {
      const c = await ask({ do: "create", name: name.value, image: image.value, cores: cores.value, memory: memory.value, disk: size.value, where: where.value });
      known = [...(known ?? []), c];
      p.close();
      go("computer", { id: c.id });
    } catch (err) { fail(err); make.disabled = false; }
  }
  make.onclick = create;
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
    const draw = (list) => {
      said();
      // a late answer for a page already left
      if (!page.isConnected && page.querySelector(".cp-card")) return;
      const live = list.filter((c) => !gone(c));
      const run = live.filter((c) => c.state === "running");
      summary.textContent = `${run.length} running · ${plural(run.reduce((a, c) => a + c.cores, 0), "core")} · ${fmt(run.reduce((a, c) => a + c.memory, 0))} GB in use`;
      grid.replaceChildren(...live.map(card),
        el("button", { type: "button", className: "cp-card cp-add", onclick: newComputer }, icon("plus", 20), "New computer"));
      const out = list.filter(gone);
      trash.hidden = out.length === 0;
      trash.replaceChildren(el("summary", {}, icon("down", 14), el("span", { text: "Trash" }), el("span", { className: "mono", text: String(out.length) })),
        ...out.map((c) => trashRow(c, again)));
    };
    const looks = () => Promise.all((known ?? []).filter((c) => c.state === "running").map(look)).then(() => known && draw(known));
    const again = () => load().then((l) => { draw(l); return looks(); }).catch(() => { if (known) draw(known); else said(); });
    page.append(
      el("div", { className: "cp-top" },
        el("div", {}, el("h1", { text: "Computers" }), summary),
        el("button", { type: "button", className: "c-btn primary cp-new-btn", onclick: newComputer }, icon("plus", 16), "New computer")),
      error, grid, trash);
    // drawn at once from what this device has: the last list this run,
    // else the one kept from before; the controller asked behind
    if (known) draw(known);
    else {
      ask({ do: "known" }).then((r) => { if (r && !known) { adopt(r); draw(known); } }).catch(() => {});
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
  return el("section", { className: "cp-now", ariaLabel: "Now" },
    el("h2", { text: "Now" }),
    figure(c, "cpu", `CPU · ${plural(c.cores, "core")}`, "cp-meter"),
    figure(c, "memory", "Memory", "cp-meter", true),
    figure(c, "system", "System disk", "cp-meter", true),
    figure(c, "home", "Home disk", "cp-meter", true),
    history(now));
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

// Open terminal: busy while the device finds and starts one (it waits a
// moment to see the terminal did not fail), and what went wrong said
function terminalButton(c) {
  const b = el("button", { type: "button", className: "c-btn primary" }, icon("terminal", 16), "Open terminal");
  b.onclick = async () => {
    b.disabled = true;
    b.ariaBusy = "true";
    try { await ask({ do: "terminal", id: c.id }); } catch (err) { fail(`Could not open a terminal: ${err}`); }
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
    const draw = (c) => {
      if (!root.isConnected && root.childElementCount) return;
      if (!c) { go("computers"); return; }
      last = c;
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
        withMenu(el("c-iconbutton", { className: "cp-more", icon: "more", label: "More" }), [
          { label: "Reset system, keep my files", onpick: () => confirmPopup({ title: "Reset system?", yes: "Reset system", danger: false,
            text: `${c.name} gets a new system disk from its image. Everything in /home stays.`,
            onyes: () => ask({ do: "rebuild", id: c.id }).then(refresh, (e) => { fail(e); throw e; }) }) },
          { label: "Delete", danger: true, onpick: () => confirmPopup({ title: `Delete ${c.name}?`, yes: "Delete", text: "It stops and goes to Trash, where it can be restored or purged.",
            onyes: () => ask({ do: "delete", id: c.id }).then(() => go("computers"), (e) => { fail(e); throw e; }) }) },
        ], { align: "end" }),
      ];
      parts.pill = pill(c, now);
      parts.now = nowPanel(c, now);
      parts.activity = activityPanel(now);
      root.replaceChildren(el("div", { className: "cp-one" },
        el("c-button", { className: "cp-back", variant: "secondary", size: "tiny", icon: "back", label: "Computers", onclick: () => go("computers") }),
        el("div", { className: "cp-hero" },
          el("span", { className: "cp-tile big" }, icon("terminal", 40)),
          el("div", { className: "cp-hero-body" },
            el("div", { className: "cp-hero-title" }, el("h1", { text: c.name }), parts.pill),
            el("p", { className: "cp-spec mono", text: `${osName(c)} · ${plural(c.cores, "core")} · ${fmt(c.memory)} GB${c.box ? ` · on ${c.box}` : ""}` }),
            c.ours === false ? el("p", { className: "cp-warn", text: LESS_SECURE }) : null,
            failed.has(c.id) ? el("p", { className: "cp-why", role: "alert", text: failed.get(c.id) })
              : c.failed ? el("p", { className: "cp-why", text: c.failed }) : null),
          el("div", { className: "cp-acts" }, ...actions)),
        el("div", { className: "cp-panels" },
          el("section", { className: "cp-connect", ariaLabel: "Connect" },
            el("h2", { text: "Connect" }),
            el("div", { className: "cp-cmd" }, el("code", { className: "mono" }, el("span", { className: "prompt", text: "$ " }), sshLine(c)), copyButton(sshLine(c))),
            el("div", { className: "cp-connect-acts" },
              terminalButton(c),
              el("button", { type: "button", className: "c-btn", disabled: true }, icon("code", 16), "Open in VS Code")),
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
        const next = make();
        parts[k].replaceWith(next);
        parts[k] = next;
      }
    };
    const find = (l) => l.find((x) => x.id === p.id);
    const refresh = () => load().then((l) => draw(find(l))).catch(fail);
    const lookNow = () => { const c = last; if (c && !gone(c)) look(c).then(redrawNow); };
    const c = known && find(known);
    if (c) draw(c);
    refresh().then(lookNow);
    clearInterval(ticker);
    let n = 0;
    ticker = setInterval(() => {
      if (!root.isConnected) { clearInterval(ticker); return; }
      n += 1;
      if (last && busy(last)) refresh();
      lookNow();
    }, 4000);
    return root;
  },
  leave() { clearInterval(ticker); },
};

export const screens = { computers, computer };
