// Files: what the account keeps, by name; a name's slashes are its folders.
// A sidebar of places (My files, Recent, Shared with me, the spaces, what is
// kept on this device, Trash), the list, and beside it the file picked. The
// drive's state shows quietly (docs/design/files-drive.md): files only
// online are greyed, kept ones carry a pin, and only syncing, waiting to
// upload and sync errors say anything on their row. Drawn at once from
// what was read last; read again behind
"use strict";

import { el, icon } from "../../kit/dom.js";
import { menu } from "../../kit/menu.js";
import "../../kit/sidebar.js";
import { invoke, go, fail, size, when, toast, here } from "../../app.js";
import { spaceList, currentSpace, pickSpace } from "../../space.js";
import { driveNotes, onDriveNotes, answer, readNotes } from "../../drive.js";

// what was read last, by space ("" for the person's own)
const seen = { things: new Map(), drive: new Map(), trash: null, usage: null };
const spaceKey = () => currentSpace()?.id ?? "";

// the entries directly in `folder` ("" for the top): folders first, by name
function inside(things, folders, folder) {
  const pre = folder ? `${folder}/` : "";
  const found = new Map();
  const files = [];
  const addFolder = (name, time) => {
    const f = found.get(name) ?? { name, time: 0 };
    f.time = Math.max(f.time, time);
    found.set(name, f);
  };
  for (const t of things) {
    if (!t.name.startsWith(pre)) continue;
    const rest = t.name.slice(pre.length);
    const cut = rest.indexOf("/");
    if (cut < 0) files.push(t);
    else addFolder(rest.slice(0, cut), t.time);
  }
  for (const f of folders) {
    if (f.startsWith(pre) && f.length > pre.length) addFolder(f.slice(pre.length).split("/")[0], 0);
  }
  const byName = (a, b) => a.name.localeCompare(b.name);
  return { folders: [...found.values()].sort(byName), files: files.sort(byName) };
}

// a size in few letters, for the sidebar: "12 GB", "880 KB"
function short(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${n < 10 && i ? Number(n.toFixed(1)) : Math.round(n)} ${units[i]}`;
}
const join = (folder, name) => (folder ? `${folder}/${name}` : name);
const base = (path) => path.slice(path.lastIndexOf("/") + 1);
const parent = (path) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "");
// "report (conflict from phone).pdf" is beside "report.pdf"
const original = (name) => name.replace(/ \(conflict from [^)]*\)(\.[^./]*)?$/u, "$1");

// the drive's word on each name: pinned, here, syncing, waiting, failing
function state(drive, notes, space) {
  const pins = drive?.pins ?? [];
  const local = new Set(drive?.local ?? []);
  const mine = (i) => (i.space ?? "") === space;
  const by = (list) => new Map((list ?? []).filter(mine).map((i) => [i.name, i]));
  const syncing = by(notes?.syncing), errors = by(notes?.errors), viewOnly = by(notes?.viewOnly);
  const waiting = new Set((notes?.waiting ?? []).filter(mine).map((i) => i.name));
  const pinned = (path, folder) => pins.some((p) => (p.name === path && p.folder === folder) || (p.folder && path.startsWith(`${p.name}/`)));
  const here = (path, folder) => (folder ? [...local].some((n) => n.startsWith(`${path}/`)) : local.has(path));
  return {
    on: Boolean(drive?.on),
    pinned,
    online: (path, folder) => Boolean(drive?.on) && !pinned(path, folder) && !here(path, folder),
    syncing: (path) => syncing.get(path),
    waiting: (path) => waiting.has(path),
    error: (path) => errors.get(path),
    viewOnly: (path) => viewOnly.get(path),
    errors: [...errors.values()],
  };
}

export const files = {
  frame: "app",
  service: "Files",
  placeholder: "Search files",
  // Monty points at the header's search field (the header carries the mark)
  searchMark: { monty: "files.search" },
  sub: (p) => Boolean(p.sel) || ["recent", "shared", "kept", "trash", "errors", "search"].includes(p.view),
  onSearch(q) { go("files", { view: "search", query: q }); },
  render(p) {
    const view = p.view ?? "mine";
    const folder = view === "mine" ? p.folder ?? "" : "";
    const space = spaceKey();
    const own = !space;
    let sel = p.sel ?? null;
    // a row asking in place: { name, mode: "rename" | "delete" | "new" }
    let asking = null;
    let noRoom = null;

    const bar = el("c-sidebar", { label: "Files", phone: "strip" });
    const main = el("div", { className: "files-main" });
    const pane = el("aside", { className: "fpane", ariaLabel: "Details" });
    const page = el("div", { className: "files-page" }, bar, main, pane);

    // what storage lists, and the files changed here not sent yet (the
    // drive's waiting ones): shown, waiting, until storage has them
    const things = () => {
      const list = seen.things.get(space) ?? [];
      const have = new Set(list.map((t) => t.name));
      const unsent = (driveNotes()?.waiting ?? []).filter((i) => (i.space ?? "") === space && !have.has(i.name))
        .map((i) => ({ name: i.name, size: null, time: 0 }));
      return unsent.length ? [...list, ...unsent] : list;
    };
    const drive = () => seen.drive.get(space) ?? null;
    const st = () => state(drive(), driveNotes(), space);
    const thing = (name) => things().find((t) => t.name === name);
    const goTo = (more) => go("files", { view, folder, sel, ...more });

    const readDrive = () => invoke("drive", { action: { do: "kept" } }).then((d) => { seen.drive.set(space, d); }, () => {});
    const readAll = () => Promise.all([
      // drawn as soon as the list is here, not after the slowest answer
      invoke("list_things").then((t) => { seen.things.set(space, t); draw(); }, fail),
      readDrive(),
      view === "trash" ? invoke("drive", { action: { do: "trash" } }).then((t) => { seen.trash = t; }, fail) : null,
      invoke("storage_usage").then((u) => { seen.usage = u; }, () => {}),
      // the folder in the file manager: its first run said from how it is
      invoke("drive", { action: { do: "status" } }).then(() => readNotes(), () => {}),
    ]).then(draw);

    // a change; in a space the person may only view, refused with the
    // view-only note instead of the toast
    const write = async (action, done) => {
      try {
        const r = await invoke("drive", { action });
        if (done && !r?.viewOnly) toast(done);
      } catch (e) { fail(e); }
      asking = null;
      await readAll();
    };

    // `root`: "" one's own, a space's id, or none for the space shown
    const keep = async (name, folderish, on, root) => {
      noRoom = null;
      try {
        const d = await invoke("drive", { action: { do: "keep", name, folder: folderish, on, root } });
        if (d.noRoom) noRoom = { name, ...d.noRoom };
        seen.drive.set(space, d);
        readDrive().then(draw);
      } catch (e) { fail(e); }
      draw();
    };

    const open = (name, folderish) => {
      if (folderish) go("files", { view: "mine", folder: name });
      else go("file", { name, namespace: thing(name)?.namespace ?? null });
    };

    // right-click: what can be done to it here
    const contextMenu = (e, name, folderish) => {
      e.preventDefault();
      const s = st();
      const items = [{ label: "Open", icon: folderish ? "folder" : "file", onclick: () => open(name, folderish) }];
      items.push(s.pinned(name, folderish)
        ? { label: "Free up space", icon: "kept", onclick: () => keep(name, folderish, false) }
        : { label: "Keep on this device", icon: "kept", onclick: () => keep(name, folderish, true) });
      if (s.error(name)) items.push({ label: "Retry", icon: "upload", onclick: () => answer("retry", { name, space: space || null }) });
      items.push("-",
        { label: "Rename", icon: "label", onclick: () => { asking = { name, mode: "rename", folder: folderish }; draw(); } },
        { label: "Delete", icon: "trash", danger: true, onclick: () => { asking = { name, mode: "delete", folder: folderish }; draw(); } });
      menu({ x: e.clientX, y: e.clientY }, items);
    };

    const small = (label, cls, fn) => el("button", { type: "button", className: `fact ${cls}`, text: label, onclick: (e) => { e.stopPropagation(); fn(); } });

    // the one place a row speaks: syncing, waiting, an error with Retry, a pin
    const mark = (name, folderish) => {
      const s = st();
      const sy = s.syncing(name);
      if (sy) {
        const fill = el("span", { className: "fill" });
        fill.style.width = `${sy.pct ?? 0}%`;
        return el("span", { className: "fmark syncing" }, el("span", { className: "fbar", role: "progressbar", ariaValueNow: String(sy.pct ?? 0), ariaLabel: "Syncing" }, fill), `${sy.pct ?? 0}%`);
      }
      if (s.error(name)) {
        return el("span", { className: "fmark error" }, el("span", { text: "Sync error" }),
          small("Retry", "retry", () => answer("retry", { name, space: space || null })));
      }
      if (s.waiting(name)) return el("span", { className: "fmark waiting", text: "Waiting to upload" });
      if (s.pinned(name, folderish)) return el("span", { className: "fmark kept", title: "Kept on this device" }, icon("kept"));
      return el("span", { className: "fmark" });
    };

    // one row; a row asked about shows its question in place
    const row = ({ name, label, folderish, kind, time, sz, onclick, end, pills = [] }) => {
      const s = st();
      const a = asking?.name === name ? asking : null;
      const cls = ["frow"];
      if (sel === name) cls.push("on");
      if (a) cls.push("asking");
      if (kind !== "space" && kind !== "trash" && s.online(name, folderish)) cls.push("online");
      const nameCell = el("span", { className: "fname" }, icon(kind === "space" ? "team" : folderish ? "folder" : "file"));
      let acts = end ?? mark(name, folderish);
      if (a?.mode === "rename" || a?.mode === "new") {
        const field = el("input", { className: "rename", ariaLabel: "Name", value: label,
          onclick: (e) => e.stopPropagation(),
          onkeydown: (e) => { if (e.key === "Enter") save(); if (e.key === "Escape") { asking = null; draw(); } } });
        const save = () => {
          const to = field.value.trim();
          if (!to || to.includes("/") || (a.mode === "rename" && to === label)) { asking = null; draw(); return; }
          if (a.mode === "new") write({ do: "newFolder", name: join(folder, to) });
          else write({ do: "rename", name, to: join(parent(name), to), folder: folderish });
        };
        nameCell.append(field);
        acts = el("span", { className: "fmark asking" }, small("Cancel", "", () => { asking = null; draw(); }), small("Save", "save", save));
        queueMicrotask(() => { field.focus(); field.select(); });
      } else {
        nameCell.append(el("span", { className: "fn", text: label, title: label }), ...pills);
        if (a?.mode === "delete") {
          acts = el("span", { className: "fmark asking" }, el("span", { className: "ask", text: `Delete ${label}?` }),
            small("Keep", "", () => { asking = null; draw(); }),
            small("Delete", "danger", () => write({ do: "delete", name, folder: folderish }, own ? `${label} in Trash` : `${label} deleted`)));
        }
      }
      const r = el("div", { className: cls.join(" "), role: "button", tabIndex: 0, dataset: { name },
        onclick: a ? undefined : onclick,
        onkeydown: (e) => { if (!a && e.key === "Enter" && e.target === r) onclick?.(); },
        ondblclick: () => { if (!a && kind === "file") open(name, false); },
        oncontextmenu: (e) => { if (kind === "file" || kind === "folder") contextMenu(e, name, folderish); } },
      nameCell, acts,
      el("span", { className: "when", text: time ? when(time, false) : "" }),
      el("span", { className: "fsize", text: sz ?? "" }));
      return r;
    };

    const pillsFor = (t) => {
      const out = [];
      if (t?.conflict) out.push(el("c-badge", { text: "Conflict", tone: "amber" }));
      if (t && st().viewOnly(t.name)) out.push(el("c-badge", { text: "View only", tone: "grey" }));
      return out;
    };
    const fileRow = (t, label) => row({ name: t.name, label, folderish: false, kind: "file", time: t.time, sz: t.size == null ? "" : size(t.size), pills: pillsFor(t),
      onclick: () => { sel = t.name; goTo({ sel: t.name }); } });
    const folderRow = (path, time) => row({ name: path, label: base(path), folderish: true, kind: "folder", time, sz: "",
      onclick: () => go("files", { view: "mine", folder: path }) });

    // the rows of the place shown, and its title
    const listing = () => {
      const list = things();
      if (view === "recent") {
        return { title: "Recent", rows: [...list].sort((a, b) => b.time - a.time).slice(0, 100).map((t) => fileRow(t, t.name)) };
      }
      if (view === "shared") {
        const spaces = spaceList().filter((s) => s.id);
        return { title: "Shared with me", none: "Nothing shared",
          rows: spaces.map((s) => row({ name: `space:${s.id}`, label: s.title, kind: "space", folderish: true, end: el("span", { className: "fmark" }),
            onclick: () => pickSpace(s.id).then(() => go("files")) })) };
      }
      if (view === "kept") {
        // what is kept of every space; one of another space opens there
        const items = drive()?.items ?? [];
        const title = (id) => spaceList().find((x) => x.id === id)?.title ?? "";
        const there = (k, then) => ((k.space ?? "") === space ? then() : pickSpace(k.space ?? null).then(then));
        return { title: "Kept on this device", none: "Nothing kept",
          rows: items.map((k) => {
            const pills = (k.space ?? "") === space ? [] : [el("c-badge", { text: k.space ? title(k.space) : "My files", tone: "grey" })];
            const open = () => there(k, () => go("files", k.folder ? { view: "mine", folder: k.name } : { view: "mine", folder: parent(k.name), sel: k.name }));
            if (k.folder) return row({ name: k.name, label: k.name, folderish: true, kind: "folder", sz: size(k.size), pills, onclick: open });
            if ((k.space ?? "") !== space) return row({ name: k.name, label: k.name, folderish: false, kind: "file", sz: size(k.size), pills, onclick: open,
              end: el("span", { className: "fmark kept", title: "Kept on this device" }, icon("kept")) });
            return fileRow({ ...(thing(k.name) ?? { name: k.name, time: 0 }), size: k.size }, k.name);
          }) };
      }
      if (view === "search") {
        const q = (p.query ?? "").toLowerCase();
        return { title: p.query ?? "", none: "No files found",
          rows: list.filter((t) => t.name.toLowerCase().includes(q)).sort((a, b) => a.name.localeCompare(b.name)).slice(0, 200).map((t) => fileRow(t, t.name)) };
      }
      if (view === "trash") {
        return { title: "Trash", none: "Trash is empty",
          rows: (seen.trash ?? []).map((t) => row({ name: t.name, label: t.name, kind: "trash", folderish: false, time: t.time, sz: size(t.size),
            end: el("span", { className: "fmark" }, small("Put back", "", () => write({ do: "putBack", name: t.name }, `${base(t.name)} put back`))) })) };
      }
      if (view === "errors") {
        return { title: "Sync errors", none: "No sync errors",
          rows: st().errors.map((x) => fileRow(thing(x.name) ?? { name: x.name, size: 0, time: 0 }, x.name)) };
      }
      const here = inside(list, drive()?.folders ?? [], folder);
      const rows = [
        ...here.folders.map((f) => folderRow(join(folder, f.name), f.time)),
        ...here.files.map((t) => fileRow(t, base(t.name))),
      ];
      if (asking?.mode === "new") {
        rows.unshift(row({ name: asking.name, label: "New folder", folderish: true, kind: "folder" }));
      }
      return { rows, crumbs: true };
    };

    const crumbs = () => {
      if (!folder) return [currentSpace()?.id ? currentSpace().title : "My files"];
      const out = [el("button", { type: "button", className: "up", text: currentSpace()?.id ? currentSpace().title : "My files", onclick: () => go("files") })];
      const parts = folder.split("/");
      parts.forEach((part, i) => {
        out.push(el("span", { className: "sep", text: "/" }));
        out.push(i === parts.length - 1 ? el("span", { text: part })
          : el("button", { type: "button", className: "up", text: part, onclick: () => go("files", { view: "mine", folder: parts.slice(0, i + 1).join("/") }) }));
      });
      return out;
    };

    const notices = () => {
      const n = driveNotes();
      const out = [];
      const note = (tone, text, acts = [], dismiss = null) => {
        const c = el("c-notice", { tone, text });
        queueMicrotask(() => {
          const box = el("span", { className: "nacts" }, ...acts.map(([label, fn, variant]) => {
            const b = el("c-button", { label, variant: variant ?? "secondary", size: "tiny" });
            b.addEventListener("click", fn);
            return b;
          }));
          if (dismiss) box.append(el("button", { type: "button", className: "nx", ariaLabel: "Dismiss", onclick: dismiss }, icon("x", 16)));
          if (box.childNodes.length) c.append(box);
        });
        return c;
      };
      const where = { windows: "File Explorer", macos: "Finder", linux: "your file manager", android: "Files" }[n?.system] ?? "your file manager";
      if (n?.setup === "ready") out.push(note("ok", `Commonty is in ${where}`, n.system === "android" ? [] : [["Open folder", () => answer("openFolder")]], () => answer("dismissSetup")));
      if (n?.setup === "notEmpty") out.push(note("warn", "~/Commonty isn't empty. Move what's in it, then try again.", [["Try again", () => answer("tryAgain")]]));
      if (n?.setup === "needsFuse") out.push(note("warn", "Files in the file manager needs fuse3. Install it from your software centre.", [["Try again", () => answer("tryAgain")]]));
      if (n?.setup === "allowInSettings") out.push(note("wait", "Allow Commonty in System Settings to see it in Finder", [["Open System Settings", () => answer("openSettings")]]));
      if (n?.restoring) out.push(note("wait", `Putting kept files back: ${n.restoring.done} of ${n.restoring.total}`));
      for (const v of n?.viewOnly ?? []) {
        if (v.why === "refused") continue;
        if (sel === v.name && (v.space ?? "") === space) continue;
        out.push(note("warn", `You can only view ${v.spaceName}. Your copy of ${base(v.name)} is kept on this device.`,
          [["Show", () => pickSpace(v.space).then(() => go("files", { view: "mine", folder: parent(v.name), sel: v.name }))]]));
      }
      // a change refused at once: said once for the space, nothing kept
      const refused = [...new Map((n?.viewOnly ?? []).filter((v) => v.why === "refused").map((v) => [v.space, v])).values()];
      for (const v of refused) out.push(note("warn", `You can only view ${v.spaceName}.`, [], () => answer("dismissViewOnly")));
      for (const name of n?.notPhoto ?? []) out.push(note("warn", `${name} isn't a photo or video. Photos didn't take it.`, [], () => answer("dismissNotPhoto")));
      return out;
    };

    const drawMain = () => {
      const l = listing();
      const head = el("div", { className: "fhead" }, el("span", { text: "Name" }), el("span"), el("span", { className: "when", text: view === "trash" ? "Deleted" : "Changed" }), el("span", { text: "Size" }));
      const empty = !l.rows.length;
      // "No files yet" only once the list is read: until then it is not known
      const table = empty && l.crumbs && !folder && !things().length && seen.things.has(space)
        ? el("div", { className: "no-files", dataset: { monty: "files.table" } }, icon("folder"), el("b", { text: "No files yet" }))
        : el("div", { className: "card ftable", dataset: { monty: "files.table" } }, head, ...(empty ? [el("div", { className: "empty", text: l.none ?? "Nothing here" })] : l.rows));
      main.replaceChildren(el("div", { className: "fnotes" }, ...notices()),
        el("div", { className: "files-top" }, el("h1", {}, ...(l.crumbs ? crumbs() : [l.title]))),
        table);
    };

    // the sidebar: its places, Files settings, the errors and the meter
    const drawBar = () => {
      const d = drive();
      const errs = st().errors.length;
      const items = [
        { key: "mine", label: "My files", icon: "home" },
        { key: "recent", label: "Recent", icon: "clock" },
        { key: "shared", label: "Shared with me", icon: "team" },
        ...spaceList().filter((s) => s.id).map((s) => ({ key: `space:${s.id}`, label: s.title, dot: s.colour, group: "Spaces" })),
        { key: "kept", label: "Kept on this device", icon: "kept", end: d ? short(d.bytes ?? 0) : "", gap: true },
        { key: "trash", label: "Trash", icon: "trash" },
      ];
      const newB = el("c-button", { label: "New", icon: "plus", full: true });
      newB.addEventListener("click", () => {
        menu(newB, [{ label: "Folder", icon: "folder", onclick: () => {
          if (view !== "mine") { go("files", { view: "mine", folder }); return; }
          asking = { name: "\u0000new", mode: "new" };
          draw();
        } }]);
      });
      const foot = [];
      if (errs) {
        foot.push(el("div", { className: "side-errors", role: "status" },
          el("span", { text: `${errs} sync error${errs === 1 ? "" : "s"} ·` }),
          el("button", { type: "button", className: "link", text: "Show", onclick: () => go("files", { view: "errors" }) })));
      }
      foot.push(el("button", { type: "button", className: "side-link", onclick: () => go("settings", { tab: "device" }) }, icon("gear"), el("span", { text: "Files settings" })));
      const u = seen.usage;
      if (u?.limit) {
        const fill = el("span", { className: "used" });
        fill.style.width = `${Math.min(100, (u.used / u.limit) * 100)}%`;
        foot.push(el("div", { className: "side-meter" },
          el("div", { className: "bar", role: "meter", ariaLabel: "Storage used", ariaValueMin: "0", ariaValueMax: String(u.limit), ariaValueNow: String(u.used) }, fill),
          el("span", { text: `${size(u.used)} of ${size(u.limit)}` })));
      }
      const active = view === "mine" ? (space ? `space:${space}` : "mine") : view;
      bar.update({ items, active, top: newB, foot });
    };

    // the file or folder picked, or the folder shown
    const drawPane = () => {
      const name = sel ?? (view === "mine" && folder ? folder : null);
      page.classList.toggle("paned", Boolean(name));
      page.classList.toggle("picked", Boolean(sel));
      if (!name) { pane.replaceChildren(); return; }
      const t = thing(name);
      const folderish = !t;
      const s = st();
      const toggle = el("c-toggle", { label: "Keep on this device", checked: s.pinned(name, folderish) });
      toggle.addEventListener("change", (e) => keep(name, folderish, e.detail));
      const count = folderish ? things().filter((x) => x.name.startsWith(`${name}/`)) : null;
      const bytes = folderish ? count.reduce((n, x) => n + x.size, 0) : t.size;
      const tags = el("span", { className: "tags" }, ...pillsFor(t));
      const openB = folderish && name === folder ? null : el("c-button", { label: "Open", size: "tiny", variant: "secondary" });
      openB?.addEventListener("click", () => open(name, folderish));
      const close = el("button", { type: "button", className: "px", ariaLabel: "Close", onclick: () => { sel = null; goTo({ sel: null }); } }, icon("x", 16));
      const card = el("div", { className: "card" },
        el("div", { className: "dhead" }, icon(folderish ? "folder" : "file"),
          el("div", { className: "dname" }, el("h2", { text: base(name), title: base(name) }), tags.childNodes.length ? tags : null),
          openB, sel ? close : null),
        el("div", { className: "rows" },
          el("c-row", { icon: "kept", title: "Keep on this device", end: toggle }),
          folderish ? el("c-row", { icon: "file", title: "Files", end: el("span", { className: "fact-v", text: count.length.toLocaleString() }) }) : null,
          el("c-row", { icon: "box", title: "Size", end: el("span", { className: "fact-v", text: size(bytes) }) }),
          t ? el("c-row", { icon: "clock", title: "Changed", end: el("span", { className: "fact-v", text: when(t.time) }) }) : null));
      if (noRoom?.name === name) {
        card.append(el("c-notice", { tone: "warn", text: `Doesn't fit. ${base(name)} is ${size(noRoom.needed)}; ${size(noRoom.kept)} kept, ${size(noRoom.free)} free.` }));
      }
      const err = s.error(name);
      if (err) {
        const retry = el("c-button", { label: "Retry", size: "small", variant: "secondary" });
        retry.addEventListener("click", () => answer("retry", { name, space: space || null }));
        card.append(el("div", { className: "dnote" }, el("c-notice", { tone: "warn", text: `Sync error. ${err.why ?? ""}`.trim() }), retry));
      }
      if (s.waiting(name)) card.append(el("div", { className: "dnote" }, el("c-notice", { text: "Waiting to upload" })));
      const vo = s.viewOnly(name);
      if (vo) {
        const save = el("c-button", { label: "Save to my Files", size: "small" });
        save.addEventListener("click", async () => { await answer("saveMine", { space: vo.space, name }); toast("Saved to Files"); });
        card.append(el("div", { className: "dnote" }, el("c-notice", { tone: "warn", text: "You can only view this. Your copy is kept on this device." }), save));
      }
      const parts = [card];
      // a conflict: both versions, each renamed or deleted here
      const orig = t ? original(t.name) : null;
      const pair = t && own ? things().filter((x) => x.name === orig || original(x.name) === orig) : [];
      if (pair.length > 1) {
        const rows = pair.sort((a, b) => Number(a.conflict ?? false) - Number(b.conflict ?? false)).map((x) => {
          const r = el("c-row", { icon: x.conflict ? "copy" : "file", title: base(x.name), action2: "Rename", rename: true, action: "Delete", danger: true, confirm: "Delete this one?" });
          r.onrename = (to) => write({ do: "rename", name: x.name, to: join(parent(x.name), to), folder: false }, "Both kept");
          r.onaction = async () => { await write({ do: "delete", name: x.name, folder: false }, `${base(x.name)} in Trash`); sel = x.name === sel ? orig : sel; goTo({ sel: orig }); };
          return r;
        });
        parts.push(el("section", { className: "sect" }, el("h2", { text: "Conflict" }), el("div", { className: "card rows" }, ...rows)));
      }
      pane.replaceChildren(...parts);
    };

    function draw() {
      if (!page.isConnected && here() !== "files") return;
      drawBar();
      drawMain();
      drawPane();
    }

    bar.addEventListener("change", (e) => {
      const key = e.detail;
      if (key.startsWith("space:")) { pickSpace(key.slice(6)).then(() => go("files")); return; }
      if (key === "mine" && space) { pickSpace(null).then(() => go("files")); return; }
      go("files", { view: key });
    });
    const stop = onDriveNotes(() => { if (page.isConnected) draw(); else stop(); });
    this.redraw = draw;
    this.backNow = () => {
      if (sel) { goTo({ sel: null }); return true; }
      if (view !== "mine") { go("files"); return true; }
      return false;
    };
    draw();
    readAll();
    return page;
  },
  back() { return this.backNow?.() ?? false; },
};

// one file: decrypted in the app and shown, as text when it is
export const file = {
  frame: "app",
  service: "Files",
  sub: true,
  render(p) {
    const name = p.name ?? "";
    const cut = name.lastIndexOf("/");
    const folder = cut > 0 ? name.slice(0, cut) : "";
    const up = () => go("files", { folder });
    const main = el("main");
    invoke("open_thing", { name, namespace: p.namespace ?? null }).then((v) => {
      main.replaceChildren(v.text !== null ? el("div", { className: "page", text: v.text })
        : el("div", { className: "opaque" }, icon("file"), el("span", { text: `${size(v.size)}, not text` })));
    }).catch((e) => { fail(e); up(); });
    this.up = up;
    return el("div", { className: "viewer" },
      el("div", { className: "viewer-bar" },
        el("button", { type: "button", className: "back-link", onclick: up }, icon("back"), el("span", { text: folder ? folder.slice(folder.lastIndexOf("/") + 1) : "Files" })),
        el("span", { className: "vname", text: name.slice(cut + 1), title: name.slice(cut + 1) }),
        el("span", { className: "fill" })),
      main);
  },
  back() { this.up?.(); return true; },
};

// on a phone the strip and the list, or the file picked over them (the
// app's own query is not there yet while this module loads)
matchMedia("(max-width: 720px)").addEventListener("change", () => { if (here() === "files") files.redraw?.(); });
