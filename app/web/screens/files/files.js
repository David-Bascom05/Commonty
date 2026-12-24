// Files: what the account keeps, by name; a name's slashes are its folders.
// A sidebar of places, the list or the grid, and beside it the details of
// what is picked. Everything is done where it is: a name is typed in its
// row, an upload fills its row, a name already there is answered in it.
// Drawn at once from what was read last, read again behind
"use strict";

import { el, icon } from "../../kit/dom.js";
import { rows as longList } from "../../kit/rows.js";
import { menu } from "../../kit/menu.js";
import "../../kit/sidebar.js";
import { invoke, go, fail, size, when, here } from "../../app.js";
import { kindOf, isPicture, iconOf, pictureUrl, setToken } from "./kinds.js";
import { catalog } from "../../apps.js";
import { spaceList, currentSpace, pickSpace } from "../../space.js";

export { file } from "./view.js";

const ask = (action) => invoke("files", { action });
// read last: { things, folders, trash, uploads, usage }, by space
const seen = new Map();
const spaceKey = () => currentSpace()?.id ?? "";
// how the person last had it, for this opening of the app
const look = { grid: false, by: "name", down: false, details: false, set: false, apps: false };
const appName = (app) => catalog.find((a) => a.key === app)?.name ?? "Commonty";

const join = (folder, name) => (folder ? `${folder}/${name}` : name);
export const base = (path) => path.slice(path.lastIndexOf("/") + 1);
const parent = (path) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "");
const order = new Intl.Collator(undefined, { numeric: true });
const left = (s) => (s < 60 ? `${Math.max(1, Math.round(s))} s` : s < 3600 ? `${Math.round(s / 60)} min` : `${Math.round(s / 3600)} h`);

// the apps' own files left out, unless this app's switch shows them: the app
// says which they are, never their names here
const own = (l) => (look.apps ? l.things : l.things.filter((t) => !t.app));

// the entries directly in `folder` ("" for the top)
function inside(l, folder) {
  const pre = folder ? `${folder}/` : "";
  const found = new Map();
  const files = [];
  const add = (path, time, bytes, count, app) => {
    const f = found.get(path) ?? { name: path, folder: true, time: 0, size: 0, count: 0, app, star: l.stars?.includes(path) };
    f.time = Math.max(f.time, time); f.size += bytes; f.count += count;
    found.set(path, f);
  };
  for (const t of own(l)) {
    if (!t.name.startsWith(pre)) continue;
    const cut = t.name.indexOf("/", pre.length);
    if (cut < 0) files.push({ ...t, star: l.stars?.includes(t.name) });
    else add(t.name.slice(0, cut), t.time, t.size, 1, t.app);
  }
  for (const f of l.folders ?? []) {
    if (f.startsWith(pre) && f.length > pre.length) {
      const cut = f.indexOf("/", pre.length);
      add(cut < 0 ? f : f.slice(0, cut), 0, 0, 0);
    }
  }
  return [...found.values(), ...files];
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
    const folder = view === "mine" ? p.folder ?? "" : "";
    const key = spaceKey();
    let l = seen.get(key) ?? null;
    const picked = new Set(p.sel ? [p.sel] : []);
    let from = p.sel ?? null; // where a shift-click reaches from
    let naming = null; // { name, folder, fresh }: a name typed in its row
    let shown = [];
    let warned = null; // a change to an app's files, waiting for its yes

    const bar = el("c-sidebar", { label: "Files", phone: "strip" });
    const top = el("div", { className: "fs-top" });
    const warn = el("div", { className: "fs-warn", role: "alert", hidden: true });
    const body = el("div", { className: "fs-body", tabIndex: -1 });
    const foot = el("div", { className: "fs-sending", role: "status", hidden: true });
    const main = el("div", { className: "fs-main" }, top, warn, body, foot);
    const pane = el("aside", { className: "fs-pane", ariaLabel: "Details", hidden: true });
    const page = el("div", { className: "fs" }, bar, main, pane);

    const read = () => ask({ do: "list" }).then((r) => { setToken(r.token); l = r; seen.set(key, r); if (page.isConnected) draw(); }, fail);
    // shown as done at once; what the app then says is what stands
    const send = (action) => ask(action).then(read, (e) => { fail(e); read(); });
    // the files of another app change only on a yes, asked above the list
    const TOUCHES = { delete: "Delete", rename: "Rename", move: "Move", restore: "Put back" };
    const change = (action) => {
      const hit = l?.things.find((t) => t.app && (action.names ?? [action.name]).some((n) => n && (t.name === n || t.name.startsWith(`${n}/`))));
      if (!hit || !TOUCHES[action.do]) return send(action);
      warned = { action, app: appName(hit.app), word: TOUCHES[action.do] };
      return draw();
    };

    const uploads = () => l?.uploads?.items ?? [];
    const sending = (name) => uploads().find((u) => u.name === name);
    const listing = () => {
      if (!l) return [];
      const all = own(l).map((t) => ({ ...t, star: l.stars?.includes(t.name) }));
      if (view === "recent") return all.sort((a, b) => b.time - a.time).slice(0, 200);
      if (view === "starred") return sorted([...(l.stars ?? [])].map((n) => all.find((t) => t.name === n) ?? { name: n, folder: true, star: true, time: 0, size: 0 }));
      if (view === "trash") return [...(l.trash ?? [])].map((t) => ({ ...t, gone: true }));
      if (view === "search") { const q = (p.query ?? "").toLowerCase(); return sorted(all.filter((t) => base(t.name).toLowerCase().includes(q))); }
      const list = inside(l, folder);
      const have = new Set(list.map((t) => t.name));
      for (const u of uploads()) {
        if (parent(u.name) === folder && !have.has(u.name)) list.push({ name: u.name, size: u.size, time: 0 });
      }
      if (naming?.fresh) list.push({ name: naming.name, folder: true, time: 0, size: 0 });
      return sorted(list);
    };

    const open = (t) => {
      if (t.gone) return;
      if (t.folder) go("files", { folder: t.name });
      else go("file", { name: t.name, from: { view, folder, query: p.query }, among: shown.filter((x) => !x.folder).map((x) => x.name) });
    };
    const pickedThings = () => shown.filter((t) => picked.has(t.name));
    const pick = (t, e) => {
      if (e.shiftKey && from) {
        const a = shown.findIndex((x) => x.name === from), b = shown.findIndex((x) => x.name === t.name);
        picked.clear();
        for (const x of shown.slice(Math.min(a, b), Math.max(a, b) + 1)) picked.add(x.name);
      } else if (e.ctrlKey || e.metaKey) {
        if (!picked.delete(t.name)) picked.add(t.name);
        from = t.name;
      } else { picked.clear(); picked.add(t.name); from = t.name; }
      mark();
    };
    // the rows marked where they are, nothing drawn again
    const mark = () => {
      for (const r of body.querySelectorAll("[data-id]")) { const on = picked.has(r.dataset.id); r.classList.toggle("on", on); r.ariaSelected = String(on); }
      drawTop(); drawPane();
    };
    const names = () => [...picked];
    const star = (list) => { const on = list.some((t) => !t.star); change({ do: "star", names: list.map((t) => t.name), on }); };
    const doing = (list) => [
      list.length === 1 && !list[0].folder ? { label: "Open", icon: iconOf(list[0].name), onclick: () => open(list[0]) } : null,
      { label: "Download", icon: "download", onclick: () => ask({ do: "download", names: names() }).catch(fail) },
      { label: "Share", icon: "invite", onclick: () => { look.details = true; look.set = false; drawPane(); } },
      "-",
      list.length === 1 ? { label: "Rename", icon: "label", onclick: () => { naming = { name: list[0].name }; draw(); } } : null,
      { label: "Move", icon: "folder", onclick: () => change({ do: "move", names: names() }) },
      { label: "Copy", icon: "copy", onclick: () => change({ do: "copy", names: names(), to: folder }) },
      { label: list.some((t) => !t.star) ? "Star" : "Unstar", icon: "star", onclick: () => star(list) },
      "-",
      { label: "Delete", icon: "trash", danger: true, onclick: () => change({ do: "delete", names: names() }) },
    ].filter(Boolean);
    const contextMenu = (e, t) => {
      e.preventDefault();
      if (!picked.has(t.name)) pick(t, {});
      const list = pickedThings();
      menu({ x: e.clientX, y: e.clientY }, t.gone ? [{ label: "Put back", icon: "recovery", onclick: () => change({ do: "putBack", names: names() }) }] : doing(list));
    };

    const face = (t, big) => {
      if (!t.folder && !sending(t.name) && isPicture(t.name)) {
        return el("img", { className: big ? "pic" : "thumb", src: pictureUrl(t.name, false), alt: "", loading: "lazy", decoding: "async", draggable: false });
      }
      const i = icon(t.folder ? "folder" : iconOf(t.name), big ? 40 : 20);
      i.classList.add(t.folder ? "dir" : `k-${kindOf(t.name)}`);
      return big ? el("span", { className: "pic" }, i) : i;
    };
    const small = (label, cls, f) => el("button", { type: "button", className: `fs-small ${cls}`, text: label, onclick: (e) => { e.stopPropagation(); f(); } });
    const nameField = (t) => {
      const was = base(t.name);
      const field = el("input", { className: "fs-name", ariaLabel: "Name", value: was, onclick: (e) => e.stopPropagation(), ondblclick: (e) => e.stopPropagation() });
      let over = false;
      const end = (save) => {
        if (over) return;
        over = true;
        const to = field.value.trim();
        const fresh = naming?.fresh;
        naming = null;
        if (save && to && !to.includes("/") && (fresh || to !== was)) change(fresh ? { do: "newFolder", name: join(folder, to) } : { do: "rename", name: t.name, to: join(parent(t.name), to) });
        draw();
      };
      field.addEventListener("keydown", (e) => { e.stopPropagation(); if (e.key === "Enter") end(true); if (e.key === "Escape") end(false); });
      field.addEventListener("blur", () => end(true));
      const dot = was.lastIndexOf(".");
      queueMicrotask(() => { field.focus(); field.setSelectionRange(0, t.folder || dot < 1 ? was.length : dot); });
      return field;
    };
    // what an upload's row says in place of its date: how far it is, or the
    // question a name already there asks
    const said = (u) => {
      if (u.state === "exists") return el("span", { className: "fs-ask" }, small("Keep both", "", () => change({ do: "answer", id: u.id, how: "both" })), small("New version", "", () => change({ do: "answer", id: u.id, how: "version" })));
      if (u.state === "failed") return el("span", { className: "fs-ask" }, el("span", { className: "bad", text: u.why ?? "Failed" }), small("Retry", "", () => change({ do: "retry", id: u.id })));
      const pct = u.size ? Math.floor((u.sent / u.size) * 100) : 0;
      const fill = el("span", { className: "fill" });
      fill.style.width = `${pct}%`;
      return el("span", { className: "fs-bar", role: "progressbar", ariaLabel: base(u.name), ariaValueNow: String(pct) }, fill);
    };
    const attrs = (t, cls) => {
      const r = { className: `${cls}${picked.has(t.name) ? " on" : ""}${sending(t.name) ? " sending" : ""}`, tabIndex: 0, role: "option", ariaSelected: String(picked.has(t.name)), dataset: { id: t.name, dir: t.folder ? "1" : "" },
        ondblclick: () => open(t), oncontextmenu: (e) => contextMenu(e, t) };
      r.onclick = (e) => { if (touch(e) && !picked.size) open(t); else if (touch(e)) pick(t, { ctrlKey: true }); else pick(t, e); };
      return r;
    };
    const touch = (e) => e.pointerType === "touch";
    const more = (t) => el("button", { type: "button", className: "fs-more", ariaLabel: `More for ${base(t.name)}`, onclick: (e) => { e.stopPropagation(); const r = e.currentTarget.getBoundingClientRect(); contextMenu({ preventDefault() {}, clientX: r.left, clientY: r.bottom }, t); } }, icon("more", 18));
    const row = (t) => {
      const u = sending(t.name);
      const where = ["recent", "search", "starred"].includes(view) && parent(t.name) ? el("span", { className: "where", text: parent(t.name) }) : null;
      return el("div", attrs(t, "fs-row"),
        el("span", { className: "face" }, face(t, false)),
        naming?.name === t.name ? nameField(t) : el("span", { className: "nm" }, el("span", { className: "t", text: base(t.name), title: base(t.name) }), where, t.star ? icon("starred", 14) : null, t.app && !folder ? el("span", { className: "of", text: appName(t.app) }) : null),
        u ? said(u) : el("span", { className: "when", text: t.time ? when(t.time, false) : "" }),
        el("span", { className: "sz", text: t.folder ? "" : size(t.size) }),
        t.gone ? small("Put back", "", () => change({ do: "putBack", names: [t.name] })) : more(t));
    };
    const card = (t) => {
      const u = sending(t.name);
      return el("div", attrs(t, `fs-card${t.folder ? " dir" : ""}`),
        t.folder ? null : face(t, true),
        el("span", { className: "cap" }, t.folder ? face(t, false) : null,
          naming?.name === t.name ? nameField(t) : el("span", { className: "t", text: base(t.name), title: base(t.name) }), t.star ? icon("starred", 14) : null, more(t)),
        u ? said(u) : null);
    };

    const act = (label, ic, f, on) => el("button", { type: "button", className: `fs-act${on ? " on" : ""}`, ariaLabel: label, title: label, onclick: f }, icon(ic, 18));
    const drawTop = () => {
      const list = pickedThings();
      const title = { recent: "Recent", starred: "Starred", trash: "Trash", search: `“${p.query ?? ""}”` }[view];
      const home = key ? currentSpace().title : "My files";
      const parts = folder ? folder.split("/") : [];
      const path = title ? [el("h1", { text: title })] : [
        parts.length ? el("button", { type: "button", className: "up", text: home, dataset: { into: "" }, onclick: () => go("files") }) : el("h1", { text: home }),
        ...parts.flatMap((x, i) => { const to = parts.slice(0, i + 1).join("/");
          return [el("span", { className: "sep", text: "/" }), i === parts.length - 1 ? el("h1", { text: x }) : el("button", { type: "button", className: "up", text: x, dataset: { into: to }, onclick: () => go("files", { folder: to }) })]; })];
      const acts = list.length ? [
        el("span", { className: "many", text: `${list.length} selected` }),
        ...(view === "trash" ? [act("Put back", "recovery", () => change({ do: "putBack", names: names() }))] : [
          act("Download", "download", () => ask({ do: "download", names: names() }).catch(fail)),
          act("Share", "invite", () => { look.details = true; look.set = false; drawTop(); drawPane(); }),
          act("Move", "folder", () => change({ do: "move", names: names() })),
          act("Star", list.every((t) => t.star) ? "starred" : "star", () => star(list)),
          act("Delete", "trash", () => change({ do: "delete", names: names() }))]),
        act("Clear", "x", () => { picked.clear(); mark(); }),
      ] : [];
      top.replaceChildren(el("nav", { className: "path", ariaLabel: "Folder" }, ...path), el("span", { className: "grow" }), ...acts,
        el("span", { className: "looks" },
          act("List", "list", () => { look.grid = false; draw(); }, !look.grid), act("Grid", "grid", () => { look.grid = true; draw(); }, look.grid)),
        act("Details", "info", () => { look.details = look.set || !look.details; look.set = false; drawTop(); drawPane(); }, look.details && !look.set),
        act("Files settings", "gear", () => { look.set = !look.set; drawTop(); drawPane(); }, look.set));
    };
    const drawBody = () => {
      shown = listing();
      for (const n of picked) if (!shown.some((t) => t.name === n)) picked.delete(n);
      if (!l) { body.replaceChildren(); return; }
      if (!shown.length) {
        const none = { trash: "Trash is empty", search: "Nothing found", starred: "Nothing starred", recent: "No files yet" }[view] ?? (folder ? "Empty folder" : "No files yet");
        body.replaceChildren(el("div", { className: "fs-none", dataset: { monty: "files.table" } }, icon(view === "trash" ? "trash" : "folder", 40), el("b", { text: none })));
        return;
      }
      if (look.grid) {
        const [dirs, plain] = [shown.filter((t) => t.folder), shown.filter((t) => !t.folder)];
        body.replaceChildren(...[dirs, plain].filter((x) => x.length).map((x) => el("div", { className: "fs-grid", role: "listbox", ariaLabel: "Files", ariaMultiSelectable: "true", dataset: { monty: "files.table" } }, ...x.map(card))));
        return;
      }
      const head = el("div", { className: "fs-head" }, ...Object.entries(COLUMNS).map(([k, label]) =>
        el("button", { type: "button", className: `c-${k}${look.by === k ? " by" : ""}`, onclick: () => { look.down = look.by === k ? !look.down : k !== "name"; look.by = k; draw(); } },
          el("span", { text: view === "trash" && k === "time" ? "Deleted" : label }), look.by === k && view !== "recent" ? el("span", { className: look.down ? "dir down" : "dir" }, icon("down", 12)) : null)));
      const list = el("div", { className: "fs-list", role: "listbox", ariaLabel: "Files", ariaMultiSelectable: "true", dataset: { monty: "files.table" } });
      const at = body.scrollTop;
      body.replaceChildren(head, list);
      longList(list, shown, row);
      body.scrollTop = at;
    };
    const drawWarn = () => {
      warn.hidden = !warned;
      const end = (yes) => { const w = warned; warned = null; draw(); if (yes) send(w.action); };
      warn.replaceChildren(...(warned ? [icon("warn"), el("span", { className: "grow", text: `${warned.app} needs these files` }), small("Cancel", "", () => end(false)), small(warned.word, "danger", () => end(true))] : []));
    };
    const drawFoot = () => {
      const u = l?.uploads;
      const under = uploads().filter((x) => x.state === "sending" || x.state === "waiting");
      foot.hidden = !under.length;
      if (!under.length) return;
      const pct = u.total ? (u.sent / u.total) * 100 : 0;
      const fill = el("span", { className: "fill" });
      fill.style.width = `${pct}%`;
      foot.replaceChildren(icon("upload", 16), el("b", { text: `${u.done} of ${u.count}` }), el("span", { className: "fs-bar", role: "progressbar", ariaLabel: "Uploading", ariaValueNow: String(Math.floor(pct)) }, fill),
        el("span", { className: "q", text: `${size(u.sent)} of ${size(u.total)}${u.left ? ` · ${left(u.left)}` : ""}` }),
        act(u.paused ? "Resume" : "Pause", u.paused ? "play" : "pause", () => change({ do: "pause", on: !u.paused })), act("Stop", "x", () => change({ do: "stop" })));
    };
    const drawBar = () => {
      const newB = el("c-button", { label: "New", icon: "plus", full: true });
      newB.addEventListener("click", () => menu(newB, [
        { label: "Folder", icon: "folder", onclick: () => { naming = { name: join(folder, "New folder"), fresh: true }; draw(); } }, "-",
        { label: "Upload files", icon: "upload", onclick: () => ask({ do: "pick", to: folder }).then(read, fail) },
        { label: "Upload a folder", icon: "upload", onclick: () => ask({ do: "pick", to: folder, folders: true }).then(read, fail) }]));
      const u = l?.usage;
      const used = el("span", { className: "used" });
      if (u) used.style.width = `${Math.min(100, (u.used / u.limit) * 100)}%`;
      bar.update({ top: newB, active: view === "mine" ? (key ? `space:${key}` : "mine") : view,
        items: [{ key: "mine", label: "My files", icon: "home" }, { key: "recent", label: "Recent", icon: "clock" }, { key: "starred", label: "Starred", icon: "star" },
          ...spaceList().filter((s) => s.id).map((s) => ({ key: `space:${s.id}`, label: s.title, dot: s.colour, group: "Shared" })),
          { key: "trash", label: "Trash", icon: "trash", gap: true }],
        foot: u ? [el("div", { className: "fs-meter" }, el("div", { className: "bar", role: "meter", ariaLabel: "Storage used", ariaValueMin: "0", ariaValueMax: String(u.limit), ariaValueNow: String(u.used) }, used), el("span", { text: `${size(u.used)} of ${size(u.limit)}` }))] : [] });
    };
    const drawPane = () => {
      const list = pickedThings();
      pane.hidden = !look.details && !look.set;
      page.classList.toggle("paned", !pane.hidden);
      if (look.set) {
        const toggle = el("c-toggle", { label: "Show other apps' folders", checked: look.apps });
        toggle.addEventListener("change", (e) => { look.apps = e.detail; draw(); });
        pane.replaceChildren(el("header", {}, el("h2", { text: "Files settings" }), act("Close", "x", () => { look.set = false; drawTop(); drawPane(); })),
          el("label", { className: "fs-set" }, el("span", { className: "grow", text: "Show other apps' folders" }), toggle));
        return;
      }
      if (!look.details) { pane.replaceChildren(); return; }
      const t = list.length === 1 ? list[0] : null;
      const x = act("Close", "x", () => { look.details = false; drawTop(); drawPane(); });
      if (!t) { pane.replaceChildren(el("header", {}, el("h2", { text: list.length ? `${list.length} selected` : folder ? base(folder) : "My files" }), x)); return; }
      const fact = (k, v) => (v ? el("div", { className: "fact" }, el("span", { text: k }), el("span", { text: v })) : null);
      const parts = [el("header", {}, el("h2", { text: base(t.name), title: base(t.name) }), x)];
      if (!t.folder) parts.push(el("div", { className: "look" }, face(t, true)));
      parts.push(el("section", {}, fact("Kind", t.folder ? "Folder" : kindOf(t.name, true)), fact("Size", size(t.size)), fact("Files", t.folder ? String(t.count) : ""), fact("Changed", t.time ? when(t.time) : ""), fact("In", parent(t.name) || "My files")));
      const who = l.shared?.[t.name] ?? [];
      parts.push(el("section", {}, el("h3", { text: "Shared with" }), ...who.map((w) => el("div", { className: "who" }, el("span", { className: "avatar", text: w.name[0].toUpperCase() }), el("span", { className: "grow", text: w.name }), el("span", { className: "may", text: w.may }))),
        el("button", { type: "button", className: "link", text: "Add someone", onclick: () => ask({ do: "share", name: t.name }).catch(fail) })));
      const vs = l.versions?.[t.name] ?? [];
      if (vs.length > 1) parts.push(el("section", {}, el("h3", { text: "Versions" }), ...vs.map((v, i) => el("div", { className: "who" }, el("span", { className: "grow", text: when(v.time) }), el("span", { className: "may", text: i ? size(v.size) : "Now" }), i ? small("Put back", "", () => change({ do: "restore", name: t.name, version: v.id })) : null))));
      pane.replaceChildren(...parts);
    };
    const draw = () => { drawBody(); drawTop(); drawWarn(); drawFoot(); drawBar(); drawPane(); };

    // a box dragged over empty room picks what it touches
    body.addEventListener("pointerdown", (e) => {
      if (e.button || e.pointerType === "touch" || e.target.closest("[data-id], button")) return;
      const at = body.getBoundingClientRect();
      const x0 = e.clientX - at.left, y0 = e.clientY - at.top + body.scrollTop;
      const had = e.ctrlKey || e.metaKey ? new Set(picked) : new Set();
      const box = el("div", { className: "fs-box" });
      const move = (m) => {
        const x = m.clientX - at.left, y = m.clientY - at.top + body.scrollTop;
        if (!box.isConnected) { if (Math.hypot(x - x0, y - y0) < 4) return; body.append(box); }
        Object.assign(box.style, { left: `${Math.min(x, x0)}px`, top: `${Math.min(y, y0)}px`, width: `${Math.abs(x - x0)}px`, height: `${Math.abs(y - y0)}px` });
        const b = box.getBoundingClientRect();
        picked.clear();
        for (const n of had) picked.add(n);
        for (const r of body.querySelectorAll("[data-id]")) { const q = r.getBoundingClientRect(); if (q.left < b.right && q.right > b.left && q.top < b.bottom && q.bottom > b.top) picked.add(r.dataset.id); }
        mark();
      };
      const up = () => { removeEventListener("pointermove", move); removeEventListener("pointerup", up); if (!box.isConnected && picked.size) { picked.clear(); mark(); } box.remove(); };
      addEventListener("pointermove", move); addEventListener("pointerup", up);
    });
    // the keyboard: along the rows, and what a file manager's keys do
    body.addEventListener("keydown", (e) => {
      if (e.target.matches("input")) return;
      const list = pickedThings();
      const at = shown.findIndex((t) => t.name === (document.activeElement?.dataset?.id ?? from));
      const across = look.grid ? Math.max(1, getComputedStyle(body.querySelector(".fs-grid:last-child")).gridTemplateColumns.split(" ").length) : 1;
      const to = { ArrowDown: at + across, ArrowUp: at - across, ArrowRight: look.grid ? at + 1 : at, ArrowLeft: look.grid ? at - 1 : at, Home: 0, End: shown.length - 1 }[e.key];
      const ctrl = e.ctrlKey || e.metaKey;
      if (to !== undefined) {
        const t = shown[Math.max(0, Math.min(shown.length - 1, to))];
        const r = body.querySelector(`[data-id="${CSS.escape(t.name)}"]`);
        r?.focus(); r?.scrollIntoView({ block: "nearest" });
        const was = from;
        if (!ctrl) pick(t, { shiftKey: e.shiftKey });
        if (e.shiftKey) from = was;
      } else if (e.key === "Enter" && list[0]) open(list[0]);
      else if (e.key === "Backspace" && folder) go("files", { folder: parent(folder), sel: folder });
      else if (e.key === "Delete" && list.length) change({ do: "delete", names: names() });
      else if (e.key === "F2" && list.length === 1) { naming = { name: list[0].name }; draw(); }
      else if (ctrl && e.key === "a") { for (const t of shown) picked.add(t.name); mark(); }
      else if (e.key === "Escape") { picked.clear(); mark(); }
      else return;
      e.preventDefault();
    });
    const dropped = ({ detail }) => { page.classList.toggle("over", detail === true); if (detail === "dropped") ask({ do: "dropped", to: folder }).then(read, fail); };
    addEventListener("commonty-drop", dropped);
    this.leave = () => removeEventListener("commonty-drop", dropped);
    this.changed = (services) => { if (services.includes("files")) read(); };
    this.backNow = () => { if (folder) go("files", { folder: parent(folder) }); else if (view !== "mine") go("files"); else return false; return true; };
    this.pick = (list) => { picked.clear(); for (const n of list) picked.add(n); from = list[0]; mark(); };
    this.look = (how) => { Object.assign(look, how); draw(); };

    bar.addEventListener("change", (e) => {
      const k = e.detail;
      if (k.startsWith("space:")) pickSpace(k.slice(6)).then(() => go("files"));
      else if (k === "mine" && key) pickSpace(null).then(() => go("files"));
      else go("files", { view: k });
    });
    draw();
    read();
    return page;
  },
  back() { return this.backNow?.() ?? false; },
};
