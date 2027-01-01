// The sums on what is put on a photo (docs/design/photos.md, Markup: the
// spec): words and stickers, turned and sized about their middle, and how one
// is lined up with what is there. Places are fractions of the picture, sizes of
// its width; `size` is its { w, h } on the page.
"use strict";

export const isPut = (m) => m.kind === "words" || m.kind === "sticker";
// how large it is, whichever it is
export const sizeOf = (m) => (m.kind === "words" ? m.size : m.at.w);
// its drawing round its middle, before it is turned, of the picture's width and
// as large as sizeOf says; until the device has drawn it, about as large
const drawn = new Map();
export const faceOf = ({ id, at, size, z, locked, by, ...what }) => JSON.stringify(what);
export function drawnAs(face, box) { if (drawn.size > 300) drawn.delete(drawn.keys().next().value); drawn.set(face, box); }
export const forgetDrawn = () => drawn.clear();
export function inkOf(m) {
  const s = sizeOf(m), b = drawn.get(faceOf(m));
  if (b) { const k = s / b.size; return { l: b.l * k, t: b.t * k, w: b.w * k, h: b.h * k }; }
  const lines = m.kind === "words" ? m.text.split("\n") : null;
  const w = lines ? Math.max(...lines.map((l) => l.length), 1) * s * 0.55 : s, h = lines ? lines.length * s * (m.line ?? 1.2) : s * (m.tall ?? 1);
  return { l: -w / 2, t: -h / 2, w, h };
}
const rad = (m) => ((m.at.turn ?? 0) * Math.PI) / 180;
// a place of the drawing (from the middle, unturned) on the picture, and back
const out = (m, x, y, size) => { const a = rad(m); return { x: m.at.x + x * Math.cos(a) - y * Math.sin(a), y: m.at.y + ((x * Math.sin(a) + y * Math.cos(a)) * size.w) / size.h }; };
const into = (m, p, size) => { const a = -rad(m), x = p.x - m.at.x, y = ((p.y - m.at.y) * size.h) / size.w; return { x: x * Math.cos(a) - y * Math.sin(a), y: x * Math.sin(a) + y * Math.cos(a) }; };
// its four corners, from the top left one round
export function corners(m, size) {
  const b = inkOf(m);
  return [[b.l, b.t], [b.l + b.w, b.t], [b.l + b.w, b.t + b.h], [b.l, b.t + b.h]].map(([x, y]) => out(m, x, y, size));
}
export function putBounds(m, size) {
  const c = corners(m, size), xs = c.map((p) => p.x), ys = c.map((p) => p.y), x = Math.min(...xs), y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}
export function onPut(m, p, size, near) {
  const q = into(m, p, size), b = inkOf(m);
  return q.x >= b.l - near && q.x <= b.l + b.w + near && q.y >= b.t - near && q.y <= b.t + b.h + near;
}
const unit = (v) => Math.min(1, Math.max(0, v));
// its middle stays on the picture
export const putMoved = (m, dx, dy) => ({ ...m, at: { ...m.at, x: unit(m.at.x + dx), y: unit(m.at.y + dy) } });
export function putSized(m, by) {
  const s = sizeOf(m), to = Math.min(m.kind === "words" ? 1 : 3, Math.max(0.01, s * by));
  return m.kind === "words" ? { ...m, size: to } : { ...m, at: { ...m.at, w: to, ...(m.at.h ? { h: (m.at.h * to) / s } : {}) } };
}
// its corner taken to `p`: as large and as far round as the hand went. Level,
// upright and halfway hold it a little; `even` turns it in steps of 15 degrees
export function putTaken(m, p, size, even) {
  const b = inkOf(m), c = out(m, b.l + b.w, b.t + b.h, size);
  const v = (q) => ({ x: q.x - m.at.x, y: ((q.y - m.at.y) * size.h) / size.w }), [was, now] = [v(c), v(p)];
  const grown = putSized(m, Math.hypot(now.x, now.y) / Math.max(1e-6, Math.hypot(was.x, was.y)));
  let t = (m.at.turn ?? 0) + ((Math.atan2(now.y, now.x) - Math.atan2(was.y, was.x)) * 180) / Math.PI;
  t = ((((t + 180) % 360) + 360) % 360) - 180;
  const near = Math.round(t / 45) * 45;
  return turnedTo(grown, even ? Math.round(t / 15) * 15 : Math.abs(t - near) < 3 ? near : Math.round(t * 10) / 10);
}
function turnedTo(m, t) { const at = { ...m.at, turn: t }; if (!t) delete at.turn; return { ...m, at }; }
// with the photo when that is turned, straightened or mirrored: words are
// turned with it, and never read backwards
export function putCarried(m, at, wide, from, to) {
  const deg = (r) => r.straighten + 90 * r.turns, flipped = Boolean(from.flip) !== Boolean(to.flip), t = m.at.turn ?? 0;
  const n = { ...m, at: { ...m.at, ...at } };
  if (m.kind === "words") n.size = wide(m.size);
  for (const k of ["w", "h"]) if (m.at[k]) n.at[k] = wide(m.at[k]);
  if (flipped && m.kind === "sticker") { n.mirror = !m.mirror; if (!n.mirror) delete n.mirror; }
  const now = flipped ? deg(to) + deg(from) - t : t + deg(to) - deg(from);
  return turnedTo(n, Math.round((((((now + 180) % 360) + 360) % 360) - 180) * 1e4) / 1e4);
}

// How far a box is moved to be in line with the picture's middle and edges and
// with the other marks, and where the lines are: { dx, dy, x, y }
export function lined(box, others, near) {
  const one = (at, long, all) => {
    let best = { d: 0, line: null }, least = near.d;
    for (const line of all) for (const edge of [at + long / 2, at, at + long]) if (Math.abs(line - edge) < least) { least = Math.abs(line - edge); best = { d: line - edge, line }; }
    return best;
  };
  const x = one(box.x, box.w, [0.5, 0, 1, ...others.flatMap((b) => [b.x + b.w / 2, b.x, b.x + b.w])]);
  near = { d: near.d * near.aspect };
  const y = one(box.y, box.h, [0.5, 0, 1, ...others.flatMap((b) => [b.y + b.h / 2, b.y, b.y + b.h])]);
  return { dx: x.d, dy: y.d, x: x.line, y: y.line };
}
// one further up or down among the marks; `i`, where it is then
export function ordered(marks, i, by) {
  const to = Math.min(marks.length - 1, Math.max(0, i + by)), list = [...marks];
  list.splice(to, 0, list.splice(i, 1)[0]);
  return { list, i: to };
}
