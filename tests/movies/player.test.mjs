// The converted stream of the film player (app/web/screens/movies/movies.js,
// convertedStream) on a stand-in for the media element, so the order of its
// steps is chosen here and not by a machine's speed:
//   node --test tests/movies/player.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/movies/movies.js", import.meta.url), "utf8");
const from = text.indexOf("function convertedStream(");
const code = text.slice(from, text.indexOf("\n}\n", from) + 2);
assert.ok(from > 0 && code.includes("const seeking = ()"), "convertedStream is where this test looks");

const soon = () => new Promise((ok) => setTimeout(ok, 0));

// a film of 180 s: a stream begun at t sends one-second pieces from t on
function world(t, { duringClear } = {}) {
  const log = [];
  class Buffer extends EventTarget {
    updating = false; timestampOffset = 0; spans = [];
    get buffered() { const s = this.spans; return { length: s.length, start: (i) => s[i][0], end: (i) => s[i][1] }; }
    work(change) { this.updating = true; setTimeout(() => { change(); this.updating = false; this.dispatchEvent(new Event("updateend")); video.look(); }, 0); }
    abort() {}
    // a stream's first piece says how it is made and holds no pictures
    appendBuffer() { const at = this.timestampOffset + this.n++ - 1; this.work(() => { if (at < this.timestampOffset) return; const last = this.spans.at(-1); if (last && last[1] === at) last[1] = at + 1; else this.spans.push([at, at + 1]); }); }
    // the old pieces still count as here while they are being cleared
    remove() { this.n = 0; const act = duringClear; duringClear = null; act?.(); this.work(() => { this.spans = []; }); }
    n = 0;
  }
  const source = new EventTarget();
  Object.assign(source, { readyState: "open", duration: 180, addSourceBuffer: () => (source.sb = new Buffer()), endOfStream() {} });
  const video = new EventTarget();
  let at = 0;
  Object.assign(video, { readyState: 1, seeking: false,
    look() { const b = source.sb; if (video.seeking && b?.spans.some(([s, e]) => s <= at && at < e)) { video.seeking = false; video.dispatchEvent(new Event("seeked")); } } });
  Object.defineProperty(video, "currentTime", { get: () => at, set: (t) => { at = t; video.seeking = true; setTimeout(() => { video.dispatchEvent(new Event("seeking")); video.look(); }, 0); } });
  let sessions = 0;
  const ask = async (what) => { log.push(what.do === "convert" ? `convert ${what.from}` : what.do); await soon(); return { session: ++sessions, mime: "video/mp4", offset: what.from }; };
  const names = ["window", "ask", "trace", "ranges", "cannot", "copying", "edgeAt", "hasLeading", "joined", "ready", "timesOf", "tracksOf", "base", "fetch", "MediaSource"];
  const make = new Function(...names, `${code}; return convertedStream;`);
  const stream = make({ __movies: {} }, ask, () => {}, () => "", (why) => log.push(`cannot ${why}`), () => true, () => false, () => false, () => null, (piece) => piece, (piece, tracks, offset) => ({ later: 0, offset }), () => null, "/",
    async () => { await soon(); return { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(8) }; }, { isTypeSupported: () => true });
  const stop = stream(video, source, { id: "film", ms: 180000 }, 0);
  t.after(stop);
  return { video, source, log };
}

const landed = async (w, t) => {
  for (let i = 0; i < 400; i++) { await soon(); if (!w.video.seeking && w.video.currentTime === t && w.source.sb.spans.some(([s, e]) => s <= t && t < e)) return true; }
  return false;
};

test("a seek far ahead lands", async (t) => {
  const w = world(t);
  await landed(w, 0);
  w.video.currentTime = 160;
  assert.ok(await landed(w, 160), w.log.join(", "));
});

// #350's walk, 2026-12-22: dragged on to 160 and back to 5 while the buffer
// was being cleared for 160. The place was "here" until the clearing ended, so
// nothing asked for it, and the player waited there for good
test("a seek back while the buffer is cleared for another lands", async (t) => {
  const w = world(t, { duringClear: () => { w.video.currentTime = 5; } });
  await landed(w, 0);
  for (let i = 0; i < 200 && !w.source.sb.spans.some(([, e]) => e > 6); i++) await soon();
  w.video.currentTime = 160;
  assert.ok(await landed(w, 5), w.log.join(", "));
});
