// The pieces of a film as the window is given them: no key picture falls on
// a time already taken, and the first after a jump holds nothing made from
// pictures the decoder was not given (app/web/screens/photos/pieces.js):
//   node --test tests/movies/pieces.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { edgeAt, hasLeading, joined, ready, sooner, timesOf, tracksOf, withoutLeading, endsBy } from "../../app/web/screens/photos/pieces.js";

const LATE = { later: 0.5, early: 0 };

const u32 = (...n) => { const b = Buffer.alloc(n.length * 4); n.forEach((x, i) => b.writeInt32BE(x | 0, i * 4)); return b; };
const box = (kind, ...body) => { const b = Buffer.concat(body); return Buffer.concat([u32(b.length + 8), Buffer.from(kind), b]); };
const KEY = 0x2000000, NOT = 0x10000;

// a piece as ffmpeg writes one: pictures ([duration, shift, key]) and, after
// them in the data, two of sound; each picture's bytes are its own number
function piece(pictures, { start = 1000, soundFirst = false } = {}) {
  const size = (i) => 10 + i;
  const data = Buffer.concat(pictures.map((_, i) => Buffer.alloc(size(i), i + 1))), sound = Buffer.alloc(8, 0xaa);
  const make = (v, a) => {
    const video = box("traf", box("tfhd", u32(0x20000, 1)), box("tfdt", u32(0x1000000, 0, start)),
      box("trun", u32(0xf01, pictures.length, v), ...pictures.map(([d, s, key], i) => u32(d, size(i), key ? KEY : NOT, s))));
    const audio = box("traf", box("tfhd", u32(0x20000 | 0x18, 2, 1024, 4)), box("tfdt", u32(0, start)), box("trun", u32(1, 2, a)));
    return box("moof", box("mfhd", u32(0, 1)), ...(soundFirst ? [audio, video] : [video, audio]));
  };
  const n = make(0, 0).length + 8;
  const moof = soundFirst ? make(n + sound.length, n) : make(n, n + data.length);
  const b = Buffer.concat([moof, box("mdat", ...(soundFirst ? [sound, data] : [data, sound]))]);
  return b.buffer.slice(b.byteOffset, b.byteOffset + b.length);
}

// read back by its own small reader, not the code's
function read(ab) {
  const b = Buffer.from(ab), out = { pictures: [], sound: null };
  const kids = (at, end) => { const r = []; while (at < end) { const n = b.readUInt32BE(at); assert.ok(n >= 8 && at + n <= end, "a box runs over"); r.push([b.toString("latin1", at + 4, at + 8), at + 8, at + n]); at += n; } return r; };
  const top = kids(0, b.length);
  assert.deepEqual(top.map((x) => x[0]), ["moof", "mdat"]);
  for (const [, at, end] of kids(top[0][1], top[0][2]).filter((x) => x[0] === "traf")) {
    const k = Object.fromEntries(kids(at, end).map((x) => [x[0], x]));
    const id = b.readUInt32BE(k.tfhd[1] + 4), t = k.trun[1], n = b.readUInt32BE(t + 4);
    let data = b.readInt32BE(t + 8), dts = b[k.tfdt[1]] === 1 ? Number(b.readBigUInt64BE(k.tfdt[1] + 4)) : b.readUInt32BE(k.tfdt[1] + 4);
    if (id === 2) { out.sound = [...b.subarray(data, data + 8)]; continue; }
    assert.equal(k.trun[2] - t, 12 + n * 16, "the table is as long as it says");
    for (let i = 0; i < n; i++) {
      const p = t + 12 + i * 16, size = b.readUInt32BE(p + 4);
      const bytes = new Set(b.subarray(data, data + size));
      assert.equal(bytes.size, 1, "a picture's bytes are one picture's");
      out.pictures.push({ id: [...bytes][0], dts, shown: dts + b.readInt32BE(p + 12), key: b.readUInt32BE(p + 8) === KEY });
      dts += b.readUInt32BE(p);
      data += size;
    }
  }
  return out;
}

// key at 1002, then three shown before it, then two after
const OPEN = [[1, 2, true], [1, -1, false], [1, -2, false], [1, -2, false], [1, 1, false], [1, 0, false]];

for (const soundFirst of [false, true]) test(`the pictures shown before the first key picture are cut, sound ${soundFirst ? "first" : "last"}`, () => {
  const was = read(piece(OPEN, { soundFirst })), now = read(withoutLeading(piece(OPEN, { soundFirst })));
  assert.ok(hasLeading(piece(OPEN, { soundFirst })));
  assert.deepEqual(now.pictures.map((p) => p.id), [1, 5, 6]);
  // each shown when it was
  assert.deepEqual(now.pictures.map((p) => p.shown), was.pictures.filter((p) => [1, 5, 6].includes(p.id)).map((p) => p.shown));
  // no gap in the decoding times, and what follows is decoded when it was
  assert.deepEqual(now.pictures.map((p) => p.dts), [1003, 1004, 1005]);
  assert.deepEqual(now.sound, was.sound);
  assert.ok(!hasLeading(withoutLeading(piece(OPEN, { soundFirst }))));
});

test("a piece with none of them is the same bytes", () => {
  const p = piece([[1, 2, true], [1, 3, false], [1, 1, false]]);
  assert.equal(withoutLeading(p), p);
  assert.ok(!hasLeading(p));
});

test("a later key picture's own are kept and seen", () => {
  const p = piece([[1, 0, true], [1, 0, false], [1, 2, true], [1, -1, false], [1, 1, false]]);
  assert.equal(withoutLeading(p), p);
  assert.ok(hasLeading(p));
});

test("a piece not laid out as ours, or cut short, is left alone", () => {
  for (const p of [new ArrayBuffer(0), new ArrayBuffer(7), new Uint8Array(200).fill(7).buffer, piece(OPEN).slice(0, 90)]) {
    assert.equal(withoutLeading(p), p);
    assert.ok(!hasLeading(p));
  }
});

// the start of a stream: a picture track (1) of 100 ticks a second, a sound track (2) of 1000
const start = (() => {
  const trak = (id, ticks, what) => box("trak", box("tkhd", u32(0, 0, 0, id, 0)), box("mdia", box("mdhd", u32(0, 0, 0, ticks, 0)), box("hdlr", u32(0, 0), Buffer.from(what), u32(0))));
  const b = Buffer.concat([box("ftyp", u32(0)), box("moov", trak(1, 100, "vide"), trak(2, 1000, "soun"), box("mvex", box("trex", u32(0, 1, 1, 0, 0, 0)), box("trex", u32(0, 2, 1, 0, 0, 0))))]);
  return b.buffer.slice(b.byteOffset, b.byteOffset + b.length);
})();

test("the tracks of a stream are read from its start", () => {
  const t = tracksOf(start);
  assert.deepEqual([t.get(1).ticks, t.get(1).picture, t.get(2).ticks, t.get(2).picture], [100, true, 1000, false]);
  assert.equal(tracksOf(new ArrayBuffer(40)).size, 0);
});

test("neighbouring pieces, one with numbers under zero and one without, are moved by the same time", () => {
  const tracks = tracksOf(start);
  const a = [[4, 0, true], [4, 4, false], [4, -4, false]], b = [[4, 0, true], [4, 0, false]];
  const one = ready(piece(a, { start: 0 }), tracks, LATE), two = ready(piece(b, { start: 12 }), tracks, LATE);
  // as GStreamer's qtdemux reads a piece: all of it moved by its own lowest number
  const shown = (ab) => { const p = read(ab).pictures, low = Math.min(0, ...p.map((x) => x.shown - x.dts)); return p.map((x) => x.shown - low); };
  const before = [...shown(piece(a, { start: 0 })), ...shown(piece(b, { start: 12 }))];
  assert.ok(new Set(before).size < before.length, "as they came, two fall on one time");
  const after = [...shown(one), ...shown(two)].map((x) => x - 50);
  assert.deepEqual(after, [0, 8, 4, 12, 16]);
  // decoded when they were, the sound as much later as the pictures
  assert.deepEqual(read(two).pictures.map((p) => p.dts), [12, 16]);
  assert.deepEqual(read(two).sound, Array(8).fill(0xaa));
});

test("a jump's first piece is both", () => {
  const p = read(ready(piece(OPEN), tracksOf(start), LATE, true)).pictures;
  assert.deepEqual(p.map((x) => x.id), [1, 5, 6]);
  assert.equal(p[0].shown, 1002 + 50);
});

test("what is not a piece is said to be none", () => {
  for (const p of [new ArrayBuffer(0), start, piece(OPEN).slice(0, 90)]) assert.equal(ready(p, tracksOf(start), LATE), null);
  assert.equal(ready(piece(OPEN), new Map(), LATE), null);
});

test("no stream decodes before 0, from the film's start or a jump to near it", () => {
  const tracks = tracksOf(start), one = (at) => piece([[4, 0, true], [4, 4, false], [4, -4, false]], { start: at });
  assert.deepEqual(timesOf(one(1000), tracks, 0), { later: 0.5, early: 0, offset: -0.5 });
  // a converted stream: its times from 0, its offset where it is in the film
  assert.deepEqual(timesOf(one(0), tracks, 30), { later: 0.5, early: 0, offset: 29.5 });
  assert.deepEqual(timesOf(one(0), tracks, 0), { later: 0, early: 0.04, offset: 0 });
  assert.deepEqual(timesOf(one(0), tracks, 0.2), { later: 0, early: 0.04, offset: 0.2 });
});

test("the film's first pictures keep their times and are decoded early, in order, none before 0", () => {
  // two pictures out of order: shown 0 16 8 4 12, then 32 24 20 28 from the next piece
  const tracks = tracksOf(start), a = piece([[4, 0, true], [4, 12, false], [4, 0, false], [4, -8, false], [4, -4, false]], { start: 0 });
  const b = piece([[4, 12, false], [4, 0, false], [4, -8, false], [4, -4, false]], { start: 20 });
  const times = timesOf(a, tracks, 0);
  assert.equal(times.early, 0.08);
  const got = [read(ready(a, tracks, times, true)), read(ready(b, tracks, times))].flatMap((p) => p.pictures);
  assert.deepEqual(got.map((s) => s.shown), [0, 16, 8, 4, 12, 32, 24, 20, 28]);
  const dts = got.map((s) => s.dts);
  assert.equal(dts[0], 0);
  dts.forEach((d, i) => { assert.ok(d <= got[i].shown, `${i} is decoded in time`); if (i) assert.ok(d > dts[i - 1], `${i} is decoded after the one before`); });
});

test("a piece that lacks just the picture waited for says so, until the next is joined to it", () => {
  // decoded 0 4 8 12, shown 0 4 16 8; the picture shown at 12 is in the next piece
  const tracks = tracksOf(start), one = piece([[4, 0, true], [4, 0, false], [4, 8, false], [4, -4, false]], { start: 0 });
  const next = piece([[4, -4, false], [4, 0, false]], { start: 16 });
  assert.equal(edgeAt(one, tracks, 0.13), true);
  assert.equal(edgeAt(one, tracks, 0.09), false);
  assert.equal(edgeAt(one, tracks, 0.17), false);
  assert.equal(edgeAt(one, tracks, 0.21), true, "it ends just before that time");
  assert.equal(edgeAt(one, tracks, 5), false, "all of it is long before that time");
  assert.equal(edgeAt(next, tracks, 0), false, "all of it is after that time");
  assert.equal(edgeAt(joined(one, next), tracks, 0.13), false);
});

test("a jump to where the held film ends is known", () => {
  const b = (...s) => ({ length: s.length, start: (i) => s[i][0], end: (i) => s[i][1] });
  const held = b([10, 58.92], [80, 120]);
  assert.ok(endsBy(held, 59));
  assert.ok(endsBy(held, 58.6));
  assert.ok(!endsBy(held, 40));
  assert.ok(!endsBy(held, 70));
  assert.ok(!endsBy(held, 80));
});

// two pictures late in the file, as x264 and phones write them: the first
// shown at 1000 of 500 a picture
const LAG = [[500, 1000, true], [500, 2500, false], [500, 1000, false], [500, 0, false], [500, 500, false], [500, 2500, false]];
test("a film's first pictures are moved to 0, in order, none decoded before 0 or after it is shown", () => {
  const was = read(piece(LAG, { start: 0 })).pictures, now = read(sooner(piece(LAG, { start: 0 }), 1000)).pictures;
  assert.deepEqual(now.map((p) => p.shown), was.map((p) => p.shown - 1000));
  assert.equal(now[0].dts, 0);
  now.forEach((p, i) => { assert.ok(p.dts <= p.shown); assert.ok(i === 0 || p.dts > now[i - 1].dts); });
  // from where they no longer bunch, each is decoded when it was less the same
  assert.deepEqual(now.slice(3).map((p) => p.dts), was.slice(3).map((p) => p.dts - 1000));
});

test("a later piece of it follows on without a gap", () => {
  const next = read(sooner(piece(LAG, { start: 3000 }), 1000)).pictures;
  assert.deepEqual(next.map((p) => p.dts), [2000, 2500, 3000, 3500, 4000, 4500]);
  assert.equal(next[0].shown, 3000);
  const same = piece(LAG);
  assert.equal(sooner(same, 0), same);
});

test("a piece that claims more samples than it has bytes is no piece, at once", () => {
  const traf = box("traf", box("tfhd", u32(0x20000, 1)), box("tfdt", u32(0, 0)), box("trun", u32(1, 0x7fffffff, 100)));
  const b = Buffer.concat([box("moof", traf), box("mdat", Buffer.alloc(8))]), ab = b.buffer.slice(b.byteOffset, b.byteOffset + b.length);
  assert.equal(hasLeading(ab), false);
  assert.equal(edgeAt(ab, new Map([[1, { ticks: 1 }]]), 0), false);
});
