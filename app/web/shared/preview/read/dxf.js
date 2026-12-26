// A drawing in DXF as a plan: a layer for each of its own. Written from the
// group codes Autodesk publishes; how a polyline's bend and a spline are worked
// out is as in ForgeCAD's reader (David's).
"use strict";

import { Bad, Budget, Grow, num } from "./bytes.js";
import { GROUND } from "./board.js";
import { Plan, arc, circle, dashed, extent, text, within } from "./plan.js";

const NOT_ONE = "This isn't a DXF file this can read.", TOO_MUCH = "This drawing has more in it than can be shown here.";
const TAU = Math.PI * 2, DEEP = 16; // blocks in blocks
// a drawing's unit in mm, by its number
const UNITS = { 1: 25.4, 2: 304.8, 4: 1, 5: 10, 6: 1000, 7: 1e6, 8: 25.4e-6, 9: 0.0254, 10: 914.4, 13: 0.001, 14: 100 };

// a colour by its number, as every program that draws these has it; one too
// dark for the ground is made lighter
const PLAIN = [null, [255, 0, 0], [255, 255, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [255, 0, 255], [255, 255, 255], [128, 128, 128], [192, 192, 192]];
export function lit([r, g, b]) {
  const light = (0.3 * r + 0.59 * g + 0.11 * b) / 255, up = light < 0.3 ? (0.3 - light) / (1 - light) : 0;
  return `#${[r, g, b].map((v) => Math.round(v + (255 - v) * up).toString(16).padStart(2, "0")).join("")}`;
}
function numbered(i) {
  if (i < 10) return lit(PLAIN[i] ?? PLAIN[7]);
  if (i > 249) return lit(Array(3).fill([51, 91, 132, 173, 214, 255][i - 250] ?? 255));
  const h = Math.floor(i / 10) - 1, v = [255, 165, 127, 76, 38][Math.floor((i % 10) / 2)], a = h / 4, x = 1 - Math.abs((a % 2) - 1);
  const c = [[1, x, 0], [x, 1, 0], [0, 1, x], [0, x, 1], [x, 0, 1], [1, 0, x]][Math.floor(a)];
  return lit(c.map((n) => Math.round(v * (i % 2 ? (n + 1) / 2 : n))));
}
const whole = (n) => lit([(n >> 16) & 255, (n >> 8) & 255, n & 255]);

// from one point to the next: straight, or bent by the tangent of a quarter of its angle
function bent(ax, ay, bx, by, bulge) {
  if (!bulge) return [ax, ay, bx, by];
  const dx = bx - ax, dy = by - ay, k = (1 - bulge * bulge) / (4 * bulge), cx = (ax + bx) / 2 - dy * k, cy = (ay + by) / 2 + dx * k;
  const out = arc(cx, cy, Math.hypot(ax - cx, ay - cy), Math.atan2(ay - cy, ax - cx), 4 * Math.atan(bulge));
  out[0] = ax; out[1] = ay; out[out.length - 2] = bx; out[out.length - 1] = by;
  return out;
}
function ellipse(cx, cy, mx, my, ratio, from, to) {
  let sweep = to - from;
  while (sweep <= 1e-9) sweep += TAU;
  sweep = Math.min(sweep, TAU);
  const n = Math.max(8, Math.ceil((sweep / TAU) * 180)), out = [];
  for (let i = 0; i <= n; i++) { const t = from + (sweep * i) / n, c = Math.cos(t), s = Math.sin(t) * ratio; out.push(cx + mx * c - my * s, cy + my * c + mx * s); }
  return out;
}
// points on a B-spline, by de Boor's way; `ctrl` as x, y, weight
function spline(ctrl, knots, p, steps) {
  const n = ctrl.length / 3, out = [];
  if (!(p >= 1 && p <= 25 && n > p && knots.length >= n + p + 1)) return null;
  for (let k = p; k < n; k++) {
    const u0 = knots[k], u1 = knots[k + 1];
    if (!(u1 > u0)) continue;
    const parts = p === 1 ? 1 : Math.max(4, Math.min(24, Math.ceil(400 / n)));
    steps.take(parts * p * p);
    for (let j = out.length ? 1 : 0; j <= parts; j++) {
      const u = u0 + ((u1 - u0) * j) / parts, d = [];
      for (let i = 0; i <= p; i++) { const a = (k - p + i) * 3, w = ctrl[a + 2]; d.push([ctrl[a] * w, ctrl[a + 1] * w, w]); }
      for (let r = 1; r <= p; r++) for (let i = p; i >= r; i--) { const lo = knots[k - p + i], wide = knots[i + 1 + k - r] - lo, f = wide > 0 ? (u - lo) / wide : 0; for (let c = 0; c < 3; c++) d[i][c] = d[i - 1][c] * (1 - f) + d[i][c] * f; }
      out.push(d[p][0] / d[p][2], d[p][1] / d[p][2]);
    }
  }
  return out.length > 2 && out.every(Number.isFinite) ? out : null;
}

// what a line of text says, its marks taken out
const signs = (s) => s.replace(/%%([dcp%])/gi, (_, c) => ({ d: "°", c: "Ø", p: "±", "%": "%" })[c.toLowerCase()]).replace(/%%[uok]/gi, "").replace(/\\U\+([0-9A-F]{4})/gi, (_, h) => String.fromCharCode(parseInt(h, 16))).replace(/([~^_])\{/g, "$1｛");
const parted = (s) => s.replace(/\\\\/g, "\u0001").replace(/\\\{/g, "\u0002").replace(/\\\}/g, "\u0003").replace(/\\P/g, "\n").replace(/\\~/g, " ").replace(/\\S([^;]*);/g, (_, v) => v.replace(/[\^#]\s*/, "/")).replace(/\\[ACFHQTWacfhpqtw][^;\\{}]*;/g, "").replace(/\\[LlOoKkNX]/g, "").replace(/[{}]/g, "").replace(/\^I/g, "    ").replace(/\u0001/g, "\\").replace(/\u0002/g, "{").replace(/\u0003/g, "}");

export function dxf(b) {
  const plan = new Plan(), steps = new Budget(40_000_000, TOO_MUCH), uses = new Budget(500_000, TOO_MUCH), cut = new Budget(2_000_000, TOO_MUCH);
  // every pair of a number and a value, by where the value stands
  const code = new Grow(Int16Array, 16_000_000, TOO_MUCH), from = new Grow(Uint32Array, 16_000_000, TOO_MUCH), to = new Grow(Uint32Array, 16_000_000, TOO_MUCH);
  if (String.fromCharCode(...b.subarray(0, 18)) === "AutoCAD Binary DXF") throw new Bad("This DXF file is a binary one, which can't be drawn here.");
  for (let i = b[0] === 0xef ? 3 : 0; i < b.length;) {
    let end = b.indexOf(10, i);
    if (end < 0) break;
    while (b[i] === 32) i++;
    const c = num(b, i, end);
    if (!Number.isInteger(c) || Math.abs(c) > 2000) { if (code.n) break; throw new Bad(NOT_ONE); }
    i = end + 1;
    end = b.indexOf(10, i);
    if (end < 0) end = b.length;
    let last = end;
    while (last > i && b[last - 1] <= 32) last--;
    while (i < last && b[i] <= 32) i++;
    code.push(c); from.push(i); to.push(last);
    i = end + 1;
  }
  const n = code.n, C = code.a, latin = new TextDecoder("windows-1252");
  let words = new TextDecoder("utf-8");
  const raw = (i) => (i < 0 ? "" : latin.decode(b.subarray(from.a[i], Math.min(to.a[i], from.a[i] + 300))));
  const string = (i) => (i < 0 ? "" : words.decode(b.subarray(from.a[i], Math.min(to.a[i], from.a[i] + 5000))));
  const value = (i) => num(b, from.a[i], to.a[i]);
  if (!n || !(C[0] === 0 || C[0] === 999)) throw new Bad(NOT_ONE);

  // an item: the pairs from `at` to `end`
  const next = (i) => { for (i++; i < n && C[i] !== 0;) i++; return i; };
  class Item {
    constructor(at) { this.at = at; this.end = next(at); this.kind = raw(at); steps.take(this.end - at); }
    find(c) { for (let i = this.at + 1; i < this.end; i++) if (C[i] === c) return i; return -1; }
    of(c, or = 0) { const i = this.find(c), v = i < 0 ? or : value(i); return Number.isFinite(v) ? v : or; }
    word(c) { return string(this.find(c)); }
    all(c) { const out = []; for (let i = this.at + 1; i < this.end; i++) if (C[i] === c) { const v = value(i); out.push(Number.isFinite(v) ? v : 0); } return out; }
  }

  const layers = new Map(), blocks = new Map(), types = new Map(), head = new Map();
  let first = null;
  for (let i = 0, last = -1; i < n;) {
    if (C[i] !== 0 || i === last) { i = next(i); continue; }
    last = i;
    const what = raw(i), name = what === "SECTION" && C[i + 1] === 2 ? raw(i + 1) : "";
    if (name === "HEADER") {
      for (i += 2; i < n && C[i] !== 0; i++) if (C[i] === 9) { const k = raw(i); if (/^\$(INSUNITS|LTSCALE|ACADVER|DWGCODEPAGE|EXTMIN|EXTMAX)$/.test(k)) head.set(k, i + 1); }
      if (Number(raw(head.get("$ACADVER") ?? -1).slice(2)) < 1021) { const page = /^ANSI_(\d+)$/i.exec(raw(head.get("$DWGCODEPAGE") ?? -1))?.[1] ?? "1252"; try { words = new TextDecoder({ 932: "shift_jis", 936: "gbk", 949: "euc-kr", 950: "big5" }[page] ?? `windows-${page}`); } catch { words = latin; } }
    } else if (name === "TABLES") {
      for (i = next(i); i < n && raw(i) !== "ENDSEC"; i = next(i)) {
        const kind = raw(i);
        if (kind === "LAYER") {
          if (layers.size > 20_000) throw new Bad(TOO_MUCH);
          const l = new Item(i), c = l.of(62, 7), own = l.find(420);
          layers.set(l.word(2), { colour: own < 0 ? numbered(Math.abs(c)) : whole(value(own)), off: c < 0 || (l.of(70) & 1) === 1, type: l.word(6) });
        } else if (kind === "LTYPE") { const l = new Item(i); types.set(l.word(2).toUpperCase(), l.all(49).slice(0, 40)); }
      }
    } else if (name === "BLOCKS") {
      let open = null;
      for (i = next(i); i < n && raw(i) !== "ENDSEC"; i = next(i)) {
        const kind = raw(i);
        if (kind === "BLOCK") { const l = new Item(i); open = { x: l.of(10), y: l.of(20), at: l.end, end: l.end }; blocks.set(l.word(2).toUpperCase(), open); } else if (kind === "ENDBLK") { if (open) open.end = i; open = null; } else if (open) open.end = next(i);
      }
    } else if (name === "ENTITIES") { first = i + 2; for (i = next(i); i < n && raw(i) !== "ENDSEC";) i = next(i); }
  }
  if (first === null) throw new Bad(NOT_ONE);

  // its measure; one of a whole country is in metres, and starts near nought
  const pair = (k) => { const i = head.get(k); return i === undefined ? [0, 0] : [value(i), value(i + 1)].map((v) => (Math.abs(v) < 1e15 ? v : 0)); };
  const [lo, hi] = [pair("$EXTMIN"), pair("$EXTMAX")], mm = UNITS[head.has("$INSUNITS") ? value(head.get("$INSUNITS")) : 0];
  let k = mm ?? 1, unit = mm ? "mm" : "";
  if (Math.max(hi[0] - lo[0], hi[1] - lo[1]) * k > 5e6) { k /= 1000; unit = mm ? "m" : ""; }
  const far = lo.map((v) => Math.trunc((v * k) / 1e6) * 1e6), scale = head.has("$LTSCALE") ? value(head.get("$LTSCALE")) || 1 : 1;
  const top = [k, 0, 0, -k, -far[0], far[1]];

  // where it is drawn, in what colour: `by` is the block's use it is part of
  function pen(e, t, by) {
    const own = e.word(8) || "0", name = own === "0" && by ? by.layer : own, l = layers.get(name) ?? { colour: numbered(7), off: false, type: "" };
    const layer = plan.layer(name, { colour: l.colour }), whole_ = e.find(420), c = e.of(62, 256);
    const colour = whole_ >= 0 ? whole(value(whole_)) : c === 0 ? by?.colour ?? numbered(7) : c > 0 && c < 256 ? numbered(c) : l.colour;
    let type = e.word(6).toUpperCase() || "BYLAYER";
    if (type === "BYLAYER") type = l.type.toUpperCase(); else if (type === "BYBLOCK") type = by?.type ?? "";
    const pattern = types.get(type), s = scale * e.of(48, 1);
    let on = null;
    if (pattern?.length > 1) {
      on = [];
      for (const v of pattern) { const gap = v < 0; if (gap === (on.length % 2 === 1)) on.push(Math.abs(v) * s); else if (on.length) on[on.length - 1] += Math.abs(v) * s; }
      if (on.length % 2) on.push(0);
      on = on.map((v, i) => (i % 2 ? v : Math.max(v, s * 0.01)));
      if (!(on.reduce((a, v) => a + v, 0) > 0)) on = null;
    }
    return { layer, name, type, colour, tint: colour === l.colour ? undefined : colour, t, line(pts, width = 0) { steps.take(pts.length); for (const p of on ? dashed(pts, on) : [pts]) layer.line(p, width * Math.hypot(t[0], t[1]), { t, colour: this.tint }); }, area(rings) { layer.area(rings, { t, colour: this.tint }); } };
  }
  const mirrored = (e, t) => (e.of(230, 1) < 0 ? within(t, [-1, 0, 0, 1, 0, 0]) : t);

  // corners [x, y, bulge, width at its start, and at its end]
  function poly(p, v, closed) {
    if (v.length < 2) return;
    const all = closed ? v.length : v.length - 1, same = v.every((c) => c[3] === v[0][3] && c[4] === v[0][3]);
    const run = [v[0][0], v[0][1]];
    for (let i = 0; i < all; i++) {
      const [ax, ay, bulge, wide, narrow] = v[i], [bx, by] = v[(i + 1) % v.length], pts = bent(ax, ay, bx, by, bulge);
      steps.take(pts.length);
      if (same) { for (let j = 2; j < pts.length; j++) run.push(pts[j]); continue; }
      if (wide === narrow) { p.line(pts, wide); continue; }
      const f = Math.hypot(bx - ax, by - ay) || 1, x = -(by - ay) / f / 2, y = (bx - ax) / f / 2;
      p.area([[ax + x * wide, ay + y * wide, bx + x * narrow, by + y * narrow, bx - x * narrow, by - y * narrow, ax - x * wide, ay - y * wide]]);
    }
    if (same) p.line(run, v[0][3]);
  }
  function said(p, t, says, x, y, turn, high, wide, side, up, slant = 0) {
    if (!(high > 0) || !says.trim()) return;
    const a = (turn * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a);
    steps.take(says.length * 20);
    text(p.layer, says, { t: within(t, [c, s, s, -c, x, y]), size: [high * 0.82 * wide, high], width: high * 0.07 * Math.hypot(t[0], t[1]), h: side, v: up, colour: p.tint, slant: Math.tan((slant * Math.PI) / 180) || 0 });
  }

  function hatch(e, p) {
    let i = e.at + 1;
    const until = (c) => { while (i < e.end && C[i] !== c) i++; return i < e.end ? value(i++) : 0; }, rings = [];
    let more = until(91);
    for (; more > 0 && i < e.end; more--) {
      const flags = until(92), ring = [];
      if (flags & 2) {
        until(73);
        const v = [];
        for (let left = until(93); left > 0 && i < e.end; left--) { const x = until(10), y = until(20); v.push([x, y, C[i] === 42 ? value(i++) : 0]); }
        v.forEach(([x, y, bulge], j) => { const [u, w] = v[(j + 1) % v.length], pts = bent(x, y, u, w, bulge); for (let q = 0; q < pts.length - 2; q++) ring.push(pts[q]); });
      } else {
        for (let left = until(93); left > 0 && i < e.end; left--) {
          const kind = until(72);
          if (kind === 1) ring.push(until(10), until(20), until(11), until(21));
          else if (kind === 2) { const x = until(10), y = until(20), r = until(40), f = until(50), g = until(51), left_ = until(73), s = ((((g - f) % 360) + 360) % 360 || 360) * (Math.PI / 180); ring.push(...(left_ ? arc(x, y, r, (f * Math.PI) / 180, s) : arc(x, y, r, (-f * Math.PI) / 180, -s))); } else if (kind === 3) { const x = until(10), y = until(20), u = until(11), w = until(21), r = until(40), f = (until(50) * Math.PI) / 180, g = (until(51) * Math.PI) / 180, left_ = until(73); ring.push(...(left_ ? ellipse(x, y, u, w, r, f, g) : ellipse(x, y, u, w, -r, f, g))); } else if (kind === 4) {
            const deg = until(94), rational = until(73), knots = [], ctrl = [];
            until(74);
            const nk = until(95), nc = until(96);
            for (let q = 0; q < nk && i < e.end; q++) knots.push(until(40));
            for (let q = 0; q < nc && i < e.end; q++) { ctrl.push(until(10), until(20), 1); if (rational && C[i] === 42) ctrl[ctrl.length - 1] = value(i++) || 1; }
            ring.push(...(spline(ctrl, knots, deg, steps) ?? []));
          } else break;
        }
      }
      steps.take(ring.length);
      if (ring.length >= 6 && ring.every(Number.isFinite)) rings.push(ring);
    }
    if (!rings.length) return;
    if (e.of(70) === 1 || e.find(450) >= 0) { p.area(rings); return; }
    // its lines, each cut where it crosses an edge
    until(78);
    while (i < e.end) {
      if (C[i] !== 53) { i++; continue; }
      const a = (value(i++) * Math.PI) / 180, bx = until(43), by = until(44), ox = until(45), oy = until(46), dashes = [];
      for (let left = until(79); left > 0 && i < e.end; left--) dashes.push(Math.abs(until(49)));
      const dx = Math.cos(a), dy = Math.sin(a), gap = ox * -dy + oy * dx, along = ox * dx + oy * dy;
      if (!(Math.abs(gap) > 1e-9)) continue;
      const high = (x, y) => (x - bx) * -dy + (y - by) * dx, on = (x, y) => (x - bx) * dx + (y - by) * dy;
      const cuts = new Map();
      for (const r of rings) for (let q = 0; q < r.length; q += 2) {
        const x = r[q], y = r[q + 1], u = r[(q + 2) % r.length], w = r[(q + 3) % r.length], h0 = high(x, y) / gap, h1 = high(u, w) / gap, l0 = on(x, y), l1 = on(u, w);
        cut.take(Math.abs(h1 - h0)); steps.take();
        for (let m = Math.ceil(Math.min(h0, h1)); m < Math.max(h0, h1); m++) { const at = l0 + ((l1 - l0) * (m - h0)) / (h1 - h0); if (cuts.has(m)) cuts.get(m).push(at); else cuts.set(m, [at]); }
      }
      for (const [m, at] of cuts) {
        at.sort((q, r) => q - r);
        for (let q = 0; q + 1 < at.length; q += 2) {
          const pts = [at[q], at[q + 1]].flatMap((l) => [bx - dy * gap * m + dx * l, by + dx * gap * m + dy * l]);
          if (dashes.length < 2) { p.layer.line(pts, 0, { t: p.t, colour: p.tint }); continue; }
          const whole_ = dashes.reduce((v, d) => v + d, 0), back = whole_ > 0 ? (((at[q] - along * m) % whole_) + whole_) % whole_ : 0;
          const long = dashed([pts[0] - dx * back, pts[1] - dy * back, pts[2], pts[3]], dashes.length % 2 ? [...dashes, 0] : dashes);
          steps.take(long.length);
          for (const d of long) { const l0 = Math.max(at[q], on(d[0], d[1])), l1 = on(d[d.length - 2], d[d.length - 1]); if (l1 >= l0) p.layer.line([bx - dy * gap * m + dx * l0, by + dx * gap * m + dy * l0, d[d.length - 2], d[d.length - 1]], 0, { t: p.t, colour: p.tint }); }
        }
      }
    }
  }

  function use(name, t, by, deep) {
    const block = blocks.get(name.toUpperCase());
    if (!block || deep >= DEEP) { plan.left++; return; }
    all(block.at, block.end, within(t, [1, 0, 0, 1, -block.x, -block.y]), by, deep + 1);
  }
  const LEFT = new Set(["VIEWPORT", "SEQEND", "ATTDEF", "ENDSEC", "ENDBLK", "XLINE", "RAY"]);
  function all(at, end, t0, by, deep) {
    for (let i = at; i < end;) {
      const e = new Item(i), kind = e.kind;
      i = e.end;
      if (kind === "ENDSEC") break;
      // what stands on a sheet of paper, not in the drawing
      if (e.of(67) === 1 || e.of(60) === 1 || LEFT.has(kind)) continue;
      const x = e.of(10), y = e.of(20), r = e.of(40);
      if (kind === "LINE") pen(e, t0, by).line([x, y, e.of(11), e.of(21)]);
      else if (kind === "POINT") pen(e, t0, by).line([x, y]);
      else if (kind === "CIRCLE") pen(e, mirrored(e, t0), by).line([...circle(x, y, r), x + r, y]);
      else if (kind === "ARC") { const f = e.of(50), s = (((e.of(51) - f) % 360) + 360) % 360 || 360; pen(e, mirrored(e, t0), by).line(arc(x, y, r, (f * Math.PI) / 180, (s * Math.PI) / 180)); } else if (kind === "ELLIPSE") pen(e, t0, by).line(ellipse(x, y, e.of(11), e.of(21), r * (e.of(230, 1) < 0 ? -1 : 1), e.of(41), e.of(42, TAU)));
      else if (kind === "LWPOLYLINE") {
        const v = [], wide = e.of(43);
        for (let q = e.at + 1; q < e.end; q++) { const c = C[q]; if (c === 10) v.push([value(q), 0, 0, wide, wide]); else if (v.length) { const l = v[v.length - 1]; if (c === 20) l[1] = value(q); else if (c === 42) l[2] = value(q); else if (c === 40 && !wide) l[3] = value(q); else if (c === 41 && !wide) l[4] = value(q); } }
        poly(pen(e, mirrored(e, t0), by), v, (e.of(70) & 1) === 1);
      } else if (kind === "POLYLINE") {
        const v = [], flags = e.of(70), w0 = e.of(40), w1 = e.of(41);
        while (i < end && raw(i) === "VERTEX") { const c = new Item(i); i = c.end; if (!(c.of(70) & 16)) v.push([c.of(10), c.of(20), c.of(42), c.of(40, w0), c.of(41, w1)]); }
        if (flags & 80) plan.left++; else poly(pen(e, mirrored(e, t0), by), v, (flags & 1) === 1);
      } else if (kind === "SPLINE") {
        const xs = e.all(10), ys = e.all(20), w = e.all(41), fx = e.all(11), fy = e.all(21), knots = e.all(40);
        const pts = spline(xs.flatMap((v, q) => [v, ys[q] ?? 0, w.length === xs.length ? w[q] || 1 : 1]), knots, e.of(71, 3), steps) ?? (fx.length > 1 ? fx.flatMap((v, q) => [v, fy[q] ?? 0]) : null);
        if (pts) pen(e, t0, by).line(pts); else plan.left++;
      } else if (kind === "SOLID" || kind === "TRACE") { const p = [10, 11, 13, 12].flatMap((c) => (e.find(c) < 0 ? [] : [e.of(c), e.of(c + 10)])); if (p.length >= 6) pen(e, mirrored(e, t0), by).area([p]); } else if (kind === "3DFACE") pen(e, t0, by).line([10, 11, 12, 13, 10].flatMap((c) => [e.of(c), e.of(c + 10)]));
      else if (kind === "LEADER") {
        const xs = e.all(10), ys = e.all(20), p = pen(e, t0, by);
        if (xs.length > 1) { p.line(xs.flatMap((v, q) => [v, ys[q] ?? 0])); }
      } else if (kind === "HATCH") hatch(e, pen(e, mirrored(e, t0), by));
      else if (kind === "TEXT" || kind === "ATTRIB") {
        if (kind === "ATTRIB" && e.of(70) & 1) continue;
        const t = mirrored(e, t0), h = e.of(72), v = e.of(kind === "TEXT" ? 73 : 74), moved = (h || v) && e.find(11) >= 0, flip = e.of(71);
        let [px, py, turn, wide] = [moved ? e.of(11) : x, moved ? e.of(21) : y, e.of(50), e.of(41, 1) || 1];
        const says = signs(e.word(1)), side = ["left", "center", "right", "left", "center", "left"][h] ?? "left";
        if ((h === 3 || h === 5) && moved) { [px, py] = [x, y]; const long = Math.hypot(e.of(11) - x, e.of(21) - y); turn = (Math.atan2(e.of(21) - y, e.of(11) - x) * 180) / Math.PI; const is = extent(says, [r * 0.82, r])[0]; if (is > 0 && long > 0) wide = long / is; }
        // a bottom line is a base line here, as near as its letters' tails
        said(pen(e, t, by), flip & 6 ? within(t, [flip & 2 ? -1 : 1, 0, 0, flip & 4 ? -1 : 1, flip & 2 ? 2 * px : 0, flip & 4 ? 2 * py : 0]) : t, says, px, py, turn, r, wide, side, h === 4 || v === 2 ? "center" : v === 3 ? "top" : "base", e.of(51));
      } else if (kind === "MTEXT") {
        let says = "";
        for (let q = e.at + 1; q < e.end; q++) if (C[q] === 3 || C[q] === 1) says += string(q);
        says = signs(parted(says)).slice(0, 100_000);
        const spot = e.of(71, 1), dx = e.of(11), dy = e.of(21), turn = e.find(11) >= 0 ? (Math.atan2(dy, dx) * 180) / Math.PI : e.of(50), wide = e.of(41);
        if (wide > 0 && r > 0) says = says.split("\n").map((l) => { const out = []; let now = ""; for (const w of l.split(" ")) { const next_ = now ? `${now} ${w}` : w; if (now && extent(next_, [r * 0.82, r])[0] > wide * 1.02) { out.push(now); now = w; } else now = next_; } return [...out, now].join("\n"); }).join("\n");
        said(pen(e, t0, by), t0, says, x, y, turn, r, 1, ["right", "left", "center"][spot % 3], spot < 4 ? "top" : spot < 7 ? "center" : "bottom");
      } else if (kind === "INSERT") {
        const t = mirrored(e, t0), p = pen(e, t, by), a = (e.of(50) * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a), sx = e.of(41, 1) || 1, sy = e.of(42, 1) || 1, cols = Math.max(1, e.of(70, 1)), rows = Math.max(1, e.of(71, 1)), dx = e.of(44), dy = e.of(45);
        for (let q = 0; q < cols; q++) for (let w = 0; w < rows; w++) { uses.take(); use(e.word(2), within(t, [c * sx, s * sx, -s * sy, c * sy, x + c * q * dx - s * w * dy, y + s * q * dx + c * w * dy]), { layer: p.name, colour: p.colour, type: p.type }, deep); }
      } else if (kind === "DIMENSION" || kind === "ACAD_TABLE") {
        const p = pen(e, t0, by);
        use(e.word(2), kind === "DIMENSION" ? t0 : within(t0, [1, 0, 0, 1, x, y]), { layer: p.name, colour: p.colour, type: p.type }, deep);
      } else plan.left++;
      if (!deep) plan.end();
    }
  }
  all(next(first - 1), n, top, null, 0);

  const rows = plan.layers.filter((l) => l.from.n).map((l) => ({ name: l.name, label: l.name, colour: l.colour, off: layers.get(l.name)?.off ?? false })).sort((x, y) => x.label.localeCompare(y.label, "en", { numeric: true }));
  return { plan, layers: rows, ground: GROUND, cut: null, unit };
}
