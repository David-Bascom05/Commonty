// Where a photo's pixels are once it is flipped, turned, corrected for
// perspective, straightened and cropped (docs/design/photos.md, Editing), as the export does it
// (photos-core, frame.rs): the editor draws, moves marks and picks colours
// by these sums alone. Places are fractions: of the original upright (`src`,
// its size { w, h }), or of what the edit leaves.
"use strict";

import { isPut, putCarried } from "./put.js";

const whole = { x: 0, y: 0, w: 1, h: 1 };
// the size turned by the quarter turns, before the crop
export const turned = (src, r) => (r.turns % 2 ? { w: src.h, h: src.w } : { w: src.w, h: src.h });
// --- the sums of photos-core's frame.rs, line by line (tests/web holds the
// two alike): about the middle of the turned photo, in halves of its longer side
const REACH = 0.4, LENS = 1.44;
export const TOOL = "perspective";
// an edit's perspective, as far as this version knows it
export function perspective(r) {
  const t = r.tools?.[TOOL];
  return { vertical: 0, horizontal: 0, skew: 0, lens: LENS, guides: [], ...(t?.v === 1 ? t : {}) };
}
// the edit with these numbers and lines; none where they change nothing
export function withPerspective(r, { vertical, horizontal, skew, lens, guides = [] }) {
  const tools = seenTools(r);
  if (vertical || horizontal || skew || guides.length) tools[TOOL] = { v: 1, vertical, horizontal, skew, lens, ...(guides.length ? { guides } : {}) };
  return { ...r, tools };
}
// the tools that change what the photo looks like, and not only where it is
export function seenTools(r) { const { [TOOL]: _, ...tools } = r.tools ?? {}; return tools; }
// What the device draws the editor's picture by; nothing where no tool does. A
// vignette lies round what is left of the photo, so how that is cut goes with it
export function seenEdit(r) {
  const tools = seenTools(r);
  if (!Object.keys(tools).length) return {};
  if (!tools.vignette) return { tools };
  const { turns, flip, straighten, crop } = r;
  return { tools: r.tools, turns, flip, straighten, ...(crop ? { crop } : {}) };
}
const other = (g) => ({ ...g, kind: g.kind === "upright" ? "level" : "upright" });
// 0, never -0: an edit is compared as it is written
const less = (v) => (v ? -v : 0);
// the correction once the photo is turned a quarter (`way` -1: back), or mirrored
export function turnedPerspective(r, way) {
  const p = perspective(r), [vertical, horizontal] = way > 0 ? [less(p.horizontal), p.vertical] : [p.horizontal, less(p.vertical)];
  return withPerspective(r, { ...p, vertical, horizontal, skew: less(p.skew), guides: p.guides.map(other) });
}
export const mirroredPerspective = (r) => { const p = perspective(r); return withPerspective(r, { ...p, horizontal: less(p.horizontal), skew: less(p.skew) }); };

const times = (a, b) => a.map((row) => [0, 1, 2].map((c) => row[0] * b[0][c] + row[1] * b[1][c] + row[2] * b[2][c]));
function inverse(m) {
  const c = (r, k) => m[(r + 1) % 3][(k + 1) % 3] * m[(r + 2) % 3][(k + 2) % 3] - m[(r + 1) % 3][(k + 2) % 3] * m[(r + 2) % 3][(k + 1) % 3];
  const det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
  return [0, 1, 2].map((r) => [0, 1, 2].map((k) => c(k, r) / det));
}
const put = (m, x, y) => { const w = m[2][0] * x + m[2][1] * y + m[2][2]; return { x: (m[0][0] * x + m[0][1] * y + m[0][2]) / w, y: (m[1][0] * x + m[1][1] * y + m[1][2]) / w }; };
function correction(p, straighten) {
  const l = [(-p.horizontal / 100) * REACH, (p.vertical / 100) * REACH];
  const m = (p.lens * p.lens) / (Math.sqrt(1 + p.lens * p.lens * (l[0] * l[0] + l[1] * l[1])) + 1);
  const a = (straighten * Math.PI) / 180, [s, c] = [Math.sin(a), Math.cos(a)];
  const turn = [[c + p.skew * s, -s + p.skew * c], [s + p.skew * c, c - p.skew * s]];
  const tilt = [[1 + m * l[0] * l[0], m * l[0] * l[1]], [m * l[0] * l[1], 1 + m * l[1] * l[1]]];
  const of = (r, k) => turn[r][0] * tilt[0][k] + turn[r][1] * tilt[1][k];
  return [[of(0, 0), of(0, 1), 0], [of(1, 0), of(1, 1), 0], [l[0], l[1], 1]];
}
// how much larger it is drawn so that the frame is full
function cover(f, f1, hw, hh) {
  const k = f1[2][2];
  return Math.max(...[[1, 1], [1, -1], [-1, 1], [-1, -1]].map(([x, y]) => {
    const e = [(f1[0][0] * x * hw + f1[0][1] * y * hh) / k, (f1[1][0] * x * hw + f1[1][1] * y * hh) / k];
    return Math.max(Math.abs(e[0]) / hw, Math.abs(e[1]) / hh) + f[2][0] * e[0] + f[2][1] * e[1];
  }));
}
let last = null; // the maps made last: asked for again for every point of a mark
function maps(src, r) {
  const p = perspective(r), c = r.crop ?? whole;
  const key = [src.w, src.h, r.turns, r.flip, r.straighten, c.x, c.y, c.w, c.h, p.vertical, p.horizontal, p.skew, p.lens].join();
  if (last?.[0].key === key) return last[0];
  if (last?.[1]?.key === key) return last[1];
  const t = turned(src, r), half = Math.max(t.w, t.h) / 2, [hw, hh] = [t.w / 2 / half, t.h / 2 / half];
  const f = correction(p, r.straighten), f1 = inverse(f), zoom = cover(f, f1, hw, hh);
  const from = [[(c.w * 2 * hw) / zoom, 0, ((2 * c.x - 1) * hw) / zoom], [0, (c.h * 2 * hh) / zoom, ((2 * c.y - 1) * hh) / zoom], [0, 0, 1]];
  let to = [[0.5 / hw, 0, 0.5], [0, 0.5 / hh, 0.5], [0, 0, 1]];
  for (let i = 0; i < r.turns % 4; i++) to = times([[0, 1, 0], [-1, 0, 1], [0, 0, 1]], to);
  if (r.flip) to = times([[-1, 0, 1], [0, 1, 0], [0, 0, 1]], to);
  const out = times(to, times(f1, from)), m = { key, out, back: inverse(out), zoom, src, left: { w: t.w * c.w, h: t.h * c.h }, even: !p.vertical && !p.horizontal && !p.skew };
  last = [m, last?.[0]];
  return m;
}
// how many times larger than in the photo as taken a place is drawn
export function scale(p, src, r) {
  const { out: m, left: l } = maps(src, r), w = m[2][0] * p.x + m[2][1] * p.y + m[2][2], at = put(m, p.x, p.y);
  const d = (row, col, v, from, to) => (((m[row][col] - v * m[2][col]) / w) * from) / to;
  return 1 / Math.sqrt(Math.abs(d(0, 0, at.x, src.w, l.w) * d(1, 1, at.y, src.h, l.h) - d(0, 1, at.x, src.w, l.h) * d(1, 0, at.y, src.h, l.w)));
}
export function left(src, r) {
  const t = turned(src, r), c = r.crop ?? whole;
  return { w: t.w * c.w, h: t.h * c.h };
}
// a place in what is left, to its place in the original
export const toSource = (p, src, r) => put(maps(src, r).out, p.x, p.y);
// and back
export const fromSource = (p, src, r) => put(maps(src, r).back, p.x, p.y);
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
  const t = turned(src, r), c = r.crop ?? whole, m = maps(src, r);
  if (m.even) return `translate(${(0.5 - c.x) * t.w * k}px, ${(0.5 - c.y) * t.h * k}px) rotate(${r.straighten + 90 * r.turns}deg) scale(${m.zoom}) scaleX(${r.flip ? -1 : 1}) translate(${(-src.w * k) / 2}px, ${(-src.h * k) / 2}px)`;
  const [w, h] = [m.left.w * k, m.left.h * k];
  const q = times([[w, 0, 0], [0, h, 0], [0, 0, 1]], times(m.back, [[1 / (src.w * k), 0, 0], [0, 1 / (src.h * k), 0], [0, 0, 1]])), n = (r1, c1) => q[r1][c1] / q[2][2];
  return `matrix3d(${[n(0, 0), n(1, 0), 0, n(2, 0), n(0, 1), n(1, 1), 0, n(2, 1), 0, 0, 1, 0, n(0, 2), n(1, 2), 0, 1].map((v) => v.toFixed(12)).join(", ")})`;
}

// marks drawn on one edit's picture, where they belong on another's: they
// stay on what they mark when the photo is turned, flipped or straightened.
// One that then stands outside the picture keeps its place there, so turning
// back brings it back as it was
export function carried(marks, src, from, to) {
  const [a, b] = [maps(src, from), maps(src, to)], even = (r, m) => m.even && !r.straighten;
  const alike = (m) => m.key.split(",").filter((_, i) => i < 5 || i > 8).join();
  const plain = (even(from, a) && even(to, b)) || alike(a) === alike(b);
  const across = (to.turns + from.turns) % 2 !== 0;
  // (one far outside the photo may stand behind the camera: held in front of it, and near)
  const near = (m, p) => { const w = Math.max(0.05, m[2][0] * p.x + m[2][1] * p.y + m[2][2]), on = (v) => Math.max(-50, Math.min(50, v / w)); return { x: on(m[0][0] * p.x + m[0][1] * p.y + m[0][2]), y: on(m[1][0] * p.x + m[1][1] * p.y + m[1][2]) }; };
  const p = (q) => near(b.back, near(a.out, q)), one = (q) => ({ x: Math.max(0, Math.min(1, q.x)), y: Math.max(0, Math.min(1, q.y)) });
  const grow = (q) => { const c = one(q); return scale(one(p(c)), src, to) / scale(c, src, from); };
  const wide = (v, k) => (v * k * a.left.w) / b.left.w;
  const middle = (r) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });
  const corners = (r) => [{ x: r.x, y: r.y }, { x: r.x + r.w, y: r.y }, { x: r.x + r.w, y: r.y + r.h }, { x: r.x, y: r.y + r.h }];
  const boxed = (r, k) => {
    const o = p(middle(r)), [pw, ph] = [r.w * a.left.w * k, r.h * a.left.h * k];
    const w = (across ? ph : pw) / b.left.w, h = (across ? pw : ph) / b.left.h;
    return { x: o.x - w / 2, y: o.y - h / 2, w, h };
  };
  // the least upright rectangle over every pixel of the photo that `r` covered
  const covering = (r) => {
    const photo = corners(whole).map((q) => put(a.back, q.x, q.y)), turn = (o, q, s) => (q.x - o.x) * (s.y - o.y) - (q.y - o.y) * (s.x - o.x);
    const way = Math.sign(turn(photo[0], photo[1], photo[2]));
    let area = corners(r);
    for (let i = 0; i < 4; i++) {
      const side = (s) => turn(photo[i], photo[(i + 1) % 4], s) * way;
      area = area.flatMap((s, j) => {
        const t = area[(j + 1) % area.length], [ds, dt] = [side(s), side(t)], k = ds / (ds - dt);
        return [...(ds >= 0 ? [s] : []), ...(ds >= 0 !== dt >= 0 ? [{ x: s.x + (t.x - s.x) * k, y: s.y + (t.y - s.y) * k }] : [])];
      });
    }
    if (!area.length) return r;
    const at = area.map((q) => { const s = put(a.out, q.x, q.y); return put(b.back, s.x, s.y); }), xs = at.map((q) => q.x), ys = at.map((q) => q.y);
    const [x0, y0, x1, y1] = [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
    return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
  };
  return marks.map((m) => {
    if (isPut(m)) { const k = grow(m.at); return putCarried(m, p(m.at), (v) => wide(v, k), from, to); }
    const n = { ...m };
    if (m.points) { const c = m.points.length; n.width = wide(m.width, grow({ x: m.points.reduce((s, q) => s + q.x / c, 0), y: m.points.reduce((s, q) => s + q.y / c, 0) })); n.points = m.points.map(p); }
    if (m.from) { n.width = wide(m.width, grow({ x: (m.from.x + m.to.x) / 2, y: (m.from.y + m.to.y) / 2 })); n.from = p(m.from); n.to = p(m.to); }
    if (m.at) { n.size = wide(m.size, grow(m.at)); n.at = p(m.at); }
    if (m.rect && (m.kind === "blur" || m.kind === "cover")) {
      // as strong as where it has to be strongest, and over all it hid
      const k = Math.max(...corners(m.rect).map(grow));
      if (m.size) n.size = wide(m.size, k);
      n.rect = plain ? boxed(m.rect, k) : covering(m.rect);
    } else if (m.rect) { const k = grow(middle(m.rect)); n.width = wide(m.width, k); n.rect = boxed(m.rect, k); }
    return n;
  });
}

// the marks as they are saved: where they were drawn, in the crop or not (the
// device cuts what older versions read, recipe.rs), no wider than the device
// takes, and a blur never too weak to hide
export function keptMarks(marks, crop) {
  const most = 0.5 / (crop?.w ?? 1);
  return marks.map((m) => {
    if (isPut(m)) return m;
    if (m.kind === "blur") return { ...m, size: Math.min(most, Math.max(0.005, m.size)) };
    return { ...m, ...(m.width ? { width: Math.min(most, m.width) } : {}), ...(m.size ? { size: Math.min(most, m.size) } : {}) };
  });
}
