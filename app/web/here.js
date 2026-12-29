// "Keep on this device" (docs/design/storage.md, Kept on this device), for
// every app: what the person keeps here, by the app's own ids, and the one
// thing its menu says. The device brings it; nothing here waits for that
"use strict";

import { invoke, fail, size } from "./app.js";
import { el, icon } from "./kit/dom.js";
import "./kit/keep.js";

let now = null; // { things, lately, waits, busy }, read last
let reads = 0;
const watchers = new Set();
const tell = () => { for (const f of watchers) f(); };
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// one after another, in the order asked: the last answer knows of them all
let line = Promise.resolve();
function ask(action) {
  const mine = ++reads;
  const answer = line.then(() => invoke("here", { action })).then((said) => {
    if (mine !== reads || same(now, said)) return;
    now = said;
    tell();
  });
  line = answer.catch(() => {}); // who asked is told; the next is asked all the same
  return answer;
}
addEventListener("commonty-locked", () => { now = null; reads++; });
addEventListener("commonty-changed", (e) => { if (now && e.detail?.services?.includes("here")) quietly(ask({ do: "list" })); });

// read behind what is shown: the page keeps what it had, and is told again
// with the next change
const quietly = (asked) => asked.catch(() => {}); // see above

export const watch = (f) => { watchers.add(f); return () => watchers.delete(f); };
export const kept = () => now;
export const read = () => ask({ do: "list" });
export const find = (app, id) => now?.things.find((t) => t.app === app && t.id === id) ?? null;
// whether all of it is on this device
export const whole = (t) => t.bytes !== null && t.have >= t.bytes;

// shown at once; the device's answer stands. A whole list is one call
function change(l, action, shown) {
  if (!l.length) return;
  if (now) { now = { ...now, things: shown(now.things) }; tell(); }
  ask({ do: action, things: l.map(({ app, id, title }) => ({ app, id, title })) }).catch((e) => { fail(e); quietly(read()); });
}
export const keep = (l) => { const more = l.filter((t) => !find(t.app, t.id)); change(more, "keep", (had) => [...had, ...more.map((t) => ({ ...t, files: null, bytes: null, have: null, gone: false }))]); };
export const letGo = (l) => change(l, "letGo", (had) => had.filter((t) => !l.some((x) => x.app === t.app && x.id === t.id)));
// before anything is kept: { bytes, have, room, fits }
export const sizeOf = (l) => invoke("here", { action: { do: "size", things: l.map(({ app, id, title }) => ({ app, id, title })) } });

// why nothing comes now, in words; none while it does
export const why = (w) => ({ boxes: "Goes on when your boxes answer", mobile: "Waiting for Wi-Fi", room: `Not enough room: ${size(w?.need ?? 0)} to come, ${size(w?.free ?? 0)} free` })[w?.why] ?? "";

// a list of things as one: what the button says of it
export function stateOf(l) {
  const all = l.map((t) => find(t.app, t.id));
  if (!l.length || all.some((t) => !t)) return { state: "", pct: 0, bytes: null };
  const known = all.every((t) => t.bytes !== null), sum = (k) => all.reduce((n, t) => n + (t[k] ?? 0), 0);
  const bytes = known ? sum("bytes") : null;
  if (known && all.every(whole)) return { state: "kept", pct: 100, bytes };
  return { state: why(now.waits) ? "waits" : "coming", pct: bytes ? (sum("have") / bytes) * 100 : 0, bytes };
}

// an app's Download button for `things`, [{ app, id, title }]: it reads its
// state itself, for as long as it is on the page. more: { small, label }
export function button(things, more = {}) {
  const b = el("c-keep", { ...more, onkeep: () => begin(), onstop: () => letGo(things) });
  let asked = null, drawn = "";
  const begin = async () => {
    // what does not fit is said before anything comes
    const s = await sizeOf(things).catch(() => null); // keeping it says what is wrong
    if (s && !s.fits) fail(why({ why: "room", need: s.bytes - s.have, free: s.room })); else keep(things);
  };
  const draw = () => {
    const s = stateOf(things), bytes = s.bytes ?? asked;
    const as = { state: s.state, pct: Math.floor(s.pct), bytes: bytes ? size(bytes) : "", why: why(now?.waits) || "Waiting" };
    if (drawn === JSON.stringify(as)) return;
    drawn = JSON.stringify(as);
    b.update(as);
  };
  let seen = false;
  const stop = watch(() => { seen ||= b.isConnected; if (seen && !b.isConnected) stop(); else draw(); });
  draw();
  if (!now) quietly(read());
  if (!more.small) sizeOf(things).then((s) => { asked = s.bytes; draw(); }, () => {}); // the button stands without its size
  return b;
}

// the menu's line for things of an app, [{ app, id, title }]
export const item = (l) => (l.every((t) => find(t.app, t.id))
  ? { label: "Stop keeping on this device", icon: "download", onpick: () => letGo(l) }
  : { label: "Keep on this device", icon: "download", onpick: () => keep(l) });

// beside the name of what is kept: green once all of it is here
export function mark(t) {
  const i = icon("download", 16);
  i.classList.add("c-here");
  i.classList.toggle("whole", whole(t));
  i.role = "img";
  i.ariaLabel = i.title = whole(t) ? "On this device" : "Coming to this device";
  return i;
}
