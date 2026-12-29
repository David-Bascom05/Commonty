// Files: what the account keeps, by name; a name's slashes are its folders.
// A sidebar of places, the list or the grid, and beside it the details of
// what is picked. Everything is done where it is: a name is typed in its
// row, an upload fills its row, a name already there is answered in it.
// Drawn at once from what was read last, read again behind
"use strict";

import { el, icon } from "../../kit/dom.js";
import { afterFrame, rows as longList } from "../../kit/rows.js";
import { copyDetails, failure, keep } from "../../kit/failure.js";
import { invoke, go, fail, size, when, moment, status, settingsWrite, toast } from "../../app.js";
import { lineOf, together } from "../../shared/file/found.js";
import { inOrder, kindOf, iconOf, isDrawn } from "../../shared/file/kinds.js";
import { catalog, mineOn, screenOn } from "../../apps.js";
import { spaceList, currentSpace, pickSpace } from "../../space.js";
import * as here from "../../here.js";
import * as store from "./store.js";
import { smallPictures } from "./small.js";
import { base, parent, join, within } from "./store.js";

export { file } from "./view.js";
export { filesSettings } from "./settings.js";

// audio and video Dictation can transcribe (docs/design/dictation.md, Recordings in Files)
const MEDIA = /\.(mp3|m4a|aac|wav|flac|ogg|opus|wma|amr|3gp|mp4|m4v|mov|mkv|webm|avi)$/i;
const transcribes = (t) => !t.folder && MEDIA.test(t.name) && status.apps?.includes("dictation") && mineOn("dictation");
// the transcript is written beside the recording, as `<name>.transcript.vtt`
async function transcribe(t) {
  toast("Transcribing…");
  try { const r = await invoke("dictation", { action: { do: "transcribe", path: t.name } }); toast(`Transcript saved as ${base(r.name)}`); } catch (e) { fail(e); }
}

// what this screen is made of beside what every screen has, asked for as it opens
const parts = () => Promise.all([import("../../kit/menu.js"), import("../../kit/sidebar.js")]);

// how the person last had it, for this opening of the app
let copied = []; // for Ctrl+V, in any folder
addEventListener("commonty-locked", () => { copied = []; });
const look = { grid: false, by: "name", down: false, details: false, set: false };
const appName = (app) => catalog.find((a) => a.key === app)?.name ?? "Commonty";
// what is read for a name: an app's own folder by the app's
const called = (name, view) => (view === "apps" && catalog.find((a) => a.key === name)?.name) || base(name);
const left = (s) => (s < 60 ? `${Math.max(1, Math.round(s))} s` : s < 3600 ? `${Math.round(s / 60)} min` : `${Math.round(s / 3600)} h`);
// why the uploads wait for room
const noRoom = (f) => {
  const disk = f.of === "disk";
  if (!f.need) return disk ? "Paused: this computer is full" : "Paused: your storage is full";
  return `Paused: ${base(f.name)} is ${size(f.need)}, ${disk ? "this computer" : "your storage"} has ${size(f.free)} left`;
};
const order = inOrder();
// the entries directly in `folder` ("" for the top)
function inside(things, folders, folder) {
  const pre = folder ? `${folder}/` : "";
  const found = new Map();
  const files = [];
  // `of`: the shared items a space's folder has its files from
  const add = (path, time, bytes, count, app, of) => {
    const f = found.get(path) ?? { name: path, folder: true, time: 0, size: 0, count: 0, app, of: new Set() };
    if (of) f.of.add(of);
    f.time = Math.max(f.time, time); f.size += bytes; f.count += count;
    found.set(path, f);
  };
  for (const t of things) {
    if (!t.name.startsWith(pre)) continue;
    const cut = t.name.indexOf("/", pre.length);
    if (cut < 0) files.push({ ...t });
    else add(t.name.slice(0, cut), t.time, t.size, 1, t.app, t.namespace);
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
function inTurn() {
  const by = { name: (a, b) => order.compare(base(a.name), base(b.name)), time: (a, b) => a.time - b.time, size: (a, b) => a.size - b.size }[look.by];
  // folders first, whichever way it is sorted
  return (a, b) => Number(b.folder ?? false) - Number(a.folder ?? false) || (look.down ? -by(a, b) : by(a, b)) || order.compare(a.name, b.name);
}
const sorted = (list) => list.sort(inTurn());
// a long list put in its order before it is asked for, a few milliseconds of
// the page at a time: `done` gets it, unless `on` says no by then
function sortAhead(all, on, done) {
  const compare = inTurn();
  let runs = [], at = 0;
  const turn = () => {
    if (!on()) return;
    for (const until = performance.now() + 5; performance.now() < until;) {
      if (at < all.length) { runs.push(all.slice(at, at += 500).sort(compare)); continue; }
      if (runs.length < 2) { done(runs[0] ?? []); return; }
      // the two shortest into one
      const [a, b] = runs.splice(0, 2), both = [];
      for (let i = 0, j = 0; i < a.length || j < b.length;) both.push(j >= b.length || (i < a.length && compare(a[i], b[j]) <= 0) ? a[i++] : b[j++]);
      runs.push(both);
    }
    setTimeout(turn, 0);
  };
  turn();
}

// the largest file Files opens from a space (VIEW_LIMIT)
const OPENS = 16 * 1024 * 1024;

export const files = {
  frame: "app",
  service: "Files",
  // a computer's: the folder it shows, and those whose new files are added
  get settings() { return status.canScan ? "" : "filesSettings"; },
  placeholder: "Search files",
  monty: "files.search",
  sub: (p) => Boolean(p.folder) || Boolean(p.view && p.view !== "mine"),
  // Enter: the list is there already, and its first opens
  onSearch(q) { if (!this.first?.(q)) go("files", q ? { view: "search", query: q } : {}); },
  render(p) {
    let view = p.view ?? "mine";
    const folder = p.folder ?? "";
    const key = store.spaceKey();
    // a shared space's files and the apps' own are looked at, not changed
    const mine = !key && view !== "apps";
    // made, renamed and moved only where the device stores it
    // in a space names change, and a file moves within the shared folder it is
    // in: what is at the top of a space is shared by itself
    const names = () => Boolean(key && adds && store.list()?.renames);
    const arranges = () => (mine ? Boolean(store.list()?.arranges) : names());
    const top1 = (f) => f.split("/")[0];
    const stay = (l, to) => mine || (to !== "" && l.every((t) => t.name.includes("/") && top1(t.name) === top1(to)));
    // into another shared folder, or out of one: a copy there, and the original to Trash
    const crosses = (l) => names() && deletes() && l.every((t) => (t.folder ? t.of.size : t.namespace));
    const goesTo = (l, to) => stay(l, to) || (crosses(l) && l.every((t) => (to ? top1(t.name) !== top1(to) : t.name.includes("/"))));
    const moves = (l) => arranges() && l.every((t) => !t.app && !t.up && !t.fresh) && (stay(l, l[0].name) || crosses(l));
    // files are added to what is open: one's own, or a space one may add to
    const adds = !key || currentSpace()?.adds === true;
    // two in Trash may have one name
    // a photo may be called as one of the person's own files is; two shared items may hold one name
    const idOf = (t) => (t.id ? t.id : view === "trash" ? t.version : t.twin ? `${t.name}//` : t.namespace ? `${t.namespace}/${t.name}` : t.name);
    const picked = new Set(p.sel ? [p.sel] : []);
    let from = p.sel ?? null; // where a shift-click reaches from
    let history = null; // { of, list }: the versions of the one picked
    let holders = null; // { of, list, all }: who has the one picked, in a shared space
    let naming = null; // { name, fresh: "folder" or "sheet" }: a name typed in its row
    let moving = null; // { list, at }: picking where to
    let drawnAs = "", drawnFor = "", drawn = 0; // how the body was last drawn whole, and with how many
    let busy = false; // the pointer holds something: nothing is drawn under it
    let shown = [];
    // what the files say inside, of the person's own (docs/design/search.md)
    let inFiles = null, waits = false, asks = 0, again = 0;
    const lookInside = (soon) => {
      clearTimeout(again);
      const mine = ++asks;
      waits = view === "search" && !key;
      if (!waits) { inFiles = null; return; }
      // until the answer is there, of the last one only what holds for this too
      const said = (p.query ?? "").toLowerCase().split(/\s+/).filter(Boolean);
      if (inFiles) inFiles = { ...inFiles, hits: said.length ? inFiles.hits.filter((h) => said.every((w) => `${h.name} ${h.line}`.toLowerCase().includes(w))) : [] };
      again = setTimeout(async () => {
        let next = null;
        try { next = await store.inside(p.query ?? ""); } catch (e) { if (mine === asks) fail(e); }
        if (mine !== asks) return;
        // another search took its place on the device: asked again
        if (next?.old) { lookInside(120); return; }
        waits = false;
        const same = JSON.stringify(next) === JSON.stringify(inFiles);
        inFiles = next;
        if (!same || !shown.length) draw();
        // files are still being read behind the window
        if (next?.left) again = setTimeout(() => lookInside(0), 3000);
      }, soon);
    };

    const bar = el("c-sidebar", { label: "Files", phone: "strip" });
    const top = el("div", { className: "fs-top" });
    const body = el("div", { className: "fs-body", tabIndex: -1 });
    const foot = el("div", { className: "fs-foot", role: "status", hidden: true });
    const coming = el("div", { className: "fs-sending", hidden: true });
    const main = el("div", { className: "fs-main" }, top, body, coming, foot);
    const pane = el("aside", { className: "fs-pane", ariaLabel: "Details", hidden: true });
    const page = el("div", { className: `fs${view === "trash" ? " trash" : ""}` }, bar, main, pane);
    const list = el("div", { className: "fs-list", role: "listbox", ariaLabel: "Files", ariaMultiSelectable: "true", dataset: { monty: "files.table" } });

    const appsOn = () => Boolean(status?.settings?.filesApps);
    const readNamed = () => { if (appsOn() && !key && (view === "apps" || view === "search")) store.readNamed((app) => screenOn(appName(app))); };
    const showApps = (on) => settingsWrite(() => invoke("set_setting", { name: "filesApps", value: on })).then((s) => {
      status.settings = s;
      if (!on && view === "apps") go("files"); else { drawBar(); store.read(); readNamed(); }
    }, (x) => { fail(x); drawPane(); });
    // all of the space's files in their order, for a search: at each letter it
    // has only to pick from them
    let ahead = null; // { of, how, done }
    const howSorted = () => `${look.by} ${look.down}`;
    const getReady = () => {
      const of = store.list()?.things, how = howSorted();
      if (!of || of.length < 1000 || (ahead?.of === of && ahead.how === how)) return;
      const mine = ahead = { of, how, done: null };
      // a list that changes again and again is sorted once it is still
      setTimeout(() => sortAhead(of, () => ahead === mine && page.isConnected && howSorted() === how, (done) => { mine.done = done; }), 300);
    };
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
        // by name as they are sorted, then those that say it inside, the newest first
        const q = p.query ?? "", low = q.toLowerCase(), has = (t) => (t.label ?? t.name).toLowerCase().includes(low);
        const named = ahead?.done && ahead.of === l.things && ahead.how === howSorted() && !(appsOn() && !key) ? ahead.done.filter(has) : sorted([...l.things, ...(appsOn() && !key ? store.apps() : [])].filter(has));
        return together(inFiles ? [...named, ...l.things.filter((t) => !has(t))] : named, inFiles, q);
      }
      const all = view === "apps" ? inside(store.apps(), [], folder) : inside(l.things, l.folders, folder);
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
      if (naming?.fresh) all.push({ name: naming.name, folder: naming.fresh === "folder", time: 0, size: 0, count: 0 });
      return sorted(all);
    };

    const open = (t) => {
      if (view === "trash" || t.fresh) return;
      // a photo is looked at in Photos' viewer, and changed in Photos alone
      if (t.app === "photos" && t.id) { go("photo", { id: t.id, media: t.media, readOnly: true, from: { view, folder, query: p.query }, among: shown.filter((x) => x.app === "photos" && x.id) }); return; }
      // a film or a song opens where it plays
      if (t.app === "movies" && t.id) { go("movies", { title: t.title }); return; }
      if (t.app === "music" && t.id) { go("music", { view: t.album ? { kind: "album", id: t.album } : { kind: "songs" } }); return; }
      if (t.folder) go("files", { ...(view === "apps" ? { view } : {}), folder: t.name });
      else if (t.app) { if (view !== "apps") go("files", { view: "apps", folder: parent(t.name), sel: t.name }); }
      else go("file", { name: t.name, namespace: t.namespace, found: t.found, from: { view, folder, query: p.query }, among: shown.filter((x) => !x.folder && !x.app).map(({ name, namespace, size, found }) => ({ name, namespace, size, found })) });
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
    // in a space it goes to that space's Trash, where whoever may write there finds it
    const deletes = () => mine || Boolean(key && adds && store.list()?.bins);
    const remove = () => { const l = pickedThings().filter((t) => !t.app && !(key && (t.up || t.fresh))); if (deletes() && l.length && view !== "trash") leaving(l, store.remove); };
    const putBack = () => { const l = pickedThings(); if (l.length && adds) leaving(l, store.putBack); };
    const rename = (t) => { naming = { name: t.name, id: idOf(t) }; draw(); };
    const move = () => { const l = pickedThings(); if (l.length && moves(l)) { moving = { list: l, at: parent(l[0].name) }; drawPane(); } };
    const moveTo = (l, to) => {
      const going = l.filter((t) => !t.app && parent(t.name) !== to && !(t.folder && within(to, t.name)));
      moving = null; picked.clear();
      if (going.length && stay(going, to)) store.move(going, to);
      else { draw(); if (going.length && goesTo(going, to)) share(going, currentSpace(), true, to); }
    };
    // named in its row; a sheet is opened then
    const makes = (fresh, called, end = "") => () => {
      const l = store.list();
      if (!l) return;
      const there = new Set(inside(l.things, l.folders, folder).map((t) => t.name));
      let name = join(folder, called + end);
      for (let n = 2; there.has(name); n++) name = join(folder, `${called} (${n})${end}`);
      naming = { name, id: name, fresh };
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
    const asPdf = (l) => import("../../shared/pdf/pictures.js").then((m) => m.pdfOfPictures({ names: l.map((t) => t.name),
      call: (action) => invoke("pdf", { action }), onDone: (name) => go("file", { name }) })).catch(fail);
    const number = (l) => import("../../shared/pdf/running.js").then((m) => m.numberPdfs({ names: l.map((t) => t.name), call: (action) => invoke("pdf", { action }), onDone: (says) => toast(says) })).catch(fail);
    const several = (l) => import("../../shared/pdf/several.js").then((m) => m.changePdfs({ names: l.map((t) => t.name), call: (action) => invoke("pdf", { action }), onDone: (says) => toast(says) })).catch(fail);
    // others read it from then on: asked first, with who they are
    const share = async (l, s, moves, into) => {
      const place = into ? base(into) : s.title;
      const { confirmPopup } = await import("../../kit/popup.js");
      const p = confirmPopup({ title: `${moves ? "Move" : "Share"} ${l.length === 1 ? base(l[0].name) : l.length} ${moves ? "to" : "with"} ${place}?`, text: "…", yes: moves ? "Move" : "Share", danger: false, onyes: () => (moves ? leaving(l, () => store.across(l, s.id, into)) : store.share(l, s.id)) });
      const say = p.el.querySelector(".c-popup-text"), yes = p.el.querySelector(".c-btn.primary");
      yes.disabled = true;
      (moves ? store.acrossReaders : store.readers)(l, s.id, into).then(({ to, unknown }) => {
        const by = new Map();
        const lines = (t) => { const only = t.readers.filter((n) => !t.change.includes(n)); return [t.change.length ? `Can open and change: ${t.change.join(", ")}` : "", only.length ? `Can only open: ${only.join(", ")}` : ""].filter(Boolean); };
        for (const t of to) { const who = lines(t).join("\n"); by.set(who, [...(by.get(who) ?? []), t]); }
        say.replaceChildren(...[...by.values()].flatMap((some) => [el("b", { className: "fs-who", text: some.map((t) => t.name).join(", ") }), ...lines(some[0]).map((text) => el("span", { className: "fs-who", text }))]),
          ...(unknown ? [el("span", { className: "fs-who", text: `Whoever can open files in ${place} can open it. Who that is, is not known without a connection.` })] : []),
          el("span", { className: "fs-who", text: moves ? "The original goes to Trash, once it is there." : "It can be deleted there again. Who opened it may keep a copy." }));
        yes.disabled = false; yes.focus();
      }, (e) => { p.close(); fail(e); });
    };
    // a change to a space's file that somebody else deleted or renamed before it
    // could go there. It waits, seen wherever one is in Files, until it is told where to go
    const spaceOf = (w) => spaceList().find((s) => s.id === w.space)?.title ?? "a shared space";
    const lost = (w) => (w.now ? `${base(w.name)} in ${spaceOf(w)} is now called ${base(w.now)}` : `${base(w.name)} was deleted in ${spaceOf(w)}`);
    // it goes on by itself once there is room
    const noSpace = (f) => `${spaceOf(f)} is full. ${base(f.name)}${f.count > 1 ? ` and ${f.count - 1} more wait` : " waits"} here.`;
    const choose = async (w) => {
      const { popup, confirmPopup } = await import("../../kit/popup.js");
      const place = (to) => store.upload({ do: "place", id: w.id, to });
      const way = (label, to, first) => el("c-button", { label, variant: first ? "primary" : "secondary", size: "small", full: true, onclick: () => { p.close(); place(to); } });
      const p = popup({ title: lost(w), className: "small", body: el("div", {}, el("p", { className: "c-popup-text", text: "Your change was not saved there. It is kept on this device until you choose." }),
        el("div", { className: "fs-ways" }, w.now ? way(`Save to ${base(w.now)}`, "now", true) : null, way(`Save in ${spaceOf(w)} as ${base(w.name)}`, "again", !w.now), way("Save in My files", "mine"),
          el("c-button", { label: "Throw away", variant: "secondary", size: "small", full: true, onclick: () => { p.close(); confirmPopup({ title: "Throw your change away?", text: `What you changed in ${base(w.name)} is gone for good.`, yes: "Throw away", safe: true, onyes: () => place("none") }); } }))) });
    };
    // the person's own files, by the names the device knows them by; a space's
    // by its item too, and a folder there by its name (shared/opened.rs, Pin)
    const keeps = (l) => l.map((t) => ({ app: "files", id: `${key ? `//${key}/${t.folder ? "" : t.namespace}/` : ""}${t.name}${t.folder ? "/" : ""}`, title: base(t.name) }));
    // kept itself, or in a folder that is
    const keptBy = (t) => {
      if (view === "apps" || view === "trash" || t.app) return null;
      const [{ id }] = keeps([t]), at = key ? `//${key}//${t.name}` : id;
      return here.kept()?.things.find((k) => k.app === "files" && (k.id === id || (k.id.endsWith("/") && at.startsWith(k.id)))) ?? null;
    };
    // what is not sent yet is here anyway, and what a space does not open is no use here
    const stays = (l) => l.every((t) => t.folder || (t.namespace && !t.unsent && t.size <= OPENS));
    const keepItem = (l) => (l.some((t) => { const k = keptBy(t); return t.fresh || t.twin || (k && k.id !== keeps([t])[0].id); }) ? null : here.item(keeps(l)));
    const doing = (l) => [
      l.length === 1 ? { label: "Open", icon: l[0].folder ? "folder" : iconOf(l[0].name), onpick: () => open(l[0]) } : null,
      mine && l.length === 1 && !l[0].app && transcribes(l[0]) ? { label: "Transcribe", icon: "mic", onpick: () => transcribe(l[0]) } : null,
      ...(mine && !l.some((t) => t.app) ? ["-", keepItem(l),
        ...(arranges() ? [l.length === 1 ? { label: "Rename", icon: "label", onpick: () => rename(l[0]) } : null,
          { label: "Move", icon: "folder", onpick: move }] : []),
        { label: "Download", icon: "download", onpick: () => store.download(l) },
        l.every((t) => !t.folder && /\.(jpe?g|png)$/i.test(t.name)) ? { label: "Make a PDF", icon: "file", onpick: () => asPdf(l) } : null,
        l.length > 1 && l.every((t) => !t.folder && /\.pdf$/i.test(t.name)) ? { label: "Number the pages", icon: "file", onpick: () => number(l) } : null,
        l.length > 1 && l.every((t) => !t.folder && /\.pdf$/i.test(t.name)) ? { label: "Change several PDFs", icon: "file", onpick: () => several(l) } : null,
        { label: l.every(store.starred) ? "Unstar" : "Star", icon: "star", onpick: () => { store.star(l, !l.every(store.starred)); } },
        ...spaceList().filter((s) => s.id && s.adds).map((s) => ({ label: `Share with ${s.title}`, icon: "team", onpick: () => share(l, s) })),
        { label: "Make a copy", icon: "copy", onpick: () => copyTo(l, view === "mine" ? folder : null) },
        "-",
        { label: "Delete", icon: "trash", danger: true, onpick: remove }] : []),
      ...(key && stays(l) && !l.some((t) => t.up || t.fresh) ? ["-", keepItem(l)] : []),
      ...(names() && l.every((t) => !t.up && !t.fresh) ? ["-", l.length === 1 ? { label: "Rename", icon: "label", onpick: () => rename(l[0]) } : null,
        moves(l) ? { label: "Move", icon: "folder", onpick: move } : null,
        ...(l.every((t) => t.folder ? t.of.size : t.namespace) ? spaceList().filter((s) => s.id && s.id !== key && s.adds).map((s) => ({ label: `Move to ${s.title}`, icon: "team", onpick: () => share(l, s, true) })) : [])] : []),
      ...(key && l.every((t) => !t.up && !t.fresh) ? [...(l.length === 1 ? [names() ? "-" : null, { label: "Who has it", icon: "team", onpick: () => { look.details = true; look.set = false; drawTop(); drawPane(); } }] : []),
        ...(deletes() ? ["-", { label: "Delete", icon: "trash", danger: true, onpick: remove }] : [])] : []),
    ].filter(Boolean);
    const contextMenu = (e, t) => {
      e.preventDefault();
      if (!picked.has(idOf(t))) pick(t, {});
      const items = view === "trash" ? !adds ? [] : [{ label: "Put back", icon: "recovery", onpick: putBack }] : doing(pickedThings());
      if (items.length) parts().then(([m]) => { if (page.isConnected) m.menu(rowOf(idOf(t)) ?? body, items[0] === "-" ? items.slice(1) : items, { label: base(t.name), at: { x: e.clientX, y: e.clientY } }); }).catch(fail);
    };

    const pictures = smallPictures(body);
    const face = (t, big) => {
      const i = icon(t.folder ? "folder" : iconOf(t.name), big ? 40 : 20);
      i.classList.add(t.folder ? "dir" : `k-${kindOf(t.name)}`);
      const src = !t.folder && (t.app === "photos" || isDrawn(t.name)) ? store.tileOf(t) : null;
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
      const end = (save, opens = false) => {
        if (over) return;
        over = true;
        const fresh = naming?.fresh;
        let to = field.value.trim().replaceAll("/", "-");
        if (fresh === "sheet" && to && !/\.xlsx$/i.test(to)) to += ".xlsx";
        naming = null;
        const name = join(parent(t.name), to);
        if (save && to && (fresh || to !== was)) {
          from = name;
          if (fresh === "folder") store.newFolder(name);
          else if (fresh) store.newSheet(name).then((n) => { if (opens && body.isConnected) go("file", { name: n }); }, () => {}); // (store.js says why)
          else from = idOf({ ...t, twin: false, name: store.rename(t, name) });
          picked.clear(); picked.add(from); mark();
        } else draw();
        focusRow(from);
      };
      field.addEventListener("keydown", (e) => { e.stopPropagation(); if (e.key === "Enter") end(true, true); if (e.key === "Escape") end(false); });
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
      if (u.state === "failed") return el("span", { className: "fs-ask" }, el("span", { className: "bad", text: u.why, title: u.why }), copyDetails(keep(failure(u.why))), small("Retry", ask({ do: "retry" })), small("Skip", ask({ do: "stop" })));
      return progress(base(u.name), u.size ? (u.sent / u.size) * 100 : 0);
    };
    const progress = (label, pct) => {
      const fill = el("span", { className: "fill" });
      fill.style.width = `${pct}%`;
      return el("span", { className: "fs-bar", role: "progressbar", ariaLabel: label, ariaValueNow: String(Math.floor(pct)) }, fill);
    };
    const attrs = (t, cls) => {
      const on = picked.has(idOf(t));
      return { className: `${cls}${on ? " on" : ""}${t.fresh ? " fresh" : ""}`, tabIndex: 0, role: "option", ariaSelected: String(on), dataset: { id: idOf(t), ...(t.folder && (mine || names()) && view !== "trash" ? { into: t.name } : {}) },
        onclick: (e) => { if (!touch(e)) pick(t, e); else if (picked.size) pick(t, { ctrlKey: true }); else open(t); },
        ondblclick: () => open(t), oncontextmenu: (e) => contextMenu(e, t), onpointerdown: (e) => drag(e, t) };
    };
    // plain, not the kit's: one in every row, of ten thousand
    const more = (t) => el("button", { type: "button", className: "fs-more", ariaLabel: `More for ${base(t.name)}`, ariaHasPopup: "menu", // one a row
      onclick: (e) => { e.stopPropagation(); const r = e.currentTarget.getBoundingClientRect(); contextMenu({ preventDefault() {}, clientX: r.left, clientY: r.bottom }, t); } }, icon("more", 18));
    const nameOf = (t) => (naming?.id === idOf(t) ? nameField(t) : null);
    const starOf = (t) => (mine && view !== "trash" && !t.app && store.starred(t) ? (() => { const i = icon("starred", 14); i.classList.add("star"); return i; })() : null);
    const markOf = (t) => { const k = keptBy(t); return k ? here.mark(k) : null; };
    const row = (t) => {
      const where = ["recent", "starred", "search", "trash"].includes(view) && parent(t.name) ? el("span", { className: "where", text: parent(t.name), title: parent(t.name) }) : null;
      const end = view === "trash" ? !adds ? el("span") : small("Put back", () => { picked.clear(); store.putBack([t]); }) : (t.app && !t.folder) || t.fresh ? el("span") : more(t);
      return el("div", attrs(t, t.found ? "fs-row said" : "fs-row"),
        el("span", { className: "face" }, face(t, false)),
        nameOf(t) ?? el("span", { className: "nm" }, el("span", { className: "t", text: called(t.name, view), title: called(t.name, view) }), starOf(t), where, t.app && view === "search" ? el("span", { className: "of", text: appName(t.app) }) : null, markOf(t)),
        t.found ? lineOf(t.found) : null,
        t.up ? said(t.up) : el("span", { className: "when", text: t.unsent ? "Not sent yet" : t.time ? when(t.time) : "" }),
        el("span", { className: "sz", text: t.folder && !t.count ? "" : size(t.size) }), end);
    };
    const card = (t) => el("div", attrs(t, `fs-card${t.folder ? " dir" : ""}`),
      t.folder ? null : face(t, true),
      el("span", { className: "cap" }, t.folder ? face(t, false) : null,
        nameOf(t) ?? el("span", { className: "t", text: called(t.name, view), title: called(t.name, view) }), starOf(t), markOf(t), view === "trash" || t.fresh || (t.app && !t.folder) ? null : more(t)),
      t.found ? lineOf(t.found) : null,
      t.up ? said(t.up) : t.unsent ? el("span", { className: "when", text: "Not sent yet" }) : null);

    // a row is made once and kept while what it says is the same: a list read
    // again, or an upload's next step, makes only what is new
    const made = new Map(); // by id: { says, e }
    let now = new Map(); // by id: what is there
    const saysOf = (t) => JSON.stringify([look.grid, t.name, t.size, t.time, t.folder, t.fresh, t.unsent, t.up && [t.up.id, t.up.state, t.up.why], mine && store.starred(t), (t.app === "photos" || isDrawn(t.name)) && store.tileOf(t), naming?.id === idOf(t), ...[keptBy(t)].map((k) => k && here.whole(k)), t.found]);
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
    // the names first to last, what is newest or largest first; pressed again, the other way
    const sortBy = (k) => { look.down = look.by === k ? !look.down : k !== "name"; look.by = k; draw(); };
    // where the columns' names are not there to press: in the grid, on a phone
    const sortMenu = (e) => { const b = e.currentTarget; parts().then(([m]) => m.menu(b.isConnected ? b : top, Object.entries(COLUMNS).map(([k, label]) => ({ label, checked: look.by === k, hint: look.by !== k ? "" : { name: ["A to Z", "Z to A"], time: ["Oldest first", "Newest first"], size: ["Smallest first", "Largest first"] }[k][Number(look.down)], onpick: () => sortBy(k) })), { label: "Sort by" })).catch(fail); };
    const drawTop = () => {
      const l = pickedThings();
      const home = view === "apps" ? "Apps' folders" : key ? currentSpace().title : "My files";
      const title = { recent: "Recent", starred: "Starred", trash: "Trash", search: `“${p.query ?? ""}”` }[view];
      const parts = folder ? folder.split("/") : [], read = (x, i) => (i ? x : called(x, view));
      const to = (f) => go("files", { ...(view === "apps" ? { view } : {}), folder: f });
      const up = (text, f) => el("button", { type: "button", className: "up", title: text, dataset: mine || (names() && (f || deletes())) ? { into: f } : {}, onclick: () => to(f) }, el("span", { className: "t", text })); // a part of the heading, and a place to drop on
      const path = title ? [el("h1", { text: title })] : [parts.length ? up(home, "") : el("h1", { text: home }),
        ...parts.flatMap((x, i) => [el("span", { className: "sep", text: "/" }), i === parts.length - 1 ? el("h1", { text: read(x, i), title: read(x, i) }) : up(read(x, i), parts.slice(0, i + 1).join("/"))])];
      const acts = l.length ? [
        el("span", { className: "many", text: `${l.length} selected` }),
        ...(view === "trash" ? (adds ? [act("Put back", "recovery", putBack)] : []) : mine && !l.some((t) => t.app) ? [act("Download", "download", () => store.download(l)), ...(arranges() ? [act("Move", "folder", move)] : []), act("Delete", "trash", remove)] : key && !l.some((t) => t.up || t.fresh) ? [...(moves(l) ? [act("Move", "folder", move)] : []), ...(deletes() ? [act("Delete", "trash", remove)] : [])] : []),
        act("Clear", "x", () => { picked.clear(); mark(); }),
      ] : [];
      top.replaceChildren(el("nav", { className: "path", ariaLabel: "Folder" }, ...path), el("span", { className: "grow" }), ...acts,
        el("span", { className: `looks${look.grid ? " grid" : ""}` },
          view === "recent" || view === "trash" ? null : el("c-iconbutton", { className: "fs-act fs-sort", icon: "sort", label: "Sort", popup: "menu", onclick: sortMenu }),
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
      // what the files say inside is still being looked for
      if (!shown.length && view === "search" && waits) { body.replaceChildren(); return; }
      if (!shown.length) {
        const none = { trash: "Trash is empty", search: "Nothing found", starred: "Nothing starred" }[view] ?? (folder ? "Empty folder" : "No files yet");
        // what an app keeps, a photo of Photos, is found once the apps' folders are shown
        const more = view === "search" && !key && !appsOn() ? el("c-button", { label: "Show apps' folders", variant: "secondary", onclick: () => showApps(true) }) : null;
        body.replaceChildren(el("c-empty", { className: "fs-none", icon: view === "trash" ? "trash" : "folder", title: none, ...(more ? { action: more } : {}), dataset: { monty: "files.table" } }));
        return;
      }
      const make = kept(look.grid ? card : row);
      // the same rows in the same order: each that says something else is
      // made again where it is
      const ids = [...now.keys()], before = [...was.keys()], how = JSON.stringify([look.grid, look.by, look.down]);
      // a letter in the search changes thousands of rows: the list draws those in turns
      const typed = drawnFor !== (drawnFor = `${view} ${p.query ?? ""}`) && ids.filter((n) => !was.has(n)).length + before.filter((n) => !now.has(n)).length > 200;
      const there = how === drawnAs && body.querySelector("[data-id]");
      const same = there && before.length === ids.length && ids.every((n, i) => n === before[i]);
      // in a list, new ones go in between and the others stay where they are
      if (same || (there && !typed && !look.grid && ids.length < 2 * drawn + 50 && !filling() && weave(before, ids, was, make))) {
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
        const at = body.scrollTop, focus = document.activeElement?.dataset?.id;
        const [dirs, plain] = [shown.filter((t) => t.folder), shown.filter((t) => !t.folder)];
        body.replaceChildren(...[dirs, plain].filter((x) => x.length).map((x) => el("div", { className: "fs-grid", role: "listbox", ariaLabel: "Files", ariaMultiSelectable: "true", dataset: { monty: "files.table" } }, ...x.map(make))));
        body.scrollTop = at;
        if (focus !== undefined) rowOf(focus)?.focus({ preventScroll: true });
        return;
      }
      // Recent and Trash are by time, the newest first
      const fixed = view === "recent" || view === "trash";
      const head = el("div", { className: "fs-head" }, ...Object.entries(COLUMNS).map(([k, label]) =>
        // over the rows, in their columns: c-table's head goes with c-table's rows, which are not renamed or carried
        el("button", { type: "button", className: `by-${k}${look.by === k && !fixed ? " by" : ""}`, disabled: fixed, // a column's name
          onclick: () => sortBy(k) },
          el("span", { text: view === "trash" && k === "time" ? "Deleted" : label }), look.by === k && !fixed ? el("span", { className: look.down ? "dir down" : "dir" }, icon("down", 12)) : null)));
      if (list.parentElement === body && body.firstElementChild !== list) body.firstElementChild.replaceWith(head);
      else body.replaceChildren(head, list);
      longList(list, shown, make);
    };
    // the last delete or move, and its Undo
    const drawFoot = () => {
      const u = mine || names() ? store.undoable() : null, unread = view === "search" && !u ? inFiles?.left ?? 0 : 0;
      foot.hidden = !u && !unread;
      if (unread) { foot.replaceChildren(icon("search", 16), el("span", { className: "t", text: `${unread} ${unread === 1 ? "file" : "files"} not read yet` })); return; }
      foot.replaceChildren(...(u ? [icon(u.did === "moved" ? "folder" : "trash", 16), el("span", { className: "t", text: `${u.count === 1 ? u.name : u.count} ${u.did}` }), small("Undo", store.undo)] : []));
    };
    // all that is on its way, in and out, wherever it goes: its lines stay
    // while they say the same, so a button pressed is there to be let go of
    let comingAs = "";
    const notSaved = (d) => {
      const why = d.failed.map((f) => `${f.name}: ${f.why}`).join("\n");
      return el("div", { className: "fs-line" }, icon("download", 16), el("b", { text: `${d.missing} not saved` }), el("span", { className: "bad grow", text: d.failed.map((f) => `${base(f.name)}: ${f.why}`).join(", "), title: why }), copyDetails(keep(failure(why))),
        small("Retry", () => store.upload({ do: "downloadRetry" })), act("Close", "x", () => store.upload({ do: "downloadStop" })));
    };
    // what an upload does not bring in, by name
    const leftOut = (o) => {
      const says = { link: "link", empty: "empty folder", other: "not a file" };
      const more = o.count > o.names.length ? [`and ${o.count - o.names.length} more`] : [];
      const all = (name) => o.names.map((n) => `${name(n.name)} (${says[n.what]})`).concat(more);
      return el("div", { className: "fs-line" }, icon("info", 16), el("b", { text: `${o.count} not uploaded` }), el("span", { className: "t grow", text: all(base).join(", "), title: all((n) => n).join("\n") }),
        act("Close", "x", () => store.upload({ do: "seen" })));
    };
    const words = (v) => [`${v.done} of ${v.count}`, `${size(v.sent)} of ${size(v.total)}${v.left ? `, ${left(v.left)}` : ""}`];
    const drawComing = () => {
      const u = store.uploads(), d = u?.down, out = u?.out;
      const as = JSON.stringify([u?.waits, u?.fullSpaces, u?.active ? [Boolean(u.paused), u.full] : u?.asks > 1 ? u.asks : u?.giving ? "sending" : null, out, d?.active ? true : d?.missing ? d.failed : null]);
      if (as === comingAs) {
        for (const [cls, v] of [["in", u], ["out", d]]) {
          const e = v?.active && coming.querySelector(`.fs-line.${cls}`);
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
        ...(u?.waits ?? []).map((w) => el("div", { className: "fs-line fs-waits" }, said(`${lost(w)}. Your change waits.`), small("Choose", () => choose(w).catch(fail)))),
        ...(u?.fullSpaces ?? []).map((f) => line(icon("info", 16), said(noSpace(f)))),
        u?.active && u.full ? line(said(noRoom(u.full)), act("Resume", "play", () => store.upload({ do: "pause", on: false })), stop())
          : u?.active ? going("in", "upload", "Uploading", u, act(u.paused ? "Resume" : "Pause", u.paused ? "play" : "pause", () => store.upload({ do: "pause", on: !u.paused })), stop())
          : u?.asks > 1 ? line(el("b", { className: "grow", text: `${u.asks} names are taken` }), small("Keep all", all("both")), small("New versions", all("version")), small("Skip all", all("skip")))
          : u?.giving ? line(icon("upload", 16), el("b", { text: "Sending" }))
          : null,
        out ? leftOut(out) : null,
        d?.active ? going("out", "download", "Downloading", d, act("Stop download", "x", () => store.upload({ do: "downloadStop" })))
          : d?.missing ? notSaved(d) : null,
      ].filter(Boolean);
      coming.hidden = !lines.length;
      coming.replaceChildren(...lines);
    };
    // from a list that is not theirs to put things in (Recent, a search, the apps' folders), into My files
    const pickFiles = (folders) => () => { if (view !== "mine") go("files"); store.add({ do: "pick", to: view === "mine" ? folder : "", folders }); };
    const drawBar = () => {
      const newB = el("c-button", { label: "New", icon: "plus", full: true, disabled: !adds, onclick: () => parts().then(([m]) => m.menu(newB.isConnected ? newB : bar.top ?? body, [...(arranges() && view === "mine" ? [{ label: "Folder", icon: "folder", onpick: makes("folder", "New folder") }] : []), ...(mine && view === "mine" ? [{ label: "Spreadsheet", icon: "grid", onpick: makes("sheet", "New spreadsheet", ".xlsx") }, "-"] : []),
        { label: "Upload files", icon: "upload", onpick: pickFiles(false) }, ...(status?.canScan ? [] : [{ label: "Upload a folder", icon: "upload", onpick: pickFiles(true) }])])).catch(fail) });
      const spaces = spaceList().filter((s) => s.id);
      // New stands everywhere: without it the entries under it would move away from the mouse
      Object.assign(bar, { top: newB, active: view === "mine" ? (key ? `space:${key}` : "mine") : view,
        items: [{ key: "mine", label: "My files", icon: "home" }, { key: "recent", label: "Recent", icon: "clock" }, ...(key ? [] : [{ key: "starred", label: "Starred", icon: "star" }]),
          ...spaces.map((s) => ({ key: `space:${s.id}`, label: s.title, dot: s.colour, group: "Shared" })),
          { key: "buckets", label: "Buckets", icon: "box", gap: true },
          ...(appsOn() && !key ? [{ key: "apps", label: "Apps' folders", icon: "all" }] : []),
          ...(key && !store.list()?.bins ? [] : [{ key: "trash", label: "Trash", icon: "trash" }])] });
    };
    const drawPane = () => {
      const l = pickedThings();
      pane.hidden = !moving && !look.details && !look.set;
      page.classList.toggle("paned", !pane.hidden);
      const head = (text, close) => el("header", {}, el("h2", { text, title: text }), act("Close", "x", () => { close(); drawTop(); drawPane(); }));
      if (moving) {
        const { list: going, at } = moving, top0 = key ? currentSpace().title : "My files";
        const all = store.list();
        const dirs = all ? sorted(inside(all.things, all.folders, at).filter((t) => t.folder && !going.some((g) => g.folder && g.name === t.name))) : [];
        const go1 = (f) => { moving.at = f; drawPane(); };
        const same = going.every((t) => parent(t.name) === at);
        const here = el("c-button", { label: "Move here", full: true, disabled: same || !goesTo(going, at), onclick: () => moveTo(going, at) });
        const line = (label, ic, f) => el("button", { type: "button", className: "fs-dir", onclick: f }, // a whole line, as a row is
          icon(ic, 18), el("span", { className: "t", text: label, title: label }));
        pane.replaceChildren(head(going.length === 1 ? `Move ${base(going[0].name)}` : `Move ${going.length}`, () => { moving = null; }),
          el("div", { className: "fs-dirs" }, at && (mine || parent(at) || crosses(going)) ? line(parent(at) ? base(parent(at)) : top0, "back", () => go1(parent(at))) : null,
            el("b", { className: "t", text: at ? base(at) : top0 }), ...dirs.map((t) => line(base(t.name), "folder", () => go1(t.name)))), here);
        return;
      }
      if (look.set) {
        const toggle = el("c-toggle", { label: "Show apps' folders", checked: appsOn() });
        toggle.addEventListener("change", (e) => showApps(e.detail));
        pane.replaceChildren(head("Files settings", () => { look.set = false; }),
          el("label", { className: "fs-set" }, el("span", { className: "grow", text: "Show apps' folders" }), toggle),
          !status.canScan ? el("c-button", { label: "On this computer", variant: "secondary", size: "small", onclick: () => { look.set = false; go("filesSettings"); } }) : "");
        return;
      }
      if (!look.details) { pane.replaceChildren(); return; }
      const t = l.length === 1 ? l[0] : null;
      const close = () => { look.details = false; };
      if (!t) { pane.replaceChildren(head(l.length ? `${l.length} selected` : folder ? base(folder) : "My files", close)); return; }
      // drawn anew meanwhile: the pane that is there now shows the answer
      const answered = () => { if (page.isConnected) drawPane(); };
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
        else { const asked = history = { of, list: [] }; store.versions(t).then((list) => { asked.list = list; if (history === asked) answered(); }, () => { if (history === asked) history = null; }); }
      }
      // who has what stands in a shared space, and what they may do
      const has = el("section", { className: "fs-past" });
      if (key && !t.up && !t.fresh) {
        const of = `${key} ${t.namespace ?? [...(t.of ?? [])].join()} ${t.name} ${t.time} ${t.size}`;
        const show = () => { if (holders?.of === of && holders.list) has.replaceChildren(el("h3", { text: "Who has it" }), ...holders.list.map((p) => el("div", { className: "fact" }, el("span", { className: "grow", text: p.name }), el("small", { text: p.change ? "Can open and change" : "Can only open" }))), holders.all ? "" : el("small", { text: "Others in the space may have it too" })); };
        if (holders?.of === of) show();
        else { const asked = holders = { of }; store.who([t], key).then((w) => { asked.list = w.people; asked.all = w.all; if (holders === asked) answered(); }, () => { if (holders === asked) holders = null; }); }
      }
      const fact = (k, v) => (v ? el("div", { className: "fact" }, el("span", { text: k }), el("span", { text: v })) : null);
      pane.replaceChildren(head(called(t.name, view), close),
        el("section", {}, fact("Kind", t.folder ? "Folder" : kindOf(t.name, true)), fact("Size", size(t.size)), fact("Files", t.folder ? String(t.count) : ""), fact(t.app === "photos" && t.id ? "Taken" : t.id ? "Added" : view === "trash" ? "Deleted" : "Changed", t.time ? moment(t.time) : ""), fact("In", parent(t.name) || (view === "apps" ? "" : key ? currentSpace().title : "My files"))), past, has);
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
    const draw = () => { if (busy) return; if (held) { late = true; return; } drawBody(); drawTop(); drawComing(); drawFoot(); drawBar(); drawPane(); getReady(); };

    // what was picked is carried to a folder: a row's, or one in the path
    const drag = (e, t) => {
      if (e.button || touch(e) || !arranges() || t.app || view === "trash" || e.target.closest("button, input")) return;
      const x0 = e.clientX, y0 = e.clientY;
      let ghost = null, over = null, going = [];
      const end = () => { removeEventListener("pointermove", onmove); removeEventListener("pointerup", onup); removeEventListener("keydown", onkey, true); over?.classList.remove("into"); ghost?.remove(); page.classList.remove("carrying"); busy = false; };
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
        const at = document.elementFromPoint(m.clientX, m.clientY)?.closest("[data-into]") ?? null;
        const ok = at && page.contains(at) && goesTo(going, at.dataset.into) && !going.some((g) => (g.folder && within(at.dataset.into, g.name)) || parent(g.name) === at.dataset.into) ? at : null;
        if (ok !== over) { over?.classList.remove("into"); ok?.classList.add("into"); over = ok; }
      };
      const onup = () => {
        const to = over?.dataset.into, carried = Boolean(ghost);
        end();
        if (!carried) return;
        // the click that ends a drag picks nothing
        addEventListener("click", (c) => c.stopPropagation(), { capture: true, once: true });
        setTimeout(() => dispatchEvent(new MouseEvent("click")), 0);
        if (to !== undefined) moveTo(going, to); else draw();
      };
      const onkey = (k) => { if (k.key === "Escape") { k.stopPropagation(); end(); draw(); } };
      addEventListener("pointermove", onmove); addEventListener("pointerup", onup); addEventListener("keydown", onkey, true);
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
      const onmove = (m) => {
        const x = m.clientX - at.left, y = m.clientY - at.top + body.scrollTop;
        if (!box.isConnected) { if (Math.hypot(x - x0, y - y0) < 4) return; busy = true; body.append(box); }
        Object.assign(box.style, { left: `${Math.min(x, x0)}px`, top: `${Math.min(y, y0)}px`, width: `${Math.abs(x - x0)}px`, height: `${Math.abs(y - y0)}px` });
        const b = box.getBoundingClientRect();
        picked.clear();
        for (const n of had) picked.add(n);
        for (const r of body.querySelectorAll("[data-id]")) { const q = r.getBoundingClientRect(); if (q.left < b.right && q.right > b.left && q.top < b.bottom && q.bottom > b.top) picked.add(r.dataset.id); }
        mark();
      };
      const onup = () => { removeEventListener("pointermove", onmove); removeEventListener("pointerup", onup); const held = busy; busy = false; if (!box.isConnected && picked.size) { picked.clear(); mark(); } box.remove(); if (held) draw(); };
      addEventListener("pointermove", onmove); addEventListener("pointerup", onup);
    });
    // the keyboard: along the rows, and what a file manager's keys do
    page.addEventListener("keydown", (e) => {
      if (e.target.matches("input") || e.target.closest("c-sidebar, .fs-pane")) return;
      const l = pickedThings();
      const ctrl = e.ctrlKey || e.metaKey;
      const at = shown.findIndex((t) => idOf(t) === (document.activeElement?.dataset?.id ?? from));
      const across = look.grid && shown.length ? Math.max(1, getComputedStyle(body.querySelector(".fs-grid:last-child")).gridTemplateColumns.split(" ").length) : 1;
      const to = { ArrowDown: at + across, ArrowUp: at - across, ArrowRight: look.grid ? at + 1 : undefined, ArrowLeft: look.grid ? at - 1 : undefined, Home: 0, End: shown.length - 1 }[e.key];
      if (to !== undefined && shown.length) {
        const t = shown[Math.max(0, Math.min(shown.length - 1, to))];
        focusRow(idOf(t));
        const was = from;
        if (!ctrl) pick(t, { shiftKey: e.shiftKey });
        if (e.shiftKey) from = was;
      } else if (e.key === "Enter" && !e.target.closest("button") && l[0]) open(l[0]);
      else if (e.key === "Backspace" && folder) this.backNow();
      else if (e.key === "Delete" && l.length) remove();
      else if (e.key === "F2" && l.length === 1 && arranges() && view !== "trash" && !l[0].app && !l[0].up && !l[0].fresh) rename(l[0]);
      else if (ctrl && e.key === "a") { for (const t of shown) picked.add(idOf(t)); mark(); }
      else if (ctrl && e.key === "c" && l.length && mine && view !== "trash" && !l.some((t) => t.app)) copied = l;
      else if (ctrl && e.key === "v" && mine && view === "mine" && copied.length) {
        const there = new Set((store.list()?.things ?? []).map((t) => t.name)), dirs = store.list()?.folders ?? [];
        const still = copied.filter((t) => !(t.folder && (folder === t.name || folder.startsWith(`${t.name}/`))) && (there.has(t.name) || (t.folder && (dirs.includes(t.name) || [...there, ...dirs].some((n) => n.startsWith(`${t.name}/`))))));
        if (still.length) copyTo(still, folder);
      }
      else if (ctrl && e.key === "z" && (mine || names()) && store.undoable()) store.undo();
      else if (e.key === "Escape") { picked.clear(); moving = null; mark(); }
      else return;
      e.preventDefault();
    });

    // a name being typed is not drawn over: what was read shows once it is done
    const unwatch = store.watch((sent) => { if (naming) return; if (sent === "list") behind = true; if (sent) drawSent(); else draw(); });
    const unkept = here.watch(() => { if (!naming) draw(); });
    here.read().catch(() => {}); // the marks alone wait for it
    // files dropped on the window go into the folder that is open
    const dropped = ({ detail }) => {
      page.classList.toggle("over", detail === true && adds);
      if (detail !== "dropped" || !adds) return;
      store.add({ do: "dropped", to: view === "mine" ? folder : "" });
      if (view !== "mine") go("files");
    };
    addEventListener("commonty-drop", dropped);
    // named otherwise by the device: what is picked is still the same
    const unnamed = store.onNamed((to) => {
      const now = (all) => {
        // a space's file goes by its item's id and its name
        const of = key ? store.list()?.things.find((t) => t.namespace && all?.startsWith(`${t.namespace}/`))?.namespace : null;
        const id = of ? all.slice(of.length + 1) : all ?? "", n = to(id, true), name = n !== id ? n : to(id);
        return of ? `${of}/${name}` : name;
      };
      const l = [...picked].map(now);
      picked.clear(); for (const id of l) picked.add(id);
      if (from) from = now(from);
    });
    this.leave = () => { this.first = null; clearTimeout(again); asks++; unwatch(); unkept(); unnamed(); pictures.stop(); letGo.abort(); removeEventListener("commonty-drop", dropped); };
    this.changed = (services) => { if (services.includes("files")) { store.read(); store.look(); lookInside(0); if (view === "trash") store.readTrash(); } if (["photos", "movies", "music"].some((x) => services.includes(x))) readNamed(); };
    this.backNow = () => {
      if (folder) go("files", { ...(view === "apps" ? { view } : {}), folder: parent(folder), sel: folder });
      else if (view !== "mine") go("files");
      else return false;
      return true;
    };
    // what is typed in the header is looked for at each letter, on this same
    // page: the field keeps its focus, and rows found again stay as they are.
    // Emptied, the page is what it was. `p` too: the page may be made again
    const was = view === "search" ? "mine" : view;
    document.querySelector("c-header").addEventListener("input", (e) => {
      const q = e.target.value.trim();
      if (!e.target.matches("input[type=search]") || q === (view === "search" ? p.query : "")) return;
      naming = null; moving = null; picked.clear(); from = null;
      view = q ? "search" : was;
      Object.assign(p, { view, query: q });
      page.classList.toggle("trash", view === "trash");
      lookInside(120);
      // in a large library the letter is seen first, the list right after it:
      // the browser takes a while to let go of thousands of rows
      if ((store.list()?.things.length ?? 0) < 2000) { found(); return; }
      if (!owed) afterFrame(() => { if (owed && !letGo.signal.aborted) found(); });
      owed = true;
    }, { signal: letGo.signal });
    let owed = false; // a letter typed is not in the list yet
    const found = () => { owed = false; draw(); body.scrollTop = 0; };
    this.first = (q) => {
      if (owed) found();
      if (view !== "search" || q !== p.query || !shown.length) return false;
      open(shown[0]);
      return true;
    };
    this.pick = (l) => { picked.clear(); for (const n of l) picked.add(n); from = l[0]; mark(); };
    this.look = (how) => { Object.assign(look, how); draw(); };

    bar.addEventListener("change", (e) => {
      const k = e.detail;
      if (k === "buckets") go("buckets");
      else if (k.startsWith("space:")) pickSpace(k.slice(6)).then(() => go("files"));
      // a space has a Trash of its own
      else if (key && k !== "trash") pickSpace(null).then(() => go("files", { view: k }));
      else go("files", { view: k });
    });
    parts().catch(fail);
    lookInside(0);
    draw();
    store.read();
    readNamed();
    store.look();
    if (view === "trash") store.readTrash();
    return page;
  },
  back() { return this.backNow?.() ?? false; },
};
