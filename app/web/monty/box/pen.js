// What a program of his draws with (docs/design/monty.md, Mania mode): a
// canvas's own words, so that he can write what he knows, each held to
// numbers that are some and to a price. No text, no picture from elsewhere,
// nothing read back. The canvas itself never comes into the program's hands.
"use strict";

import { Bad } from "./read.js";
import { Given, Over, num, str } from "./run.js";

export const MOST = {
  points: 8_000, // of all paths in one frame
  inks: 800, // fills, lines and cuts in one frame, a long path as several (`price`)
  dashes: 10_000, // of dashed lines in one frame
  shades: 200, // gradients in one frame
  saves: 40, // one in another
};
const FAR = 1000; // px from his middle: further away is not to be seen
const LARGE = 40; // times as large
const NAMED = /^[a-z]{3,20}$/i, HEX = /^#(?:[\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i, MADE = /^(?:rgb|hsl)a?\((?:-?[\d.]{1,12}deg)?[\d.,%/ +-]{3,60}\)$/i;
const BLENDS = new Set(["source-over", "source-atop", "source-in", "source-out", "destination-over", "destination-out", "destination-in", "destination-atop", "lighter", "xor", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity"]);
const PLAIN = [["fillStyle", "#000"], ["strokeStyle", "#000"], ["lineWidth", 1], ["lineCap", "butt"], ["lineJoin", "miter"], ["globalAlpha", 1], ["globalCompositeOperation", "source-over"], ["shadowBlur", 0], ["shadowColor", "#0000"], ["shadowOffsetX", 0], ["shadowOffsetY", 0], ["lineDashOffset", 0]];
const FROM_TO = new Map([["lineWidth", [0, 200]], ["globalAlpha", [0, 1]], ["shadowBlur", [0, 16]], ["shadowOffsetX", [-60, 60]], ["shadowOffsetY", [-60, 60]], ["lineDashOffset", [-FAR, FAR]]]);
const ONE_OF = new Map([["lineCap", new Set(["butt", "round", "square"])], ["lineJoin", new Set(["miter", "round", "bevel"])], ["globalCompositeOperation", BLENDS]]);

const colour = (v) => { const s = str(v).trim(); return s.length < 130 && (NAMED.test(s) || HEX.test(s) || MADE.test(s)) ? s : null; };
const between = (v, least, most) => Math.max(least, Math.min(most, v));

class Shade extends Given {
  constructor(real) { super(); this.real = real; this.stops = 0; }
  call(name, args) {
    if (name !== "addColorStop") return super.call(name);
    const at = num(args[0]), c = colour(args[1]);
    if (++this.stops > 16) throw new Over("too many colours in one gradient");
    if (at >= 0 && at <= 1 && c) this.real.addColorStop(at, c);
    return undefined;
  }
}

// those that work on all of the picture, however little is drawn
const WHOLE = new Set(["source-in", "source-out", "destination-in", "destination-atop"]);

const times = (m, n) => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];

/** What one frame may cost, for all pens together */
export class Ink {
  constructor() { this.fresh(); }
  fresh() { this.points = this.inks = this.dashes = this.shades = 0; }
  use(what, n = 1) { this[what] += n; if (!(this[what] <= MOST[what])) throw new Over({ points: "too many points in one picture", inks: "too much drawn in one picture", dashes: "too much dashed line in one picture", shades: "too many gradients in one picture" }[what]); }
}

// a way that takes numbers alone: with one that is none, or too far off, it does nothing
const sure = (args, n) => { const all = Array.from({ length: n }, (_, i) => num(args[i])); return all.every((v) => Math.abs(v) <= FAR) ? all : null; };

export class Pen extends Given {
  /** `base`: the transform of a picture's own px to the canvas's. `head`: where his head is now, as a transform */
  constructor(ctx, base, ink, head) {
    super();
    Object.assign(this, { ctx, base, ink, head, saved: [], at: null, dash: null, cut: 0, has: null, way: null });
  }

  begin() {
    this.ctx.save();
    this.saved = [];
    this.at = [1, 0, 0, 1, 0, 0];
    this.has = new Map(PLAIN);
    this.dash = null;
    this.cut = 0;
    this.path();
    this.moved();
  }
  // whatever he left open is closed: the next frame begins as the first
  end() { for (const _ of this.saved) this.ctx.restore(); this.saved = []; this.ctx.restore(); }

  // the path so far, in the picture's px whatever it was turned and sized by: its points and length, where it is and where it began
  path() { this.ctx.beginPath(); this.way = { points: 0, length: 0, now: null, from: null }; }
  moved() {
    const [a, b, c, d, e, f] = this.at;
    this.seen = [a, b, c, d].every((v) => Math.abs(v) <= LARGE) && Math.abs(e) <= 4 * FAR && Math.abs(f) <= 4 * FAR;
    if (this.seen) this.ctx.setTransform(...times(this.base, this.at));
  }
  by(m) { this.at = times(this.at, m); this.moved(); }
  size() { const [a, b, c, d] = this.at; return Math.max(Math.hypot(a, b), Math.hypot(c, d)); }
  // on to a point, by a line or by a curve `far` long at most in his own px; false where it is out of all size, and nothing is drawn.
  // `lift`: without a line, as another path in this one
  to(x, y, n = 1, far = 0, lift = false) {
    this.ink.use("points", n);
    if (!this.seen) return false;
    const [a, b, c, d, e, f] = this.at, at = [a * x + c * y + e, b * x + d * y + f], w = this.way;
    w.points += n;
    if (w.now && !lift) w.length += far * this.size() || Math.hypot(at[0] - w.now[0], at[1] - w.now[1]);
    else w.length += far * this.size();
    if (lift || !w.from) w.from = at;
    w.now = at;
    return true;
  }
  // a point of the picture in his own px, as they are now
  back([x, y]) { const [a, b, c, d, e, f] = this.at, of = a * d - b * c; return [(d * (x - e) - c * (y - f)) / of, (a * (y - f) - b * (x - e)) / of]; }
  close() { const w = this.way; this.ink.use("points"); if (w.now) { w.points++; w.length += Math.hypot(w.now[0] - w.from[0], w.now[1] - w.from[1]); w.now = w.from; } }

  // what a fill, a line or a cut costs: by the path's points and length, dearer with a glow, in what was cut out by a path, and where the whole picture is worked on
  inks(kind, way = this.way) {
    const path = way.points / 50 + way.length / 2000;
    this.ink.use("inks", (1 + path + this.cut) * (this.has.get("shadowBlur") ? 8 : 1) * (WHOLE.has(this.has.get("globalCompositeOperation")) ? 4 : 1));
    if (kind === "cut") this.cut += path / 4;
    if (kind === "line" && this.dash && this.seen) {
      // a line of dots too fine to see is drawn whole; it is as fine as it is sized now
      const [a, b, c, d] = this.at, one = this.dash.long * (Math.abs(a * d - b * c) / (this.size() || 1));
      if (one >= 2) this.ink.use("dashes", (way.length / one) * Math.ceil(this.dash.of.length / 2));
      this.ctx.setLineDash(one >= 2 ? this.dash.of : []);
    }
    return this.seen;
  }

  read(name) { return this.has.get(name); }
  write(name, v) {
    if (!this.has.has(name)) throw new Bad(`a pen has no ${name.slice(0, 40)}`);
    let set = v;
    if (FROM_TO.has(name)) { set = num(v); if (Number.isNaN(set)) return; set = between(set, ...FROM_TO.get(name)); }
    else if (ONE_OF.has(name)) { if (!ONE_OF.get(name).has(v)) return; }
    else if (!(v instanceof Shade)) { set = colour(v); if (!set) return; }
    else if (name === "shadowColor") return;
    this.has.set(name, set);
    this.ctx[name] = set instanceof Shade ? set.real : set;
  }

  call(name, args) {
    const does = WAYS.get(name);
    if (!does) throw new Bad(`a pen can't ${name.slice(0, 40)}`);
    return does(this, args);
  }
}

const numbered = (n, act) => (p, args) => { const all = sure(args, n); if (all) act(p, all, args); };
const arc = (p, [x, y, rx, ry, turn, from, to], back) => {
  if (rx < 0 || ry < 0) return;
  const on = (a) => { const [u, v] = [rx * Math.cos(a), ry * Math.sin(a)]; return [x + u * Math.cos(turn) - v * Math.sin(turn), y + u * Math.sin(turn) + v * Math.cos(turn)]; };
  // a line leads to where it begins
  if (p.to(...on(from)) && p.to(...on(to), 4, Math.max(rx, ry) * 2 * Math.PI)) p.ctx.ellipse(x, y, rx, ry, turn, from, to, Boolean(back));
};
const box = (p, [x, y, w, h]) => { if (p.to(x, y, 4, 2 * (Math.abs(w) + Math.abs(h)), true)) p.ctx.rect(x, y, w, h); };
const round = (p, [x, y, w, h], corner) => {
  const r = Math.max(0, Math.min(Math.abs(num(Array.isArray(corner) ? corner[0] : corner ?? 0)) || 0, Math.abs(w) / 2, Math.abs(h) / 2)), [l, t, wide, high] = [Math.min(x, x + w), Math.min(y, y + h), Math.abs(w), Math.abs(h)], c = p.ctx;
  if (!p.to(l + r, t, 12, 2 * (wide + high), true)) return;
  c.moveTo(l + r, t);
  c.arcTo(l + wide, t, l + wide, t + high, r);
  c.arcTo(l + wide, t + high, l, t + high, r);
  c.arcTo(l, t + high, l, t, r);
  c.arcTo(l, t, l + wide, t, r);
  c.closePath();
};
// round a corner: with a large radius and a sharp corner a canvas goes far past it, so there it goes to the corner alone
const corner = (p, [a, b, x, y, r]) => {
  if (r < 0 || !p.seen) return;
  if (!p.way.now) { if (p.to(a, b, 2, 0, true)) p.ctx.moveTo(a, b); return; }
  const [from, to] = [p.back(p.way.now), [x, y]].map((q) => Math.atan2(q[1] - b, q[0] - a)), half = Math.abs(Math.atan2(Math.sin(to - from), Math.cos(to - from))) / 2, off = r / Math.tan(half);
  // (also where he was made flat, and there is no way back)
  if (!(off <= FAR)) { if (p.to(a, b, 2)) p.ctx.lineTo(a, b); return; }
  const [s, e] = [from, to].map((w) => [a + off * Math.cos(w), b + off * Math.sin(w)]);
  p.to(...s, 2);
  p.to(...e, 2, 2 * off);
  p.ctx.arcTo(a, b, x, y, r);
};
const alone = (p, w, h) => { const size = p.size(); return { points: 4, length: p.seen ? 2 * (Math.abs(w) + Math.abs(h)) * size : 0 }; };
const shade = (p, make) => { p.ink.use("shades"); return new Shade(make()); };

const WAYS = new Map(Object.entries({
  save(p) { if (p.saved.length >= MOST.saves) throw new Over("save without restore"); p.saved.push({ at: p.at, has: new Map(p.has), dash: p.dash, cut: p.cut }); p.ctx.save(); },
  restore(p) { const s = p.saved.pop(); if (!s) return; Object.assign(p, s); p.ctx.restore(); p.moved(); },
  translate: numbered(2, (p, [x, y]) => p.by([1, 0, 0, 1, x, y])),
  rotate: numbered(1, (p, [a]) => p.by([Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a), 0, 0])),
  scale(p, args) { const [x, y] = [num(args[0]), num(args.length > 1 ? args[1] : args[0])]; if (Number.isFinite(x) && Number.isFinite(y)) p.by([x, 0, 0, y, 0, 0]); },
  transform: numbered(6, (p, m) => p.by(m)),
  resetTransform(p) { p.at = [1, 0, 0, 1, 0, 0]; p.moved(); },
  // from here on it is worn: it leans and hops with his head
  onHead(p) { p.by(p.head()); },
  beginPath(p) { p.path(); },
  closePath(p) { p.close(); p.ctx.closePath(); },
  moveTo: numbered(2, (p, [x, y]) => { if (p.to(x, y, 1, 0, true)) p.ctx.moveTo(x, y); }),
  lineTo: numbered(2, (p, [x, y]) => { if (p.to(x, y)) p.ctx.lineTo(x, y); }),
  quadraticCurveTo: numbered(4, (p, [a, b, x, y]) => { if (p.to(a, b) && p.to(x, y, 2)) p.ctx.quadraticCurveTo(a, b, x, y); }),
  bezierCurveTo: numbered(6, (p, [a, b, c, d, x, y]) => { if (p.to(a, b) && p.to(c, d) && p.to(x, y, 2)) p.ctx.bezierCurveTo(a, b, c, d, x, y); }),
  arc: numbered(5, (p, [x, y, r, from, to], args) => arc(p, [x, y, r, r, 0, from, to], args[5])),
  ellipse: numbered(7, (p, all, args) => arc(p, all, args[7])),
  arcTo: numbered(5, corner),
  rect: numbered(4, box),
  roundRect: numbered(4, (p, all, args) => round(p, all, args[4])),
  fill(p, args) { if (p.inks("fill")) p.ctx.fill(args[0] === "evenodd" ? "evenodd" : "nonzero"); },
  stroke(p) { if (p.inks("line")) p.ctx.stroke(); },
  clip(p, args) { if (p.inks("cut")) p.ctx.clip(args[0] === "evenodd" ? "evenodd" : "nonzero"); },
  fillRect: numbered(4, (p, [x, y, w, h]) => { if (p.inks("fill", alone(p, w, h))) p.ctx.fillRect(x, y, w, h); }),
  clearRect: numbered(4, (p, [x, y, w, h]) => { if (p.inks("fill", alone(p, w, h))) p.ctx.clearRect(x, y, w, h); }),
  strokeRect: numbered(4, (p, [x, y, w, h]) => { if (p.inks("line", alone(p, w, h))) p.ctx.strokeRect(x, y, w, h); }),
  setLineDash(p, [l]) {
    const all = Array.isArray(l) && l.length <= 8 ? l.map((v) => between(num(v) || 0, 0, FAR)) : [];
    const long = all.reduce((a, b) => a + b, 0);
    p.dash = long > 0 ? { of: all, long } : null;
    if (!p.dash) p.ctx.setLineDash([]);
  },
  createLinearGradient(p, args) { const all = sure(args, 4) ?? [0, 0, 1, 0]; return shade(p, () => p.ctx.createLinearGradient(...all)); },
  createRadialGradient(p, args) { const [a, b, r, x, y, s] = sure(args, 6) ?? [0, 0, 0, 0, 0, 1]; return shade(p, () => p.ctx.createRadialGradient(a, b, Math.abs(r), x, y, Math.abs(s))); },
}));
