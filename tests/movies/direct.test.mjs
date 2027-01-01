// The reader of films played as they are (app/web/shared/video/video.js) on
// a stand-in for the window's buffer and for the file's index, so the order of
// the window's steps is chosen here and not by a machine's speed:
//   node --test tests/movies/direct.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/shared/video/video.js", import.meta.url), "utf8");
const from = text.indexOf("function player(");
const code = text.slice(from, text.indexOf("\n}\n", from) + 2);
assert.ok(from > 0 && code.includes("const seeking = ()"), "the reader is where this test looks");

const lagFrom = text.indexOf("export function lagOf(");
const lagOf = new Function(`${text.slice(lagFrom + 7, text.indexOf("\n}\n", lagFrom) + 2)}; return lagOf;`)();

const soon = () => new Promise((ok) => setTimeout(ok, 0));

// a film whose pictures begin 1000 of 15360 ticks after 0, as its edit list says
const lagging = { edits: [{ segment_duration: 0, media_time: 1024 }], timescale: 15360, samples: [{ cts: 1024, duration: 512, timescale: 15360 }] };

function world(t, { edits, timescale = 24, samples = [], closed = false, whole = false, get = () => new Promise(() => {}) } = {}) {
  const log = [];
  // the window's buffer. It says that an update is over (`updating`) a moment
  // before it tells of it (`updateend`): `over` and `tell` are those two steps
  class Buffer extends EventTarget {
    updating = false; cut = [];
    get buffered() { return { length: 1, start: () => 0, end: () => 100 }; }
    appendBuffer(piece) { assert.ok(!this.updating); if (source.readyState === "ended") source.readyState = "open"; this.updating = true; this.piece = piece; log.push(`append ${piece}`); }
    remove(from, to) { assert.ok(!this.updating); if (source.readyState === "ended") source.readyState = "open"; this.updating = true; this.piece = null; log.push(to === Infinity ? "remove all" : "remove"); }
    abort() {
      must("abort");
      log.push("abort");
      if (!this.updating) return;
      assert.ok(this.piece, "a removal cannot be aborted");
      this.cut.push(this.piece); this.updating = false;
    }
    over() { this.updating = false; }
    tell() { this.dispatchEvent(new Event("updateend")); }
    done() { this.over(); this.tell(); }
  }
  const sb = new Buffer();
  // (as the window's: it takes these only while it is open)
  const must = (what) => { if (source.readyState !== "open") throw new DOMException(`${what}: the source is ${source.readyState}`, "InvalidStateError"); };
  const source = Object.assign(new EventTarget(), { readyState: closed ? "closed" : "open", addSourceBuffer: () => { must("addSourceBuffer"); return sb; },
    endOfStream() { must("endOfStream"); assert.ok(!sb.updating); log.push("the end"); this.readyState = "ended"; } });
  Object.defineProperty(source, "duration", { set: () => must("duration") });
  const video = Object.assign(new EventTarget(), { currentTime: 0, seeking: false });
  const track = { id: 1, codec: "avc1.640028", type: "video", timescale, nb_samples: 240, duration: 10 * timescale, edits };
  const info = { videoTracks: [track], duration: 240, timescale: 24 };
  const file = { appendBuffer() { log.push("read"); this.onReady(info); return 10; }, setSegmentOptions() {}, initializeSegmentation: () => [{ user: sb, buffer: "head" }], getTrackSamplesInfo: () => samples, getTrackById: (id) => id, getTrackDuration: () => 1000,
    seekTrack: (at) => { log.push(`seek ${at.toFixed(4)}`); return { offset: 0, time: at }; },
    releaseUsedSamples() {}, start() {}, stop() {}, flush() {}, seek: (at) => ({ offset: 0, time: at }) };
  const names = ["lagOf", "sooner", "createFile", "NEAR", "edgeAt", "endsBy", "joined", "withoutLeading", "leads", "turn", "early", "taken", "fetch", "window", "MediaSource", "release", "CHUNK", "AHEAD", "BEHIND", "MP4BoxBuffer"];
  const engine = { isTypeSupported: () => true };
  const make = new Function(...names, `${code}; return player;`);
  // (its bytes never come: the pieces are given by hand)
  const p = make(lagOf, (x, by) => `${x} ${by} sooner`, () => file, 0.1, () => false, () => false, null, (x) => x, () => false, () => 0, closed || whole ? new Map([["film", Promise.resolve({ status: 206, range: `bytes 0-9/${whole ? 10 : 1000}`, ab: new ArrayBuffer(10) })]]) : new Map(), null, get, { MediaSource: engine }, engine, () => {}, 1, 20, 30, { fromArrayBuffer: (ab) => ab })(video, source, "film");
  const stop = p.start((why) => log.push(`cannot ${why}`));
  t.after(stop);
  if (!closed && !whole) { file.onReady(info); sb.done(); }
  return { source, sb, video, log, piece: (name) => file.onSegment(1, sb, name, 1) };
}

// Seen in the window, 2026-12-29: an episode whose subtitles last longer than
// its picture stood at its last picture, the wheel turning, for good
test("once a film's last piece is taken the window is told that nothing more comes, and a jump back plays on", async (t) => {
  const w = world(t, { whole: true });
  await soon();
  w.piece("the last");
  assert.ok(!w.log.includes("the end"), "a piece still waits");
  w.sb.done(); w.sb.done();
  await soon();
  assert.equal(w.log.at(-1), "the end", w.log.join(", "));
  // what has played long ago stays: letting it go would open the film again
  w.video.currentTime = 60;
  w.video.dispatchEvent(new Event("timeupdate"));
  assert.equal(w.log.at(-1), "the end");
  // a jump to where the window holds nothing
  w.video.currentTime = 150;
  w.video.dispatchEvent(new Event("seeking"));
  assert.equal(w.log.at(-1), "remove all");
  w.piece("150 s");
  w.sb.done();
  assert.deepEqual(w.log.slice(-2), ["abort", "append 150 s"], w.log.join(", "));
  assert.ok(!w.log.some((x) => x.startsWith("cannot")), w.log.join(", "));
});

// The box of a film away for a moment: the film was given up as one that this
// device cannot play
test("a part no box answered for is asked for again, and the film goes on", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = () => new Promise((ok) => setImmediate(ok));
  const asked = [], w = world(t, { get: async (_, { headers }) => { asked.push(headers.Range); const here = asked.length > 3; if (asked.length > 4) return new Promise(() => {});
    return { status: here ? 206 : 503, range: here ? "bytes 10-19/1000" : null, ab: new ArrayBuffer(10) }; } });
  for (let k = 0; k < 3; k++) { await turn(); await turn(); assert.equal(asked.length, k + 1, "one at a time"); t.mock.timers.tick(1000); }
  await turn(); await turn();
  assert.equal(new Set(asked.slice(0, 4)).size, 1, asked.join(", "));
  assert.ok(w.log.includes("read"), w.log.join(", "));
  assert.ok(!w.log.some((x) => x.startsWith("cannot")), w.log.join(", "));
});

// Seen in the window, 2026-12-26: an H.264 film stood for good at 67 s with
// 66.083 to 66.125 held, the first picture of a piece of two seconds
test("a piece given to the window before it tells that a removal is over is not cut off", async (t) => {
  const w = world(t);
  // long ago played is let go, and a jump out of what is held comes meanwhile
  w.video.currentTime = 60;
  w.video.dispatchEvent(new Event("timeupdate"));
  assert.equal(w.log.at(-1), "remove");
  w.video.currentTime = 150;
  w.video.dispatchEvent(new Event("seeking"));
  w.sb.over();
  w.piece("150 s");
  w.sb.tell();
  await soon();
  assert.deepEqual(w.sb.cut, [], w.log.join(", "));
  // and the buffer was reset after the removal, before the new place's first piece
  assert.deepEqual(w.log.slice(w.log.indexOf("remove")), ["remove", "abort", "append 150 s"]);
});

test("a jump while the window takes a piece of the old place ends that one, and the new place's follow", async (t) => {
  const w = world(t);
  w.piece("1 s");
  w.video.currentTime = 150;
  w.video.dispatchEvent(new Event("seeking"));
  assert.deepEqual(w.sb.cut, ["1 s"]);
  // its end is told while what was held is being removed: that goes on, and
  // another jump meanwhile ends nothing
  w.sb.tell();
  w.piece("150 s");
  assert.equal(w.log.at(-1), "remove all");
  w.video.currentTime = 160;
  w.video.dispatchEvent(new Event("seeking"));
  w.piece("160 s");
  assert.equal(w.log.at(-1), "remove all");
  w.sb.done();
  assert.equal(w.log.at(-1), "append 160 s");
  assert.deepEqual(w.sb.cut, ["1 s"]);
});

// Without it a jump to a key picture's own second began a second before it:
// the window made 30 pictures and threw them away (MoviesSeek, 121 and 141 ms)
test("pictures that begin after 0 in the file are given at their own time, and a jump reads from there", (t) => {
  const w = world(t, lagging);
  w.piece("1 s");
  assert.equal(w.log.at(-1), "append 1 s 1024 sooner");
  w.sb.done();
  w.video.currentTime = 150;
  w.video.dispatchEvent(new Event("seeking"));
  assert.equal(w.log.at(-1), `seek ${(150 + 1024 / 15360).toFixed(4)}`);
});

test("a film cut at its start, or with no edit list, is played as it is", () => {
  const s = [{ cts: 1024, duration: 512 }];
  assert.equal(lagOf([{ media_time: 1024 }], s), 1024);
  assert.equal(lagOf([{ media_time: 90000 }], s), 0);
  assert.equal(lagOf([{ media_time: -1 }, { media_time: 1024 }], s), 0);
  assert.equal(lagOf(undefined, s), 0);
  assert.equal(lagOf([{ media_time: 2 }], [{ cts: 2, duration: 1 }]), 0);
});

// Back 10 s and on again: the place was still held, its pieces were given
// again over the ones already played from, and the picture broke into grey
// blocks until the next key picture (2026-12-26, one such jump in 120)
test("a jump out of the stretch being read lets go of what is held before anything new is given", async (t) => {
  const w = world(t);
  w.piece("1 s");
  w.sb.done();
  // inside what is read on from: nothing is let go
  w.video.currentTime = 5;
  w.video.dispatchEvent(new Event("seeking"));
  assert.equal(w.log.at(-1), "append 1 s");
  w.video.currentTime = 150;
  w.video.dispatchEvent(new Event("seeking"));
  w.piece("150 s");
  assert.deepEqual(w.log.slice(-2), ["abort", "remove all"]);
  w.sb.done();
  assert.equal(w.log.at(-1), "append 150 s");
});

// Its first bytes are often here before the window has opened the source: they
// are asked for ahead of the tap. Read then, the film failed with an
// InvalidStateError and never started
test("a film whose first bytes are here before the source is open waits for it, and then starts", async (t) => {
  const w = world(t, { closed: true });
  await soon();
  assert.deepEqual(w.log, []);
  w.source.readyState = "open";
  w.source.dispatchEvent(new Event("sourceopen"));
  await soon();
  assert.deepEqual(w.log, ["read", "append head"]);
});

// The same for a film being converted (movies.js): its answer can take seconds,
// and the window can have closed the source meanwhile. That is told by the
// video's own error, which ends the stream; nothing is asked of the source
test("a conversion that answers after the source has closed asks nothing of it", async () => {
  const page = readFileSync(new URL("../../app/web/screens/movies/movies.js", import.meta.url), "utf8");
  const at = page.indexOf("function convertedStream("), body = page.slice(at, page.indexOf("\n}\n", at) + 2);
  assert.ok(at > 0 && body.includes("addSourceBuffer"), "the stream is where this test looks");
  const asked = [], said = [], threw = [];
  let answer;
  const source = Object.assign(new EventTarget(), { readyState: "closed", addSourceBuffer: () => { throw new DOMException("not open", "InvalidStateError"); } });
  const video = Object.assign(new EventTarget(), { currentTime: 0 });
  const ask = (a) => { asked.push(a.do); return a.do === "convert" ? new Promise((ok) => { answer = ok; }) : Promise.resolve(); };
  const make = new Function("ask", "trace", "window", "copying", "MediaSource", "ranges", "NEAR", "endsBy", "fetch", "base", `${body}; return convertedStream;`);
  const stream = make(ask, () => {}, { __movies: {} }, () => null, { isTypeSupported: () => true }, () => "", 0.1, () => false, () => new Promise(() => {}), "");
  const caught = (e) => threw.push(e.name);
  process.on("unhandledRejection", caught);
  const stop = stream(video, source, { id: "v" }, 0, (why) => said.push(why));
  assert.deepEqual(asked, []);
  source.readyState = "open";
  source.dispatchEvent(new Event("sourceopen"));
  assert.deepEqual(asked, ["convert"]);
  source.readyState = "closed";
  answer({ session: "s", mime: "video/mp4" });
  await soon();
  await soon();
  process.off("unhandledRejection", caught);
  assert.deepEqual(threw, []);
  // the error that closed it: said once, and the conversion is let go
  video.dispatchEvent(new Event("error"));
  assert.deepEqual(said, ["the window could not play this video"]);
  stop();
  assert.deepEqual(asked, ["convert", "convertStop"]);
});

// A film being converted, its device keeping two conversions: a jump on the
// heels of another ends the one that plays. That refusal was taken for the
// film's end: its length was cut to what was loaded, the jump landed there and
// not where it was sent, and the window's decoder failed (seen 2026-12-26:
// sent to 52.8 s, landed at 48.0 s, the film dead)
const converted = (t) => {
  const page = readFileSync(new URL("../../app/web/screens/movies/movies.js", import.meta.url), "utf8");
  const at = page.indexOf("function convertedStream("), body = page.slice(at, page.indexOf("\n}\n", at) + 2);
  const w = { asks: [], ends: 0, held: [], pieces: [] };
  const sb = Object.assign(new EventTarget(), { updating: false, timestampOffset: 0, abort() {}, remove() { w.held = []; },
    appendBuffer() { if (w.refuses) throw new DOMException("The object is in an invalid state.", "InvalidStateError"); const from = w.from; w.held = [[from, (w.held[0]?.[1] ?? from) + 2]]; } });
  // (Object.assign would read it once, now, with nothing held)
  Object.defineProperty(sb, "buffered", { get: () => { if (w.source.readyState === "closed") throw new DOMException("The object is in an invalid state.", "InvalidStateError"); return { length: w.held.length, start: (i) => w.held[i][0], end: (i) => w.held[i][1] }; } });
  const source = Object.assign(new EventTarget(), { readyState: "open", addSourceBuffer: () => sb, endOfStream() { w.ends++; this.readyState = "ended"; } });
  Object.assign(w, { sb, source });
  w.video = Object.assign(new EventTarget(), { currentTime: 0, readyState: 4, seeking: false });
  const ask = (a) => (a.do === "convert" ? new Promise((ok, no) => w.asks.push({ from: a.from, fail: no, answer: (session) => { w.from = a.from; ok({ session, mime: "video/mp4", offset: a.from }); } })) : Promise.resolve());
  const get = (url) => new Promise((ok) => w.pieces.push({ url, give: (status, text = "") => ok({ ok: status === 200, status, text: async () => text, arrayBuffer: async () => new ArrayBuffer(8) }) }));
  const names = ["ask", "trace", "window", "copying", "MediaSource", "ranges", "NEAR", "endsBy", "fetch", "base", "tracksOf", "hasLeading", "timesOf", "edgeAt", "ready", "joined", "performance"];
  const stop = new Function(...names, `${body}; return convertedStream;`)(ask, () => {}, { __movies: {} }, () => null, { isTypeSupported: () => true }, () => "", 0.1, () => false, get, "",
    () => ({}), () => false, () => ({ offset: 0 }), () => false, (p) => p, (a) => a, { now: () => performance.now() + 60000 })(w.video, source, { id: "v" }, 0, (...why) => { w.said = why; });
  t.after(stop);
  w.stop = stop;
  w.seek = (to) => { w.video.currentTime = to; w.video.dispatchEvent(new Event("seeking")); };
  w.next = async (status, text) => { for (let k = 0; k < 5 && !w.pieces.length; k++) await soon(); w.pieces.shift().give(status, text); await soon(); await soon(); };
  return w;
};
const playing = async (w) => { w.asks.shift().answer("one"); for (let k = 0; k < 4; k++) await w.next(200); assert.deepEqual(w.held, [[0, 8]]); };

test("a conversion ended for a jump's own is not the film's end", async (t) => {
  const w = converted(t);
  await playing(w);
  w.seek(100);
  assert.equal(w.asks[0].from, 100);
  await w.next(404, "no such session");
  assert.equal(w.ends, 0);
  // the jump gone back on meanwhile: the place is still loaded, but nothing
  // more of that stream comes, so one is begun there
  w.seek(3);
  w.asks.shift().answer("two");
  await soon();
  await soon();
  assert.deepEqual(w.asks.map((a) => a.from), [3]);
  assert.equal(w.said, undefined);
});

test("a conversion let go while nothing else was asked for is begun again, and the film's own end is its end", async (t) => {
  const w = converted(t);
  await playing(w);
  w.video.currentTime = 5;
  await w.next(404, "no such session");
  assert.equal(w.ends, 0);
  assert.deepEqual(w.asks.map((a) => a.from), [5]);
  w.asks.shift().answer("two");
  await soon();
  for (let k = 0; k < 3; k++) await w.next(200);
  await w.next(404, "the end");
  assert.equal(w.ends, 1);
});

// A box that goes while it converts: what was here was taken for the whole film
test("a conversion that breaks off is not the film's end: it goes on from another, asked for until there is one", async (t) => {
  const w = converted(t);
  await playing(w);
  w.video.currentTime = 1;
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = async () => { for (let k = 0; k < 4; k++) await new Promise((ok) => setImmediate(ok)); };
  w.pieces.shift().give(404, "connection lost");
  await turn();
  assert.deepEqual([w.ends, w.asks.length], [0, 0], "8 s are here: they play first");
  w.video.currentTime = 4;
  t.mock.timers.tick(500);
  await turn();
  for (let k = 0; k < 3; k++) {
    assert.deepEqual(w.asks.map((a) => a.from), [4]);
    w.asks.shift().fail("none of your boxes can now");
    await turn();
    assert.equal(w.asks.length, 0, "not at once");
    t.mock.timers.tick(2000);
    await turn();
  }
  w.asks.shift().answer("two");
  await turn();
  assert.match(w.pieces[0].url, /two/);
  assert.deepEqual([w.ends, w.said], [0, undefined]);
});

// The window refuses every piece with an InvalidStateError once its decoder has
// stopped, a moment before it tells of that: the film was given up for the
// refusal ("cannot play this file yet") and not begun again another way
test("a piece refused because the decoder stopped is told as the decoder's, not as the piece's", async (t) => {
  const w = converted(t);
  await playing(w);
  w.refuses = true;
  w.video.error = { message: "Media failed to decode" };
  await w.next(200);
  assert.deepEqual(w.said, ["the window could not play this video", true]);
});

// Closed before its source opened: the window tells of the opening afterwards all the same
test("a film closed before its source opened begins no conversion", () => {
  const page = readFileSync(new URL("../../app/web/screens/movies/movies.js", import.meta.url), "utf8");
  const at = page.indexOf("function convertedStream("), body = page.slice(at, page.indexOf("\n}\n", at) + 2), asked = [];
  const source = Object.assign(new EventTarget(), { readyState: "closed" });
  Object.defineProperty(source, "duration", { set() { asked.push("length"); } });
  const stop = new Function("ask", "trace", "window", "copying", `${body}; return convertedStream;`)((a) => { asked.push(a.do); return new Promise(() => {}); }, () => {}, { __movies: {} }, () => null)(
    Object.assign(new EventTarget(), { currentTime: 0 }), source, { id: "v", ms: 5000 }, 0, () => {});
  stop();
  source.dispatchEvent(new Event("sourceopen"));
  assert.deepEqual(asked, []);
});

// The decoder stopped while a piece went in: the window closes the source, whose
// buffer then answers nothing, and tells of the error only after the piece's end
for (const during of ["a piece", "the clearing before a jump", "the wait far enough ahead"]) {
  test(`a source closed during ${during} is asked nothing more, and the decoder's error is what is said`, async (t) => {
    const w = converted(t), threw = [];
    const caught = (e) => threw.push(String(e));
    process.on("unhandledRejection", caught);
    t.after(() => process.off("unhandledRejection", caught));
    await playing(w);
    const close = () => { w.source.readyState = "closed"; w.sb.updating = false; w.sb.dispatchEvent(new Event("updateend")); };
    if (during === "a piece") {
      w.sb.appendBuffer = () => { w.sb.updating = true; setTimeout(close, 5); };
      await w.next(200);
    } else if (during === "the clearing before a jump") {
      w.sb.remove = () => { w.sb.updating = true; setTimeout(close, 5); };
      w.seek(100);
      w.asks.shift().answer("two");
    } else {
      w.held = [[0, 60]];
      await w.next(200);
      close();
      await new Promise((ok) => setTimeout(ok, 520));
    }
    await new Promise((ok) => setTimeout(ok, 30));
    const pieces = w.pieces.length;
    w.video.dispatchEvent(new Event("seeking"));
    assert.deepEqual(threw, []);
    assert.equal(w.said, undefined);
    w.video.dispatchEvent(new Event("error"));
    assert.deepEqual(w.said, ["the window could not play this video", true]);
    assert.equal(w.pieces.length, pieces);
  });
}

// The jump asks for its conversion as it begins. Taken for one asked for ahead,
// its failure was asked again without a word (2026-12-26)
test("a conversion the jump asked for itself that fails is said; one asked for ahead of it is asked again", async (t) => {
  for (const early of [true, false]) {
    const w = converted(t);
    await playing(w);
    w.stop.ahead(100);
    // before the jump takes it, or after
    if (early) { w.asks.shift().fail("no room to convert"); await soon(); w.seek(100); } else { w.seek(100); w.asks.shift().fail("no room to convert"); }
    await soon();
    await soon();
    assert.equal(w.said?.[0], "no room to convert", early ? "failed before the jump" : "failed after it");
    assert.equal(w.asks.length, 0);
  }
  const w = converted(t);
  await playing(w);
  w.stop.prepare(100);
  w.seek(99.5);
  w.asks.shift().fail("no room to convert");
  await soon();
  await soon();
  assert.equal(w.said, undefined);
  assert.deepEqual(w.asks.map((a) => a.from), [99.5]);
});
