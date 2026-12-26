// The reader of a file played as it is (app/web/screens/photos/video.js),
// with a made-up file and a made-up window
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const code = readFileSync(new URL("../../app/web/screens/photos/video.js", import.meta.url), "utf8").replace(/^import .*$/gm, "").replace(/^export /gm, "");
const soon = () => new Promise((ok) => setTimeout(ok, 0));

const world = () => {
  const log = [];
  class Buffer extends EventTarget {
    updating = false;
    buffered = { length: 1, start: () => 0, end: () => 100 };
    appendBuffer(piece) { this.updating = true; this.piece = piece; }
    remove() { this.updating = this.removes = true; }
    abort() { if (this.updating && this.removes) throw new Error("InvalidStateError"); if (this.updating) log.push(`cut ${this.piece}`); else log.push("reset"); this.updating = false; this.piece = null; }
    end() { this.updating = this.removes = false; if (this.piece) log.push(`whole ${this.piece}`); this.piece = null; }
    say() { this.dispatchEvent(new Event("updateend")); }
  }
  const sb = new Buffer();
  const source = Object.assign(new EventTarget(), { readyState: "open", addSourceBuffer: () => sb });
  const video = Object.assign(new EventTarget(), { currentTime: 60, seeking: false, pause() {}, play: async () => {}, getAttribute: () => "", removeAttribute() {}, load() {} });
  const file = { setSegmentOptions() {}, start() {}, stop() {}, flush() {}, releaseUsedSamples() {}, getTrackSamplesInfo: () => [],
    initializeSegmentation: () => [{ user: sb, buffer: "head" }], seek: () => { log.push("read anew"); return { offset: 0, time: 60 }; }, appendBuffer: () => 1 };
  const names = ["createFile", "Log", "MP4BoxBuffer", "edgeAt", "endsBy", "joined", "NEAR", "withoutLeading", "window", "MediaSource", "fetch"];
  const play = new Function(...names, `${code}; return play;`)(() => file, {}, {}, () => false, () => false, () => "", 0.08, (p) => p,
    { MediaSource: true }, { isTypeSupported: () => true }, () => new Promise(() => {}));
  const stop = play(video, source, "photo:x", (why) => log.push(`cannot ${why}`));
  file.onReady({ videoTracks: [{ id: 1, type: "video", codec: "hvc1", timescale: 24, duration: 2880, nb_samples: 2880 }], audioTracks: [] });
  return { log, sb, video, file, stop };
};

// The window says that a removal is done (`updating`) a moment before its
// event says so. A piece it was given in between was cut off by the event's
// abort after its first picture and never read again: the film stood at that
// place for good (h264.mp4, jumps by hand, 2026-12-26)
test("a piece given between a removal's end and its event is whole", async () => {
  const { log, sb, video, file, stop } = world();
  sb.end(); sb.say();

  // what has long played is let go, and in the midst of that comes a jump
  video.dispatchEvent(new Event("timeupdate"));
  assert.ok(sb.updating);
  video.currentTime = 200;
  video.dispatchEvent(new Event("seeking"));
  sb.end();
  file.onSegment(1, sb, "piece", 1);
  sb.say();
  await soon();
  sb.end(); sb.say();
  assert.ok(log.includes("whole piece") && !log.some((x) => x.startsWith("cut")), log.join(", "));
  // and what comes after a jump follows a reset
  assert.ok(log.indexOf("reset") < log.indexOf("whole piece") && log.includes("reset"), log.join(", "));
  stop();
});

// The event of the update before a removal, told once that runs, is not the
// removal's: taken for it, the jump's abort threw in the midst of the removal
// and nothing of its place was ever read (h264.mp4 and hevc.mp4, the same day)
test("a jump while a removal runs is read, whatever event comes late", async () => {
  const { log, sb, video, stop } = world();
  sb.end();
  video.dispatchEvent(new Event("timeupdate"));
  assert.ok(sb.removes);
  sb.say();
  video.currentTime = 200;
  video.dispatchEvent(new Event("seeking"));
  assert.ok(log.includes("read anew"), log.join(", "));
  stop();
});
