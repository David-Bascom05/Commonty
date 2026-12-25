// What Files' screens show, by space: read from the device, and each change
// shown as done at once. A change is asked of the device in the order made and
// stands in what is read meanwhile, until the device has answered
"use strict";

import { invoke, fail } from "../../app.js";
import { currentSpace } from "../../space.js";

const seen = new Map(); // by space: { things, folders, apps }
const asked = new Set(); // changes the device has not answered yet
let gone = null; // Trash, read last
let undone = null; // the last delete: { count, name, was, answer }
let line = Promise.resolve();
let reads = 0;
// where a file's bytes are, for this sitting (files_open.rs)
const scheme = (() => { try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; } })();
let token = null;
const address = (kind, t) => (token && !spaceKey() && !t.app && !t.fresh && !t.version ? `${scheme}${token}/${kind}/${t.time}-${t.size}/${hex(t.name)}` : null);
const hex = (s) => Array.from(new TextEncoder().encode(s), (b) => b.toString(16).padStart(2, "0")).join("");
// a file opened by its name alone (from Home, Monty): as the list has it
export async function known(t) {
  if (!token) await read();
  return t.time === undefined ? list()?.things.find((x) => x.name === t.name) ?? t : t;
}
export const tileOf = (t) => address("ft", t);
export const pictureOf = (t) => address("fp", t);
export const bytesOf = (t) => address("fv", t);
let sending = null; // files on their way in, read last
let looking = false;
const watchers = new Set();

// nothing of the account's is kept over a lock
addEventListener("commonty-locked", () => { seen.clear(); asked.clear(); gone = undone = sending = token = null; reads++; });

export const base = (path) => path.slice(path.lastIndexOf("/") + 1);
export const parent = (path) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "");
export const join = (folder, name) => (folder ? `${folder}/${name}` : name);
export const within = (name, folder) => name === folder || name.startsWith(`${folder}/`);

export const spaceKey = () => currentSpace()?.id ?? "";
export const list = () => seen.get(spaceKey()) ?? null;
export const trash = () => gone;
export const uploads = () => sending;
export const undoable = () => undone;
export function watch(f) { watchers.add(f); return () => watchers.delete(f); }
const tell = () => { for (const f of watchers) f(); };
const ask = (action) => invoke("files", { action });

// `l` as it is once `a` is done
function after(l, a) {
  if (a.do === "newFolder") return { ...l, folders: [...l.folders, a.name] };
  // what a read has already is not added again
  const more = (add) => { const there = new Set(l.things.map((t) => t.name)); return [...l.things, ...add.filter((t) => !there.has(t.name))]; };
  if (a.do === "putBack") return { ...l, things: more(a.was.things), folders: [...l.folders, ...a.was.folders] };
  if (a.do === "star") { const stars = new Set(l.stars); for (const n of a.names) stars[a.on ? "add" : "delete"](n); return { ...l, stars }; }
  if (a.do === "restore") return { ...l, things: l.things.map((t) => (t.name === a.name ? { ...t, size: a.size, time: Math.floor(Date.now() / 1000) } : t)) };
  if (a.do === "copy") {
    const made = (n) => a.pairs.filter(([from]) => within(n, from)).map(([from, to]) => to + n.slice(from.length));
    return { ...l, things: more(l.things.flatMap((t) => made(t.name).map((name) => ({ ...t, name })))), folders: [...new Set([...l.folders, ...l.folders.flatMap(made)])] };
  }
  const hit = (n) => a.pairs.find(([from]) => within(n, from));
  const to = (n) => { const p = hit(n); return p ? (a.do === "delete" ? null : p[1] + n.slice(p[0].length)) : n; };
  const things = l.things.flatMap((t) => { const n = to(t.name); return n === null ? [] : [n === t.name ? t : { ...t, name: n }]; });
  // a star goes with what it is on; one on what is deleted waits for its return
  const stars = a.do === "delete" ? l.stars : new Set([...(l.stars ?? [])].map((s) => { const f = s.endsWith("/"), n = to(f ? s.slice(0, -1) : s); return f ? `${n}/` : n; }));
  // a folder that was emptied stays
  const kept = a.do === "rename" ? [] : a.pairs.map(([from]) => parent(from)).filter((f) => f && !hit(f));
  return { ...l, things, stars, folders: [...new Set([...l.folders.map(to).filter((f) => f !== null), ...kept])] };
}

export async function read() {
  const key = spaceKey(), mine = ++reads;
  try {
    const r = await ask({ do: "list" });
    // an older answer, or one of another space or sitting
    if (mine !== reads || key !== spaceKey()) return;
    token = r.token ?? token;
    let l = { things: r.things, folders: r.folders.map((f) => f.slice(0, -1)), apps: r.apps ?? [], stars: new Set(r.stars ?? []) };
    if (!key) for (const a of asked) l = after(l, a);
    seen.set(key, l);
    tell();
  } catch (e) { if (mine === reads) fail(e); }
}

export async function readTrash() {
  try { gone = await ask({ do: "trash" }); tell(); } catch (e) { fail(e); }
}

// shown at once; `wire` is what the device is asked, or a promise of it
function change(a, wire) {
  const l = seen.get("");
  asked.add(a);
  if (l) seen.set("", after(l, a));
  const answer = line.then(() => wire).then(ask);
  const end = () => { asked.delete(a); read(); };
  line = answer.then(end, (e) => { fail(e); end(); });
  tell();
  return answer;
}

// Files on their way in: looked at while there are any. What came in is read
// at most once a second
let readAt = 0;
function sent(u) {
  const active = u.active || u.giving || u.down?.active;
  const came = u.done !== (sending?.done ?? 0) || (sending?.active && !u.active) || (sending?.giving && !u.giving);
  sending = u;
  if (came && (performance.now() - readAt > 1000 || !(u.active || u.giving))) { readAt = performance.now(); read(); }
  tell();
  if (!active || looking) return;
  looking = true;
  setTimeout(() => { looking = false; if (sending) look(); }, 400);
}
export function look() { return ask({ do: "uploads" }).then(sent, () => {}); }
export function upload(action) { return ask(action).then(sent, fail); }

const data = (f) => new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result.slice(r.result.indexOf(",") + 1)); r.onerror = () => no(r.error); r.readAsDataURL(f); });
// one after another: each is whole in the page's memory on its way
export async function paste(files, to) {
  for (const f of files) {
    try {
      if (f.size > 100 * 2 ** 20) throw new Error(`${f.name}: too large to paste`);
      sent(await ask({ do: "paste", to, name: f.name || "Pasted", data: await data(f) }));
    } catch (e) { fail(e); }
  }
  // in before it was answered: the counts may look as after the last
  if (!sending?.active) read();
}
export const share = (list, space) => upload({ do: "share", names: list.map((t) => (t.folder ? `${t.name}/` : t.name)), space });
export const download = (list) => upload({ do: "download", names: list.map((t) => (t.folder ? `${t.name}/` : t.name)) });

const wired = (t) => (t.folder ? `${t.name}/` : t.name);
export function newFolder(name) { undone = null; change({ do: "newFolder", name }, { do: "newFolder", name }); }
export function rename(t, to) { undone = null; change({ do: "rename", pairs: [[t.name, to]] }, { do: "rename", name: wired(t), to }); }
export function move(list, to) {
  undone = null;
  change({ do: "move", pairs: list.map((t) => [t.name, join(to, base(t.name))]) }, { do: "move", names: list.map(wired), to });
}
// beside what is there, as the device names it: "a (2).txt"
export function copy(list, to) {
  undone = null;
  const l = seen.get("");
  const there = new Set([...(l?.things ?? []).map((t) => t.name), ...(l?.folders ?? [])]);
  const taken = (n) => there.has(n) || [...there].some((x) => x.startsWith(`${n}/`));
  const pairs = list.map((t) => {
    const last = base(t.name), dot = t.folder ? -1 : last.lastIndexOf(".");
    const [stem, end] = dot > 0 ? [last.slice(0, dot), last.slice(dot)] : [last, ""];
    let name = join(to, last);
    for (let n = 2; taken(name); n++) name = join(to, `${stem} (${n})${end}`);
    there.add(name);
    return [t.name, name];
  });
  change({ do: "copy", pairs }, { do: "copy", names: list.map(wired), to });
  return pairs.map((p) => p[1]);
}
export const starred = (t) => !!list()?.stars?.has(wired(t));
export function star(list, on) { change({ do: "star", names: list.map(wired), on }, { do: "star", names: list.map(wired), on }); }
// a file's versions, the newest first
export const versions = (t) => ask({ do: "versions", name: t.name });
export const restore = (t, v) => change({ do: "restore", name: t.name, size: v.size }, { do: "restore", name: t.name, version: v.version });
export function remove(list) {
  const l = seen.get("");
  const of = (n) => list.some((t) => within(n, t.name));
  const was = { things: l?.things.filter((t) => of(t.name)) ?? [], folders: l?.folders.filter(of) ?? [] };
  undone = { count: list.length, name: base(list[0].name), was };
  const mine = undone;
  mine.answer = change({ do: "delete", pairs: list.map((t) => [t.name]) }, { do: "delete", names: list.map(wired) });
  mine.answer.catch(() => { if (undone === mine) { undone = null; tell(); } });
}
export function undo() {
  const u = undone;
  if (!u) return;
  undone = null;
  change({ do: "putBack", was: u.was }, u.answer.then((r) => r.undo));
}
export function putBack(list) {
  const back = new Set(list);
  gone = gone.filter((t) => !back.has(t));
  const items = list.map(({ name, version }) => ({ name, version }));
  change({ do: "putBack", was: { things: list.map((t) => ({ name: t.name, size: t.size, time: t.time })), folders: [] } }, { do: "putBack", items }).then(readTrash, readTrash);
}
