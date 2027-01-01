// Playing a stored video, the same way on every system (photos.md,
// Browsing): its bytes come by ranges from the `photo:` scheme (the opening
// seconds from this device, the rest from storage), mp4box.js
// (vendor/mp4box) cuts them into fragments as they arrive, and those go to a
// MediaSource. Nothing is re-encoded. A video this window cannot play says
// so; it never fails silently.
"use strict";

import { createFile, Log, MP4BoxBuffer } from "../../vendor/mp4box/mp4box.js";
import { edgeAt, endsBy, joined, NEAR, sooner, withoutLeading } from "./pieces.js";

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

// whether a key picture of a track is followed by pictures shown before it
function leads(samples = []) {
  let key = null;
  for (const s of samples) {
    if (s.is_sync) key = s;
    else if (key && s.cts < key.cts) return true;
    else key = null;
  }
  return false;
}

// How many ticks after 0 a track's first picture is in the file, where its edit
// list says that the film begins there. (One that begins later still is a film
// cut at its start: played whole, as ever; and ticks too coarse to decode the
// first pictures closer together leave it as it is)
export function lagOf(edits, samples = []) {
  const at = edits?.length === 1 ? edits[0].media_time : 0;
  return at > 0 && samples[0]?.duration >= 16 && at <= samples[0].cts ? at : 0;
}

// The opening range of the videos on screen, asked for before a tap (photos.md,
// Browsing: what is near the screen is fetched ahead), so opening one starts
// from bytes already here. A few at once, the oldest let go.
const early = new Map();
const MOST_EARLY = 8;
const taken = (r) => r.arrayBuffer().then((ab) => ({ status: r.status, range: r.headers.get("content-range"), ab }));
export function ahead(url) {
  if (early.has(url)) return;
  early.set(url, fetch(url, { headers: { Range: `bytes=0-${CHUNK - 1}` } }).then(taken).catch(() => null)); // asked for again, and said, when it is played
  while (early.size > MOST_EARLY) early.delete(early.keys().next().value);
}

/// Play `url` in `video` (made with a MediaSource address by the caller).
/// `cannot(why)` when this window cannot play it; `turned(degrees)` when the
/// file's picture is turned and this window does not turn it itself (some
/// engines ignore the matrix in a MediaSource). Returns a stop function.
/// `sound`: which of its soundtracks, counted from 0.
export function play(video, source, url, cannot, turned = () => {}, sound = 0) {
  return player(video, source, url, sound).start(cannot, turned);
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

function player(video, source, url, sound = 0) {
  // until start: what the file said, told once there is someone to tell
  let waiting = true, cannot = null, turned = null, why = null, turnedBy = 0;
  const file = createFile();
  const buffers = [];
  let next = 0, total = Infinity, fetching = false, stopped = false, ready = false, failed = false;
  // `decoder`: the window's decoder stopped at it, though its kind is one it plays
  const fail = (w, decoder = false) => { if (failed || stopped) return; failed = true; stop(); if (waiting) why = w; else cannot(w, decoder); };
  const tellTurned = (d) => { if (waiting) turnedBy = d; else turned(d); };

  // the picture's own buffer, and whether its next segment is the first after a jump
  let picture = null, jumped = false, openGroups = false;
  // each track's ticks a second, for pieces.js
  let times = null;
  // the picture's track, and how many ticks late it is in the file (lagOf)
  let pictures = 0, lag = 0;

  // the place of the last jump the video told of
  let toldOf = 0;
  const within = (b, t) => { for (let i = 0; i < b.length; i++) if (b.start(i) <= t + NEAR && t < b.end(i)) return true; return false; };
  // each track's SourceBuffer takes its segments one after another
  const feed = (sb) => {
    if (sb.updating || !sb.queue.length || source.readyState === "closed") return;
    // a jump just made and not told of yet (seeking): what is queued is for the
    // place left, and the window would take it for the picture it waits for
    if (video.seeking && video.currentTime !== toldOf && !within(sb.buffered, video.currentTime)) return;
    // what a jump waits for can come with the next segment: together, then (pieces.js)
    if (times && !within(sb.buffered, video.currentTime) && edgeAt(sb.queue[0], times, video.currentTime)) {
      if (sb.queue.length > 1) sb.queue.splice(0, 2, joined(sb.queue[0], sb.queue[1]));
      else if (next < total) return;
    }
    // here and not when the update before tells that it has ended: the window
    // tells it a moment after it has, and a piece given to it in between was
    // then cut off after its first picture, and never read again
    if (sb.resets) { sb.resets = false; sb.abort(); }
    try { sb.appendBuffer(sb.queue.shift()); } catch (e) { fail(String(e)); }
  };
  // The film is read and the window has all of it: it is told so, and plays to
  // its last picture. (It waited there for good for what never came, where
  // the file says it lasts longer than its picture does: subtitles past it)
  const ends = () => {
    if (!ready || stopped || next < total || source.readyState !== "open" || buffers.some((sb) => sb.updating || sb.queue.length)) return;
    source.endOfStream();
  };
  // how far the reading has come. (What the buffers hold does not say: with
  // the sound there from an earlier jump and the picture not, the reading
  // stopped short of the hole, and the film stood at it for good)
  let readTo = 0;

  // the opening range: fetched ahead from the grid, else asked for at once,
  // while the MediaSource opens
  const range = (at) => {
    const next = Math.min(Infinity, ...kept.map((x) => x.at).filter((a) => a > at));
    return fetch(url, { headers: { Range: `bytes=${at}-${Math.min(at + CHUNK, next) - 1}` } }).then(taken);
  };
  let first = (early.get(url) ?? Promise.resolve(null)).then((got) => got ?? range(0));
  early.delete(url);
  first.catch(() => {}); // said by the pump, which waits for it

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
    // before the window has opened the source it takes no buffer and no length:
    // sourceopen comes here again. (What is asked for at once is, all the same)
    if (source.readyState === "closed") return;
    // held: its opening range only
    if (waiting && next > 0) return;
    if (ready && readTo - video.currentTime > AHEAD && !video.seeking) return;
    fetching = true;
    const at = next;
    try {
      const r = await (at === 0 && first ? first : fromKept(at) ?? range(at));
      if (at === 0) phase("bytes");
      // before the index is known, what is read is kept (at most the opening range and the index)
      if (!ready && r.status === 206 && kept.length < 3 && !kept.some((x) => x.at === at)) kept.push({ at, ab: r.ab });
      // the opening range is let go once the index is read and the reading is past it
      if (ready && kept[0]?.at === 0 && at >= kept[0].ab.byteLength) kept.shift();
      first = null;
      // no box answered: what is here plays on, and the part is asked for again
      if (r.status === 503) { fetching = false; setTimeout(pump, 1000); return; }
      if (r.status !== 206) throw new Error(`the video's bytes did not come (${r.status})`);
      const whole = /\/(\d+)$/.exec(r.range ?? "");
      if (whole) total = Number(whole[1]);
      const ab = r.ab;
      if (stopped || at !== next) { fetching = false; queueMicrotask(pump); return; }
      const end = at + ab.byteLength;
      // (told that a range is the file's last, mp4box.js makes each picture in
      // it a segment of its own; flush, below, ends the file)
      next = file.appendBuffer(MP4BoxBuffer.fromArrayBuffer(ab, at)) ?? end;
      if (end >= total && next >= total) {
        file.flush();
        for (const sb of buffers) feed(sb);
        ends();
        // read to its end and still no movie in it
        if (!ready) { fetching = false; fail("the file does not read as a video"); return; }
      }
    } catch (e) { fetching = false; fail(String(e)); return; }
    fetching = false;
    queueMicrotask(pump);
  }

  file.onError = (_, msg) => fail(msg ?? "the file does not read as a video");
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
    const spoken = info.audioTracks?.[sound] ?? info.audioTracks?.[0];
    const tracks = [videoTrack, ...(spoken && MediaSource.isTypeSupported(mime(spoken)) ? [spoken] : [])];
    // segments of about a second, so the first is whole after few bytes and plays at once
    const nbSamples = Math.max(8, Math.round(fps(videoTrack)));
    try {
      if (info.duration && info.timescale) source.duration = info.duration / info.timescale;
      for (const t of tracks) {
        const sb = source.addSourceBuffer(mime(t));
        sb.queue = [];
        // an update that ends after the video was let go (its buffers no
        // longer the window's: reading them throws) is nothing to act on
        sb.addEventListener("updateend", () => {
          // (the piece a jump cut off tells its end while the removal after it goes on)
          if (!sb.updating) sb.removing = false;
          if (stopped) return;
          atFirstFrame();
          feed(sb);
          ends();
        });
        sb.addEventListener("error", () => fail("the window refused part of the video"));
        buffers.push(sb);
        picture ??= sb;
        file.setSegmentOptions(t.id, sb, { nbSamples, rapAlignement: true });
      }
      for (const seg of file.initializeSegmentation("per-track")) { seg.user.queue.push(seg.buffer); feed(seg.user); }
    } catch (e) { fail(String(e)); return; }
    times = new Map(tracks.map((t) => [t.id, { ticks: t.timescale }]));
    pictures = videoTrack.id;
    lag = lagOf(videoTrack.edits, file.getTrackSamplesInfo(pictures));
    openGroups = /^avc/.test(videoTrack.codec) && leads(file.getTrackSamplesInfo(videoTrack.id));
    ready = true;
    file.start();
    if (!waiting) video.play?.().catch(() => {}); // not let play by itself: its button does
  };
  file.onSegment = (id, sb, buffer, sampleNumber) => {
    // a jump begins with nothing its decoder cannot make (pieces.js)
    const first = sb === picture && jumped;
    if (first) jumped = false;
    const piece = first ? withoutLeading(buffer) : buffer;
    sb.queue.push(sb === picture && lag ? sooner(piece, lag) : piece);
    feed(sb);
    const last = file.getTrackSamplesInfo(id)[sampleNumber - 1];
    if (last) readTo = Math.max(readTo, (last.cts - (id === pictures ? lag : 0)) / last.timescale);
    file.releaseUsedSamples(id, sampleNumber);
  };

  // a seek inside what the window holds, in the stretch still being read
  // on from (feeding from `from`), needs nothing: reading the keyframe
  // before it again would only fetch and append what is already there
  let from = 0;
  const holds = (t) => buffers.every((sb) => {
    const b = sb.buffered;
    for (let i = 0; i < b.length; i++) if (b.start(i) <= Math.min(t, from) + NEAR && Math.max(t, from) < b.end(i)) return true;
    return false;
  });
  // where in the file the reading begins for a place: each track at its own time
  const placeOf = (t) => {
    if (!lag) return file.seek(t, true);
    let offset = Infinity, time = Infinity;
    for (const [id, { ticks }] of times) {
      const trak = file.getTrackById(id), later = id === pictures ? lag / ticks : 0;
      if (t + later > file.getTrackDuration(trak)) continue;
      const got = file.seekTrack(t + later, true, trak);
      offset = Math.min(offset, got.offset);
      time = Math.min(time, got.time - later);
    }
    return offset === Infinity ? file.seek(t, true) : { offset, time };
  };
  // a seek elsewhere reads from the keyframe before it
  const seeking = () => {
    toldOf = video.currentTime;
    if (!ready || stopped) return;
    if (!lost && holds(video.currentTime)) { pump(); return; }
    lost = false;
    for (const sb of buffers) {
      sb.queue.length = 0;
      // what comes next is no continuation of what came last: without this the
      // window (WebKitGTK 2.52) now and then dropped the first second of sound
      // after a jump back, and waited there for good. While it removes, which
      // no abort may end, before the next piece (feed)
      if (sb.removing) sb.resets = true;
      // told that the film is over, the window aborts nothing until a removal
      // or a piece opens it again
      else if (source.readyState === "ended") {
        if (sb.buffered.length) { sb.remove(0, Infinity); sb.removing = sb.resets = true; }
      } else if (source.readyState === "open") {
        sb.abort();
        // The place is read anew, and what the window still held of it goes
        // first: given over pictures it plays from, the new ones left its
        // decoder without their key picture, grey blocks until the next (one
        // jump back and on again in 120). Here and not before the jump: with
        // nothing held, a jump to where it already was set its clock wrong
        if (sb.buffered.length) { sb.remove(0, Infinity); sb.removing = true; }
      }
    }
    const { offset, time } = placeOf(video.currentTime);
    readTo = from = time ?? video.currentTime;
    next = offset;
    jumped = true;
    file.start();
    pump();
  };
  // what `fresh` let go is read anew by the jump, wherever it then goes
  let lost = false;
  // Before a jump to where what the window holds ends (pieces.js, endsBy):
  // that end is let go. Of an H.264 film with open groups of pictures: what the
  // window holds is let go, so the jump is read anew and begins as above. The
  // window begins a jump inside what it holds by itself, at a key picture
  // with the ones shown before it behind it, which its decoder cannot make
  const fresh = async (t) => {
    if (!ready || stopped || !(openGroups || buffers.some((sb) => endsBy(sb.buffered, t)))) return;
    lost = true;
    for (const sb of buffers) sb.queue.length = 0;
    file.stop();
    for (const sb of buffers) {
      while (sb.updating) await new Promise((ok) => sb.addEventListener("updateend", ok, { once: true }));
      if (stopped || source.readyState === "closed") return;
      if (sb.buffered.length) { if (openGroups) sb.remove(0, Infinity); else sb.remove(Math.max(0, t - 1), t + 1); sb.removing = true; while (sb.updating) await new Promise((ok) => sb.addEventListener("updateend", ok, { once: true })); }
    }
  };
  // what has played long ago leaves the window's memory
  const trim = () => {
    for (const sb of buffers) {
      if (source.readyState === "ended") break; // nothing more comes that needs the room
      if (sb.updating || !sb.buffered.length) continue;
      const from = sb.buffered.start(0), to = video.currentTime - BEHIND;
      if (to > from + 1) { try { sb.remove(from, to); sb.removing = true; } catch { /* a remove is only tidying */ } }
    }
    pump();
  };
  video.addEventListener("seeking", seeking);
  video.addEventListener("timeupdate", trim);
  video.addEventListener("error", () => fail("the window could not play this video", true));

  function stop() {
    stopped = true;
    file.stop();
    video.removeEventListener("seeking", seeking);
    video.removeEventListener("timeupdate", trim);
    release(video);
  }
  stop.fresh = fresh;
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
    if (ready) video.play?.().catch(() => {}); // not let play by itself: its button does
    pump();
    return stop;
  };
  return { start, stop };
}
