// Playing a stored video, the same way on every system (photos.md,
// Browsing): its bytes come by ranges from the `photo:` scheme (the opening
// seconds from this device, the rest from storage), mp4box.js
// (vendor/mp4box) cuts them into fragments as they arrive, and those go to a
// MediaSource. Nothing is re-encoded. A video this window cannot play says
// so; it never fails silently.
"use strict";

// mp4box.js, loaded with the first video held, asked for ahead or played: a
// quarter of all the page would load at its start, for who opens no video.
// Its errors go to the file's own onError, which says so on the page; one it
// has no file for (its box parser on bytes that are not a video) is not
// printed: the file then fails to read, and that is said
let lib = null;
const mp4box = () => (lib ??= import("../../vendor/mp4box/mp4box.js").then((m) => {
  m.Log.error = (module, msg, isofile) => isofile?.onError?.(module, msg);
  return m;
}, (e) => { lib = null; throw e; }));
/// A video may be played soon: the press does not wait for mp4box.js (about 50 ms)
export function prepare() { mp4box().catch(() => {}); } // the video, played, says so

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
  prepare();
  early.set(url, fetch(url, { headers: { Range: `bytes=0-${CHUNK - 1}` } }).then(taken).catch(() => null));
  while (early.size > MOST_EARLY) early.delete(early.keys().next().value);
}

/// Play `url` in `video` (made with a MediaSource address by the caller).
/// `cannot(why)` when this window cannot play it; `turned(degrees)` when the
/// file's picture is turned and this window does not turn it itself (some
/// engines ignore the matrix in a MediaSource). Returns a stop function.
export function play(video, source, url, cannot, turned = () => {}) {
  return player(video, source, url).start(cannot, turned);
}

// The video tile a tap is most likely to open, made ready to play before it
// (photos.md, Browsing: what is near the screen is decoded ahead): its
// opening range read into a paused player whose window has its first picture
// decoded, so a tap only starts it. Starting the window's media engine and
// decoder from cold is most of a video's start; a held one has done it.
const held = new Map();
const MOST_HELD = 2;

const drop = (h) => { h.p.stop(); h.video.remove(); };

/// The window's player behind `video` let go now: its decoders, sound output
/// and MediaSource. A closed player left to the garbage collector kept them
/// all running (WebKitGTK: about 10 threads and 40 MB each, never collected).
export function release(video) {
  const src = video.getAttribute("src");
  video.pause();
  video.removeAttribute("src");
  video.load();
  if (src?.startsWith("blob:")) URL.revokeObjectURL(src);
}

/// Hold `url`, paused, until `takeHeld` or newer holds, in the `{ video, source }`
/// `make()` gives (the video with the source's address and in the page, so
/// the window readies its picture).
export function hold(url, make) {
  if (held.has(url)) return;
  const { video, source } = make();
  held.set(url, { video, source, p: player(video, source, url) });
  while (held.size > MOST_HELD) {
    const [old, h] = held.entries().next().value;
    held.delete(old);
    drop(h);
  }
}

/// Every held player and early range let go (a lock: none of it shows now).
export function letGo() {
  for (const h of held.values()) drop(h);
  held.clear();
  early.clear();
}

/// The held player of `url`, if there is one, no longer held: its `video`
/// and `source`, and `start(cannot, turned)` that plays it, as `play` does.
export function takeHeld(url) {
  const h = held.get(url);
  if (!h) return null;
  held.delete(url);
  return { video: h.video, source: h.source, start: h.p.start };
}

function player(video, source, url) {
  // until start: what the file said, told once there is someone to tell
  let waiting = true, cannot = null, turned = null, why = null, turnedBy = 0;
  // the file's reader once mp4box is here, and what it tells
  let file = null;
  const on = {};
  const reader = mp4box().then((m) => { file = Object.assign(m.createFile(), on); return m; });
  reader.catch(() => {}); // the first read awaits it and says so
  const buffers = [];
  let next = 0, total = Infinity, fetching = false, stopped = false, ready = false, failed = false;
  const fail = (w) => { if (failed || stopped) return; failed = true; stop(); if (waiting) why = w; else cannot(w); };
  const tellTurned = (d) => { if (waiting) turnedBy = d; else turned(d); };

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
  const range = (at) => {
    const next = Math.min(Infinity, ...kept.map((x) => x.at).filter((a) => a > at));
    return fetch(url, { headers: { Range: `bytes=${at}-${Math.min(at + CHUNK, next) - 1}` } }).then(taken);
  };
  let first = (early.get(url) ?? Promise.resolve(null)).then((got) => got ?? range(0));
  early.delete(url);
  first.catch(() => {});

  // What was read before the index was, kept: a file whose index comes after
  // its media (a phone's) is read from its start, then from its index at the
  // end, then from its start again, and its last range would run over the
  // index. Those bytes come from here, not from the scheme again: a request
  // and the bytes of a range that were already here.
  const kept = [];
  const fromKept = (at) => {
    const k = total !== Infinity && kept.find((x) => at >= x.at && at < x.at + x.ab.byteLength);
    return k ? { status: 206, range: `bytes ${at}-${k.at + k.ab.byteLength - 1}/${total}`, ab: k.ab.slice(at - k.at) } : null;
  };

  async function pump() {
    if (fetching || stopped || failed || next >= total) return;
    // held: its opening range only
    if (waiting && next > 0) return;
    if (ready && ahead() > AHEAD && !video.seeking) return;
    fetching = true;
    const at = next;
    try {
      const r = await (at === 0 && first ? first : fromKept(at) ?? range(at));
      if (at === 0) phase("bytes");
      const { MP4BoxBuffer } = await reader;
      // before the index is known, what is read is kept (at most the opening range and the index)
      if (!ready && r.status === 206 && kept.length < 3 && !kept.some((x) => x.at === at)) kept.push({ at, ab: r.ab });
      // the opening range is let go once the index is read and the reading is past it
      if (ready && kept[0]?.at === 0 && at >= kept[0].ab.byteLength) kept.shift();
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

  on.onError = (_, msg) => fail(msg ?? "the file does not read as a video");
  // the first media the window holds, and from when (for the walk's note)
  let started = false;
  const atFirstFrame = () => {
    if (started || !buffers.length) return;
    const from = Math.max(...buffers.map((b) => { try { return b.buffered.length ? b.buffered.start(0) : Infinity; } catch { return Infinity; } }));
    if (!Number.isFinite(from)) return;
    started = true;
    phase("buffered");
    phases.from = Math.round(from * 1000);
  };
  // when each step of starting happened, for the walk's note
  const t0 = performance.now();
  const phases = {};
  const phase = (name) => { phases[name] ??= Math.round(performance.now() - t0); };
  video.addEventListener("playing", () => phase("playing"), { once: true });

  on.onReady = (info) => {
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
        if (!done) tellTurned(deg);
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
      for (const t of tracks) {
        const sb = source.addSourceBuffer(mime(t));
        sb.queue = [];
        // an update that ends after the video was let go (its buffers no
        // longer the window's: reading them throws) is nothing to act on
        sb.addEventListener("updateend", () => { if (stopped) return; atFirstFrame(); feed(sb); });
        sb.addEventListener("error", () => fail("the window refused part of the video"));
        buffers.push(sb);
        file.setSegmentOptions(t.id, sb, { nbSamples, rapAlignement: true });
      }
      for (const seg of file.initializeSegmentation("per-track")) { seg.user.queue.push(seg.buffer); feed(seg.user); }
    } catch (e) { fail(String(e)); return; }
    ready = true;
    file.start();
    if (!waiting) video.play?.().catch(() => {});
  };
  on.onSegment = (id, sb, buffer, sampleNumber) => {
    sb.queue.push(buffer);
    feed(sb);
    file.releaseUsedSamples(id, sampleNumber);
  };

  // a seek inside what the window holds, in the stretch still being read
  // on from (feeding from `from`), needs nothing: reading the keyframe
  // before it again would only fetch and append what is already there
  let from = 0;
  const holds = (t) => buffers.every((sb) => {
    const b = sb.buffered;
    for (let i = 0; i < b.length; i++) if (b.start(i) <= Math.min(t, from) + 0.1 && Math.max(t, from) < b.end(i)) return true;
    return false;
  });
  // a seek elsewhere reads from the keyframe before it
  const seeking = () => {
    if (!ready || stopped || holds(video.currentTime)) return;
    for (const sb of buffers) sb.queue.length = 0;
    const { offset, time } = file.seek(video.currentTime, true);
    from = time ?? video.currentTime;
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
    file?.stop();
    video.removeEventListener("seeking", seeking);
    video.removeEventListener("timeupdate", trim);
    release(video);
  }
  source.addEventListener("sourceopen", () => phase("open"), { once: true });
  if (source.readyState === "open") pump();
  else source.addEventListener("sourceopen", pump, { once: true });
  const start = (c, t = () => {}) => {
    cannot = c;
    turned = t;
    waiting = false;
    phase("start");
    window.__videoPhases = phases;
    if (why) { cannot(why); return stop; }
    if (turnedBy) turned(turnedBy);
    if (ready) video.play?.().catch(() => {});
    pump();
    return stop;
  };
  return { start, stop };
}
