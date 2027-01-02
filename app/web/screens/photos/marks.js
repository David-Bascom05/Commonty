// The sums on drawn marks (docs/design/photos.md, Editing): where one is,
// whether a press is on it, and what moving and resizing makes of it. Places
// are fractions of the edited picture, `size` its { w, h }; how wide a mark's
// words are is asked of `wide(mark)`, in fractions of the picture's width.
"use strict";

import { isPut, putBounds, onPut, putMoved, putTaken, corners as putCorners } from "./put.js";

const unit = (v) => Math.min(1, Math.max(0, v));
const box = (points) => {
  const xs = points.map((p) => p.x), ys = points.map((p) => p.y);
  const x = Math.min(...xs), y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
};
// a mark this version can draw: one of a later kind is kept, and left alone
export const known = (m) => ["pen", "arrow", "text", "blur", "rect", "ellipse", "words", "sticker", "cover"].includes(m.kind);
// a line is a pen's stroke of two points, as is an arrow with its ends to hold
export const isLine = (m) => m.kind === "pen" && m.points.length === 2;
export function bounds(m, size, wide) {
  if (isPut(m)) return putBounds(m, size);
  if (m.kind === "pen") return box(m.points);
  if (m.kind === "arrow") return box([m.from, m.to]);
  if (m.kind === "text") { const h = (m.size * size.w) / size.h; return { x: m.at.x, y: m.at.y - h * 0.78, w: wide(m), h }; }
  return m.rect;
}
function apart(p, a, b) {
  const [dx, dy] = [b.x - a.x, b.y - a.y], len = dx * dx + dy * dy;
  const t = len ? unit(((p.x - a.x) * dx + (p.y - a.y) * dy) / len) : 0;
  return Math.hypot(p.x - a.x - t * dx, p.y - a.y - t * dy);
}
// whether a press at `p` is on the mark, give or take `near` (both in the
// picture's own measure: `near` a fraction of its width)
export function on(m, p, size, near, wide) {
  if (!known(m)) return false;
  if (isPut(m)) return onPut(m, p, size, near);
  const s = (q) => ({ x: q.x, y: (q.y * size.h) / size.w });
  const at = s(p), reach = (m.width ?? 0) / 2 + near;
  if (m.kind === "pen") return m.points.some((q, i) => apart(at, s(m.points[Math.max(0, i - 1)]), s(q)) <= reach);
  if (m.kind === "arrow") return apart(at, s(m.from), s(m.to)) <= reach;
  const b = bounds(m, size, wide), a = s(b), h = (b.h * size.h) / size.w;
  if (m.kind === "text") return at.x >= a.x - near && at.x <= a.x + b.w + near && at.y >= a.y - near && at.y <= a.y + h + near;
  if (m.kind === "blur" || m.kind === "cover") return at.x >= a.x - near && at.x <= a.x + b.w + near && at.y >= a.y - near && at.y <= a.y + h + near;
  if (m.kind === "rect") {
    const c = [[a.x, a.y], [a.x + b.w, a.y], [a.x + b.w, a.y + h], [a.x, a.y + h]].map(([x, y]) => ({ x, y }));
    return c.some((q, i) => apart(at, q, c[(i + 1) % 4]) <= reach);
  }
  const [rx, ry] = [b.w / 2, h / 2], [cx, cy] = [a.x + rx, a.y + ry];
  for (let i = 0; i < 64; i++) {
    const q = (n) => ({ x: cx + rx * Math.cos((n * Math.PI) / 32), y: cy + ry * Math.sin((n * Math.PI) / 32) });
    if (apart(at, q(i), q(i + 1)) <= reach) return true;
  }
  return false;
}
// the topmost mark there, its place in the list, or -1
export const hit = (marks, p, size, near, wide) => marks.findLastIndex((m) => on(m, p, size, near, wide));

// put through `f`, point by point, never off the picture
const through = (m, f) => {
  const p = (q) => { const o = f(q); return { x: unit(o.x), y: unit(o.y) }; };
  if (m.kind === "pen") return { ...m, points: m.points.map(p) };
  if (m.kind === "arrow") return { ...m, from: p(m.from), to: p(m.to) };
  if (m.kind === "text") return { ...m, at: p(m.at) };
  const a = p({ x: m.rect.x, y: m.rect.y }), b = p({ x: m.rect.x + m.rect.w, y: m.rect.y + m.rect.h });
  return { ...m, rect: { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.max(0.001, Math.abs(a.x - b.x)), h: Math.max(0.001, Math.abs(a.y - b.y)) } };
};
// moved whole: at an edge it stops, its shape kept
export function moved(m, dx, dy, size, wide) {
  if (isPut(m)) return putMoved(m, dx, dy);
  const b = m.kind === "text" ? { x: m.at.x, y: m.at.y, w: 0, h: 0 } : bounds(m, size, wide);
  const [x, y] = [Math.min(1 - b.x - b.w, Math.max(-b.x, dx)), Math.min(1 - b.y - b.h, Math.max(-b.y, dy))];
  return through(m, (q) => ({ x: q.x + x, y: q.y + y }));
}
// the handles a selected mark has, by name
export function handles(m, size, wide) {
  if (m.kind === "arrow") return { from: m.from, to: m.to };
  if (isLine(m)) return { from: m.points[0], to: m.points[1] };
  if (isPut(m)) return { se: putCorners(m, size)[2] };
  const b = bounds(m, size, wide), [r, u] = [b.x + b.w, b.y + b.h];
  const corners = { nw: { x: b.x, y: b.y }, ne: { x: r, y: b.y }, se: { x: r, y: u }, sw: { x: b.x, y: u } };
  if (m.kind === "text") return { se: corners.se };
  return { ...corners, n: { x: b.x + b.w / 2, y: b.y }, e: { x: r, y: b.y + b.h / 2 }, s: { x: b.x + b.w / 2, y: u }, w: { x: b.x, y: b.y + b.h / 2 } };
}
// its handle `name` taken to `p`; `even` keeps a shape's proportions
export function resized(m, name, p, size, wide, even = false) {
  if (isPut(m)) return putTaken(m, p, size, even);
  if (m.kind === "arrow" || isLine(m)) {
    const ends = handles(m, size, wide), to = even ? level(ends[name === "to" ? "from" : "to"], p, size) : { x: unit(p.x), y: unit(p.y) };
    return m.kind === "arrow" ? { ...m, [name]: to } : { ...m, points: name === "from" ? [to, ends.to] : [ends.from, to] };
  }
  const b = bounds(m, size, wide);
  if (m.kind === "text") return { ...m, size: Math.min(0.5, Math.max(0.01, m.size * Math.max(0.05, (p.x - b.x) / b.w))) };
  const fixed = { x: name.includes("w") ? b.x + b.w : b.x, y: name.includes("n") ? b.y + b.h : b.y };
  const [w, h] = [Math.max(b.w, 1e-4), Math.max(b.h, 1e-4)];
  let sx = /[ew]/.test(name) ? (name.includes("w") ? fixed.x - unit(p.x) : unit(p.x) - fixed.x) / w : 1;
  let sy = /[ns]/.test(name) ? (name.includes("n") ? fixed.y - unit(p.y) : unit(p.y) - fixed.y) / h : 1;
  if (even && name.length === 2) sx = sy = Math.max(sx, sy);
  return through(m, (q) => ({ x: fixed.x + (q.x - fixed.x) * sx, y: fixed.y + (q.y - fixed.y) * sy }));
}
// a square (or a circle) drawn from `s` towards `p`: as large as the hand went
// the farther way, and no larger than the picture has room for either way
export function evenly(s, p, size) {
  const [dx, dy] = [p.x - s.x, p.y - s.y];
  const d = Math.min(Math.max(Math.abs(dx) * size.w, Math.abs(dy) * size.h), (dx < 0 ? s.x : 1 - s.x) * size.w, (dy < 0 ? s.y : 1 - s.y) * size.h);
  const [w, h] = [d / size.w, d / size.h];
  return { x: dx < 0 ? s.x - w : s.x, y: dy < 0 ? s.y - h : s.y, w, h };
}
// the end of a line from `s` towards `p`, turned to the nearest eighth of a
// turn, on the picture
export function level(s, p, size) {
  const [dx, dy] = [(p.x - s.x) * size.w, (p.y - s.y) * size.h];
  const a = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4), [c, d] = [Math.cos(a), Math.sin(a)];
  // as far as the hand went that way, and no farther than the picture's edge
  const room = (v, from, most) => (Math.abs(v) < 1e-9 ? Infinity : ((v > 0 ? 1 - from : from) * most) / Math.abs(v));
  const far = Math.min(Math.max(0, dx * c + dy * d), room(c, s.x, size.w), room(d, s.y, size.h));
  return { x: unit(s.x + (far * c) / size.w), y: unit(s.y + (far * d) / size.h) };
}
// what an eraser as wide as `wide_` (a fraction of the picture's width) leaves
// of the marks, gone over from `p` to `q`: a pen's stroke is cut where it was,
// anything else it touches goes whole. The same list when it touched nothing
export function erased(marks, p, q, wide_, size, wide) {
  const s = (v) => ({ x: v.x, y: (v.y * size.h) / size.w }), back = (v) => ({ x: v.x, y: (v.y * size.w) / size.h });
  const [a, b] = [s(p), s(q)], r = wide_ / 2;
  let touched = false;
  const out = marks.flatMap((m) => {
    if (m.locked) return [m];
    if (m.kind !== "pen") {
      // every place the eraser was, no farther apart than half of it
      const n = Math.max(1, Math.ceil(Math.hypot(b.x - a.x, b.y - a.y) / Math.max(r / 2, 1e-3)));
      for (let i = 0; i <= n; i++) if (on(m, { x: p.x + ((q.x - p.x) * i) / n, y: p.y + ((q.y - p.y) * i) / n }, size, r, wide)) { touched = true; return []; }
      return [m];
    }
    const reach = r + m.width / 2, inside = (v) => apart(v, a, b) < reach, points = m.points.map(s);
    if (points.length === 1) { if (!inside(points[0])) return [m]; touched = true; return []; }
    // walked in steps finer than the eraser; where it goes in or out is found
    // between two of them
    const runs = [];
    let run = null, hit_ = false;
    const mix = (u, v, t) => ({ x: u.x + (v.x - u.x) * t, y: u.y + (v.y - u.y) * t });
    const crossing = (u, v) => { let [lo, hi] = [0, 1]; const was = inside(u); for (let i = 0; i < 40; i++) { const t = (lo + hi) / 2; if (inside(mix(u, v, t)) === was) lo = t; else hi = t; } return mix(u, v, (lo + hi) / 2); };
    let last = points[0];
    if (inside(last)) hit_ = true; else run = [last];
    for (const next of points.slice(1)) {
      const n = Math.max(1, Math.ceil(Math.hypot(next.x - last.x, next.y - last.y) / (reach / 2))), from = last;
      for (let i = 1; i <= n; i++) {
        const v = i === n ? next : mix(from, next, i / n);
        if (inside(v)) { hit_ = true; if (run) { run.push(crossing(last, v)); runs.push(run); run = null; } } else {
          if (!run) run = [crossing(last, v)];
          if (i === n) run.push(v);
        }
        last = v;
      }
    }
    if (run) runs.push(run);
    if (!hit_) return [m];
    touched = true;
    return runs.map((one) => ({ ...m, points: one.map(back) }));
  });
  return touched ? out : marks;
}
