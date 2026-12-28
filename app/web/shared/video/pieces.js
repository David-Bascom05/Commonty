// The pieces of a film (fragmented MP4) made fit for the window's player
// before they are appended (movies.md, Playing). Three faults of a stream show
// as a broken picture, grey, green or smeared until the next key picture, or
// as a decoder that stops:
//
// - A key picture lost. Where pictures are shown in another order than they
//   are decoded, a piece says how much later than its decoding each one is
//   shown, and ffmpeg's say it with numbers under zero too. The window's
//   reader (GStreamer's qtdemux) moves every picture of a piece by that
//   piece's own lowest number, so two neighbours are moved by different
//   times, the key picture at the head of the second falls on a time already
//   taken, and it is dropped. Written here with no number under zero (`timesOf`),
//   nothing is moved, and each picture has its own time.
// - A jump that begins with pictures no decoder can make. In a film with open
//   groups of pictures (most discs) a few pictures stand after a key picture
//   and are shown before it: made from it and from ones before it. They are
//   cut from the first piece after a jump; every later piece keeps its own.
// - A jump to the edge of a piece. One can end just before the time jumped to,
//   or lack just that picture (it is cut in the order of decoding, and the
//   next piece brings it). Appended alone, the window takes the time as there,
//   finds nothing to begin at, and then sends its decoder only what is shown
//   from there on, without the key picture. Such a piece is appended together
//   with the next (`edgeAt`).
"use strict";

// seconds added to a stream's times
const LATER = 0.5;

const NOT_SYNC = 0x10000;
const kind = (d, at) => String.fromCharCode(d.getUint8(at + 4), d.getUint8(at + 5), d.getUint8(at + 6), d.getUint8(at + 7));

// the boxes directly inside [at, end): their kind, start, body and end
function boxes(d, at, end) {
  const out = [];
  while (at + 8 <= end) {
    const size = d.getUint32(at);
    if (size < 8 || at + size > end) break;
    out.push({ kind: kind(d, at), at, body: at + 8, end: at + size });
    at += size;
  }
  return out;
}

/// What the start of a stream (its moov) says of each track: its ticks a
/// second and what a sample is where a piece leaves it out. By track id.
export function tracksOf(start) {
  const d = new DataView(start), out = new Map();
  const moov = boxes(d, 0, start.byteLength).find((b) => b.kind === "moov");
  if (!moov) return out;
  const inside = boxes(d, moov.body, moov.end), find = (b, k) => b && boxes(d, b.body, b.end).find((x) => x.kind === k);
  for (const trak of inside.filter((b) => b.kind === "trak")) {
    const tkhd = find(trak, "tkhd"), mdia = find(trak, "mdia"), mdhd = find(mdia, "mdhd"), hdlr = find(mdia, "hdlr");
    if (!tkhd || !mdhd || !hdlr) continue;
    out.set(d.getUint32(tkhd.body + (d.getUint8(tkhd.body) === 1 ? 20 : 12)), {
      ticks: d.getUint32(mdhd.body + (d.getUint8(mdhd.body) === 1 ? 20 : 12)), picture: kind(d, hdlr.body + 4) === "vide", duration: 0, size: 0, flags: 0,
    });
  }
  for (const trex of boxes(d, find(moov, "mvex")?.body ?? 0, find(moov, "mvex")?.end ?? 0).filter((b) => b.kind === "trex")) {
    const t = out.get(d.getUint32(trex.body + 4));
    if (t) Object.assign(t, { duration: d.getUint32(trex.body + 12), size: d.getUint32(trex.body + 16), flags: d.getUint32(trex.body + 20) });
  }
  return out;
}

// a moof's tracks, each with its samples: size, flags, decoded at, shown at,
// and where its bytes are in the piece; null when it is not laid out as our
// makers lay it out (ffmpeg and mp4box.js: places said from the moof)
function read(d, moof, tracks) {
  const out = [];
  for (const traf of boxes(d, moof.body, moof.end).filter((b) => b.kind === "traf")) {
    const inside = boxes(d, traf.body, traf.end), one = (k) => inside.find((b) => b.kind === k);
    const tfhd = one("tfhd"), tfdt = one("tfdt");
    if (!tfhd || !tfdt) return null;
    const hf = d.getUint32(tfhd.body) & 0xffffff, id = d.getUint32(tfhd.body + 4), base = tracks.get(id) ?? {};
    if (hf & 1 || !(hf & 0x20000)) return null;
    let p = tfhd.body + 8;
    const next = () => { p += 4; return d.getUint32(p - 4); };
    if (hf & 2) next();
    const duration = hf & 8 ? next() : base.duration ?? 0, size = hf & 16 ? next() : base.size ?? 0, flags = hf & 32 ? next() : base.flags ?? 0;
    let dts = d.getUint8(tfdt.body) === 1 ? Number(d.getBigUint64(tfdt.body + 4)) : d.getUint32(tfdt.body + 4);
    let from = null;
    const samples = [];
    for (const trun of inside.filter((b) => b.kind === "trun")) {
      const tf = d.getUint32(trun.body) & 0xffffff, n = d.getUint32(trun.body + 4);
      p = trun.body + 8;
      if (tf & 1) from = moof.at + (next() | 0);
      if (from === null) return null;
      const first = tf & 4 ? next() : null, width = [0x100, 0x200, 0x400, 0x800].reduce((w, bit) => w + (tf & bit ? 4 : 0), 0);
      // (samples of no width in the table can claim any number)
      if (p + n * width > trun.end || n > d.byteLength) return null;
      for (let i = 0; i < n; i++) {
        const s = { duration, size, flags: i === 0 && first !== null ? first : flags, dts, from };
        if (tf & 0x100) s.duration = next();
        if (tf & 0x200) s.size = next();
        if (tf & 0x400) s.flags = next();
        s.shown = dts + (tf & 0x800 ? next() | 0 : 0);
        dts += s.duration;
        from += s.size;
        samples.push(s);
      }
    }
    out.push({ id, samples });
  }
  return out;
}

const sync = (s) => !(s.flags & NOT_SYNC);
// how many samples after sample `i`, a key picture, are shown before it
const leadingAfter = (samples, i) => {
  let k = 0;
  while (i + 1 + k < samples.length && !sync(samples[i + 1 + k]) && samples[i + 1 + k].shown < samples[i].shown) k++;
  return k;
};

// the only moof of a piece and its data, read; null for anything else
function piece1(piece, tracks) {
  const d = new DataView(piece), top = boxes(d, 0, piece.byteLength), m = top.findIndex((b) => b.kind === "moof");
  if (m < 0 || top[m + 1]?.kind !== "mdat" || top.slice(m + 2).some((b) => b.kind === "moof")) return null;
  const trafs = read(d, top[m], tracks), mdat = top[m + 1];
  if (!trafs || trafs.some((t) => t.samples.some((s) => s.from < mdat.body || s.from + s.size > mdat.end))) return null;
  return trafs;
}

/// Whether a key picture in this piece is followed by pictures shown before it.
export function hasLeading(piece, tracks = new Map()) {
  return (piece1(piece, tracks) ?? []).some((t) => t.samples.some((s, i) => sync(s) && leadingAfter(t.samples, i) > 0));
}

// Without the pictures shown before the first key picture. It is decoded that
// much later instead, so the decoding times run on (over a gap a MediaSource
// drops all up to the next key picture)
function cutLeading(samples) {
  const n = samples.length && sync(samples[0]) ? leadingAfter(samples, 0) : 0;
  if (!n) return samples;
  const later = samples.slice(1, n + 1).reduce((t, s) => t + s.duration, 0);
  return [{ ...samples[0], dts: samples[0].dts + later }, ...samples.slice(n + 1)];
}

/// Whether a track of this piece ends just before `at` (seconds, in the
/// piece's own times), or lacks what is shown then though more follows.
export function edgeAt(piece, tracks, at) {
  // how near the window takes a time as there (WebKit: up to a tenth)
  const NEAR = 0.1;
  const d = new DataView(piece), found = new Map();
  for (const moof of boxes(d, 0, piece.byteLength).filter((b) => b.kind === "moof")) {
    for (const t of read(d, moof, tracks) ?? []) {
      const { ticks } = tracks.get(t.id) ?? {};
      if (!ticks) continue;
      const f = found.get(t.id) ?? { there: false, first: Infinity, end: -Infinity };
      found.set(t.id, f);
      for (const s of t.samples) {
        const from = s.shown / ticks, to = (s.shown + s.duration) / ticks;
        f.there ||= from <= at && at < to;
        f.first = Math.min(f.first, from);
        f.end = Math.max(f.end, to);
      }
    }
  }
  return [...found.values()].some((f) => !f.there && f.first <= at && f.end > at - NEAR);
}

/// Two pieces as one.
export function joined(a, b) {
  const out = new Uint8Array(a.byteLength + b.byteLength);
  out.set(new Uint8Array(a));
  out.set(new Uint8Array(b), a.byteLength);
  return out.buffer;
}

/// How a stream's times are written, for `ready`, from its first piece and the
/// offset its own times have in the film: `offset`, for the buffer; `later`,
/// seconds added to them. From the film's very start taking those back would
/// leave decoding times before 0, and the window then lets its first pictures
/// go when the next come: there the pictures keep their times and are decoded
/// `early`, by as much as they are out of order.
export function timesOf(piece, tracks, offset) {
  const pictures = (piece1(piece, tracks) ?? []).find((t) => tracks.get(t.id)?.picture && t.samples.length);
  const { ticks } = tracks.get(pictures?.id) ?? {}, samples = pictures?.samples;
  if (!samples || samples[0].dts / ticks + offset >= LATER) return { later: LATER, early: 0, offset: offset - LATER };
  return { later: 0, early: samples.reduce((m, s) => Math.max(m, s.dts - s.shown), 0) / ticks, offset };
}

// The first pictures of a film decoded `early` ticks early, none before 0:
// the first few follow each other faster
function pack(samples, early) {
  const start = Math.max(0, samples[0].dts - early), after = samples.findIndex((s) => s.dts - early > start);
  // (a film of fewer pictures than that: a tick apart)
  const n = after < 0 ? samples.length : after, step = after < 0 ? 1 : (samples[n].dts - early - start) / n;
  return samples.map((s, i) => ({ ...s, dts: i < n ? Math.round(start + i * step) + early : s.dts }))
    .map((s, i, all) => ({ ...s, duration: i < n && all[i + 1] ? all[i + 1].dts - s.dts : s.duration }));
}

/// A piece as the window is given it, its `times` as `timesOf` says, no number
/// under zero; with `first`, a stream's first, without the pictures its
/// decoder could not make. Null when it is not one of ours.
export function ready(piece, tracks, { later, early }, first = false) {
  const trafs = piece1(piece, tracks);
  if (!trafs || trafs.some((t) => !tracks.get(t.id)?.ticks)) return null;
  const all = trafs.map((t) => ({ ...tracks.get(t.id), id: t.id, samples: first ? cutLeading(t.samples) : t.samples })).filter((t) => t.samples.length);
  if (early) {
    for (const t of all.filter((x) => x.picture)) {
      const ticks = Math.round(early * t.ticks);
      t.samples = (first ? pack(t.samples, ticks) : t.samples).map((s) => ({ ...s, dts: s.dts - ticks, shown: Math.max(s.shown, s.dts - ticks) }));
    }
  }
  // how far a picture may be shown before it is decoded, at most
  if (later && all.some((t) => t.samples.some((s) => s.shown + later * t.ticks < s.dts - 1))) return null;
  return write(piece, all, later);
}

/// The first piece after a jump, its times as they were, without the pictures
/// its decoder could not make (a stream whose times need nothing: mp4box.js's).
export function withoutLeading(piece) {
  const trafs = piece1(piece, new Map());
  if (!trafs?.some((t) => cutLeading(t.samples) !== t.samples)) return piece;
  return write(piece, trafs.map((t) => ({ id: t.id, ticks: 0, picture: true, samples: cutLeading(t.samples) })), 0);
}

/// A piece of a film's pictures `by` ticks sooner. Pictures shown in another
/// order than they are decoded begin that much after 0 in the file, whose edit
/// list says so; the window reads no edit list of a piece.
export function sooner(piece, by) {
  const trafs = by > 0 ? piece1(piece, new Map()) : null;
  if (!trafs) return piece;
  return write(piece, trafs.map((t) => ({ id: t.id, ticks: 0, picture: true,
    samples: (t.samples.length ? pack(t.samples, by) : []).map((s) => ({ ...s, dts: s.dts - by, shown: Math.max(s.shown - by, s.dts - by) })) })), 0);
}

// a moof and its mdat anew: each track one run, every sample saying all of
// itself. A picture is shown `later` than it was and decoded when it was; a
// sound, which is shown as it is decoded, is all of it later
function write(piece, trafs, later) {
  const TRAF = 8 + 16 + 20 + 20, moofSize = 8 + 16 + trafs.reduce((n, t) => n + TRAF + 16 * t.samples.length, 0);
  const bytes = trafs.reduce((n, t) => n + t.samples.reduce((m, s) => m + s.size, 0), 0);
  const src = new Uint8Array(piece), out = new Uint8Array(moofSize + 8 + bytes), o = new DataView(out.buffer);
  let p = 0, data = moofSize + 8;
  const u32 = (...ns) => { for (const n of ns) { o.setInt32(p, n | 0); p += 4; } };
  const head = (size, k) => { u32(size); for (const c of k) out[p++] = c.charCodeAt(0); };
  head(moofSize, "moof");
  head(16, "mfhd"); u32(0, 1);
  for (const t of trafs) {
    const more = Math.round(later * t.ticks), start = t.samples[0].dts + (t.picture ? 0 : more);
    head(TRAF + 16 * t.samples.length, "traf");
    head(16, "tfhd"); u32(0x20000, t.id);
    head(20, "tfdt"); u32(0x1000000); o.setBigUint64(p, BigInt(start)); p += 8;
    head(20 + 16 * t.samples.length, "trun"); u32(0x1000f01, t.samples.length, data);
    for (const s of t.samples) {
      u32(s.duration, s.size, s.flags, Math.max(later ? 0 : -Infinity, s.shown - s.dts + (t.picture ? more : 0)));
      out.set(src.subarray(s.from, s.from + s.size), data);
      data += s.size;
    }
  }
  head(8 + bytes, "mdat");
  return out.buffer;
}

/// How far after a place what a buffer holds may begin and still be taken as
/// having it. The window's own measure is 2002/24000 s: with a tenth, a place
/// 0.098 s before what was held was read by nobody, and waited for good.
export const NEAR = 0.08;

/// Whether what a buffer holds ends at `t`, just before it or just after. A
/// jump there is a trap: the window takes the place as held, and its decoder
/// gets the pictures that come next without the key picture they are made
/// from (H.264 is smeared, AV1 waits for good, a rewrapped film's decoder
/// stops). What it holds there is let go before such a jump, so that the place
/// is read anew from its key picture.
export function endsBy(b, t) {
  for (let i = 0; i < b.length; i++) if (b.end(i) > t - 0.2 && b.end(i) < t + 0.5) return true;
  return false;
}
