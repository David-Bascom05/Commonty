// Playing a stored video, the same way on every system (photos.md,
// Browsing): its bytes come by ranges from the `photo:` scheme (the opening
// seconds from this device, the rest from storage), mp4box.js
// (vendor/mp4box) cuts them into fragments as they arrive, and those go to a
// MediaSource. Nothing is re-encoded. A video this window cannot play says
// so; it never fails silently.
"use strict";

import { createFile, Log, MP4BoxBuffer } from "../../vendor/mp4box/mp4box.js";

// mp4box.js's errors go to the file's own onError, which says so on the
// page; one it has no file for (its box parser on bytes that are not a
// video) is not printed: the file then fails to read, and that is said
Log.error = (module, msg, isofile) => isofile?.onError?.(module, msg);

// how much is asked for at once, and kept ahead of what plays
const CHUNK = 1 << 20;
const AHEAD = 20;
const BEHIND = 30;

// how far a track's matrix turns its picture, in degrees as CSS turns them
export function turn(matrix) {
  if (!matrix || matrix.length < 2) return 0;
  const deg = Math.round(Math.atan2(matrix[1], matrix[0]) * 180 / Math.PI);
  return ((deg % 360) + 360) % 360;
}

// The opening range of the videos on screen, asked for before a tap (photos.md,
// Browsing: what is near the screen is fetched ahead), so opening one starts
// from bytes already here. A few at once, the oldest let go.
const early = new Map();
const MOST_EARLY = 8;
const taken = (r) => r.arrayBuffer().then((ab) => ({ status: r.status, range: r.headers.get("content-range"), ab }));
export function ahead(url) {
  if (early.has(url)) return;
  early.set(url, fetch(url, { headers: { Range: `bytes=0-${CHUNK - 1}` } }).then(taken).catch(() => null));
  while (early.size > MOST_EARLY) early.delete(early.keys().next().value);
}

/// Play `url` in `video` (made with a MediaSource address by the caller).
/// `cannot(why)` when this window cannot play it; `turned(degrees)` when the
/// file's picture is turned and this window does not turn it itself (some
/// engines ignore the matrix in a MediaSource). Returns a stop function.
export function play(video, source, url, cannot, turned = () => {}) {
  const file = createFile();
  const buffers = [];
  let next = 0, total = Infinity, fetching = false, stopped = false, ready = false, failed = false;
  const fail = (why) => { if (failed || stopped) return; failed = true; stop(); cannot(why); };

  // each track's SourceBuffer takes its segments one after another
  const feed = (sb) => {
    if (sb.updating || !sb.queue.length || source.readyState !== "open") return;
    try { sb.appendBuffer(sb.queue.shift()); } catch (e) { fail(String(e)); }
  };
  const ahead = () => {
    let end = 0;
    for (const sb of buffers) {
      const b = sb.buffered;
      for (let i = 0; i < b.length; i++) if (b.start(i) <= video.currentTime + 0.5 && b.end(i) > video.currentTime) end = Math.max(end, b.end(i));
    }
    return end - video.currentTime;
  };

  // the opening range: fetched ahead from the grid, else asked for at once,
  // while the MediaSource opens
  const range = (at) => fetch(url, { headers: { Range: `bytes=${at}-${at + CHUNK - 1}` } }).then(taken);
  let first = (early.get(url) ?? Promise.resolve(null)).then((got) => got ?? range(0));
  early.delete(url);
  first.catch(() => {});

  async function pump() {
    if (fetching || stopped || failed || next >= total) return;
    if (ready && ahead() > AHEAD && !video.seeking) return;
    fetching = true;
    const at = next;
    try {
      const r = await (at === 0 && first ? first : range(at));
      if (at === 0) phase("bytes");
      first = null;
      if (r.status !== 206) throw new Error(`the video's bytes did not come (${r.status})`);
      const whole = /\/(\d+)$/.exec(r.range ?? "");
      if (whole) total = Number(whole[1]);
      const ab = r.ab;
      if (stopped || at !== next) { fetching = false; queueMicrotask(pump); return; }
      const end = at + ab.byteLength;
      next = file.appendBuffer(MP4BoxBuffer.fromArrayBuffer(ab, at), end >= total) ?? end;
      if (end >= total && next >= total) {
        file.flush();
        // read to its end and still no movie in it
        if (!ready) { fetching = false; fail("the file does not read as a video"); return; }
      }
    } catch (e) { fetching = false; fail(String(e)); return; }
    fetching = false;
    queueMicrotask(pump);
  }

  file.onError = (_, msg) => fail(msg ?? "the file does not read as a video");
  // the first media the window holds, and from when
  let started = false;
  const atFirstFrame = () => {
    if (started || !buffers.length) return;
    const from = Math.max(...buffers.map((b) => (b.buffered.length ? b.buffered.start(0) : Infinity)));
    if (!Number.isFinite(from)) return;
    started = true;
    phase("buffered");
    phases.from = Math.round(from * 1000);
  };
  // when each step of starting happened, for the walk's note
  const t0 = performance.now();
  const phases = (window.__videoPhases = {});
  const phase = (name) => { phases[name] ??= Math.round(performance.now() - t0); };
  video.addEventListener("playing", () => phase("playing"), { once: true });

  file.onReady = (info) => {
    phase("ready");
    const fps = (t) => (t.nb_samples && t.duration ? t.nb_samples / (t.duration / t.timescale) : 30);
    const videoTrack = info.videoTracks?.[0];
    if (!videoTrack) { fail("no picture in this file"); return; }
    const deg = turn(videoTrack.matrix);
    if (deg) {
      // once the window knows the picture's size (WebKit's MediaSource can say
      // its metadata is loaded before it has one, and tells a size by resize)
      const check = () => {
        if (!video.videoWidth || !video.videoHeight) return false;
        const wide = (w, h) => w > h;
        const quarter = deg === 90 || deg === 270;
        // a quarter turn the window made shows as swapped sides
        const done = quarter && wide(video.videoWidth, video.videoHeight) !== wide(videoTrack.track_width ?? videoTrack.video?.width, videoTrack.track_height ?? videoTrack.video?.height);
        if (!done) turned(deg);
        return true;
      };
      if (!check()) {
        const later = () => { if (check()) { video.removeEventListener("resize", later); video.removeEventListener("loadedmetadata", later); } };
        video.addEventListener("resize", later);
        video.addEventListener("loadedmetadata", later);
      }
    }
    const mime = (t) => `${t.type === "audio" ? "audio" : "video"}/mp4; codecs="${t.codec}"`;
    if (!window.MediaSource || !MediaSource.isTypeSupported(mime(videoTrack))) { fail(`this window cannot play ${videoTrack.codec}`); return; }
    // the sound, when the window can play it; else the picture alone
    const tracks = [videoTrack, ...(info.audioTracks ?? []).slice(0, 1).filter((t) => MediaSource.isTypeSupported(mime(t)))];
    // segments of about a second, so the first is whole after few bytes and plays at once
    const nbSamples = Math.max(8, Math.round(fps(videoTrack)));
    try {
      if (info.duration && info.timescale) source.duration = info.duration / info.timescale;
      // a phone's video with B-frames shows its first picture a little after
      // 0, and the window waited at that gap before playing: every track is
      // moved back by it, so the first picture is at 0 (no seek: seeking
      // before the first frame hung WebKit's MediaSource)
      const samples = file.getTrackById(videoTrack.id)?.samples ?? [];
      const firstShown = samples.length ? Math.min(...samples.slice(0, 16).map((x) => x.cts)) / (samples[0].timescale || videoTrack.timescale) : 0;
      phases.shift = Math.round(firstShown * 1000);
      for (const t of tracks) {
        const sb = source.addSourceBuffer(mime(t));
        if (firstShown > 0 && firstShown < 1) sb.timestampOffset = -firstShown;
        sb.queue = [];
        sb.addEventListener("updateend", () => { atFirstFrame(); feed(sb); });
        sb.addEventListener("error", () => fail("the window refused part of the video"));
        buffers.push(sb);
        file.setSegmentOptions(t.id, sb, { nbSamples, rapAlignement: true });
      }
      for (const seg of file.initializeSegmentation("per-track")) { seg.user.queue.push(seg.buffer); feed(seg.user); }
    } catch (e) { fail(String(e)); return; }
    ready = true;
    file.start();
    video.play?.().catch(() => {});
  };
  file.onSegment = (id, sb, buffer, sampleNumber) => {
    sb.queue.push(buffer);
    feed(sb);
    file.releaseUsedSamples(id, sampleNumber);
  };

  // what every track holds at `t`: a seek there needs nothing read again
  const held = (t) => buffers.length > 0 && buffers.every((sb) => {
    const b = sb.buffered;
    for (let i = 0; i < b.length; i++) if (b.start(i) <= t && t < b.end(i)) return true;
    return false;
  });
  // a seek reads from the keyframe before it, unless what it lands on is here
  const seeking = () => {
    if (!ready || stopped || held(video.currentTime)) return;
    for (const sb of buffers) sb.queue.length = 0;
    const { offset } = file.seek(video.currentTime, true);
    next = offset;
    file.start();
    pump();
  };
  // what has played long ago leaves the window's memory
  const trim = () => {
    for (const sb of buffers) {
      if (sb.updating || !sb.buffered.length) continue;
      const from = sb.buffered.start(0), to = video.currentTime - BEHIND;
      if (to > from + 1) { try { sb.remove(from, to); } catch { /* a remove is only tidying */ } }
    }
    pump();
  };
  video.addEventListener("seeking", seeking);
  video.addEventListener("timeupdate", trim);
  video.addEventListener("error", () => fail("the window could not play this video"));

  function stop() {
    stopped = true;
    file.stop();
    video.removeEventListener("seeking", seeking);
    video.removeEventListener("timeupdate", trim);
  }
  source.addEventListener("sourceopen", () => phase("open"), { once: true });
  if (source.readyState === "open") pump();
  else source.addEventListener("sourceopen", pump, { once: true });
  return stop;
}
