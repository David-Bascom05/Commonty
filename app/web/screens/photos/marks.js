// The sums on drawn marks (docs/design/photos.md, Editing): where one is,
// whether a press is on it, and what moving and resizing makes of it. Places
// are fractions of the edited picture, `size` its { w, h }; how wide a mark's
// words are is asked of `wide(mark)`, in fractions of the picture's width.
"use strict";

const unit = (v) => Math.min(1, Math.max(0, v));
const box = (points) => {
  const xs = points.map((p) => p.x), ys = points.map((p) => p.y);
  const x = Math.min(...xs), y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
};
export function bounds(m, size, wide) {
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
  const s = (q) => ({ x: q.x, y: (q.y * size.h) / size.w });
  const at = s(p), reach = (m.width ?? 0) / 2 + near;
  if (m.kind === "pen") return m.points.some((q, i) => apart(at, s(m.points[Math.max(0, i - 1)]), s(q)) <= reach);
  if (m.kind === "arrow") return apart(at, s(m.from), s(m.to)) <= reach;
  const b = bounds(m, size, wide), a = s(b), h = (b.h * size.h) / size.w;
  if (m.kind === "text") return at.x >= a.x - near && at.x <= a.x + b.w + near && at.y >= a.y - near && at.y <= a.y + h + near;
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
  const b = m.kind === "text" ? { x: m.at.x, y: m.at.y, w: 0, h: 0 } : bounds(m, size, wide);
  const [x, y] = [Math.min(1 - b.x - b.w, Math.max(-b.x, dx)), Math.min(1 - b.y - b.h, Math.max(-b.y, dy))];
  return through(m, (q) => ({ x: q.x + x, y: q.y + y }));
}
// the handles a selected mark has, by name
export function handles(m, size, wide) {
  if (m.kind === "arrow") return { from: m.from, to: m.to };
  const b = bounds(m, size, wide), [r, u] = [b.x + b.w, b.y + b.h];
  const corners = { nw: { x: b.x, y: b.y }, ne: { x: r, y: b.y }, se: { x: r, y: u }, sw: { x: b.x, y: u } };
  if (m.kind === "text") return { se: corners.se };
  return { ...corners, n: { x: b.x + b.w / 2, y: b.y }, e: { x: r, y: b.y + b.h / 2 }, s: { x: b.x + b.w / 2, y: u }, w: { x: b.x, y: b.y + b.h / 2 } };
}
// its handle `name` taken to `p`; `even` keeps a shape's proportions
export function resized(m, name, p, size, wide, even = false) {
  if (m.kind === "arrow") return { ...m, [name]: { x: unit(p.x), y: unit(p.y) } };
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
