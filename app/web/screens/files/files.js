// Files: what the account keeps, by name; a name's slashes are its folders.
// A sidebar of places, the list or the grid, and beside it the details of
// what is picked. Everything is done where it is: a name is typed in its
// row, an upload fills its row, a name already there is answered in it.
// Drawn at once from what was read last, read again behind
"use strict";

import { el, icon } from "../../kit/dom.js";
import { rows as longList } from "../../kit/rows.js";
import { invoke, go, fail, size, when, status, settingsWrite } from "../../app.js";
import { kindOf, iconOf, isDrawn } from "./kinds.js";
import { catalog } from "../../apps.js";
import { spaceList, currentSpace, pickSpace } from "../../space.js";
import * as store from "./store.js";
import { smallPictures } from "./small.js";
import { base, parent, join, within } from "./store.js";

export { file } from "./view.js";
export { filesSettings } from "./settings.js";

// what this screen is made of beside what every screen has, asked for as it opens
const parts = () => Promise.all([import("../../kit/menu.js"), import("../../kit/sidebar.js")]);

// how the person last had it, for this opening of the app
let copied = []; // for Ctrl+V, in any folder
addEventListener("commonty-locked", () => { copied = []; });
const look = { grid: false, by: "name", down: false, details: false, set: false };
const appName = (app) => catalog.find((a) => a.key === app)?.name ?? "Commonty";
const left = (s) => (s < 60 ? `${Math.max(1, Math.round(s))} s` : s < 3600 ? `${Math.round(s / 60)} min` : `${Math.round(s / 3600)} h`);
// why the uploads wait for room
const noRoom = (f) => {
  const disk = f.of === "disk";
  if (!f.need) return disk ? "Paused: this computer is full" : "Paused: your storage is full";
  return `Paused: ${base(f.name)} is ${size(f.need)}, ${disk ? "this computer" : "your storage"} has ${size(f.free)} left`;
};
const order = new Intl.Collator(undefined, { numeric: true });
// the entries directly in `folder` ("" for the top)
function inside(things, folders, folder) {
  const pre = folder ? `${folder}/` : "";
  const found = new Map();
  const files = [];
  const add = (path, time, bytes, count, app) => {
    const f = found.get(path) ?? { name: path, folder: true, time: 0, size: 0, count: 0, app };
    f.time = Math.max(f.time, time); f.size += bytes; f.count += count;
    found.set(path, f);
  };
  for (const t of things) {
    if (!t.name.startsWith(pre)) continue;
    const cut = t.name.indexOf("/", pre.length);
    if (cut < 0) files.push({ ...t });
    else add(t.name.slice(0, cut), t.time, t.size, 1, t.app);
  }
  for (const f of folders) {
    if (f.startsWith(pre) && f.length > pre.length) {
      const cut = f.indexOf("/", pre.length);
      add(cut < 0 ? f : f.slice(0, cut), 0, 0, 0);
    }
  }
  // two devices may each make one of a name, a file and a folder: told apart
  return [...found.values(), ...files.map((t) => (found.has(t.name) ? { ...t, twin: true } : t))];
}

const COLUMNS = { name: "Name", time: "Changed", size: "Size" };
function sorted(list) {
  const by = { name: (a, b) => order.compare(base(a.name), base(b.name)), time: (a, b) => a.time - b.time, size: (a, b) => a.size - b.size }[look.by];
  // folders first, whichever way it is sorted
  return list.sort((a, b) => Number(b.folder ?? false) - Number(a.folder ?? false) || (look.down ? -by(a, b) : by(a, b)) || order.compare(a.name, b.name));
}

export const files = {
  frame: "app",
  service: "Files",
  placeholder: "Search files",
  sub: (p) => Boolean(p.folder) || Boolean(p.view && p.view !== "mine"),
  onSearch(q) { go("files", q ? { view: "search", query: q } : {}); },
  render(p) {
    const view = p.view ?? "mine";
    const folder = p.folder ?? "";
    const key = store.spaceKey();
    // a shared space's files and the apps' own are looked at, not changed
    const mine = !key && view !== "apps";
    // files are added to what is open: one's own, or a space one may add to
    const adds = view === "mine" && (!key || currentSpace()?.adds === true);
    // two in Trash may have one name
    const idOf = (t) => (view === "trash" ? t.version : t.twin ? `${t.name}//` : t.name);
    const picked = new Set(p.sel ? [p.sel] : []);
    let from = p.sel ?? null; // where a shift-click reaches from
    let history = null; // { of, list }: the versions of the one picked
    let naming = null; // { name, fresh }: a name typed in its row
    let moving = null; // { list, at }: picking where to
    let drawnAs = "", drawn = 0; // how the body was last drawn whole, and with how many
    let busy = false; // the pointer holds something: nothing is drawn under it
    let shown = [];

    const bar = el("c-sidebar", { label: "Files", phone: "strip" });
    const top = el("div", { className: "fs-top" });
    const body = el("div", { className: "fs-body", tabIndex: -1 });
    const foot = el("div", { className: "fs-foot", role: "status", hidden: true });
    const coming = el("div", { className: "fs-sending", hidden: true });
    const main = el("div", { className: "fs-main" }, top, body, coming, foot);
    const pane = el("aside", { className: "fs-pane", ariaLabel: "Details", hidden: true });
    const page = el("div", { className: "fs" }, bar, main, pane);
    const list = el("div", { className: "fs-list", role: "listbox", ariaLabel: "Files", ariaMultiSelectable: "true", dataset: { monty: "files.table" } });
    const grids = [0, 1].map(() => el("div", { className: "fs-grid", role: "listbox", ariaLabel: "Files", ariaMultiSelectable: "true", dataset: { monty: "files.table" } }));
    let across = 1;
    // cards of 176 pixels or more, 14 apart; two on a phone
    const fits = () => {
      if (matchMedia("(max-width: 720px)").matches) return 2;
      const s = getComputedStyle(body);
      return Math.max(1, Math.floor((body.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) + 14) / 190));
    };

    const appsOn = () => Boolean(status?.settings?.filesApps);
    const listing = () => {
      const l = store.list();
      if (view === "trash") return (store.trash() ?? []).map((t) => t);
      if (!l) return [];
      if (view === "recent") return [...l.things].sort((a, b) => b.time - a.time).slice(0, 200);
      if (view === "starred") {
        const at = new Map(l.things.map((t) => [t.name, t]));
        return sorted([...l.stars].map((s) => {
          if (!s.endsWith("/")) return at.get(s);
          const name = s.slice(0, -1);
          return inside(l.things, l.folders, parent(name)).find((t) => t.folder && t.name === name);
        }).filter(Boolean));
      }
      if (view === "search") {
        const q = (p.query ?? "").toLowerCase();
        return sorted([...l.things, ...l.apps].filter((t) => base(t.name).toLowerCase().includes(q)));
      }
      const all = view === "apps" ? inside(l.apps, [], folder) : inside(l.things, l.folders, folder);
      // what is on its way here has its row already, and a folder of such has one
      if (mine || key) {
        const there = new Map(all.map((t) => [t.name, t]));
        const pre = folder ? `${folder}/` : "";
        for (const u of store.uploads()?.items ?? []) {
          if (!u.name.startsWith(pre) || (u.space ?? null) !== (key || null)) continue;
          const cut = u.name.indexOf("/", pre.length), name = cut < 0 ? u.name : u.name.slice(0, cut);
          const had = there.get(name);
          if (had) { if (cut < 0) had.up = u; continue; }
          const t = cut < 0 ? { name, size: u.size, time: 0, up: u, fresh: true } : { name, folder: true, size: 0, time: 0, count: 0 };
          there.set(name, t); all.push(t);
        }
      }
      if (naming?.fresh) all.push({ name: naming.name, folder: true, time: 0, size: 0, count: 0 });
      return sorted(all);
    };

    const open = (t) => {
      if (view === "trash" || t.fresh) return;
      if (t.folder) go("files", { ...(view === "apps" ? { view } : {}), folder: t.name });
      else if (t.app) { if (view !== "apps") go("files", { view: "apps", folder: parent(t.name), sel: t.name }); }
      else go("file", { name: t.name, namespace: t.namespace, from: { view, folder, query: p.query }, among: shown.filter((x) => !x.folder && !x.app).map(({ name, namespace }) => ({ name, namespace })) });
    };
    const pickedThings = () => shown.filter((t) => picked.has(idOf(t)) && !t.fresh);
    const pick = (t, e) => {
      const id = idOf(t);
      if (e.shiftKey && from) {
        const a = shown.findIndex((x) => idOf(x) === from), b = shown.findIndex((x) => idOf(x) === id);
        picked.clear();
        for (const x of shown.slice(Math.max(0, Math.min(a, b)), Math.max(a, b) + 1)) picked.add(idOf(x));
      } else if (e.ctrlKey || e.metaKey) {
        if (!picked.delete(id)) picked.add(id);
        from = id;
      } else { picked.clear(); picked.add(id); from = id; }
      mark();
    };
    // the rows marked where they are, nothing drawn again
    const marked = (r) => { const on = picked.has(r.dataset.id); if (r.classList.contains("on") !== on) { r.classList.toggle("on", on); r.ariaSelected = String(on); } return r; };
    const mark = () => { body.querySelectorAll("[data-id]").forEach(marked); drawTop(); drawPane(); };

    // what is done to the picked
    // the keyboard goes on from the row after what went, or the one before
    const leaving = (l, f) => {
      const last = shown.indexOf(l[l.length - 1]);
      const going = new Set(l);
      const next = shown.slice(last + 1).find((t) => !going.has(t)) ?? shown.slice(0, last).findLast((t) => !going.has(t));
      picked.clear(); from = next ? idOf(next) : null;
      f(l);
      (rowOf(from) ?? body).focus({ preventScroll: true });
    };
    const remove = () => { const l = pickedThings(); if (mine && l.length && view !== "trash") leaving(l, store.remove); };
    const putBack = () => { const l = pickedThings(); if (l.length) leaving(l, store.putBack); };
    const rename = (t) => { naming = { name: t.name, id: idOf(t) }; draw(); };
    const move = () => { const l = pickedThings(); if (l.length) { moving = { list: l, at: parent(l[0].name) }; drawPane(); } };
    const moveTo = (l, to) => {
      const going = l.filter((t) => parent(t.name) !== to && !(t.folder && within(to, t.name)));
      moving = null; picked.clear();
      if (going.length) store.move(going, to); else draw();
    };
    const newFolder = () => {
      const l = store.list();
      if (!l) return;
      const there = new Set(inside(l.things, l.folders, folder).map((t) => t.name));
      let name = join(folder, "New folder");
      for (let n = 2; there.has(name); n++) name = join(folder, `New folder (${n})`);
      naming = { name, id: name, fresh: true };
      draw();
    };
    // the copies are picked: what is done next is done to them. With no
    // folder open, each beside its own
    const copyTo = (l, to) => {
      const by = new Map();
      for (const t of l) { const at = to ?? parent(t.name); by.set(at, [...(by.get(at) ?? []), t]); }
      picked.clear();
      for (const [at, some] of by) for (const n of store.copy(some, at)) picked.add(n);
      mark();
    };
    const doing = (l) => [
      l.length === 1 ? { label: "Open", icon: l[0].folder ? "folder" : iconOf(l[0].name), onpick: () => open(l[0]) } : null,
      ...(mine && !l.some((t) => t.app) ? ["-",
        l.length === 1 ? { label: "Rename", icon: "label", onpick: () => rename(l[0]) } : null,
        { label: "Move", icon: "folder", onpick: move },
        { label: "Download", icon: "download", onpick: () => store.download(l) },
        { label: l.every(store.starred) ? "Unstar" : "Star", icon: "star", onpick: () => { store.star(l, !l.every(store.starred)); } },
        ...spaceList().filter((s) => s.id && s.adds).map((s) => ({ label: `Share with ${s.title}`, icon: "team", onpick: () => store.share(l, s.id) })),
        { label: "Make a copy", icon: "copy", onpick: () => copyTo(l, view === "mine" ? folder : null) },
        "-",
        { label: "Delete", icon: "trash", danger: true, onpick: remove }] : []),
    ].filter(Boolean);
    let byTouch = false, finger = false, lifted = -1000; // a finger is down; when the last one that held a row went up
    const contextMenu = (e, t) => {
      e.preventDefault();
      // a finger held down picks; the row's button has the menu
      if (finger) return;
      if (!picked.has(idOf(t))) pick(t, {});
      const items = view === "trash" ? [{ label: "Put back", icon: "recovery", onpick: putBack }] : doing(pickedThings());
      if (items.length) parts().then(([m]) => { if (page.isConnected) m.menu(rowOf(idOf(t)) ?? body, items[0] === "-" ? items.slice(1) : items, { label: base(t.name), at: { x: e.clientX, y: e.clientY } }); }).catch(fail);
    };

    const pictures = smallPictures(body);
    const face = (t, big) => {
      const i = icon(t.folder ? "folder" : iconOf(t.name), big ? 40 : 20);
      i.classList.add(t.folder ? "dir" : `k-${kindOf(t.name)}`);
      const src = !t.folder && isDrawn(t.name) ? store.tileOf(t) : null;
      const box = big ? el("span", { className: "pic" }, i) : src ? el("span", { className: "thumb" }, i) : i;
      if (src) pictures.put(box, src, i); // takes the sign's place once it is there
      return box;
    };
    const small = (label, f) => el("c-button", { className: "fs-small", label, variant: "secondary", size: "small", onclick: (e) => { e.stopPropagation(); f(); } });
    const nameField = (t) => {
      const was = base(t.name);
      // the name itself, typed over where it stands: no label, no room of its own
      const field = el("input", { className: "fs-name", ariaLabel: "Name", value: was, onclick: (e) => e.stopPropagation(), ondblclick: (e) => e.stopPropagation() }); // in its row
      let over = false;
      const end = (save) => {
        if (over) return;
        over = true;
        const to = field.value.trim().replaceAll("/", "-");
        const fresh = naming?.fresh;
        naming = null;
        const name = join(parent(t.name), to);
        if (save && to && (fresh || to !== was)) {
          from = name;
          if (fresh) store.newFolder(name); else from = store.rename(t, name);
          picked.clear(); picked.add(from); mark();
        } else draw();
        focusRow(from);
      };
      field.addEventListener("keydown", (e) => { e.stopPropagation(); if (e.key === "Enter") end(true); if (e.key === "Escape") end(false); });
      field.addEventListener("blur", () => end(true));
      const dot = was.lastIndexOf(".");
      queueMicrotask(() => { field.focus(); field.setSelectionRange(0, t.folder || dot < 1 ? was.length : dot); });
      return field;
    };
    const rowOf = (id) => body.querySelector(`[data-id="${CSS.escape(id ?? "")}"]`);
    const focusRow = (id) => { const r = rowOf(id); r?.focus({ preventScroll: true }); r?.scrollIntoView({ block: "nearest" }); };
    const touch = (e) => e.pointerType === "touch";
    // what an upload's row says in place of its date: how far it is, or what a
    // name already there asks
    const said = (u) => {
      const ask = (action) => () => store.upload({ ...action, id: u.id });
      if (u.state === "exists") return el("span", { className: "fs-ask" }, small("Keep both", ask({ do: "answer", how: "both" })), small("New version", ask({ do: "answer", how: "version" })), small("Skip", ask({ do: "answer", how: "skip" })));
      if (u.state === "failed") return el("span", { className: "fs-ask" }, el("span", { className: "bad", text: u.why, title: u.why }), small("Retry", ask({ do: "retry" })), small("Skip", ask({ do: "stop" })));
      return progress(base(u.name), u.size ? (u.sent / u.size) * 100 : 0);
    };
    const progress = (label, pct) => {
      const fill = el("span", { className: "fill" });
      fill.style.width = `${pct}%`;
      return el("span", { className: "fs-bar", role: "progressbar", ariaLabel: label, ariaValueNow: String(Math.floor(pct)) }, fill);
    };
    const attrs = (t, cls) => {
      const on = picked.has(idOf(t));
      return { className: `${cls}${on ? " on" : ""}${t.fresh ? " fresh" : ""}`, tabIndex: 0, role: "option", ariaSelected: String(on), dataset: { id: idOf(t), ...(t.folder && mine && view !== "trash" ? { into: t.name } : {}) },
        onclick: (e) => { if (performance.now() - lifted < 300) return; if (!touch(e)) pick(t, e); else if (picked.size) pick(t, { ctrlKey: true }); else open(t); },
        ondblclick: () => { if (!byTouch) open(t); }, oncontextmenu: (e) => contextMenu(e, t), onpointerdown: (e) => drag(e, t) };
    };
    // plain, not the kit's: one in every row, of ten thousand
    const more = (t) => el("button", { type: "button", className: "fs-more", ariaLabel: `More for ${base(t.name)}`, ariaHasPopup: "menu", // one a row
      onclick: (e) => { e.stopPropagation(); const r = e.currentTarget.getBoundingClientRect(); contextMenu({ preventDefault() {}, clientX: r.left, clientY: r.bottom }, t); } }, icon("more", 18));
    const nameOf = (t) => (naming?.id === idOf(t) ? nameField(t) : null);
    const starOf = (t) => (mine && view !== "trash" && !t.app && store.starred(t) ? (() => { const i = icon("starred", 14); i.classList.add("star"); return i; })() : null);
    const row = (t) => {
      const where = ["recent", "starred", "search", "trash"].includes(view) && parent(t.name) ? el("span", { className: "where", text: parent(t.name) }) : null;
      const end = view === "trash" ? small("Put back", () => { picked.clear(); store.putBack([t]); }) : (t.app && !t.folder) || t.fresh ? el("span") : more(t);
      return el("div", attrs(t, "fs-row"),
        el("span", { className: "face" }, face(t, false)),
        nameOf(t) ?? el("span", { className: "nm" }, el("span", { className: "t", text: base(t.name), title: base(t.name) }), starOf(t), where, t.app && !folder ? el("span", { className: "of", text: appName(t.app) }) : null),
        t.up ? said(t.up) : el("span", { className: "when", text: t.time ? when(t.time, false) : "" }),
        el("span", { className: "sz", text: t.folder ? "" : size(t.size) }), end);
    };
    const card = (t) => el("div", attrs(t, `fs-card${t.folder ? " dir" : ""}`),
      t.folder ? null : face(t, true),
      el("span", { className: "cap" }, t.folder ? face(t, false) : null,
        nameOf(t) ?? el("span", { className: "t", text: base(t.name), title: base(t.name) }), starOf(t), view === "trash" || t.fresh || (t.app && !t.folder) ? null : more(t)),
      t.up ? said(t.up) : null);

    // a row is made once and kept while what it says is the same: a list read
    // again, or an upload's next step, makes only what is new
    const made = new Map(); // by id: { says, e }
    let now = new Map(); // by id: what is there
    const saysOf = (t) => JSON.stringify([look.grid, t.name, t.size, t.time, t.folder, t.fresh, t.up && [t.up.id, t.up.state, t.up.why], mine && store.starred(t), isDrawn(t.name) && store.tileOf(t), naming?.id === idOf(t)]);
    const kept = (make) => (old) => {
      const t = now.get(idOf(old)) ?? old, says = saysOf(t);
      let m = made.get(idOf(t));
      if (m?.says !== says) made.set(idOf(t), m = { says, e: make(t) });
      if (t.up) far(m.e, t.up);
      return marked(m.e);
    };
    // how far an upload is, in the row or line that is there
    const far = (e, v) => {
      const p = e.querySelector(".fs-bar"), pct = (v.size ?? v.total) ? (v.sent / (v.size ?? v.total)) * 100 : 0;
      if (p) { p.firstChild.style.width = `${pct}%`; p.ariaValueNow = String(Math.floor(pct)); }
    };
    const act = (label, ic, f, on) => el("c-iconbutton", { className: "fs-act", icon: ic, label, onclick: f, ...(on === undefined ? {} : { pressed: on }) });
    const drawTop = () => {
      const l = pickedThings();
      const home = view === "apps" ? "Apps' folders" : key ? currentSpace().title : "My files";
      const title = { recent: "Recent", starred: "Starred", trash: "Trash", search: `“${p.query ?? ""}”` }[view];
      const parts = folder ? folder.split("/") : [];
      const to = (f) => go("files", { ...(view === "apps" ? { view } : {}), folder: f });
      const up = (text, f) => el("button", { type: "button", className: "up", title: text, dataset: mine ? { into: f } : {}, onclick: () => to(f) }, el("span", { className: "t", text })); // a part of the heading, and a place to drop on
      const path = title ? [el("h1", { text: title })] : [parts.length ? up(home, "") : el("h1", { text: home }),
        ...parts.flatMap((x, i) => [el("span", { className: "sep", text: "/" }), i === parts.length - 1 ? el("h1", { text: x, title: x }) : up(x, parts.slice(0, i + 1).join("/"))])];
      const acts = l.length ? [
        el("span", { className: "many", text: `${l.length} selected` }),
        ...(view === "trash" ? [act("Put back", "recovery", putBack)] : mine && !l.some((t) => t.app) ? [act("Download", "download", () => store.download(l)), act("Move", "folder", move), act("Delete", "trash", remove)] : []),
        act("Clear", "x", () => { picked.clear(); mark(); }),
      ] : [];
      top.replaceChildren(el("nav", { className: "path", ariaLabel: "Folder" }, ...path), el("span", { className: "grow" }), ...acts,
        el("span", { className: "looks" },
          act("List", "list", () => { look.grid = false; draw(); }, !look.grid), act("Grid", "grid", () => { look.grid = true; draw(); }, look.grid)),
        act("Details", "info", () => { look.details = look.set || !look.details; look.set = false; moving = null; drawTop(); drawPane(); }, look.details && !look.set),
        act("Files settings", "gear", () => { look.set = !look.set; moving = null; drawTop(); drawPane(); }, look.set));
    };
    // the rest of a long list is still being made (kit/rows.js)
    const filling = () => list.isConnected && [...list.children].some((b) => b.matches(".rows-block") && !b.firstElementChild);
    // the list from `before` to `ids` without moving a row; false if one moves
    const weave = (before, ids, was, make) => {
      const stay = ids.filter((n) => was.has(n)), left = before.filter((n) => now.has(n));
      if (!stay.length || stay.some((n, i) => n !== left[i] || !made.get(n)?.e.isConnected)) return false;
      const at = new Map([...list.querySelectorAll("[data-id]")].map((r) => [r.dataset.id, r]));
      for (const n of before) if (!now.has(n)) at.get(n)?.remove();
      let last = null;
      for (const n of ids) {
        if (was.has(n)) { last = at.get(n); continue; }
        const e = make(now.get(n));
        if (last) last.after(e); else at.get(stay[0]).before(e);
        last = e;
      }
      return true;
    };
    const drawBody = () => {
      shown = listing();
      const was = now;
      now = new Map(shown.map((t) => [idOf(t), t]));
      for (const n of picked) if (!now.has(n)) picked.delete(n);
      for (const n of made.keys()) if (!now.has(n)) made.delete(n);
      const inTrash = view === "trash";
      if (inTrash ? !store.trash() : !store.list()) {
        const e = store.why(inTrash);
        const again = () => (inTrash ? store.readTrash() : store.read());
        body.replaceChildren(...(e === undefined ? [] : [el("c-empty", { className: "fs-none", failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: again }) })]));
        return;
      }
      if (!shown.length) {
        const none = { trash: "Trash is empty", search: "Nothing found", starred: "Nothing starred" }[view] ?? (folder ? "Empty folder" : "No files yet");
        body.replaceChildren(el("c-empty", { className: "fs-none", icon: view === "trash" ? "trash" : "folder", title: none, dataset: { monty: "files.table" } }));
        return;
      }
      const make = kept(look.grid ? card : row);
      // the same rows in the same order: each that says something else is
      // made again where it is
      if (look.grid) across = fits();
      const ids = [...now.keys()], before = [...was.keys()], how = JSON.stringify([look.grid && across, look.by, look.down]);
      const there = how === drawnAs && body.querySelector("[data-id]");
      const same = there && before.length === ids.length && ids.every((n, i) => n === before[i]);
      // in a list, new ones go in between and the others stay where they are
      if (same || (there && !look.grid && ids.length < 2 * drawn + 50 && !filling() && weave(before, ids, was, make))) {
        for (const t of shown) {
          const e = made.get(idOf(t))?.e;
          if (!e) continue;
          const f = e.contains(document.activeElement), next = make(t);
          if (next === e) continue;
          e.replaceWith(next);
          if (f) next.focus({ preventScroll: true });
        }
        return;
      }
      drawnAs = how; drawn = ids.length;
      if (look.grid) {
        // in lines of as many cards as fit, each a row of the long list
        const parts = [shown.filter((t) => t.folder), shown.filter((t) => !t.folder)];
        const used = grids.filter((_, i) => parts[i].length);
        if (body.childElementCount !== used.length || used.some((g, i) => body.children[i] !== g)) body.replaceChildren(...used);
        const line = (l) => { const e = el("div", { className: "fs-cards" }, ...l.map(make)); e.style.setProperty("--across", across); return e; };
        parts.forEach((x, i) => { if (x.length) longList(grids[i], Array.from({ length: Math.ceil(x.length / across) }, (_, n) => x.slice(n * across, (n + 1) * across)), line); });
        return;
      }
      // Recent and Trash are by time, the newest first
      const fixed = view === "recent" || view === "trash";
      const head = el("div", { className: "fs-head" }, ...Object.entries(COLUMNS).map(([k, label]) =>
        // over the rows, in their columns: c-table's head goes with c-table's rows, which are not renamed or carried
        el("button", { type: "button", className: `by-${k}${look.by === k && !fixed ? " by" : ""}`, disabled: fixed, // a column's name
          onclick: () => { look.down = look.by === k ? !look.down : k !== "name"; look.by = k; draw(); } },
          el("span", { text: view === "trash" && k === "time" ? "Deleted" : label }), look.by === k && !fixed ? el("span", { className: look.down ? "dir down" : "dir" }, icon("down", 12)) : null)));
      if (list.parentElement === body && body.firstElementChild !== list) body.firstElementChild.replaceWith(head);
      else body.replaceChildren(head, list);
      longList(list, shown, make);
    };
    // the last delete or move, and its Undo
    const drawFoot = () => {
      const u = mine ? store.undoable() : null;
      foot.hidden = !u;
      foot.replaceChildren(...(u ? [icon(u.did === "moved" ? "folder" : "trash", 16), el("span", { className: "t", text: `${u.count === 1 ? u.name : u.count} ${u.did}` }), small("Undo", store.undo)] : []));
    };
    // all that is on its way, in and out, wherever it goes: its lines stay
    // while they say the same, so a button pressed is there to be let go of
    let comingAs = "";
    const words = (v) => [`${v.done} of ${v.count}`, `${size(v.sent)} of ${size(v.total)}${v.left ? `, ${left(v.left)}` : ""}`];
    const drawComing = () => {
      const u = store.uploads(), d = u?.down, cut = key ? null : store.cutOff();
      const as = JSON.stringify([u?.active ? [Boolean(u.paused), u.full] : u?.asks > 1 ? u.asks : u?.giving ? "sending" : cut, d?.active ? true : d?.missing ? d.failed : null]);
      if (as === comingAs) {
        for (const [cls, v] of [["in", u], ["out", d]]) {
          const e = v?.active && !v.full && coming.querySelector(`.fs-line.${cls}`);
          if (!e) continue;
          far(e, { sent: v.sent, total: v.total });
          [e.querySelector("b").textContent, e.querySelector(".q").textContent] = words(v);
        }
        return;
      }
      comingAs = as;
      const line = (...parts) => el("div", { className: "fs-line" }, ...parts);
      const going = (cls, ic, label, v, ...acts) => el("div", { className: `fs-line ${cls}` }, icon(ic, 16), el("b", { text: words(v)[0] }), progress(label, v.total ? (v.sent / v.total) * 100 : 0),
        el("span", { className: "q", text: words(v)[1] }), ...acts);
      const all = (how) => () => store.upload({ do: "answer", id: null, how });
      const said = (text) => el("b", { className: "grow t", text, title: text });
      const stop = () => act("Stop", "x", () => store.upload({ do: "stop", id: null }));
      const lines = [
        u?.active && u.full ? line(said(noRoom(u.full)), act("Resume", "play", () => store.upload({ do: "pause", on: false })), stop())
          : u?.active ? going("in", "upload", "Uploading", u, act(u.paused ? "Resume" : "Pause", u.paused ? "play" : "pause", () => store.upload({ do: "pause", on: !u.paused })), stop())
          : u?.asks > 1 ? line(el("b", { className: "grow", text: `${u.asks} names are taken` }), small("Keep all", all("both")), small("New versions", all("version")), small("Skip all", all("skip")))
          : u?.giving ? line(icon("upload", 16), el("b", { text: "Sending" }))
          : cut ? line(said(cut.whole ? `${cut.done} of ${cut.count} came in before Commonty locked` : `${cut.done} came in before Commonty locked, not all`), act("Close", "x", store.cutSeen)) : null,
        d?.active ? going("out", "download", "Downloading", d, act("Stop download", "x", () => store.upload({ do: "downloadStop" })))
          : d?.missing ? line(icon("download", 16), el("b", { text: `${d.missing} not saved` }), el("span", { className: "bad grow", text: d.failed.map((f) => `${base(f.name)}: ${f.why}`).join(", "), title: d.failed.map((f) => `${f.name}: ${f.why}`).join("\n") }),
            small("Retry", () => store.upload({ do: "downloadRetry" })), act("Close", "x", () => store.upload({ do: "downloadStop" }))) : null,
      ].filter(Boolean);
      coming.hidden = !lines.length;
      coming.replaceChildren(...lines);
    };
    const pickFiles = (folders) => () => store.upload({ do: "pick", to: folder, folders });
    const drawBar = () => {
      const newB = el("c-button", { label: "New", icon: "plus", full: true, onclick: () => parts().then(([m]) => m.menu(newB, [...(key ? [] : [{ label: "Folder", icon: "folder", onpick: newFolder }, "-"]),
        { label: "Upload files", icon: "upload", onpick: pickFiles(false) }, ...(status?.canScan ? [] : [{ label: "Upload a folder", icon: "upload", onpick: pickFiles(true) }])])).catch(fail) });
      const spaces = spaceList().filter((s) => s.id);
      Object.assign(bar, { top: adds ? newB : null, active: view === "mine" ? (key ? `space:${key}` : "mine") : view,
        items: [{ key: "mine", label: "My files", icon: "home" }, { key: "recent", label: "Recent", icon: "clock" }, ...(key ? [] : [{ key: "starred", label: "Starred", icon: "star" }]),
          ...spaces.map((s) => ({ key: `space:${s.id}`, label: s.title, dot: s.colour, group: "Shared" })),
          { key: "buckets", label: "Buckets", icon: "box", gap: true },
          ...(appsOn() && !key ? [{ key: "apps", label: "Apps' folders", icon: "all" }] : []),
          ...(key ? [] : [{ key: "trash", label: "Trash", icon: "trash" }])] });
    };
    const drawPane = () => {
      const l = pickedThings();
      pane.hidden = !moving && !look.details && !look.set;
      page.classList.toggle("paned", !pane.hidden);
      const head = (text, close) => el("header", {}, el("h2", { text, title: text }), act("Close", "x", () => { close(); drawTop(); drawPane(); }));
      if (moving) {
        const { list: going, at } = moving;
        const all = store.list();
        const dirs = all ? sorted(inside(all.things, all.folders, at).filter((t) => t.folder && !going.some((g) => g.folder && g.name === t.name))) : [];
        const go1 = (f) => { moving.at = f; drawPane(); };
        const same = going.every((t) => parent(t.name) === at);
        const here = el("c-button", { label: "Move here", full: true, disabled: same, onclick: () => moveTo(going, at) });
        const line = (label, ic, f) => el("button", { type: "button", className: "fs-dir", onclick: f }, // a whole line, as a row is
          icon(ic, 18), el("span", { className: "t", text: label, title: label }));
        pane.replaceChildren(head(going.length === 1 ? `Move ${base(going[0].name)}` : `Move ${going.length}`, () => { moving = null; }),
          el("div", { className: "fs-dirs" }, at ? line(parent(at) ? base(parent(at)) : "My files", "back", () => go1(parent(at))) : null,
            el("b", { className: "t", text: at ? base(at) : "My files" }), ...dirs.map((t) => line(base(t.name), "folder", () => go1(t.name)))), here);
        return;
      }
      if (look.set) {
        const toggle = el("c-toggle", { label: "Show apps' folders", checked: appsOn() });
        toggle.addEventListener("change", (e) => {
          const on = e.detail;
          settingsWrite(() => invoke("set_setting", { name: "filesApps", value: on })).then((s) => {
            status.settings = s;
            if (!on && view === "apps") go("files"); else { drawBar(); store.read(); }
          }, (x) => { fail(x); drawPane(); });
        });
        pane.replaceChildren(head("Files settings", () => { look.set = false; }),
          el("label", { className: "fs-set" }, el("span", { className: "grow", text: "Show apps' folders" }), toggle),
          status.filesFolder ? el("c-button", { label: "Show in the file manager", variant: "secondary", size: "small", onclick: () => { look.set = false; go("filesSettings"); } }) : "");
        return;
      }
      if (!look.details) { pane.replaceChildren(); return; }
      const t = l.length === 1 ? l[0] : null;
      const close = () => { look.details = false; };
      if (!t) { pane.replaceChildren(head(l.length ? `${l.length} selected` : folder ? base(folder) : "My files", close)); return; }
      // its earlier versions, read once for each picked and changed file
      const past = el("section", { className: "fs-past" });
      if (mine && view !== "trash" && !t.folder && !t.app && !t.fresh) {
        const of = `${t.name} ${t.time} ${t.size}`;
        const show = () => {
          if (history?.of !== of || history.list.length < 2) return;
          past.replaceChildren(el("h3", { text: "Versions" }), ...history.list.map((v, i) => el("div", { className: "fact" },
            el("span", { className: "grow" }, el("span", { text: when(v.time) }), el("small", { text: [size(v.size), v.device].filter(Boolean).join(", ") })),
            i ? small("Put back", () => store.restore(t, v)) : el("small", { text: "Now" }))));
        };
        if (history?.of === of) show();
        else { const asked = history = { of, list: [] }; store.versions(t).then((list) => { asked.list = list; if (past.isConnected) show(); }, () => { if (history === asked) history = null; }); }
      }
      const fact = (k, v) => (v ? el("div", { className: "fact" }, el("span", { text: k }), el("span", { text: v })) : null);
      pane.replaceChildren(head(base(t.name), close),
        el("section", {}, fact("Kind", t.folder ? "Folder" : kindOf(t.name, true)), fact("Size", size(t.size)), fact("Files", t.folder ? String(t.count) : ""), fact(view === "trash" ? "Deleted" : "Changed", t.time ? when(t.time) : ""), fact("In", parent(t.name) || (view === "apps" ? "" : "My files"))), past);
    };
    // a press that began on something ends on it: what is drawn meanwhile
    // waits for the pointer to go up
    let held = false, late = false;
    const letGo = new AbortController();
    const upNow = () => { held = false; if (late) { late = false; setTimeout(draw, 0); } };
    page.addEventListener("pointerdown", () => { held = true; }, { capture: true });
    for (const k of ["pointerup", "pointercancel", "blur"]) addEventListener(k, upNow, { capture: true, signal: letGo.signal });
    addEventListener("pointermove", (e) => { if (held && !e.buttons) upNow(); }, { capture: true, signal: letGo.signal });
    // the uploads' next step: their rows and the line below, no more
    let sentAs = "", behind = false;
    const drawSent = () => {
      if (busy || held) { late = true; return; }
      drawComing();
      const items = store.uploads()?.items ?? [], as = items.map((u) => `${u.id} ${u.state}`).join();
      // a long list still being made is let finish first
      if ((as !== sentAs || behind) && !(filling() && store.uploads()?.active)) { sentAs = as; behind = false; drawBody(); return; }
      for (const u of items) { const m = made.get(u.name); if (m) far(m.e, u); }
    };
    const draw = () => { if (busy) return; if (held) { late = true; return; } drawBody(); drawTop(); drawComing(); drawFoot(); drawBar(); drawPane(); };

    // what was picked is carried to a folder: a row's, or one in the path
    const drag = (e, t) => {
      byTouch = touch(e);
      lifted = -1000; // a click after this one is its own
      if (e.button || t.fresh || e.target.closest("button, input")) return;
      if (touch(e)) hold(e, t);
      else if (mine && view !== "trash") carry(e, t);
    };
    // held for a moment it is picked, and can be carried from there; moved
    // before that, the finger scrolls
    const hold = (e, t) => {
      finger = true;
      const at = e.currentTarget;
      let held = false;
      const stay = (m) => { if (held) m.preventDefault(); };
      const onmove = (m) => { if (!held && Math.hypot(m.clientX - e.clientX, m.clientY - e.clientY) > 10) end(); };
      const end = () => {
        clearTimeout(timer); finger = false;
        if (held) lifted = performance.now();
        removeEventListener("pointermove", onmove); removeEventListener("pointerup", end); removeEventListener("pointercancel", end); at.removeEventListener("touchmove", stay);
      };
      const timer = setTimeout(() => {
        if (!at.isConnected) return end();
        held = true;
        if (!picked.has(idOf(t))) pick(t, { ctrlKey: true });
        if (mine && view !== "trash" && !t.app) carry(e, t);
      }, 450);
      addEventListener("pointermove", onmove); addEventListener("pointerup", end); addEventListener("pointercancel", end); at.addEventListener("touchmove", stay, { passive: false });
    };
    // near the list's upper or lower edge it scrolls, faster the nearer, and
    // `moved` is told as if the pointer had
    const scrolls = (moved) => {
      let last = null, frame = 0;
      const step = () => {
        frame = 0;
        const r = body.getBoundingClientRect(), y = last.clientY;
        if (last.clientX < r.left || last.clientX > r.right) return;
        const by = y < r.top + 48 ? y - r.top - 48 : y > r.bottom - 48 ? y - r.bottom + 48 : 0;
        const was = body.scrollTop;
        if (by) body.scrollTop += Math.max(-24, Math.min(24, by / 2));
        if (body.scrollTop !== was) { moved(last); frame = requestAnimationFrame(step); }
      };
      return { at: (m) => { last = m; frame ||= requestAnimationFrame(step); }, stop: () => cancelAnimationFrame(frame) };
    };
    const carry = (e, t) => {
      const x0 = e.clientX, y0 = e.clientY;
      let ghost = null, over = null, going = [];
      const end = () => { edge.stop(); removeEventListener("pointermove", onmove); removeEventListener("pointerup", onup); removeEventListener("pointercancel", off); removeEventListener("keydown", onkey, true); over?.classList.remove("into"); ghost?.remove(); page.classList.remove("carrying"); busy = false; };
      const onmove = (m) => {
        if (!ghost) {
          if (Math.hypot(m.clientX - x0, m.clientY - y0) < 6) return;
          if (!picked.has(idOf(t))) pick(t, {});
          going = pickedThings();
          busy = true;
          ghost = el("div", { className: "fs-ghost" }, icon(going.length === 1 && !going[0].folder ? iconOf(going[0].name) : "folder", 18), el("span", { className: "t", text: going.length === 1 ? base(going[0].name) : String(going.length) }));
          document.body.append(ghost);
          page.classList.add("carrying");
        }
        ghost.style.transform = `translate(${m.clientX + 12}px, ${m.clientY + 8}px)`;
        onto(m);
        edge.at(m);
      };
      const onto = (m) => {
        const at = document.elementFromPoint(m.clientX, m.clientY)?.closest("[data-into]") ?? null;
        const ok = at && page.contains(at) && !going.some((g) => (g.folder && within(at.dataset.into, g.name)) || parent(g.name) === at.dataset.into) ? at : null;
        if (ok !== over) { over?.classList.remove("into"); ok?.classList.add("into"); over = ok; }
      };
      const edge = scrolls(onto);
      const onup = () => {
        const to = over?.dataset.into, carried = Boolean(ghost);
        end();
        if (!carried) return;
        // the click that ends a drag picks nothing
        lifted = performance.now();
        if (to !== undefined) moveTo(going, to); else draw();
      };
      const off = () => { end(); draw(); };
      const onkey = (k) => { if (k.key === "Escape") { k.stopPropagation(); off(); } };
      addEventListener("pointercancel", off); addEventListener("pointermove", onmove); addEventListener("pointerup", onup); addEventListener("keydown", onkey, true);
    };
    // the pointer picks and carries rows, not their text
    body.addEventListener("mousedown", (e) => {
      if (e.target.closest("input, button")) return;
      e.preventDefault();
      (e.target.closest("[data-id]") ?? body).focus({ preventScroll: true });
    });
    // a box dragged over empty room picks what it touches
    body.addEventListener("pointerdown", (e) => {
      if (e.button || touch(e) || e.target.closest("[data-id], button")) return;
      const at = body.getBoundingClientRect();
      const x0 = e.clientX - at.left, y0 = e.clientY - at.top + body.scrollTop;
      const had = e.ctrlKey || e.metaKey ? new Set(picked) : new Set();
      const box = el("div", { className: "fs-box" });
      const drawn = (m) => {
        const x = m.clientX - at.left, y = m.clientY - at.top + body.scrollTop;
        if (!box.isConnected) { if (Math.hypot(x - x0, y - y0) < 4) return; busy = true; body.append(box); }
        Object.assign(box.style, { left: `${Math.min(x, x0)}px`, top: `${Math.min(y, y0)}px`, width: `${Math.abs(x - x0)}px`, height: `${Math.abs(y - y0)}px` });
        const b = box.getBoundingClientRect();
        picked.clear();
        for (const n of had) picked.add(n);
        const meets = (r) => { const q = r.getBoundingClientRect(); return q.left < b.right && q.right > b.left && q.top < b.bottom && q.bottom > b.top; };
        // a part of a long list first, then the rows in it
        const parts = [...body.querySelectorAll(".rows-block")];
        for (const part of parts.length ? [...parts.filter(meets), ...body.querySelectorAll(".fs-grid > .fs-cards")] : [body]) for (const r of part.querySelectorAll("[data-id]")) if (meets(r)) picked.add(r.dataset.id);
        mark();
      };
      const edge = scrolls(drawn);
      const onmove = (m) => { drawn(m); if (box.isConnected) edge.at(m); };
      const onup = () => { edge.stop(); removeEventListener("pointermove", onmove); removeEventListener("pointerup", onup); const held = busy; busy = false; if (!box.isConnected && picked.size) { picked.clear(); mark(); } box.remove(); if (held) draw(); };
      addEventListener("pointermove", onmove); addEventListener("pointerup", onup);
    });
    // the keyboard: along the rows, and what a file manager's keys do
    page.addEventListener("keydown", (e) => {
      if (e.target.matches("input") || e.target.closest("c-sidebar, .fs-pane")) return;
      const l = pickedThings();
      const ctrl = e.ctrlKey || e.metaKey;
      const at = shown.findIndex((t) => idOf(t) === (document.activeElement?.dataset?.id ?? from));
      const by = look.grid ? across : 1;
      const to = { ArrowDown: at + by, ArrowUp: at - by, ArrowRight: look.grid ? at + 1 : undefined, ArrowLeft: look.grid ? at - 1 : undefined, Home: 0, End: shown.length - 1 }[e.key];
      if (to !== undefined && shown.length) {
        const t = shown[Math.max(0, Math.min(shown.length - 1, to))];
        focusRow(idOf(t));
        const was = from;
        if (!ctrl) pick(t, { shiftKey: e.shiftKey });
        if (e.shiftKey) from = was;
      } else if (e.key === "Enter" && !e.target.closest("button") && l[0]) open(l[0]);
      else if (e.key === "Backspace" && folder) this.backNow();
      else if (e.key === "Delete" && l.length) remove();
      else if (e.key === "F2" && l.length === 1 && mine && view !== "trash" && !l[0].app) rename(l[0]);
      else if (ctrl && e.key === "a") { for (const t of shown) picked.add(idOf(t)); mark(); }
      else if (ctrl && e.key === "c" && l.length && mine && view !== "trash" && !l.some((t) => t.app)) copied = l;
      else if (ctrl && e.key === "v" && mine && view === "mine" && copied.length) {
        const there = new Set((store.list()?.things ?? []).map((t) => t.name)), dirs = store.list()?.folders ?? [];
        const still = copied.filter((t) => !(t.folder && (folder === t.name || folder.startsWith(`${t.name}/`))) && (there.has(t.name) || (t.folder && (dirs.includes(t.name) || [...there, ...dirs].some((n) => n.startsWith(`${t.name}/`))))));
        // the clipboard's own files come first: its event follows this key
        const to = folder, at = performance.now();
        if (still.length) setTimeout(() => { if (pastedAt < at && this.leave) copyTo(still, to); }, 30);
      }
      else if (ctrl && e.key === "z" && mine && store.undoable()) store.undo();
      else if (e.key === "Escape") { picked.clear(); moving = null; mark(); }
      else return;
      e.preventDefault();
    });

    // a name being typed is not drawn over: what was read shows once it is done
    const unwatch = store.watch((sent) => { if (naming) return; if (sent === "list") behind = true; if (sent) drawSent(); else draw(); });
    // files dropped on the window go into the folder that is open
    const dropped = ({ detail }) => {
      page.classList.toggle("over", detail === true && (!key || adds));
      if (detail !== "dropped" || (key && !adds)) return;
      store.upload({ do: "dropped", to: view === "mine" ? folder : "" });
      if (view !== "mine") go("files");
    };
    addEventListener("commonty-drop", dropped);
    // named otherwise by the device: what is picked is still the same
    const unnamed = store.onNamed((to) => {
      const now = (id) => { const n = to(id ?? "", true); return n !== id ? n : to(id ?? ""); };
      const l = [...picked].map(now);
      picked.clear(); for (const id of l) picked.add(id);
      if (from) from = now(from);
    });
    // files from the clipboard; none in it: what was copied here (Ctrl+V below)
    let pastedAt = -1;
    const pasted = (e) => {
      const files = [...(e.clipboardData?.files ?? [])];
      if (!adds || !files.length || e.target.closest?.("input, textarea")) return;
      e.preventDefault();
      pastedAt = performance.now();
      store.paste(files, folder);
    };
    document.addEventListener("paste", pasted);
    const wide = new ResizeObserver(() => { if (look.grid && shown.length && fits() !== across) draw(); });
    wide.observe(body);
    this.leave = () => { wide.disconnect(); unwatch(); unnamed(); pictures.stop(); letGo.abort(); removeEventListener("commonty-drop", dropped); document.removeEventListener("paste", pasted); };
    this.changed = (services) => { if (services.includes("files")) { store.read(); if (view === "trash") store.readTrash(); } };
    this.backNow = () => {
      if (folder) go("files", { ...(view === "apps" ? { view } : {}), folder: parent(folder), sel: folder });
      else if (view !== "mine") go("files");
      else return false;
      return true;
    };
    this.pick = (l) => { picked.clear(); for (const n of l) picked.add(n); from = l[0]; mark(); };
    this.look = (how) => { Object.assign(look, how); draw(); };

    bar.addEventListener("change", (e) => {
      const k = e.detail;
      if (k === "buckets") go("buckets");
      else if (k.startsWith("space:")) pickSpace(k.slice(6)).then(() => go("files"));
      else if (key) pickSpace(null).then(() => go("files", { view: k }));
      else go("files", { view: k });
    });
    parts().catch(fail);
    draw();
    store.read();
    store.look();
    if (view === "trash") store.readTrash();
    return page;
  },
  back() { return this.backNow?.() ?? false; },
};
