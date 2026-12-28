// Computers' settings, and one computer's: the sections on the left, the
// picked one's rows on the right, as Settings has them (settings.css). What
// neither the controller nor a box can change yet is shown, with no button
"use strict";

import { el } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { popup } from "../../kit/popup.js";
import { LESS_SECURE } from "../../kit/words.js";
import { invoke, go, fail, refresh, settingsWrite, status, toast, when } from "../../app.js";
import { amount, ask, askDelete, askReset, bar, busy, change, copyButton, disk, fmt, gone, imagePicker, images, known, load, look, newComputer, nows, osName, partOf, pill, plural, put, putOff, room, sshLine, startsWith } from "./computers.js";
import { afterPurge, allBackupsTab, backupsTab } from "./backups.js";

// a terminal of the app's own is on Linux and Mac (docs/design/terminal.md)
export const terminals = () => !status?.canScan && !/Win/.test(navigator.platform);

const section = (title, ...kids) => el("section", { className: "sect" }, el("h2", { text: title }), ...kids);
const rows = (...kids) => el("div", { className: "card rows" }, ...kids);
const said = (text) => el("span", { className: "cp-said", text });
const value = (iconName, title, text, meta = "") => el("c-row", { icon: iconName, title, meta, end: said(text) });
const copied = (iconName, title, text, copy = text) => el("c-row", { className: "cp-copied", icon: iconName, title, meta: text, end: copyButton(copy) });
const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick });
const size = (c) => `${plural(c.cores, "core")} · ${fmt(c.memory)} GB`;

// the page both are: `up` where Back goes, `tabs` [{ key, label, icon, body }]
function shell({ screen, params, title, of = "", up, upLabel, tabs }) {
  const active = tabs.find((t) => t.key === params.tab) ?? tabs[0];
  const bar = el("c-sidenav", { tabs, active: active.key, label: title });
  bar.addEventListener("change", (e) => {
    go(screen, { ...params, tab: e.detail });
    document.querySelector(".cp-set c-sidenav")?.focusActive();
  });
  const back = el("c-button", { className: "cp-back", variant: "secondary", size: "tiny", icon: "back", label: upLabel, onclick: up });
  return el("div", { className: `settings cp-set${params.tab ? " open" : ""}` },
    el("nav", { className: "side" }, back, el("h1", { text: title, title }), bar),
    el("div", { className: "page" }, el("h2", { className: "page-title", text: of ? `${of} · ${active.label}` : active.label }), active.body()));
}
const sections = (...kids) => el("div", { className: "tab cp-sects" }, ...kids);

// what a slow ask gives, drawn when it comes; why it did not, said with a way to ask again
function later(ask_, draw) {
  const box = el("div", { className: "tab cp-sects" }, el("div", { className: "empty", text: "Loading…" }));
  const run = () => ask_().then((v) => box.replaceChildren(...draw(v).filter(Boolean))).catch((e) => {
    box.replaceChildren(el("div", { className: "cp-wide" }, says(el("div", { className: "empty" }), String(e)), button("Try again", run)));
  });
  run();
  return box;
}

// what a new computer starts with, kept as it is changed
function newTab() {
  const now = startsWith();
  let saving = 0;
  const save = () => {
    clearTimeout(saving);
    saving = setTimeout(async () => {
      const to = { cpuMillis: Math.round(cores.value * 1000), memoryMb: Math.round(memory.value * 1024), diskGb: disk.value, image: system.value, mine: where.value === "mine" };
      try { await settingsWrite(() => invoke("set_setting", { name: "newComputer", value: to })); await refresh(); }
      catch (e) { fail(e); }
    }, 300);
    draw();
  };
  const cores = amount("Cores", "cores", { min: 0.25, max: 64, step: 0.25, value: now.cores }, save);
  const memory = amount("Memory", "GB", { min: 0.5, max: 512, step: 0.5, value: now.memory }, save);
  const disk = amount("Disk", "GB", { min: 16, max: 1024, step: 1, value: now.disk }, save);
  const system = imagePicker(images, now.image, save);
  const where = el("c-choice", { ariaLabel: "Runs on", value: now.where, options: [{ value: "any", label: "Any box" }, { value: "mine", label: "My hardware only" }] });
  where.addEventListener("change", save);
  const line = el("p", { className: "cp-start mono" });
  const fits = el("p", { className: "cp-quiet" });
  const draw = () => {
    const most = room?.[system.value]?.[where.value];
    if (most) { cores.limit(Math.max(most.cores, now.cores)); memory.limit(Math.max(most.memory, now.memory)); }
    line.textContent = `${images.find((i) => i.id === system.value)?.name ?? system.value} · ${plural(cores.value, "core")} · ${fmt(memory.value)} GB · ${disk.value} GB disk`;
    fits.textContent = !known ? "" : most ? `Room now for up to ${plural(most.cores, "core")} · ${fmt(most.memory)} GB, on ${most.box}`
      : where.value === "mine" ? "None of your boxes has room now" : "No box has room now";
  };
  draw();
  if (!known) load().then(draw).catch((e) => says(fits, `What your boxes have room for did not come: ${e}`));
  return sections(
    el("section", { className: "sect cp-wide" }, el("h2", { text: "A new computer starts with" }),
      el("div", { className: "card cp-starts" }, el("div", {}, line, fits),
        el("c-button", { label: "New computer", icon: "plus", onclick: () => newComputer() }))),
    section("Size", el("div", { className: "card cp-pad" }, cores, memory, disk)),
    section("System and place", el("div", { className: "card cp-pad" },
      el("div", { className: "cp-field" }, el("span", { className: "lab", text: "System" }), system),
      el("div", { className: "cp-field" }, el("span", { className: "lab", text: "Runs on" }), where, el("p", { className: "cp-warn", text: LESS_SECURE })))));
}

const opened = (at) => (at ? `Last opened from this device: ${when(at)}` : "Not opened from this device yet");
const keyRow = (v) => copied("key", "This device's SSH key", v.fingerprint, v.key);

function accessTab() {
  const where = terminals() ? el("c-select", { bare: true, size: "small", label: "Open terminal in", value: status.settings.terminalHere ? "here" : "own",
    options: [{ value: "own", label: "A window on the desktop" }, { value: "here", label: "The app" }],
    onchange: async () => {
      try { await settingsWrite(() => invoke("set_setting", { name: "terminalHere", value: where.value === "here" })); }
      catch (e) { fail(e); }
      await refresh();
      where.value = status.settings.terminalHere ? "here" : "own";
    } }) : null;
  const terminal = where ? section("Terminal", rows(el("c-row", { icon: "terminal", title: "Open terminal in", end: where }))) : null;
  return later(async () => { if (!known) await load(); return ask({ do: "access" }); }, (v) => {
    const mine = known.filter((c) => !gone(c));
    return [terminal,
      section("Access key", rows(keyRow(v))),
      mine.length ? el("section", { className: "sect cp-wide" }, el("h2", { text: "Computers" }), el("p", { className: "cp-quiet", text: "Each has a key of its own, and every device of your account opens it." }),
        rows(...mine.map((c) => el("c-row", { icon: "terminal", title: c.name, meta: opened(v.opened[c.id]), action2: "Settings",
          onaction2: () => go("computerSettings", { id: c.id, tab: "access" }) })))) : null];
  });
}

const KINDS = {
  computer: (t) => ({ icon: "terminal", title: t.name, meta: "Computer", action2: "Settings", onaction2: () => go("computerSettings", { id: t.id }) }),
  game: (t) => ({ icon: "game", title: t.name, meta: "Game server", action2: "Open", onaction2: () => go("gameServer", { id: t.id }) }),
  given: (t) => ({ icon: "team", title: t.name, meta: t.owner ? `Chipped in to ${t.owner}'s game server` : "Chipped in to a game server" }),
};

function allowanceTab() {
  return later(async () => { if (!known) await load(); return ask({ do: "allowance" }); }, (v) => {
    const used = (k) => v.takes.reduce((a, t) => a + t[k], 0);
    const meter = (label, k, words) => {
      const u = used(k), all = u + (v.free?.[k] ?? 0);
      return bar(label, v.free ? (all ? u / all : 1) : null, "cp-meter", v.free ? `${words(u)} used · ${words(v.free[k])} free` : null);
    };
    const mine = known.filter((c) => c.ours && !gone(c));
    return [
      v.error ? el("div", { className: "cp-wide" }, el("c-notice", { tone: "warn", failure: `This may be out of date: ${v.error}` })) : null,
      el("section", { className: "sect cp-wide" }, el("h2", { text: "On other people's boxes" }),
        el("div", { className: "card" },
          el("div", { className: "cp-meters" }, meter("Cores", "cores", (n) => plural(n, "core")), meter("Memory", "memory", (n) => `${fmt(n)} GB`)),
          v.takes.length ? el("div", { className: "rows cp-takes" }, ...v.takes.map((t) => {
            const row = el("c-row", { ...(KINDS[t.kind] ?? KINDS.given)(t) });
            row.badge = size(t);
            row.badgeTone = "grey";
            return row;
          })) : null)),
      mine.length ? el("section", { className: "sect cp-wide" }, el("h2", { text: "On your own hardware" }), el("p", { className: "cp-quiet", text: "These take nothing of the allowance." }),
        rows(...mine.map((c) => el("c-row", { icon: "terminal", title: c.name, meta: `On ${c.box}`, badge: size(c), badgeTone: "grey", action2: "Settings",
          onaction2: () => go("computerSettings", { id: c.id }) })))) : null];
  });
}

export const computersSettings = {
  frame: "app",
  service: "Computers",
  sub: true,
  search: false,
  render(p) {
    return shell({ screen: "computersSettings", params: p, title: "Computers settings", up: () => go("computers"), upLabel: "Computers", tabs: [
      { key: "new", label: "New computers", icon: "plus", body: newTab },
      { key: "backups", label: "Backups", icon: "clock", body: () => allBackupsTab(p.of, (of) => go("computersSettings", { tab: "backups", of })) },
      { key: "access", label: "Access", icon: "key", body: accessTab },
      { key: "allowance", label: "Allowance", icon: "box", body: allowanceTab }] });
  },
  back() { go(document.querySelector(".cp-set.open") && matchMedia("(max-width: 720px)").matches ? "computersSettings" : "computers"); return true; },
};

// one computer's size, each part with how much of it is in use
function sizeOf(c) {
  const now = nows.get(c.id), live = now?.running ? now : null;
  const gb = (n) => `${fmt(n / 2 ** 30)} GB`;
  const part = (label, whole, share, right) => el("div", { className: "cp-part" }, el("b", { className: "mono", text: whole }), bar(label, share, "cp-meter", right));
  const of = (label, whole, p) => part(label, `${fmt(whole)} GB`, partOf(c, p), p?.used != null ? `${gb(p.used)} used` : null);
  return el("div", { className: "cp-parts" },
    part("CPU", plural(c.cores, "core"), c.state === "running" ? live?.cpu ?? null : undefined),
    of("Memory", c.memory, live?.memory), of("System disk", c.system, live?.system), of("Home disk", c.home, live?.home));
}

// the largest disk the form for a new one offers too
const DISK_MOST = 1024;
function askLarger(c, draw) {
  const has = Math.round(disk(c));
  const size = amount("Disk", "GB", { min: has + 1, max: DISK_MOST, step: 1, value: Math.min(DISK_MOST, has * 2) }, () => { /* read when it is asked for */ });
  const p = popup({ title: `Make ${c.name}'s disk larger`, className: "cp-pop",
    body: el("div", { className: "cp-new" }, size,
      el("p", { className: "cp-quiet", text: `It has ${has} GB now, and cannot be made smaller again.${c.state === "running" ? " Its system uses the new space after a restart." : ""}` })),
    foot: [el("c-button", { label: "Cancel", variant: "secondary", onclick: () => p.close() }),
      el("c-button", { label: "Make larger", onclick: () => { p.close(); putOff.delete(c.id); change(c, "resize", draw, { disk: size.value }); } })] });
}

// under its size: a larger disk, what came of it, and another of this size
function madeOf(c, draw) {
  const restart = c.state === "running" && !busy(c) && nows.get(c.id)?.grown && !putOff.has(c.id);
  return el("div", { className: "cp-under" },
    c.notLarger ? el("div", { className: "cp-made" }, el("p", { className: "cp-why", text: `Its disk was not made larger: ${c.notLarger}` })) : null,
    restart ? el("div", { className: "cp-made" }, el("p", { className: "cp-quiet", text: "Its system uses the new space after a restart." }),
      el("span", { className: "cp-both" }, button("Later", () => { putOff.add(c.id); draw(); }), button("Restart now", () => change(c, "restart", draw)))) : null,
    el("div", { className: "cp-made" }, el("p", { className: "cp-quiet", text: "Its name, cores and memory are set when it is made." }),
      el("span", { className: "cp-both" },
        // how large it is may not be known of one made long ago
        !gone(c) && c.system && c.home && disk(c) < DISK_MOST ? el("c-button", { label: "Larger disk", variant: "secondary", size: "small", disabled: busy(c), onclick: () => askLarger(c, draw) }) : null,
        button("New computer this size", () => newComputer(c)))));
}

// what can be done to it: reset and put in Trash, or taken out of there
function endings(c) {
  const did = (what, word) => () => ask({ do: what, id: c.id }).then(() => { toast(`${c.name} ${word}`); go("computers"); }, fail);
  if (c.state === "purging") return section("Trash", rows(value("trash", "Being purged", "Its disks are erased")));
  if (gone(c)) {
    return section("Trash", rows(
      el("c-row", { icon: "undo", title: "Restore", meta: "It comes back stopped, with everything on it.", action2: "Restore", onaction2: did("restore", "restored") }),
      el("c-row", { icon: "trash", title: "Purge", meta: "Its disks are erased. Its backups stay.", action: "Purge", danger: true, confirm: "Purge? Its disks are erased. Its backups stay.",
        onaction: () => ask({ do: "purge", id: c.id }).then(() => { toast(`${c.name} purged`); go("computers"); return afterPurge(c); }).catch(fail) })));
  }
  return section("Reset and delete", rows(
    el("c-row", { icon: "redo", title: "Reset system", meta: "A new system disk from its image. Everything in /home stays.",
      end: button("Reset system", () => askReset(c, () => toast(`${c.name} gets a new system disk`))) }),
    el("c-row", { icon: "trash", title: "Delete", meta: "It stops and goes to Trash, where it can be restored or purged.",
      end: el("c-button", { label: "Delete", variant: "danger", size: "small", onclick: () => askDelete(c) }) })));
}

function generalTab(c, draw) {
  const end = endings(c);
  end.classList.add("cp-wide");
  return sections(
    section("Computer", rows(value("terminal", "Name", c.name), value("box", "System", osName(c)),
      el("c-row", { icon: "power", title: "State", end: pill(c, nows.get(c.id)) }))),
    section("Where it runs", rows(value("box", "Box", c.box || "Not known yet"),
      value("lock", "Hardware", c.ours ? "Yours" : "Another member's", c.ours ? "" : LESS_SECURE),
      value("person", "Allowance", c.ours || gone(c) ? "Takes none" : size(c)))),
    el("section", { className: "sect cp-wide" }, el("h2", { text: "Size" }), el("div", { className: "card" }, sizeOf(c), madeOf(c, draw))),
    end);
}

function oneAccessTab(c) {
  const key = el("div", { className: "card rows" }, el("div", { className: "empty", text: "Loading…" }));
  const run = () => ask({ do: "access", id: c.id }).then((v) => key.replaceChildren(v.its ? copied("key", "This computer's SSH key", v.its.fingerprint, v.its.key) : keyRow(v), value("clock", "Last opened from this device", v.opened[c.id] ? when(v.opened[c.id]) : "Not yet")))
    .catch((e) => key.replaceChildren(says(el("div", { className: "empty" }), String(e))));
  run();
  return sections(
    section("Address", rows(copied("terminal", "SSH", sshLine(c)), copied("globe", "On your network", c.address), copied("person", "Login", c.user))),
    section("Access key", key, el("p", { className: "cp-quiet cp-after", text: "Every device of your account opens it. A computer made with an earlier version opens on your other devices once the one it was made on has been on." })));
}

export const computerSettings = {
  frame: "app",
  service: "Computers",
  sub: true,
  search: false,
  render(p) {
    const root = el("div", { className: "cp-one-set" });
    const params = { id: p.id, ...(p.tab ? { tab: p.tab } : {}) };
    this.under = null;
    const draw = () => {
      const c = known.find((x) => x.id === p.id);
      // after this page is in its place, so the list is not put behind it
      if (!c) { setTimeout(() => go("computers")); return; }
      root.replaceChildren(shell({ screen: "computerSettings", params, title: c.name, of: c.name, up: () => go(gone(c) ? "computers" : "computer", { id: c.id }), upLabel: gone(c) ? "Computers" : "Overview", tabs: [
        { key: "general", label: "General", icon: "gear", body: () => generalTab(c, now) },
        { key: "backups", label: "Backups", icon: "clock", body: () => backupsTab(c) },
        { key: "access", label: "Access", icon: "key", body: () => oneAccessTab(c) }] }));
    };
    // its state and numbers as its box says them, while the page shows
    const now = () => {
      const c = known?.find((x) => x.id === p.id);
      if (!c || !root.querySelector(".cp-parts")) return;
      put(root.querySelector(".cp-pill"), pill(c, nows.get(c.id)));
      put(root.querySelector(".cp-parts"), sizeOf(c));
      const under = [c.notLarger, nows.get(c.id)?.grown, putOff.has(c.id), busy(c), c.state, disk(c)].join();
      if (under !== this.under) { this.under = under; root.querySelector(".cp-under").replaceWith(madeOf(c, now)); }
    };
    const lookNow = () => { const c = known?.find((x) => x.id === p.id); if (c && !gone(c)) look(c).then(now); };
    clearInterval(this.ticker);
    this.ticker = setInterval(() => {
      if (!root.isConnected) { clearInterval(this.ticker); return; }
      const c = known?.find((x) => x.id === p.id);
      if (c && busy(c)) load().then(now, () => { /* its last state stays, and it is asked for again */ });
      lookNow();
    }, 4000);
    if (known) { draw(); lookNow(); }
    else {
      root.append(el("div", { className: "empty", text: "Loading…" }));
      load().then(draw).catch((e) => root.replaceChildren(says(el("div", { className: "empty" }), String(e))));
    }
    this.id = p.id;
    return root;
  },
  leave() { clearInterval(this.ticker); },
  back() { go(document.querySelector(".cp-set.open") && matchMedia("(max-width: 720px)").matches ? "computerSettings" : "computer", { id: this.id }); return true; },
};
