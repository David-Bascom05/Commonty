// A flat drawing: layers of lines, areas and letters, in the file's own
// measure (mm), y down. What KiCad's, Gerber's and DXF's readers make and what
// ink.js draws. Everything is counted for the whole drawing, each repeat too.
"use strict";

import { Bad, Budget, Grow } from "./bytes.js";
import { glyph } from "./strokes.js";

const TOO_MUCH = "This drawing has more in it than can be shown here.";
export const LINE = 0, AREA = 1, HOLE = 2, LETTER = 3; // HOLE: one more ring of the area before it
export const FINE = 1e6; // to a mm: finer than KiCad's own smallest step is the same place
const TAU = Math.PI * 2;
// a number for a word, to find what may be the same
const numberOf = (s) => { let h = 7; for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193); return h; };

// a place: turned and mirrored about a point, then moved
export const still = [1, 0, 0, 1, 0, 0];
export const at = (x, y, degrees = 0, flip = 1) => {
  const quarter = ((degrees % 360) + 360) % 360, a = (quarter * Math.PI) / 180;
  const c = quarter === 90 || quarter === 270 ? 0 : Math.cos(a), s = quarter === 180 ? 0 : Math.sin(a);
  return [c * flip, -s * flip, s, c, x, y];
};
// `inner` first, then `outer`
export const within = (o, i) => [o[0] * i[0] + o[2] * i[1], o[1] * i[0] + o[3] * i[1], o[0] * i[2] + o[2] * i[3], o[1] * i[2] + o[3] * i[3], o[0] * i[4] + o[2] * i[5] + o[4], o[1] * i[4] + o[3] * i[5] + o[5]];
export const put = (t, x, y) => [t[0] * x + t[2] * y + t[4], t[1] * x + t[3] * y + t[5]];

// round shapes as points, closer than a five-thousandth of a mm or so to the round one
export function arc(x, y, r, from, sweep) {
  const n = Math.max(2, Math.min(720, Math.ceil(Math.abs(sweep) / Math.max(0.012, 2 * Math.acos(Math.max(0, 1 - 0.002 / Math.max(r, 1e-6))))))), out = [];
  for (let i = 0; i <= n; i++) { const a = from + (sweep * i) / n; out.push(x + r * Math.cos(a), y + r * Math.sin(a)); }
  return out;
}
export const circle = (x, y, r) => arc(x, y, r, 0, TAU).slice(0, -2);
// through three points; a straight line where they are in one
export function through([ax, ay], [bx, by], [cx, cy]) {
  const d = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by)), a = ax * ax + ay * ay, b = bx * bx + by * by, c = cx * cx + cy * cy;
  const x = (a * (by - cy) + b * (cy - ay) + c * (ay - by)) / d, y = (a * (cx - bx) + b * (ax - cx) + c * (bx - ax)) / d, r = Math.hypot(ax - x, ay - y);
  if (!Number.isFinite(r) || r > 1e5) return [ax, ay, bx, by, cx, cy];
  const f = Math.atan2(ay - y, ax - x), turn = (v) => ((v % TAU) + TAU) % TAU, m = turn(Math.atan2(by - y, bx - x) - f), e = turn(Math.atan2(cy - y, cx - x) - f);
  return arc(x, y, r, f, m <= e ? e : e - TAU);
}
export function curve([ax, ay], [bx, by], [cx, cy], [dx, dy]) {
  const out = [];
  for (let i = 0; i <= 32; i++) { const t = i / 32, u = 1 - t, p = u * u * u, q = 3 * u * u * t, r = 3 * u * t * t, s = t * t * t; out.push(p * ax + q * bx + r * cx + s * dx, p * ay + q * by + r * cy + s * dy); }
  return out;
}
export const box = (w, h) => [-w / 2, -h / 2, w / 2, -h / 2, w / 2, h / 2, -w / 2, h / 2];
// a box with corners rounded by `r` or cut by `cut`, `cuts` says which: top left, top right, bottom right, bottom left
export function rounded(w, h, r, cut = 0, cuts = []) {
  const out = [], x = w / 2, y = h / 2;
  [[-1, -1, Math.PI], [1, -1, -Math.PI / 2], [1, 1, 0], [-1, 1, Math.PI / 2]].forEach(([sx, sy, a], i) => {
    if (cuts[i]) out.push(...(sx * sy > 0 ? [sx * x, sy * (y - cut), sx * (x - cut), sy * y] : [sx * (x - cut), sy * y, sx * x, sy * (y - cut)]));
    else if (r > 1e-6) out.push(...arc(sx * (x - r), sy * (y - r), r, a, Math.PI / 2));
    else out.push(sx * x, sy * y);
  });
  return out;
}
// lines broken into dashes: `pattern` is on, off, on, off ..
export function dashed(pts, pattern) {
  const whole = pattern.reduce((a, b) => a + b, 0), out = [];
  let far = 0;
  for (let i = 0; i + 3 < pts.length; i += 2) far += Math.hypot(pts[i + 2] - pts[i], pts[i + 3] - pts[i + 1]);
  if (!(whole > 0) || (far / whole) * pattern.length > 20_000) return [pts];
  let k = 0, left = pattern[0], now = [pts[0], pts[1]];
  for (let i = 0; i + 3 < pts.length; i += 2) {
    let x = pts[i], y = pts[i + 1], l = Math.hypot(pts[i + 2] - x, pts[i + 3] - y);
    const dx = (pts[i + 2] - x) / (l || 1), dy = (pts[i + 3] - y) / (l || 1);
    while (l > left) {
      x += dx * left; y += dy * left; l -= left;
      if (k % 2 === 0) { now.push(x, y); out.push(now); }
      now = [x, y];
      k = (k + 1) % pattern.length;
      left = pattern[k];
    }
    left -= l;
    if (k % 2 === 0) now.push(pts[i + 2], pts[i + 3]);
  }
  if (k % 2 === 0 && now.length > 2) out.push(now);
  return out;
}

class Layer {
  constructor(plan, name, look) {
    Object.assign(this, { plan, name, label: name, colour: "#888888", clear: 1, of: [name], least: 0 }, look);
    this.letters = [];
    this.number = numberOf(name);
    if (plan.bare) return;
    this.pts = new Grow(Float64Array, 40_000_000, TOO_MUCH);
    this.from = new Grow(Uint32Array, 4_000_000, TOO_MUCH);
    this.width = new Grow(Float32Array, 4_000_000, TOO_MUCH);
    this.kind = new Grow(Uint8Array, 4_000_000, TOO_MUCH);
    this.tint = new Grow(Uint16Array, 4_000_000, TOO_MUCH);
    this.item = new Grow(Uint32Array, 4_000_000, TOO_MUCH);
    this.box = new Grow(Float32Array, 16_000_000, TOO_MUCH);
  }
  #shape(kind, pts, t, width, colour, around) {
    const p = this.plan, n = pts.length;
    if (n < 2) return;
    p.points.take(n / 2);
    p.shapes.take();
    if (p.bare) {
      const b = p.box, e = width / 2;
      for (let k = 0; k < n; k += 2) { const [x, y] = put(t, pts[k], pts[k + 1]); b[0] = Math.min(b[0], x - e); b[1] = Math.min(b[1], y - e); b[2] = Math.max(b[2], x + e); b[3] = Math.max(b[3], y + e); }
      return;
    }
    this.from.push(this.pts.n);
    this.pts.room(n);
    const a = this.pts.a;
    let i = this.pts.n, x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity, h = p.hash;
    for (let k = 0; k < n; k += 2) {
      const x = t[0] * pts[k] + t[2] * pts[k + 1] + t[4], y = t[1] * pts[k] + t[3] * pts[k + 1] + t[5];
      if (!(Math.abs(x) < 1e7 && Math.abs(y) < 1e7)) throw new Bad(TOO_MUCH);
      a[i++] = x; a[i++] = y;
      if (x < x0) x0 = x;
      if (x > x1) x1 = x;
      if (y < y0) y0 = y;
      if (y > y1) y1 = y;
      h = Math.imul(h ^ Math.round(x * FINE), 0x01000193); h = Math.imul(h ^ (h >>> 15) ^ Math.round(y * FINE), 0x85ebca6b);
    }
    this.pts.n = i;
    this.width.push(width);
    this.kind.push(kind);
    this.tint.push(colour ? p.tint(colour) : 0);
    this.item.push(p.items.length);
    p.hash = Math.imul(h ^ ((kind === LETTER ? numberOf(this.letters[width]) : Math.round(width * 1e4)) + kind * 7 + this.number), 0x5bd1e995) ^ (colour ? numberOf(colour) : 0);
    p.open = true;
    const w = width / 2;
    if (around) { x0 = Math.min(x0, around[0]); y0 = Math.min(y0, around[1]); x1 = Math.max(x1, around[2]); y1 = Math.max(y1, around[3]); }
    this.box.push3(x0 - w, y0 - w, x1 + w); this.box.push(y1 + w);
    if (kind !== HOLE) { const b = p.box; b[0] = Math.min(b[0], x0 - w); b[1] = Math.min(b[1], y0 - w); b[2] = Math.max(b[2], x1 + w); b[3] = Math.max(b[3], y1 + w); }
  }
  line(pts, width, { t = still, colour, around } = {}) { this.#shape(LINE, pts, t, width, colour, around); return this; }
  // an area, and more rings of it: a hole, or a piece apart
  area(rings, { t = still, colour, edge = 0 } = {}) { rings.forEach((r, i) => this.#shape(i ? HOLE : AREA, r, t, i ? 0 : edge, colour)); return this; }
  letter(c, spot, colour, around) { this.letters.push(c); this.#shape(LETTER, spot, still, this.letters.length - 1, colour, around); }
}

// `of`: only the box of what would be drawn is wanted, counted with that plan's own
export class Plan {
  constructor(of = null) {
    this.bare = Boolean(of);
    this.layers = [];
    this.byName = new Map();
    this.points = of?.points ?? new Budget(30_000_000, TOO_MUCH);
    this.shapes = of?.shapes ?? new Budget(4_000_000, TOO_MUCH);
    this.items = []; // a number for each item, from all that is drawn of it: only to find those that may be the same (told.js)
    this.hash = 1;
    this.open = false; // something is drawn since the last
    this.tints = [""]; // colours other than their layer's
    this.tinted = new Map();
    this.box = [Infinity, Infinity, -Infinity, -Infinity];
    this.left = 0; // items there is no way to draw here
  }
  layer(name, look = {}) {
    let l = this.byName.get(name);
    if (!l) { l = new Layer(this, name, look); this.layers.push(l); this.byName.set(name, l); }
    return l;
  }
  tint(colour) {
    let i = this.tinted.get(colour);
    if (i === undefined) { if (this.tints.length > 60_000) throw new Bad(TOO_MUCH); i = this.tints.push(colour) - 1; this.tinted.set(colour, i); }
    return i;
  }
  // what was drawn since the last is one item, for telling what changed
  end() { if (this.open) { this.items.push(this.hash >>> 0); this.hash = 1; this.open = false; } }
}

// Characters KiCad writes out in names, as they can't stand there: {slash}
const WRITTEN = { slash: "/", backslash: "\\", space: " ", dblquote: "\"", lt: "<", gt: ">", colon: ":", bar: "|", brace: "{", tab: "\t", return: "\n" };
const meant = (s) => (s.includes("{") ? s.replace(/(?<![~^_$])\{(\w+)\}/g, (all, k) => (Object.hasOwn(WRITTEN, k) ? WRITTEN[k] : all)) : s);

// KiCad's marks in a text: ~{over}, ^{raised}, _{lowered}
function runs(line) {
  if (!/[~^_]\{/.test(line)) return [[line, 0, false]];
  const out = [], open = [];
  let now = "", up = 0, over = false;
  const cut = () => { if (now) out.push([now, up, over]); now = ""; };
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if ("~^_".includes(c) && line[i + 1] === "{" && open.length < 8) { cut(); open.push([up, over]); if (c === "~") over = true; else up = c === "^" ? 1 : -1; i++; } else if (c === "}" && open.length) { cut(); [up, over] = open.pop(); } else now += c;
  }
  cut();
  return out;
}
const WIDE = 1.05; // the pen's way for a letter there is no glyph of
const ways = new Map();
function wayOf(line) {
  if (ways.has(line)) return ways.get(line);
  let on = 0;
  for (const [text, up] of runs(line)) for (const c of text.replace(/\t/g, "    ")) on += (glyph(c)?.on ?? WIDE) * (up ? 0.8 : 1);
  if (ways.size < 20_000) ways.set(line, on);
  return on;
}
export const PITCH = 1.61, UP = { top: 1.04, center: 0.46, bottom: -0.13 };
// how wide and high a text is: [w, h], for a size of [w, h]
export const extent = (text, [w, h]) => { const lines = meant(text).split("\n"); return [Math.max(...lines.map(wayOf)) * w, (1 + (lines.length - 1) * PITCH) * h]; };

// A text on a layer. `t` is where its point is and how it is turned; `size`
// [w, h] of a capital; `h` and `v` say which side of it is at the point
export function text(layer, words, { t, size: [w, h], width, h: side = "center", v = "center", colour, slant = 0 }) {
  if (words.length > 100_000) throw new Bad(TOO_MUCH);
  const lines = meant(words).split("\n"), all = lines.length;
  const first = v === "base" ? 0 : v === "top" ? UP.top : v === "bottom" ? UP.bottom - (all - 1) * PITCH : UP.center - ((all - 1) * PITCH) / 2;
  lines.forEach((line, n) => {
    const way = wayOf(line) * w;
    let x = side === "left" ? width * 0.65 : side === "right" ? -way - width * 0.65 : -way / 2;
    const y = (first + n * PITCH) * h, corners = [put(t, x, y - h), put(t, x + way, y - h), put(t, x + way, y + 0.3 * h), put(t, x, y + 0.3 * h)];
    const around = [Math.min(...corners.map((c) => c[0])), Math.min(...corners.map((c) => c[1])), Math.max(...corners.map((c) => c[0])), Math.max(...corners.map((c) => c[1]))];
    for (const [part, up, over] of runs(line)) {
      const k = up ? 0.8 : 1, base = y - (up > 0 ? 0.29 : up < 0 ? -0.11 : 0) * h, from = x;
      for (const c of part.replace(/\t/g, "    ")) {
        const g = glyph(c);
        if (g) for (const s of g.strokes) layer.line(s.map((p, i) => (i % 2 ? base - p * h * k : x + p * w * k + slant * s[i + 1] * h * k)), width, { t, colour, around });
        // a letter of another script: the device's own, in the place kept for it
        else layer.letter(c, [...put(t, x, base), ...put(t, x + w * k, base), ...put(t, x, base - h * k)], colour, around);
        x += (g?.on ?? WIDE) * w * k;
      }
      if (over) layer.line([from + 0.05 * w, base - 1.28 * h, x - 0.05 * w, base - 1.28 * h], width, { t, colour, around });
    }
  });
}
