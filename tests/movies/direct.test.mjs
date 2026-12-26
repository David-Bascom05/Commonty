// The reader of films played as they are (app/web/screens/photos/video.js) on
// a stand-in for the window's buffer and for the file's index, so the order of
// the window's steps is chosen here and not by a machine's speed:
//   node --test tests/movies/direct.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/photos/video.js", import.meta.url), "utf8");
const from = text.indexOf("function player(");
const code = text.slice(from, text.indexOf("\n}\n", from) + 2);
assert.ok(from > 0 && code.includes("const seeking = ()"), "the reader is where this test looks");

const lagFrom = text.indexOf("export function lagOf(");
const lagOf = new Function(`${text.slice(lagFrom + 7, text.indexOf("\n}\n", lagFrom) + 2)}; return lagOf;`)();

const soon = () => new Promise((ok) => setTimeout(ok, 0));

// a film whose pictures begin 1000 of 15360 ticks after 0, as its edit list says
const lagging = { edits: [{ segment_duration: 0, media_time: 1024 }], timescale: 15360, samples: [{ cts: 1024, duration: 512, timescale: 15360 }] };

function world(t, { edits, timescale = 24, samples = [] } = {}) {
  const log = [];
  // the window's buffer. It says that an update is over (`updating`) a moment
  // before it tells of it (`updateend`): `over` and `tell` are those two steps
  class Buffer extends EventTarget {
    updating = false; cut = [];
    get buffered() { return { length: 1, start: () => 0, end: () => 100 }; }
    appendBuffer(piece) { assert.ok(!this.updating); this.updating = true; this.piece = piece; log.push(`append ${piece}`); }
    remove(from, to) { assert.ok(!this.updating); this.updating = true; this.piece = null; log.push(to === Infinity ? "remove all" : "remove"); }
    abort() {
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
  const source = Object.assign(new EventTarget(), { readyState: "open", addSourceBuffer: () => sb });
  const video = Object.assign(new EventTarget(), { currentTime: 0, seeking: false });
  const track = { id: 1, codec: "avc1.640028", type: "video", timescale, nb_samples: 240, duration: 10 * timescale, edits };
  const file = { setSegmentOptions() {}, initializeSegmentation: () => [{ user: sb, buffer: "head" }], getTrackSamplesInfo: () => samples, getTrackById: (id) => id, getTrackDuration: () => 1000,
    seekTrack: (at) => { log.push(`seek ${at.toFixed(4)}`); return { offset: 0, time: at }; },
    releaseUsedSamples() {}, start() {}, stop() {}, seek: (at) => ({ offset: 0, time: at }) };
  const names = ["lagOf", "sooner", "createFile", "NEAR", "edgeAt", "endsBy", "joined", "withoutLeading", "leads", "turn", "early", "taken", "fetch", "window", "MediaSource", "release", "CHUNK", "AHEAD", "BEHIND", "MP4BoxBuffer"];
  const engine = { isTypeSupported: () => true };
  const make = new Function(...names, `${code}; return player;`);
  // (its bytes never come: the pieces are given by hand)
  const p = make(lagOf, (x, by) => `${x} ${by} sooner`, () => file, 0.1, () => false, () => false, null, (x) => x, () => false, () => 0, new Map(), null, () => new Promise(() => {}), { MediaSource: engine }, engine, () => {}, 1, 20, 30, null)(video, source, "film");
  const stop = p.start((why) => log.push(`cannot ${why}`));
  t.after(stop);
  file.onReady({ videoTracks: [track], duration: 240, timescale: 24 });
  sb.done();
  return { sb, video, log, piece: (name) => file.onSegment(1, sb, name, 1) };
}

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
