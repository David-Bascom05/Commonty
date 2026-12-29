// The converted stream of the film player (app/web/screens/movies/movies.js,
// convertedStream) on a stand-in for the media element, so the order of its
// steps is chosen here and not by a machine's speed:
//   node --test tests/movies/player.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { endsBy, NEAR } from "../../app/web/shared/video/pieces.js";

const text = readFileSync(new URL("../../app/web/screens/movies/movies.js", import.meta.url), "utf8");
const from = text.indexOf("function convertedStream(");
const code = text.slice(from, text.indexOf("\n}\n", from) + 2);
assert.ok(from > 0 && code.includes("const seeking = ()"), "convertedStream is where this test looks");

const soon = () => new Promise((ok) => setTimeout(ok, 0));

// a film of 180 s: a stream begun at t sends one-second pieces from t on
function world(t, { duringClear, ended = () => false, slow = () => false } = {}) {
  const log = [];
  class Buffer extends EventTarget {
    updating = false; timestampOffset = 0; spans = [];
    get buffered() { if (source.readyState === "closed") throw new DOMException("The object is in an invalid state.", "InvalidStateError"); const s = this.spans; return { length: s.length, start: (i) => s[i][0], end: (i) => s[i][1] }; }
    work(change) { this.updating = true; setTimeout(() => { change(); this.updating = false; this.dispatchEvent(new Event("updateend")); video.look(); }, 0); }
    abort() { this.n = 0; }
    // a stream's first piece says how it is made and holds no pictures
    appendBuffer() { if (video.seeking && !this.spans.some(([s, e]) => s <= video.currentTime + 0.1 && video.currentTime < e)) log.push(`awaited ${this.timestampOffset}`); const at = this.timestampOffset + this.n++ - 1; this.work(() => { if (at < this.timestampOffset) return; const last = this.spans.at(-1); if (last && last[1] === at) last[1] = at + 1; else this.spans.push([at, at + 1]); }); }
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
  const ask = async (what) => { log.push(what.do === "convert" ? `convert ${what.from}` : what.do); await soon(); if (what.do === "convert") while (slow(what.from)) await soon(); return { session: ++sessions, mime: "video/mp4", offset: what.from }; };
  const names = ["window", "ask", "trace", "ranges", "cannot", "copying", "edgeAt", "endsBy", "hasLeading", "joined", "NEAR", "ready", "timesOf", "tracksOf", "base", "fetch", "MediaSource"];
  const make = new Function(...names, `${code}; return convertedStream;`);
  const stream = make({ __movies: {} }, ask, () => {}, () => "", (why) => log.push(`cannot ${why}`), () => true, () => false, endsBy, () => false, () => null, NEAR, (piece) => piece, (piece, tracks, offset) => ({ later: 0, offset }), () => null, "/",
    async (url) => { await soon(); const [s, k] = url.split("/").slice(-2).map(Number); if (ended(s, k)) return { ok: false, status: 404, text: async () => "no such session" }; return { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(8) }; }, { isTypeSupported: () => true });
  const stop = stream(video, source, { id: "film", ms: 180000 }, 0, (why) => log.push(`cannot ${why}`));
  t.after(stop);
  return { video, source, log, stop };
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

// closed while a piece was being given: the window ends that with an updateend,
// and the buffer, no longer its source's, answers nothing (one close in 60, 2026-12-28)
test("a film closed while a piece is given to the window asks the buffer nothing more", async (t) => {
  const w = world(t), wrong = [];
  const said = (e) => wrong.push(String(e));
  process.on("unhandledRejection", said);
  t.after(() => process.off("unhandledRejection", said));
  for (let i = 0; i < 200 && !w.source.sb?.updating; i++) await soon();
  assert.ok(w.source.sb.updating, "a piece is being given");
  w.video.look = () => {};
  w.stop();
  w.source.readyState = "closed";
  for (let i = 0; i < 20; i++) await soon();
  assert.deepEqual(wrong, []);
});

// The window takes the next piece for the one a jump waits for; one that goes
// on from the piece before has no key picture, and its decoder stopped or drew
// grey (AV1, one jump in 600, 2026-12-26)
test("a stream the player jumped away from adds nothing while the jump waits for its own", async (t) => {
  let wait = true;
  t.after(() => { wait = false; });
  const w = world(t, { slow: (from) => from > 0 && wait });
  await landed(w, 0);
  for (let i = 0; i < 200 && !w.source.sb.spans.some(([, e]) => e > 6); i++) await soon();
  const to = w.source.sb.spans.at(-1)[1] + 3, before = w.log.length;
  w.video.currentTime = to;
  for (let i = 0; i < 60; i++) await soon();
  assert.ok(!w.log.slice(before).includes("awaited 0"), w.log.join(", "));
  wait = false;
  assert.ok(await landed(w, to), w.log.join(", "));
  assert.ok(w.log.includes(`awaited ${to}`), w.log.join(", "));
});

// asked for and its first piece here (never sooner than 1.5 s after the last)
const askedAhead = async (w) => {
  for (let i = 0; i < 300 && w.log.filter((x) => x.startsWith("convert ")).length < 2; i++) await new Promise((ok) => setTimeout(ok, 10));
  for (let i = 0; i < 20; i++) await soon();
};

// the bar lands on whole seconds, the pointer rests between them: a stream
// begun a moment after the place never showed it, and the player waited there
test("a click on the bar lands where the pointer rested, though the bar rounds down", async (t) => {
  const w = world(t);
  await landed(w, 0);
  w.stop.prepare(160.25);
  await askedAhead(w);
  w.video.currentTime = 160;
  assert.ok(await landed(w, 160), w.log.join(", "));
  assert.equal(w.log.filter((x) => x.startsWith("convert ")).length, 2, `the stream asked for ahead is the one played: ${w.log.join(", ")}`);
});

test("a stream asked for ahead that has ended when the jump takes it is asked for again", async (t) => {
  const w = world(t, { ended: (s, k) => s === 2 && k > 0 });
  await landed(w, 0);
  w.stop.prepare(160);
  await askedAhead(w);
  w.video.currentTime = 160;
  assert.ok(await landed(w, 160), w.log.join(", "));
  assert.ok(!w.log.some((x) => x.startsWith("cannot")), w.log.join(", "));
});

// the window took the place as held and played on from there without the key
// picture: smeared, or its decoder stopped
test("before a jump to where the held film ends, what is held is let go, and only then", async (t) => {
  const w = world(t);
  await landed(w, 0);
  for (let i = 0; i < 200 && !w.source.sb.spans.some(([, e]) => e > 6); i++) await soon();
  await w.stop.fresh(3);
  assert.ok(w.source.sb.spans.length, "a jump well inside keeps it");
  await w.stop.fresh(w.source.sb.spans.at(-1)[1]);
  assert.equal(w.source.sb.spans.length, 0);
  w.video.currentTime = 8;
  assert.ok(await landed(w, 8), w.log.join(", "));
});

// The jump itself (seekTo) can wait until what is held is made ready for it;
// the clock and the bar do not wait with it
const jumpFrom = text.indexOf("  let nextSeek = null, leaving = null, wanted = 0;");
const jumpCode = text.slice(jumpFrom, text.indexOf("\n  };\n", jumpFrom) + 6);

test("the clock is at the place of a jump the moment it is asked for, and the last one asked for wins", async () => {
  const shown = [], held = [];
  const video = { currentTime: 50, seeking: false };
  const { seekTo, clockAt } = new Function("video", "playing", "listen", "landAgain", "paint", "hold", `let landing = 0; ${jumpCode}; paint = paint(() => clockAt()); return { seekTo, clockAt };`)(
    video, { video, stop: { fresh: () => new Promise((ok) => held.push(ok)) } }, () => {}, () => {}, (at) => () => shown.push(at()), () => {});
  const jump = seekTo(40);
  assert.deepEqual([shown.at(-1), clockAt(), video.currentTime], [40, 40, 50]);
  seekTo(30);
  assert.deepEqual([shown.at(-1), video.currentTime], [30, 50]);
  // (made ready for where it goes now, too)
  held.shift()();
  await soon();
  held.shift()();
  await jump;
  assert.deepEqual([clockAt(), video.currentTime], [30, 30]);
});

// Which soundtrack a film begins with, and how the menu names them
const cut = (name) => text.slice(text.indexOf(`function ${name}(`), text.indexOf("\n}\n", text.indexOf(`function ${name}(`)) + 2);
const THREES = text.slice(text.indexOf("const THREE = "), text.indexOf("// Which captions a film begins with"));
test("a film begins with the soundtrack in the language chosen last, else its first", () => {
  const soundFor = new Function(`${THREES}${cut("soundFor")}; return soundFor;`)();
  assert.equal(soundFor(["eng", "ger"], "de"), 1);
  assert.equal(soundFor(["eng", "ger"], ""), 0);
  assert.equal(soundFor(["eng", "ger"], "fre"), 0);
  assert.equal(soundFor(["", "ger"], ""), 0);
  assert.equal(soundFor(undefined, "ger"), 0);
});

test("soundtracks in one language, or in none, are told apart", () => {
  const names = new Function("langName", `${cut("soundNames")}; return soundNames;`)((l) => ({ eng: "English", ger: "German" })[l] ?? "");
  assert.deepEqual(names(["eng", "eng", "ger"]), ["English", "English 2", "German"]);
  assert.deepEqual(names(["", ""]), ["Soundtrack 1", "Soundtrack 2"]);
  assert.deepEqual(names(undefined), []);
});

// Three seconds after a jump it is asked whether it landed. One that has is not
// made again when the video goes elsewhere meanwhile (the film went back to 0:00)
test("a jump that landed is not made again while the video goes to another place", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const ends = "  // a skip is shown: a mark by the side it goes to";
  assert.ok(text.indexOf(ends) > jumpFrom);
  const video = Object.assign(new EventTarget(), { currentTime: 50, seeking: false, readyState: 4, buffered: { length: 1, start: () => 0, end: () => 180 } });
  const playing = { video };
  const seekTo = new Function("video", "playing", "paint", "trace", "el", `const NEAR = 0.1; ${text.slice(jumpFrom, text.indexOf(ends))}; return seekTo;`)(video, playing, () => {}, () => {}, () => ({ hidden: true }));
  await seekTo(0);
  video.seeking = true;
  t.mock.timers.tick(100);
  video.seeking = false;
  video.dispatchEvent(new Event("seeked"));
  t.mock.timers.tick(2800);
  video.currentTime = 174;
  video.seeking = true;
  t.mock.timers.tick(200);
  assert.equal(video.currentTime, 174);
  // one that does not land is still made again, also when the window says of
  // the move before it that it landed
  video.seeking = false;
  await seekTo(20);
  video.seeking = true;
  video.dispatchEvent(new Event("seeked"));
  video.currentTime = 19;
  t.mock.timers.tick(3000);
  assert.equal(video.currentTime, 20);
});

// Which captions a film begins with
const capFrom = text.indexOf("const THREE = ");
const captionsFor = new Function(`${text.slice(capFrom, text.indexOf("\n}\n", text.indexOf("function captionsFor(")) + 2)}; return captionsFor;`)();

test("captions show by themselves, in the language chosen last, else the app's own, else the first there is", () => {
  const film = [null, "ger", "eng", null];
  assert.equal(captionsFor(film, "", "en-US"), 2);
  assert.equal(captionsFor(film, undefined, "fi"), 1);
  assert.equal(captionsFor(film, "de", "en"), 1);
  assert.equal(captionsFor(film, "fre", "en"), 2, "the film lacks the one chosen");
  assert.equal(captionsFor([null, "", null], "", "en"), 1, "a track that names no language");
});

test("captions turned off stay off, and a film with none, or only pictures, shows none", () => {
  assert.equal(captionsFor([null, "eng"], "off", "en"), 0);
  assert.equal(captionsFor([null, null], "", "en"), 0);
});

test("an import says at its end which files were in Movies already", () => {
  const says = new Function(`${text.slice(text.indexOf("function importSaid("), text.indexOf("\n}\n", text.indexOf("function importSaid(")) + 2)}; return importSaid;`)();
  assert.equal(says({ done: 2 }), "Added to Movies");
  assert.equal(says({ done: 3, already: ["a.mp4"] }), "Added to Movies. Already in Movies: a.mp4");
  assert.equal(says({ done: 5, already: ["a", "b", "c", "d", "e"] }), "Already in Movies: a, b, c and 2 more");
  assert.equal(says({ done: 1, errors: ["a: no"] }), "");
  assert.equal(says({ done: 0 }), "");
});
