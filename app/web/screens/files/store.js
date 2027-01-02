// What Files' screens show, by space: read from the device, and each change
// shown as done at once. A change is asked of the device in the order made and
// stands in what is read meanwhile, until the device has answered
"use strict";

import { invoke, fail, toast, status } from "../../app.js";
import { currentSpace } from "../../space.js";
import { hold, tell as tellApp } from "../../leaving.js";

const seen = new Map(); // by space: { things, folders, apps }
const asked = new Set(); // changes the device has not answered yet
let gone = null; // Trash, read last
let goneOf = ""; // and whose: a space's id, none for the person's own
let photosAt = null; // where Photos' own pictures are, in this unlocking
// what the apps that keep letters for names have, by names a person reads, as each says them, read last: by app
let readable = {};
let mixed = {}; // the apps' files, made once for each list: { of, readable, all }
const unread = new Map(); // why a list never read could not be: by space, and "trash"
let undone = null; // the last delete or move, and what takes it back: { count, name, did, back, answer }
let line = Promise.resolve();
let reads = 0, locks = 0;
// where a file's bytes are, for this sitting (files_open.rs)
const scheme = (() => { try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; } })();
let token = null;
const address = (kind, t) => {
  if (!token) return null;
  const at = (state) => `${scheme}${token}/${kind}/${state}/${hex(t.name)}`;
  // a page's file never changes under its name; only its bytes are had, not a picture of it
  if (t.page) return ["fv", "fs"].includes(kind) ? at("page") : null;
  return spaceKey() || t.app || t.fresh || t.version ? null : at(`${t.time}-${t.size}`);
};
const hex = (s) => Array.from(new TextEncoder().encode(s), (b) => b.toString(16).padStart(2, "0")).join("");
// a file opened by its name alone (from Home, Monty): as the list has it
export async function known(t) {
  if (!token) await read();
  return t.time === undefined && !t.page ? list()?.things.find((x) => x.name === t.name) ?? t : t;
}
// a photo of the library has its small picture in Photos
export const tileOf = (t) => (t.app === "photos" ? photosAt && t.id && `${photosAt}g/${t.id}` : address("ft", t));
export const pictureOf = (t) => address("fp", t);
export const bytesOf = (t) => address("fv", t);
// what the app makes of a 3D file or a DWG (app/tauri/src/opened.rs)
export const shapesOf = (t) => address("fs", t);
let sending = null; // files on their way in, read last
let looking = false;
const watchers = new Set();

// nothing of the account's is kept over a lock
addEventListener("commonty-locked", () => { seen.clear(); labels = new Map(); unread.clear(); asked.clear(); gone = photosAt = undone = sending = token = null; readable = {}; mixed = {}; reads++; locks++; held(); });
// a change the device has not answered would be lost, and so would what is
// still to come in or go out: the app waits for the change
// before it locks, closes or quits, and then asks (leaving.js)
export const holds = () => asked.size > 0 || Boolean(sending?.active || sending?.down?.active);
export const settled = async () => { while (asked.size) await line; };
hold("files", holds);
const held = () => tellApp(invoke, fail);

const last = (path) => path.slice(path.lastIndexOf("/") + 1);
// a second version of a file is shown by whose it is and when; where that is
// not known yet, never by the number an earlier version called it
let labels = new Map(); // name: what it is shown as
export const base = (path) => last(labels.get(path) ?? path.replace(/(\.[^./]+)?\.conflict-[0-9a-f]{64}$/, " (another version)$1"));
export const parent = (path) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "");
export const join = (folder, name) => (folder ? `${folder}/${name}` : name);
export const within = (name, folder) => name === folder || name.startsWith(`${folder}/`);

export const spaceKey = () => currentSpace()?.id ?? "";
export const list = () => seen.get(spaceKey()) ?? null;
export const trash = () => (goneOf === spaceKey() ? gone : null);
// the apps' files. What Photos, Movies and Music keep has letters for names:
// their photos, films and songs stand for it, by their own names
const NAMED = ["photos", "movies", "music"];
export function apps() {
  const of = list()?.apps ?? [];
  if (mixed.of !== of || mixed.readable !== readable) mixed = { of, readable, all: [...of.filter((t) => !NAMED.includes(t.app)), ...Object.values(readable).flat()] };
  return mixed.all;
}
export const why = (inTrash) => unread.get(inTrash ? "trash" : spaceKey());
export const uploads = () => sending;
// one of a space is offered while that space is open
export const undoable = () => (undone?.back.space && undone.back.space !== spaceKey() ? null : undone);
export function watch(f) { watchers.add(f); return () => watchers.delete(f); }
const tell = (sent) => { for (const f of watchers) f(sent); };
const ask = (action) => invoke("files", { action });
/** The files that say every word of `query` inside, each with its line */
export const inside = (query) => ask({ do: "search", query });

// where a file goes by `pairs`, [from, to] with a folder's slash after it and
// no `to` for what goes away: itself if it stays, null if it is gone. A map by
// name, so ten thousand of them cost one look each
function goes(pairs) {
  const by = new Map(pairs);
  return (name, folder) => {
    const n = folder ? `${name}/` : name;
    const from = by.has(n) ? n : [...n.matchAll(/\//g)].map((m) => n.slice(0, m.index + 1)).find((f) => by.has(f));
    if (from === undefined) return name;
    const to = by.get(from);
    if (to === undefined) return null;
    const made = to + n.slice(from.length);
    return folder ? made.slice(0, -1) : made;
  };
}

// names nothing has, as the device makes them (app/device/src/files.rs, free):
// what is shown is what it will be called
function free(l) {
  const taken = new Set();
  const add = (n) => { taken.add(n); for (let i = n.indexOf("/"); i >= 0; i = n.indexOf("/", i + 1)) taken.add(n.slice(0, i)); };
  for (const t of l?.things ?? []) add(t.name);
  for (const f of l?.folders ?? []) add(f);
  return (name, folder) => {
    const dot = folder ? -1 : base(name).lastIndexOf(".");
    const cut = dot > 0 ? name.length - base(name).length + dot : name.length;
    let to = name;
    for (let n = 2; taken.has(to); n++) to = `${name.slice(0, cut)} (${n})${name.slice(cut)}`;
    taken.add(to);
    return to;
  };
}

// `l` as it is once `a` is done
function after(l, a) {
  if (a.do === "newFolder") return { ...l, folders: [...l.folders, a.name] };
  if (a.do === "keepBack") { const keptBack = new Set(l.keptBack); for (const n of a.names) keptBack[a.on ? "add" : "delete"](n); return { ...l, keptBack }; }
  if (a.do === "star") { const stars = new Set(l.stars); for (const n of a.names) stars[a.on ? "add" : "delete"](n); return { ...l, stars }; }
  // what a read has already is not added again
  const more = (add) => { const there = new Set(l.things.map((t) => t.name)); return [...l.things, ...add.filter((t) => !there.has(t.name))]; };
  if (a.do === "putBack") return { ...l, things: more(a.was.things), folders: [...l.folders, ...a.was.folders] };
  if (a.do === "restore") return { ...l, things: l.things.map((t) => (t.name === a.name ? { ...t, size: a.size, time: Math.floor(Date.now() / 1000) } : t)) };
  if (a.do === "copy") {
    const to = goes(a.pairs), made = (n, folder) => { const m = to(n, folder); return m === n ? [] : [m]; };
    return { ...l, things: more(l.things.flatMap((t) => made(t.name).map((name) => ({ ...t, name })))), folders: l.arranges ? [...new Set([...l.folders, ...l.folders.flatMap((f) => made(f, true))])] : l.folders };
  }
  if (a.do === "bin") {
    const goes = (t) => a.items.some((i) => (i.name.endsWith("/") ? t.name.startsWith(i.name) && (!t.namespace || t.namespace === i.thing) : t.name === i.name && (t.namespace ?? null) === i.thing));
    return { ...l, things: l.things.filter((t) => !goes(t)) };
  }
  if (a.do === "unbin") {
    const there = new Set(l.things.map((t) => `${t.namespace}/${t.name}`));
    return { ...l, things: [...l.things, ...a.was.filter((t) => !there.has(`${t.namespace}/${t.name}`))] };
  }
  if (a.do === "name") {
    return { ...l, things: l.things.map((t) => a.names.reduce((t, n) => {
      const folder = n.from.endsWith("/");
      // what was saved here with a name alone goes along with its folder
      if ((t.namespace ?? null) !== n.thing && !(folder && !t.namespace)) return t;
      return folder ? (t.name.startsWith(n.from) ? { ...t, name: n.to + t.name.slice(n.from.length), label: undefined } : t) : t.name === n.from ? { ...t, name: n.to, label: undefined } : t;
    }, t)) };
  }
  const to = goes(a.pairs);
  const things = l.things.flatMap((t) => { const n = to(t.name); return n === null ? [] : [n === t.name ? t : { ...t, name: n }]; });
  // a star goes with what it is on; one on what is deleted waits for its return
  const along = (of) => (a.do === "delete" ? of : new Set([...(of ?? [])].map((s) => { const f = s.endsWith("/"), n = to(f ? s.slice(0, -1) : s, f); return f ? `${n}/` : n; })));
  const stars = along(l.stars), keptBack = along(l.keptBack);
  // a folder that was emptied stays
  const kept = a.do === "rename" || !l.arranges ? [] : [...new Set(a.pairs.map(([from]) => parent(from.replace(/\/$/, ""))))].filter((f) => f && to(f, true) === f);
  return { ...l, things, stars, keptBack, folders: [...new Set([...l.folders.map((f) => to(f, true)).filter((f) => f !== null), ...kept])] };
}

export async function read(bySent) {
  const key = spaceKey(), mine = ++reads;
  try {
    const r = await ask({ do: "list" });
    // an older answer, or one of another space or sitting
    if (mine !== reads || key !== spaceKey()) return;
    token = r.token ?? token;
    let l = { things: r.things, folders: r.folders.map((f) => f.slice(0, -1)), arranges: r.arranges === true, renames: r.renames === true, bins: r.bins === true, apps: r.apps ?? [], stars: new Set(r.stars ?? []), keptBack: new Set(r.keptBack ?? []) };
    for (const a of asked) if ((a.space ?? "") === key) l = after(l, a);
    seen.set(key, l);
    for (const t of l.things) if (t.label) labels.set(t.name, t.label);
    unread.delete(key);
    tell(bySent === true && "list");
  } catch (e) { if (mine === reads) missed(key, seen.has(key), e); }
}

// `on`: whether an app is there for this person. Each stands as soon as it answers
export function readNamed(on) {
  const mine = locks;
  for (const app of NAMED.filter(on)) {
    Promise.all(["named", ...(app === "photos" ? ["session"] : [])].map((d) => invoke(app, { action: { do: d } }))).then(([l, s]) => {
      if (mine !== locks) return;
      if (s) photosAt = `${scheme}${s.token}/`;
      readable = { ...readable, [app]: l.map((t) => ({ ...t, app })) }; tell();
    }).catch((e) => { if (mine === locks) fail(e); });
  }
}

export async function readTrash() {
  const mine = locks, key = spaceKey();
  try {
    const l = await ask({ do: "trash" });
    if (mine !== locks || key !== spaceKey()) return;
    goneOf = key; gone = l; unread.delete("trash"); tell();
  } catch (e) { if (mine === locks && key === spaceKey()) missed("trash", Boolean(trash()), e); }
}

// what was read before still shows, and a word says it is not the newest; with
// nothing to show, the page itself says why (files.js)
function missed(what, shows, e) {
  if (shows) { fail(e); return; }
  unread.set(what, e);
  tell();
}

// another device had a name first, and this one's got another: what still
// waits goes by it, and so do the screens (`onNamed`)
const named = new Set();
export function onNamed(f) { named.add(f); return () => named.delete(f); }
function renamed(meant, got, space) {
  const pairs = meant.flatMap((n, i) => (got[i] && got[i] !== n ? [[n, got[i]]] : []));
  if (!pairs.length) return;
  const to = goes(pairs);
  const now = (n) => (typeof n === "string" ? (n.endsWith("/") ? `${to(n.slice(0, -1), true)}/` : to(n)) : n);
  for (const a of asked) {
    if (a.space !== space) continue;
    // `names` is what the device is asked too
    if (space) { for (const n of a.names ?? []) [n.from, n.to] = [now(n.from), now(n.to)]; continue; }
    a.pairs = a.pairs?.map((p) => p.map(now));
    if (a.wire?.names) a.wire.names = a.wire.names.map((n) => (Array.isArray(n) ? n.map(now) : now(n)));
    if (a.wire?.name && a.do !== "newFolder") a.wire.name = now(a.wire.name);
    if (a.do === "restore") a.name = now(a.name);
    if (a.wire?.to && ["move", "copy"].includes(a.do)) a.wire.to = to(a.wire.to, true);
  }
  if (!space && undone?.back.pairs) undone.back.pairs = undone.back.pairs.map((p) => p.map(now));
  for (const f of named) f(to);
}

// shown at once; `wire` is what the device is asked, or a promise of it, and
// `meant` the names it is to have after
function change(a, wire, meant) {
  const at = a.space ?? "", l = seen.get(at);
  a.wire = wire;
  asked.add(a);
  held();
  if (l) seen.set(at, after(l, a));
  const answer = line.then(() => a.wire).then(ask);
  const end = (r) => { asked.delete(a); held();
    if (r?.stillBack?.length && status?.account?.contact) toast("Still kept from your recovery contact");
    if (meant && r?.names) renamed(meant, r.names, a.space); read(); };
  line = answer.then(end, (e) => { fail(e); end(); });
  tell();
  return answer;
}

// Files on their way in: looked at while there are any. What came in is read
// at most once a second
let readAt = 0;
function sent(u) {
  // somebody took the right away before it was sent
  for (const n of u.unnamed ?? []) fail(`${base(n)} keeps its name: you may not change it there`);
  for (const said of u.stays ?? []) fail(said);
  const active = u.active || u.giving || u.down?.active;
  const came = u.done !== (sending?.done ?? 0) || (sending?.active && !u.active) || (sending?.giving && !u.giving);
  sending = u;
  held();
  if (came && (performance.now() - readAt > 1000 || !(u.active || u.giving))) { readAt = performance.now(); read(true); }
  tell("sent");
  if (!active || looking) return;
  looking = true;
  setTimeout(() => { looking = false; if (sending) look(); }, 400);
}
export function look() { return ask({ do: "uploads" }).then(sent, () => {}); } // locked meanwhile, most often: nothing was asked for, and Files looks again as it opens
// into the space that is open: the device refuses if it is another by then
export const add = (action) => upload({ ...action, space: spaceKey() || null });
export function upload(action) { return ask(action).then(sent, fail); }

export const readers = (list, space) => ask({ do: "readers", names: list.map((t) => (t.folder ? `${t.name}/` : t.name)), space });
const itemsOf = (list) => parts(list).map(({ thing, t }) => ({ thing, name: wired(t) }));
export const acrossReaders = (list, to, into) => ask({ do: "acrossReaders", space: spaceKey(), items: itemsOf(list), to, into });
export const who = (list, space) => ask({ do: "who", items: list.flatMap((t) => (t.folder ? [...t.of].map((thing) => ({ thing, name: `${t.name}/` })) : [{ thing: t.namespace, name: t.name }])), space });
export const share = (list, space) => upload({ do: "share", names: list.map((t) => (t.folder ? `${t.name}/` : t.name)), space });
export const download = (list) => upload({ do: "download", names: list.map((t) => (t.folder ? `${t.name}/` : t.name)) });

const wired = (t) => (t.folder ? `${t.name}/` : t.name);
export function newFolder(name) { undone = null; change({ do: "newFolder", name }, { do: "newFolder", name }); }
// a folder of a space may be of several shared items: each by itself
const parts = (list) => list.flatMap((t, i) => (t.folder ? (t.of.size ? [...t.of] : [null]) : [t.namespace ?? null]).map((thing) => ({ thing, t, i })));
// in the open space: each by its shared item's id, a folder by those it is of
function naming(list, tos) {
  const space = spaceKey();
  const names = parts(list).map(({ thing, t, i }) => ({ thing, from: wired(t), to: wired({ ...t, name: tos[i] }) }));
  return [{ do: "name", space, names }, change({ do: "name", space, names }, { do: "name", space, names }, names.map((n) => n.to))];
}
// the name it gets: its own again, or the first one free
export function rename(t, to) {
  undone = null;
  if (spaceKey()) { const as = free(list())(to, t.folder); naming([t], [as]); return as; }
  const l = seen.get(""), from = wired(t), as = wired({ ...t, name: free(l)(to, t.folder) });
  change({ do: "rename", pairs: [[from, as]] }, { do: "rename", name: from, to }, [as]);
  return as.replace(/\/$/, "");
}
export function move(list, to) {
  if (spaceKey()) {
    const as = free(seen.get(spaceKey()));
    const [a, answer] = naming(list, list.map((t) => as(join(to, base(t.name)), t.folder)));
    const back = { do: "name", space: a.space, names: a.names.map((n) => ({ thing: n.thing, from: n.to, to: n.from })) };
    // by the names they got
    const wire = answer.then((r) => { back.names.forEach((n, i) => { n.from = r.names[i]; }); return { ...back }; });
    wire.catch(() => {}); // the move failed, which `change` shows
    undoableIs({ count: list.length, name: base(list[0].name), did: "moved", back, wire }, answer);
    return;
  }
  const as = free(seen.get(""));
  const pairs = list.map((t) => [wired(t), wired({ ...t, name: as(join(to, base(t.name)), t.folder) })]);
  const back = { do: "moveBack", pairs: pairs.map(([a, b]) => [b, a]) };
  undoableIs({ count: list.length, name: base(list[0].name), did: "moved", back }, change({ do: "move", pairs }, { do: "move", names: list.map(wired), to }, pairs.map((p) => p[1])));
}
// from a recovery contact: it, or a folder it is in, whose own choice it then is
export const keptBack = (t) => !!list()?.keptBack?.has(wired(t));
export const keptBackIn = (t) => [...(list()?.keptBack ?? [])].some((f) => f.endsWith("/") && f !== wired(t) && wired(t).startsWith(f));
export function keepBack(list, on) { change({ do: "keepBack", names: list.map(wired), on }, { do: "keepBack", names: list.map(wired), on }); }
export const starred = (t) => !!list()?.stars?.has(wired(t));
export function star(list, on) { change({ do: "star", names: list.map(wired), on }, { do: "star", names: list.map(wired), on }); }
// beside what is there
export function copy(list, to) {
  undone = null;
  const as = free(seen.get(""));
  const pairs = list.map((t) => [wired(t), wired({ ...t, name: as(join(to, base(t.name)), t.folder) })]);
  change({ do: "copy", pairs }, { do: "copy", names: list.map(wired), to }, pairs.map((p) => p[1]));
  return pairs.map((p) => p[1].replace(/\/$/, ""));
}
// a file's versions, the newest first
export const versions = (t) => ask({ do: "versions", name: t.name });
export const restore = (t, v) => change({ do: "restore", name: t.name, size: v.size }, { do: "restore", name: t.name, version: v.version });
export function remove(list) {
  const space = spaceKey();
  if (space) {
    const l = seen.get(space), items = parts(list).map(({ thing, t }) => ({ thing, name: wired(t) }));
    const left = after(l, { do: "bin", items }).things, stays = new Set(left);
    const back = { do: "unbin", space, was: l.things.filter((t) => !stays.has(t)) };
    undoableIs({ count: list.length, name: base(list[0].name), did: "deleted", back }, change({ do: "bin", space, items }, { do: "bin", space, items }));
    return;
  }
  const l = seen.get("");
  const pairs = list.map((t) => [wired(t)]), to = goes(pairs);
  const was = { things: l?.things.filter((t) => to(t.name) === null) ?? [], folders: l?.folders.filter((f) => to(f, true) === null) ?? [] };
  undoableIs({ count: list.length, name: base(list[0].name), did: "deleted", back: { do: "putBack", was } }, change({ do: "delete", pairs }, { do: "delete", names: list.map(wired) }));
}
function undoableIs(u, answer) {
  undone = u;
  u.answer = answer;
  answer.catch(() => { if (undone === u) { undone = null; tell(); } });
  tell();
}
export function undo() {
  const u = undone;
  if (!u) return;
  undone = null;
  change(u.back, u.wire ?? u.answer.then((r) => r.undo));
}
// out of the open space, into another; or into a folder `into` of it
export function across(list, to, into) {
  const space = spaceKey(), l = seen.get(space), items = itemsOf(list);
  const stays = new Set(after(l, { do: "bin", items }).things);
  undoableIs({ count: list.length, name: base(list[0].name), did: "moved", back: { do: "unbin", space, was: l.things.filter((t) => !stays.has(t)) } },
    change({ do: "bin", space, items }, { do: "across", space, items, to, into }));
}
export function putBack(list) {
  const back = new Set(list);
  gone = gone.filter((t) => !back.has(t));
  const space = spaceKey();
  if (space) {
    const was = list.map((t) => ({ namespace: t.thing ?? undefined, name: t.name, size: t.size, time: t.time }));
    change({ do: "unbin", space, was }, { do: "unbin", space, items: list.map((t) => ({ thing: t.thing, name: t.bin })) }).then(readTrash, readTrash);
    return;
  }
  const items = list.map(({ name, version }) => ({ name, version }));
  change({ do: "putBack", was: { things: list.map((t) => ({ name: t.name, size: t.size, time: t.time })), folders: [] } }, { do: "putBack", items }).then(readTrash, readTrash);
}
