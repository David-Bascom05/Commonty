// Where a photo's pixels are once it is flipped, turned, straightened and
// cropped (docs/design/photos.md, Editing), as the export does it
// (photos-render, edit.rs): the editor draws, moves marks and picks colours
// by these sums alone. Places are fractions: of the original upright (`src`,
// its size { w, h }), or of what the edit leaves.
"use strict";

const whole = { x: 0, y: 0, w: 1, h: 1 };
// the size turned by the quarter turns, before the crop
export const turned = (src, r) => (r.turns % 2 ? { w: src.h, h: src.w } : { w: src.w, h: src.h });
// how much larger a straightened picture is drawn so no corner shows
export function cover(size, deg) {
  const a = (Math.abs(deg) * Math.PI) / 180;
  return Math.cos(a) + Math.sin(a) * (Math.max(size.w, size.h) / Math.min(size.w, size.h));
}
export function left(src, r) {
  const t = turned(src, r), c = r.crop ?? whole;
  return { w: t.w * c.w, h: t.h * c.h };
}
// a place in what is left, to its place in the original
export function toSource(p, src, r) {
  const t = turned(src, r), c = r.crop ?? whole;
  const a = (r.straighten * Math.PI) / 180, z = cover(t, r.straighten);
  const [dx, dy] = [((c.x + p.x * c.w - 0.5) * t.w) / z, ((c.y + p.y * c.h - 0.5) * t.h) / z];
  let x = (dx * Math.cos(a) + dy * Math.sin(a)) / t.w + 0.5;
  let y = (-dx * Math.sin(a) + dy * Math.cos(a)) / t.h + 0.5;
  for (let i = 0; i < r.turns % 4; i++) [x, y] = [y, 1 - x];
  return { x: r.flip ? 1 - x : x, y };
}
// and back
export function fromSource(p, src, r) {
  const t = turned(src, r), c = r.crop ?? whole;
  let x = r.flip ? 1 - p.x : p.x, y = p.y;
  for (let i = 0; i < r.turns % 4; i++) [x, y] = [1 - y, x];
  const a = (r.straighten * Math.PI) / 180, z = cover(t, r.straighten);
  const [dx, dy] = [(x - 0.5) * t.w * z, (y - 0.5) * t.h * z];
  x = (dx * Math.cos(a) - dy * Math.sin(a)) / t.w + 0.5;
  y = (dx * Math.sin(a) + dy * Math.cos(a)) / t.h + 0.5;
  return { x: (x - c.x) / c.w, y: (y - c.y) / c.h };
}
// a place on the page, in fractions of the picture that stands in `box`
export const placeIn = (box, x, y) => ({ x: (x - box.x) / box.w, y: (y - box.y) / box.h });
// the original's pixel under a place in what is left; null outside it
export function pixelAt(p, src, r) {
  if (p.x < 0 || p.y < 0 || p.x >= 1 || p.y >= 1) return null;
  const s = toSource(p, src, r);
  const one = (v, n) => Math.min(n - 1, Math.max(0, Math.floor(v * n + 1e-6)));
  return { x: one(s.x, src.w), y: one(s.y, src.h) };
}
// the same for the page: what the original's own box, drawn `k` CSS pixels
// to one of its pixels, is put through to stand in what is left
export function css(src, r, k) {
  const t = turned(src, r), c = r.crop ?? whole;
  return `translate(${(0.5 - c.x) * t.w * k}px, ${(0.5 - c.y) * t.h * k}px) rotate(${r.straighten + 90 * r.turns}deg) scale(${cover(t, r.straighten)}) scaleX(${r.flip ? -1 : 1}) translate(${(-src.w * k) / 2}px, ${(-src.h * k) / 2}px)`;
}

// marks drawn on one edit's picture, where they belong on another's: they
// stay on what they mark when the photo is turned, flipped or straightened.
// One that then stands outside the picture keeps its place there, so turning
// back brings it back as it was
export function carried(marks, src, from, to) {
  const [a, b] = [left(src, from), left(src, to)];
  const p = (q) => fromSource(toSource(q, src, from), src, to);
  const grow = (cover(turned(src, to), to.straighten) / cover(turned(src, from), from.straighten));
  const wide = (v) => ((v * a.w) / b.w) * grow;
  const across = (to.turns - from.turns) % 2 !== 0;
  return marks.map((m) => {
    const n = { ...m };
    if (m.width) n.width = wide(m.width);
    if (m.points) n.points = m.points.map(p);
    if (m.from) { n.from = p(m.from); n.to = p(m.to); }
    if (m.at) { n.at = p(m.at); n.size = wide(m.size); }
    if (m.rect) {
      const o = fromSource(toSource({ x: m.rect.x + m.rect.w / 2, y: m.rect.y + m.rect.h / 2 }, src, from), src, to);
      const [pw, ph] = [m.rect.w * a.w * grow, m.rect.h * a.h * grow];
      const w = (across ? ph : pw) / b.w, h = (across ? pw : ph) / b.h;
      n.rect = { x: o.x - w / 2, y: o.y - h / 2, w, h };
      if (m.kind === "blur") {
        n.size = wide(m.size);
        // over all it hid, whatever the angle: as large as its turned corners reach
        if (to.straighten !== from.straighten) {
          const c = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([x, y]) => p({ x: m.rect.x + x * m.rect.w, y: m.rect.y + y * m.rect.h })), xs = c.map((q) => q.x), ys = c.map((q) => q.y);
          n.rect = { x: Math.min(...xs), y: Math.min(...ys), w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
        }
      }
    }
    return n;
  });
}

const unit = (v) => Math.min(1, Math.max(0, v));
// the marks as they are saved: every place in the picture, as the device asks
export function inside(marks) {
  const p = (q) => ({ x: unit(q.x), y: unit(q.y) });
  return marks.map((m) => {
    const n = { ...m };
    if (m.width) n.width = Math.min(0.5, m.width);
    if (m.points) n.points = m.points.map(p);
    if (m.from) { n.from = p(m.from); n.to = p(m.to); }
    if (m.at) { n.at = p(m.at); n.size = Math.min(0.5, m.size); }
    if (m.kind === "blur") {
      // cut at the picture's edge, never moved off what it hides
      const [x, y] = [unit(m.rect.x), unit(m.rect.y)];
      n.size = Math.min(0.5, Math.max(0.005, m.size));
      n.rect = { x, y, w: Math.max(0, unit(m.rect.x + m.rect.w) - x), h: Math.max(0, unit(m.rect.y + m.rect.h) - y) };
    } else if (m.rect) {
      const w = Math.min(1, m.rect.w), h = Math.min(1, m.rect.h);
      n.rect = { x: Math.min(1 - w, unit(m.rect.x)), y: Math.min(1 - h, unit(m.rect.y)), w, h };
    }
    return n;
  });
}
