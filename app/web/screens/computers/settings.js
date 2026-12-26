// Computers' settings, and one computer's: the sections on the left, the
// picked one's rows on the right, on the kit's settings page. What
// neither the controller nor its box can change yet is shown, with no button
"use strict";

import { el } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { popup } from "../../kit/popup.js";
import { LESS_SECURE } from "../../kit/words.js";
import { invoke, go, fail, refresh, settingsWrite, status, toast, when } from "../../app.js";
import { amount, ask, askDelete, askReset, bar, busy, copyButton, disk, fmt, gone, imagePicker, images, known, load, look, newComputer, nows, osName, partOf, pill, plural, put, room, sshLine, startsWith } from "./computers.js";

// a terminal of the app's own is on Linux and Mac (docs/design/terminal.md)
const terminals = () => !status?.canScan && !/Win/.test(navigator.platform);

const section = (title, ...kids) => el("section", { className: "sect" }, el("h2", { text: title }), ...kids);
const rows = (...kids) => el("div", { className: "card rows" }, ...kids);
const said = (text) => el("span", { className: "cp-said", text });
const value = (iconName, title, text, meta = "") => el("c-row", { icon: iconName, title, meta, end: said(text) });
const copied = (iconName, title, text, copy = text) => el("c-row", { className: "cp-copied", icon: iconName, title, meta: text, end: copyButton(copy) });
const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick });
// a number and its unit are never on two lines
const size = (c) => `${plural(c.cores, "core")} · ${fmt(c.memory)} GB`.replace(/ (?=core|GB)/g, "\u00a0");

// the page both are: `up` where Back goes, `tabs` [{ key, label, icon, body }]
function shell({ screen, params, title, up, upLabel, tabs }) {
  const { tab, ...rest } = params;
  const active = tabs.find((t) => t.key === tab) ?? tabs[0];
  return el("c-settings", { className: "cp-set", sections: tabs, active: active.key, open: Boolean(tab), label: title, back: upLabel, body: active.body(),
    onpick: (e) => go(screen, { ...params, tab: e.detail }),
    onback: (e) => (e.detail === "list" ? go(screen, rest) : up()) });
}
const sections = (...kids) => el("c-sections", { className: "tab cp-sects" }, ...kids);
// on a phone a section stands without the list and the name over it
const whose = (c) => el("p", { className: "cp-whose", text: c.name });

// what a slow ask gives, drawn when it comes; why it did not, said with a way to ask again
function later(ask_, draw) {
  const box = sections(el("div", { className: "empty", text: "Loading…" }));
  const run = () => ask_().then((v) => box.replaceChildren(...draw(v).filter(Boolean))).catch((e) => {
    box.replaceChildren(el("div", { className: "empty cp-later" }, says(el("div"), String(e)), button("Try again", run)));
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
  const warn = el("p", { className: "cp-warn", text: LESS_SECURE });
  const line = el("p", { className: "cp-start mono" });
  const fits = el("p", { className: "cp-quiet" });
  const draw = () => {
    const most = room?.[where.value];
    warn.hidden = where.value !== "any";
    if (most) { cores.limit(Math.max(most.cores, now.cores)); memory.limit(Math.max(most.memory, now.memory)); }
    line.textContent = `${images.find((i) => i.id === system.value)?.name ?? system.value} · ${plural(cores.value, "core")} · ${fmt(memory.value)} GB · ${disk.value} GB disk`;
    fits.textContent = !known ? "" : most ? `Room now for up to ${plural(most.cores, "core")} · ${fmt(most.memory)} GB, on ${most.box}`
      : where.value === "mine" ? "None of your boxes has room now" : "No box has room now";
  };
  draw();
  if (!known) load().then(draw).catch((e) => says(fits, `What your boxes have room for did not come: ${e}`));
  return sections(
    el("section", { className: "sect wide" }, el("h2", { text: "A new computer starts with" }),
      el("div", { className: "card cp-starts" }, el("div", {}, line, fits),
        el("c-button", { label: "New computer", icon: "plus", onclick: () => newComputer() }))),
    section("Size of a new computer", el("div", { className: "card cp-pad" }, cores, memory, disk)),
    section("System and place of a new computer", el("div", { className: "card cp-pad" },
      el("div", { className: "cp-field" }, el("span", { className: "lab", text: "System" }), system),
      el("div", { className: "cp-field" }, el("span", { className: "lab", text: "Runs on" }), where, warn))));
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
      mine.length ? el("section", { className: "sect wide" }, el("h2", { text: "Computers" }),
        rows(...mine.map((c) => el("c-row", { icon: "terminal", title: c.name, meta: opened(v.opened[c.id]), action2: "Settings",
          onaction2: () => go("computerSettings", { id: c.id, tab: "access" }) })))) : null];
  });
}

const KINDS = {
  computer: (t) => ({ icon: "terminal", title: t.name, meta: `Computer · ${size(t)}`, action2: "Settings", onaction2: () => go("computerSettings", { id: t.id }) }),
  game: (t) => ({ icon: "game", title: t.name, meta: `Game server · ${size(t)}`, action2: "Open", onaction2: () => go("gameServer", { id: t.id }) }),
  given: (t) => ({ icon: "team", title: t.name, meta: `${t.owner ? `Chipped in to ${t.owner}'s game server` : "Chipped in to a game server"} · ${size(t)}` }),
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
      v.error ? el("div", {}, el("c-notice", { tone: "warn", failure: `This may be out of date: ${v.error}` })) : null,
      el("section", { className: "sect wide" }, el("h2", { text: "On other people's boxes" }),
        el("div", { className: "card" },
          el("div", { className: "cp-meters" }, meter("Cores", "cores", (n) => plural(n, "core")), meter("Memory", "memory", (n) => `${fmt(n)} GB`)),
          v.takes.length ? el("div", { className: "rows cp-takes" }, ...v.takes.map((t) => el("c-row", (KINDS[t.kind] ?? KINDS.given)(t)))) : null)),
      mine.length ? el("section", { className: "sect wide" }, el("h2", { text: "On your own hardware" }), el("p", { className: "cp-quiet", text: "These take nothing of the allowance." }),
        rows(...mine.map((c) => el("c-row", { icon: "terminal", title: c.name, meta: `On ${c.box} · ${size(c)}`, action2: "Settings",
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
      { key: "access", label: "Access", icon: "key", body: accessTab },
      { key: "allowance", label: "Allowance", icon: "box", body: allowanceTab }] });
  },
  back() { go(document.querySelector(".cp-set.open") && matchMedia("(max-width: 720px)").matches ? "computersSettings" : "computers"); return true; },
};

// one computer's size, each part with how much of it is in use
function sizeOf(c) {
  const now = nows.get(c.id), live = now?.running ? now : null;
  const gb = (n) => `${fmt(n / 2 ** 30)} GB`;
  // what is not running uses nothing: its size alone, with no empty bar
  const part = (label, whole, share, right) => el("div", { className: "cp-part" }, el("b", { className: "mono", text: whole }),
    c.state === "running" ? bar(label, share, "cp-meter", right) : el("span", { className: "cp-of", text: label }));
  const of = (label, whole, p) => part(label, `${fmt(whole)} GB`, partOf(c, p), p?.used != null ? `${gb(p.used)} used` : null);
  return el("div", { className: "cp-parts" },
    part("CPU", plural(c.cores, "core"), live?.cpu ?? null),
    of("Memory", c.memory, live?.memory), of("System disk", c.system, live?.system), of("Home disk", c.home, live?.home));
}

// what can be done to it: reset and put in Trash, or taken out of there
function endings(c) {
  const did = (what, word) => () => ask({ do: what, id: c.id }).then(() => { toast(`${c.name} ${word}`); go("computers"); }, fail);
  if (c.state === "purging") return section("Trash", rows(value("trash", "Being purged", "Its disks are erased")));
  if (gone(c)) {
    return section("Trash", rows(
      el("c-row", { icon: "undo", title: "Restore", meta: "It comes back stopped, with everything on it.", action2: "Restore", onaction2: did("restore", "restored") }),
      el("c-row", { icon: "trash", title: "Purge", meta: "Its disks are erased, and it cannot come back.", action: "Purge", danger: true, confirm: "Purge? Its disks are erased.", onaction: did("purge", "purged") })));
  }
  return section("Reset and delete", rows(
    el("c-row", { icon: "redo", title: "Reset system", meta: "A new system disk from its image. Everything in /home stays.",
      end: button("Reset system", () => askReset(c, () => toast(`${c.name} gets a new system disk`))) }),
    el("c-row", { icon: "trash", title: "Delete", meta: "It stops and goes to Trash, where it can be restored or purged.",
      end: el("c-button", { label: "Delete", variant: "danger", size: "small", onclick: () => askDelete(c) }) })));
}

// what it is and where it runs, side by side over the page's width
function facts(c) {
  const fact = (label, what, note = "") => el("div", { className: "cp-fact" }, el("dt", { text: label }), el("dd", {}, typeof what === "string" ? el("span", { text: what }) : what,
    note ? el("small", { text: note }) : null));
  return el("dl", { className: "card cp-facts" },
    fact("State", pill(c, nows.get(c.id))),
    fact("Size", size(c), `${fmt(disk(c))} GB disk`), fact("System", osName(c)),
    fact("Box", c.box || "Not known yet", c.ours ? "Your own hardware" : LESS_SECURE),
    fact("Allowance", c.ours || gone(c) ? "Not used" : size(c)));
}

// its name, changed in its row: its box puts it on, restarting one that runs
function naming(c) {
  const row = el("c-row", { icon: "terminal", title: c.name });
  if (c.renaming) { row.badge = "Renaming"; row.badgeTone = "amber"; row.meta = `It was ${c.renaming}. Its box is putting the new name on.`; }
  else row.meta = c.canRename && c.state === "running" ? `${c.address} · A new name restarts it` : c.address;
  if (c.canRename && !c.renaming && !busy(c)) Object.assign(row, { action2: "Rename", rename: true, onrename: async (name) => {
    try {
      const now = await ask({ do: "rename", id: c.id, name });
      known.splice(known.findIndex((x) => x.id === c.id), 1, now);
    } catch (e) { fail(e); }
    go("computerSettings", { id: c.id });
  } });
  return el("section", { className: "sect wide" }, el("h2", { text: "Name" }), rows(row),
    c.renameFailed ? el("c-notice", { tone: "warn", failure: `Its box did not take the last name: ${c.renameFailed}` }) : null);
}

function generalTab(c) {
  const about = el("section", { className: "sect wide" }, el("h2", { text: "About" }), facts(c));
  const end = endings(c);
  end.classList.add("wide");
  // what can be done with one in Trash comes first
  return gone(c) ? sections(end, about) : sections(naming(c), about, end);
}

// its size with what is in use; what one who wants another size can do
function sizeTab(c) {
  return sections(whose(c), el("section", { className: "sect wide" }, el("h2", { text: "Size now" }), el("div", { className: "card" }, sizeOf(c))),
    el("section", { className: "sect wide" }, el("h2", { text: "Another size" }), el("div", { className: "card cp-made" },
      el("div", {}, el("b", { text: "The size of this computer can't be changed" }),
        el("p", { className: "cp-quiet", text: "Make a new computer in the size you need. It starts empty, and this one stays as it is." })),
      button("New computer in another size", () => newComputer(c)))));
}

// a key pasted by hand, with a name to know it by
function addKey(c, change) {
  const name = el("c-field", { label: "Name", maxlength: 40, placeholder: "Work laptop" });
  const key = el("c-field", { label: "Public key", mono: true, maxlength: 1000, placeholder: "ssh-ed25519 AAAA…", oninput: () => { if (key.error) key.error = null; } });
  const add = el("button", { type: "button", className: "c-btn primary", text: "Add key" });
  const body = el("form", { className: "cp-new", onsubmit: (e) => { e.preventDefault(); add.click(); } }, name, key, el("button", { type: "submit", hidden: true }));
  const p = popup({ title: `Add a key to ${c.name}`, className: "cp-pop", body,
    foot: [el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), add] });
  add.onclick = async () => {
    if (!key.value.trim()) { key.error = "Paste the key first"; key.focus(); return; }
    add.disabled = true;
    try { await change({ add: key.value, name: name.value }); p.close(); }
    catch (e) { key.error = String(e); add.disabled = false; }
  };
  name.focus();
}

// the keys it lets in, as its box says them; a box that cannot change them
// yet says none, and this device's own is shown
function keysOf(c, mine) {
  const now = nows.get(c.id);
  const change = async (what) => {
    const v = await ask({ do: "key", id: c.id, ...what });
    nows.set(c.id, { ...nows.get(c.id), ...v });
    document.querySelector(".cp-keys")?.redraw();
  };
  const did = (what) => () => change(what).catch(fail);
  if (!now?.keys) return [keyRow(mine)];
  const waits = c.state === "running" ? "On its way" : "At its next start";
  const row = (k, more) => el("c-row", { className: "cp-copied", icon: "key", title: k.name || (k.key === mine.key ? "This device" : "Unnamed key"), meta: k.fingerprint, ...more });
  const here = now.keys.some((k) => k.key === mine.key);
  return [
    ...now.keys.map((k) => row(k, { ...(k.due ? { badge: waits, badgeTone: "amber" } : k.key === mine.key ? { badge: "This device", badgeTone: "green" } : {}),
      ...(now.keys.length > 1 ? { action: "Remove", danger: true, confirm: k.key === mine.key ? "Remove? This device can then not open it." : "Remove?", onaction: did({ remove: k.key }) } : {}) })),
    ...(now.leaving ?? []).map((k) => row(k, { badge: c.state === "running" ? "Being removed" : "Removed at its next start", badgeTone: "amber" })),
    el("div", { className: "cp-made" }, here ? null : button("Let this device in", did({ here: true }), "primary"), button("Add a key", () => addKey(c, change))),
  ];
}

function oneAccessTab(c) {
  const key = el("div", { className: "card rows cp-keys" }, el("div", { className: "empty", text: "Loading…" }));
  const last = el("div", { className: "card rows" });
  let mine = null, drawn = "";
  key.redraw = () => {
    const says_ = JSON.stringify([nows.get(c.id)?.keys, nows.get(c.id)?.leaving, c.state]);
    // drawn again only when it says something else: a question being asked in a row stays
    if (!mine || says_ === drawn) return;
    drawn = says_;
    key.replaceChildren(...keysOf(c, mine));
  };
  ask({ do: "access" }).then((v) => {
    mine = v;
    key.redraw();
    last.replaceChildren(value("clock", "Last opened from this device", v.opened[c.id] ? when(v.opened[c.id]) : "Not yet"));
  }).catch((e) => key.replaceChildren(says(el("div", { className: "empty" }), String(e))));
  return sections(whose(c),
    section("Address", rows(copied("terminal", "SSH", sshLine(c)), copied("globe", "On your network", c.address), copied("person", "Login", c.user)), last),
    section("Keys it lets in", key));
}

export const computerSettings = {
  frame: "app",
  service: "Computers",
  sub: true,
  search: false,
  render(p) {
    const root = el("div", { className: "cp-one-set" });
    const params = { id: p.id, ...(p.tab ? { tab: p.tab } : {}) };
    let was;
    const draw = () => {
      const c = known.find((x) => x.id === p.id);
      if (!c) { go("computers"); return; }
      was = c.renaming;
      root.replaceChildren(shell({ screen: "computerSettings", params, title: c.name, up: () => go(gone(c) ? "computers" : "computer", { id: c.id }), upLabel: gone(c) ? "Computers" : "Overview", tabs: [
        { key: "general", label: "General", icon: "gear", body: () => generalTab(c) },
        // nothing opens one in Trash
        ...(gone(c) ? [] : [{ key: "size", label: "Size", icon: "box", body: () => sizeTab(c) }, { key: "access", label: "Access", icon: "key", body: () => oneAccessTab(c) }])] }));
    };
    // its state and numbers as its box says them, while the page shows
    const now = () => {
      const c = known?.find((x) => x.id === p.id);
      if (!c) return;
      // its new name put on, or refused: the page by that name
      if (c.renaming !== was) { draw(); return; }
      root.querySelector(".cp-keys")?.redraw();
      const state = root.querySelector(".cp-pill"), parts = root.querySelector(".cp-parts");
      if (state) put(state, pill(c, nows.get(c.id)));
      if (parts) put(parts, sizeOf(c));
    };
    const lookNow = () => { const c = known?.find((x) => x.id === p.id); if (c && !gone(c)) look(c).then(now); };
    clearInterval(this.ticker);
    this.ticker = setInterval(() => {
      if (!root.isConnected) { clearInterval(this.ticker); return; }
      const c = known?.find((x) => x.id === p.id);
      if (c && (busy(c) || c.renaming)) load().then(now, () => { /* its last state stays, and it is asked for again */ });
      lookNow();
    }, 4000);
    if (known) { draw(); lookNow(); }
    else load().then(draw).catch((e) => root.replaceChildren(says(el("div", { className: "empty" }), String(e))));
    this.id = p.id;
    return root;
  },
  leave() { clearInterval(this.ticker); },
  back() { go(document.querySelector(".cp-set.open") && matchMedia("(max-width: 720px)").matches ? "computerSettings" : "computer", { id: this.id }); return true; },
};
