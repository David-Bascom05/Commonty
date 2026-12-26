// One layer of a board as it goes to be made (Gerber, RS-274X and X2) as a
// plan. Written from the format its keeper, Ucamco, publishes.
"use strict";

import { Bad, Budget, space } from "./bytes.js";
import { GROUND } from "./board.js";
import { Plan, arc, circle, within } from "./plan.js";

const NOT_ONE = "This isn't a Gerber file this can read.", TOO_MUCH = "This drawing has more in it than can be shown here.";
const TAU = Math.PI * 2, UP = [1, 0, 0, -1, 0, 0]; // its y goes up, a plan's down
const DEEP = 24; // blocks in blocks, brackets in brackets
const MOST_IN = 1_000_000; // things in one block
// what a layer is for, as the file says, and the colour it has on a board
const FOR = [[/^Copper,.*Top/i, "#c83434"], [/^Copper,.*Bot/i, "#4d7fc4"], [/^Copper/i, "#7fc87f"], [/^Soldermask,Bot/i, "#02ffee"], [/^Soldermask/i, "#d864ff"], [/^Legend,Bot/i, "#e8b2a7"], [/^Legend/i, "#f2eda1"], [/^Paste/i, "#b4a09a"], [/^Profile/i, "#d0d2cd"]];
const ENDS = [[/\.gtl$/i, 0], [/\.gbl$/i, 1], [/\.g(p?\d+)$/i, 2], [/\.gbs$/i, 3], [/\.gts$/i, 4], [/\.gbo$/i, 5], [/\.gto$/i, 6], [/\.g[tb]p$/i, 7], [/\.g(ko|ml|m\d+)$/i, 8]];

const turned = (degrees) => { const a = (degrees * Math.PI) / 180, q = ((degrees % 360) + 360) % 360, c = q === 90 || q === 270 ? 0 : Math.cos(a), s = q === 180 ? 0 : Math.sin(a); return [c, s, -s, c, 0, 0]; };
const moved = (t, pts) => { const out = new Array(pts.length); for (let i = 0; i < pts.length; i += 2) { out[i] = t[0] * pts[i] + t[2] * pts[i + 1] + t[4]; out[i + 1] = t[1] * pts[i] + t[3] * pts[i + 1] + t[5]; } return out; };
const box = (x0, y0, x1, y1) => [x0, y0, x1, y0, x1, y1, x0, y1];
const regular = (x, y, r, n, degrees) => { const out = []; for (let i = 0; i < n; i++) { const a = (degrees * Math.PI) / 180 + (TAU * i) / n; out.push(x + r * Math.cos(a), y + r * Math.sin(a)); } return out; };
const oval = (w, h) => { const r = Math.min(w, h) / 2, x = w / 2 - r, y = h / 2 - r; return w > h ? [...arc(x, 0, r, -Math.PI / 2, Math.PI), ...arc(-x, 0, r, Math.PI / 2, Math.PI)] : [...arc(0, y, r, 0, Math.PI), ...arc(0, -y, r, Math.PI, Math.PI)]; };
function inside(ring, x, y) {
  let is = false;
  for (let i = 0, j = ring.length - 2; i < ring.length; j = i, i += 2) if (ring[i + 1] > y !== ring[j + 1] > y && x < ((ring[j] - ring[i]) * (y - ring[i + 1])) / (ring[j + 1] - ring[i + 1]) + ring[i]) is = !is;
  return is;
}
// the smallest shape without dents around points: what a tool passes over between two places
export function hull(pts) {
  const p = [];
  for (let i = 0; i < pts.length; i += 2) p.push([pts[i], pts[i + 1]]);
  p.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const half = (list) => { const out = []; for (const c of list) { while (out.length > 1) { const [a, b] = out.slice(-2); if ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0) break; out.pop(); } out.push(c); } out.pop(); return out; };
  return [...half(p), ...half(p.reverse())].flat();
}

// a sum in a macro: + - x / and brackets, over numbers and $1, $2 ..
function sum(text, vars, steps) {
  let i = 0, deep = 0;
  const one = () => {
    steps.take();
    if (text[i] === "-") { i++; return -one(); }
    if (text[i] === "+") { i++; return one(); }
    if (text[i] === "(") { if (++deep > DEEP) throw new Bad(TOO_MUCH); i++; const v = all(); if (text[i++] !== ")") throw new Bad(NOT_ONE); deep--; return v; }
    const m = /^(?:\$(\d{1,6})|\d*\.?\d+|\d+\.)/.exec(text.slice(i, i + 40));
    if (!m) throw new Bad(NOT_ONE);
    i += m[0].length;
    return m[1] ? vars.get(Number(m[1])) ?? 0 : Number(m[0]);
  };
  const times = () => { let v = one(); while (/[xX/]/.test(text[i] ?? "")) v = text[i++] === "/" ? v / one() : v * one(); return v; };
  const all = () => { let v = times(); while (text[i] === "+" || text[i] === "-") v = text[i++] === "+" ? v + times() : v - times(); return v; };
  const v = all();
  if (i !== text.length || !Number.isFinite(v)) throw new Bad(NOT_ONE);
  return v;
}

// a macro with its numbers put in: areas [rings, dark], in the file's measure
function made(macro, given, steps) {
  const vars = new Map(given.map((v, i) => [i + 1, v])), out = [];
  const add = (dark, turn, ...rings) => {
    steps.take(rings.reduce((a, r) => a + r.length, 1));
    rings = rings.map((r) => moved(turned(turn), r));
    if (dark) { out.push([rings, true]); return; }
    // a hole in what is there; where it isn't wholly inside, it is wiped over
    const [ring] = rings, whole = out.filter(([[outer], d]) => { if (!d) return false; steps.take(outer.length * ring.length / 4); for (let i = 0; i < ring.length; i += 2) if (!inside(outer, ring[i], ring[i + 1])) return false; return true; });
    if (whole.length === 1 && out.length === 1) whole[0][0].push(ring); else out.push([rings, false]);
  };
  for (const line of macro) {
    if (/^0(\s|$)/.test(line) || !line) continue;
    const text = line.replace(/\s/g, ""), set = /^\$(\d{1,6})=(.+)$/.exec(text);
    if (set) { vars.set(Number(set[1]), sum(set[2], vars, steps)); continue; }
    const [what, ...rest] = text.split(","), n = rest.map((v) => sum(v, vars, steps)), at = (i) => n[i] ?? 0, on = at(0) !== 0;
    if (what === "1") add(on, at(4), circle(at(2), at(3), Math.abs(at(1)) / 2));
    else if (what === "20" || what === "2") {
      const dx = at(4) - at(2), dy = at(5) - at(3), f = Math.hypot(dx, dy) || 1, x = (-dy / f) * at(1) / 2, y = (dx / f) * at(1) / 2;
      add(on, at(6), [at(2) + x, at(3) + y, at(4) + x, at(5) + y, at(4) - x, at(5) - y, at(2) - x, at(3) - y]);
    } else if (what === "21") add(on, at(5), box(at(3) - at(1) / 2, at(4) - at(2) / 2, at(3) + at(1) / 2, at(4) + at(2) / 2));
    else if (what === "22") add(on, at(5), box(at(3), at(4), at(3) + at(1), at(4) + at(2)));
    else if (what === "4") { const k = Math.round(at(1)) * 2 + 2; if (!(k >= 6 && k + 2 <= n.length)) throw new Bad(NOT_ONE); add(on, at(k + 2), n.slice(2, k)); }
    else if (what === "5") { const k = Math.round(at(1)); if (!(k >= 3 && k <= 100)) throw new Bad(NOT_ONE); add(on, at(5), regular(at(2), at(3), at(4) / 2, k, 0)); }
    else if (what === "6") {
      for (let i = 0, r = at(2) / 2; i < Math.min(100, at(5)) && r > 0; i++, r -= at(3) + at(4)) add(true, at(8), circle(at(0), at(1), r), ...(r > at(3) ? [circle(at(0), at(1), r - at(3))] : []));
      const l = at(7) / 2, w = at(6) / 2;
      if (l > 0) { add(true, at(8), box(at(0) - l, at(1) - w, at(0) + l, at(1) + w)); add(true, at(8), box(at(0) - w, at(1) - l, at(0) + w, at(1) + l)); }
    } else if (what === "7") {
      // a ring in four pieces, a gap between each two
      const [x, y, R, r, g] = [at(0), at(1), at(2) / 2, at(3) / 2, at(4) / 2];
      if (!(R > r && r >= 0 && g >= 0)) throw new Bad(NOT_ONE);
      if (g * Math.SQRT2 >= R) continue;
      const far = Math.asin(g / R), near = g < r * Math.SQRT1_2 ? Math.asin(g / r) : null;
      for (let q = 0; q < 4; q++) {
        const a = (q * Math.PI) / 2, outer = arc(0, 0, R, far, Math.PI / 2 - 2 * far), rest_ = near === null ? [g, g] : arc(0, 0, r, Math.PI / 2 - near, 2 * near - Math.PI / 2);
        add(true, at(5), moved([1, 0, 0, 1, x, y], moved([Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a), 0, 0], [...outer, ...rest_])));
      }
    } else throw new Bad(NOT_ONE);
  }
  return out;
}

const place = () => ({ x: 0, y: 0 });

export function gerber(b, name = "") {
  const plan = new Plan(), layer = plan.layer("drawing"), steps = new Budget(20_000_000, TOO_MUCH);
  const macros = new Map(), tools = new Map(), scale = () => unit;
  let unit = 1, whole = 3, fine = 6, trailing = false, steady = true, tool = null, way = 1, quarter = false, op = 2, dark = true;
  let at = place(), region = null, ring = null, look = { mirror: "N", turn: 0, size: 1 }, said = "", ended = false, seen = false, given = false;
  // what is drawn goes to the plan, or into the block or the repeat that is open
  const open = [];
  let into = null;

  const shaped = () => { const t = turned(look.turn), mx = look.mirror.includes("X") ? -1 : 1, my = look.mirror.includes("Y") ? -1 : 1, s = look.size; return within(t, [s * mx, 0, 0, s * my, 0, 0]); };
  function draw(o, t = UP, is = true) {
    steps.take();
    const on = o.dark === is;
    if (o.block) { for (const p of o.block) draw(p, within(t, o.t), on); return; }
    const how = { t, colour: on ? undefined : GROUND };
    if (o.line) layer.line(o.line, o.width * Math.hypot(t[0], t[1]), how); else layer.area(o.rings, how);
  }
  // what a block takes to draw, blocks in it and all: [steps, shapes, points].
  // Known when it closes, so that one too large is refused before it is begun
  const costs = (block) => block.reduce((c, o) => {
    if (o.block) return c.map((v, i) => v + o.block.cost[i] + (i ? 0 : 1));
    for (const r of o.line ? [o.line] : o.rings) if (r.length >= 2) { c[1]++; c[2] += r.length / 2; }
    c[0]++;
    return c;
  }, [0, 0, 0]);
  const afford = (block, times = 1) => { const [n, shapes, points] = block.cost; if (times * (n + 1) > steps.left || times * shapes > plan.shapes.left || times * points > plan.points.left) throw new Bad(TOO_MUCH); };
  function put(o) { seen = true; if (into) { steps.take(1 + (o.line?.length ?? 0)); into.push(o); if (into.length > MOST_IN) throw new Bad(TOO_MUCH); } else { draw(o); plan.end(); } }

  function flash(x, y) {
    if (!tool) { plan.left++; return; }
    const t = [...shaped()];
    t[4] = x; t[5] = y;
    if (tool.block) { if (!into) afford(tool.block); put({ block: tool.block, t, dark }); }
    else if (tool.round !== undefined) put({ line: [x, y], width: tool.round * look.size, dark });
    else for (const [rings, on] of tool.areas) put({ rings: rings.map((r) => moved(t, r)), dark: on === dark });
  }
  function stroke(pts) {
    if (!tool || tool.block) { plan.left++; return; }
    if (tool.width !== undefined) { put({ line: pts, width: tool.width * look.size, dark }); return; }
    const outline = moved(shaped(), tool.areas[0]?.[0][0] ?? []);
    for (let i = 0; i + 3 < pts.length; i += 2) {
      steps.take(outline.length * 4);
      put({ rings: [hull([...moved([1, 0, 0, 1, pts[i], pts[i + 1]], outline), ...moved([1, 0, 0, 1, pts[i + 2], pts[i + 3]], outline)])], dark });
    }
  }
  // the points of an arc from where it is to `to`, the last one exact
  function bend(to, i, j) {
    let cx = at.x + i, cy = at.y + j;
    const from = (x, y) => Math.atan2(at.y - y, at.x - x), left = way === 3, turn = (x, y) => { let s = Math.atan2(to.y - y, to.x - x) - from(x, y); if (left) { while (s <= 1e-9) s += TAU; } else while (s >= -1e-9) s -= TAU; return s; };
    let sweep;
    if (quarter) {
      let best = Infinity;
      for (const [sx, sy] of [[1, 1], [1, -1], [-1, 1], [-1, -1]]) {
        const x = at.x + Math.abs(i) * sx, y = at.y + Math.abs(j) * sy, off = Math.abs(Math.hypot(at.x - x, at.y - y) - Math.hypot(to.x - x, to.y - y)), s = turn(x, y);
        if (Math.abs(s) <= Math.PI / 2 + 1e-3 && off < best) { best = off; cx = x; cy = y; sweep = s; }
      }
      if (sweep === undefined) return [at.x, at.y, to.x, to.y];
    } else sweep = turn(cx, cy);
    const r = Math.hypot(at.x - cx, at.y - cy), out = arc(cx, cy, r, from(cx, cy), sweep);
    out[0] = at.x; out[1] = at.y; out[out.length - 2] = to.x; out[out.length - 1] = to.y;
    return out;
  }
  const close = () => { if (ring && ring.length >= 6) region.push(ring); ring = null; };
  function act(to, i, j) {
    if (op === 1) {
      const pts = way === 1 ? [at.x, at.y, to.x, to.y] : bend(to, i, j);
      if (region) { steps.take(pts.length); ring ??= [at.x, at.y]; for (let k = 2; k < pts.length; k++) ring.push(pts[k]); } else stroke(pts);
    } else if (op === 2) { if (region) close(); } else if (op === 3 && !region) flash(to.x, to.y);
    at = to;
  }

  function aperture(text) {
    const m = /^ADD(\d{1,9})([^,]+)(?:,(.*))?$/.exec(text);
    if (!m) throw new Bad(NOT_ONE);
    const n = (m[3] ? m[3].split(/[Xx]/) : []).map(Number), u = scale();
    if (n.some((v) => !Number.isFinite(v)) || tools.size > 20_000) throw new Bad(NOT_ONE);
    const macro = macros.get(m[2]), hole = (i) => (n[i] > 0 ? [circle(0, 0, (n[i] * u) / 2)] : []), w = (n[0] ?? 0) * u, h = (n[1] ?? n[0] ?? 0) * u;
    let it;
    if (macro) it = { areas: made(macro, n, steps).map(([rings, on]) => [rings.map((r) => r.map((v) => v * u)), on]) };
    else if (m[2] === "C") it = n[1] > 0 ? { areas: [[[circle(0, 0, w / 2), ...hole(1)], true]], width: w } : { round: w, width: w };
    else if (m[2] === "R") it = { areas: [[[box(-w / 2, -h / 2, w / 2, h / 2), ...hole(2)], true]] };
    else if (m[2] === "O") it = { areas: [[[oval(w, h), ...hole(2)], true]] };
    else if (m[2] === "P") { if (!(n[1] >= 3 && n[1] <= 100)) throw new Bad(NOT_ONE); it = { areas: [[[regular(0, 0, w / 2, Math.round(n[1]), n[2] ?? 0), ...hole(3)], true]] }; } else throw new Bad(NOT_ONE);
    tools.set(Number(m[1]), it);
  }
  function shut(kind) {
    const o = open.pop();
    if (o?.kind !== kind) throw new Bad(NOT_ONE);
    const all = into;
    into = o.into;
    all.cost = costs(all);
    if (kind === "AB") { tools.set(o.no, { block: all }); return; }
    if (into) { if (into.length + o.nx * o.ny > MOST_IN) throw new Bad(TOO_MUCH); } else afford(all, o.nx * o.ny);
    for (let i = 0; i < o.nx; i++) for (let j = 0; j < o.ny; j++) put({ block: all, t: [1, 0, 0, 1, i * o.dx, j * o.dy], dark: true });
  }
  function start(o) { if (open.length >= DEEP) throw new Bad(TOO_MUCH); open.push({ ...o, into }); into = []; }
  function parameter(text) {
    const two = text.slice(0, 2), rest = text.slice(2);
    if (two === "FS") {
      given = true;
      const m = /^([LTD]?)([AI]?)(?:N\d)?(?:G\d)?X(\d)(\d)Y\d\d/.exec(rest);
      if (!m) throw new Bad(NOT_ONE);
      trailing = m[1] === "T"; steady = m[2] !== "I"; whole = Number(m[3]); fine = Number(m[4]);
    } else if (two === "MO") unit = rest === "IN" ? 25.4 : 1;
    else if (two === "AD") aperture(text);
    else if (two === "LP") dark = rest !== "C";
    else if (two === "LM") look = { ...look, mirror: rest };
    else if (two === "LR") look = { ...look, turn: Number(rest) || 0 };
    else if (two === "LS") look = { ...look, size: Number(rest) > 0 ? Number(rest) : 1 };
    else if (two === "AB") { if (rest) { const m = /^D(\d{1,9})$/.exec(rest); if (!m) throw new Bad(NOT_ONE); start({ kind: "AB", no: Number(m[1]) }); } else shut("AB"); }
    else if (two === "SR") {
      if (open.at(-1)?.kind === "SR") shut("SR");
      const m = /^X(\d{1,6})Y(\d{1,6})(?:I([\d.]+))?(?:J([\d.]+))?$/.exec(rest);
      if (m && Number(m[1]) * Number(m[2]) > 1) start({ kind: "SR", nx: Number(m[1]), ny: Number(m[2]), dx: Number(m[3] ?? 0) * unit, dy: Number(m[4] ?? 0) * unit });
      else if (rest && !m) throw new Bad(NOT_ONE);
    } else if (text.startsWith("TF.FileFunction,")) said = text.slice(16, 200);
    else if ((two === "IP" && rest !== "POS") || (two === "OF" && /[1-9]/.test(rest)) || (two === "MI" && /1/.test(rest)) || (two === "SF" && !/^(A1(\.0*)?)?(B1(\.0*)?)?$/.test(rest))) throw new Bad("This Gerber file is of an old kind this can't draw.");
  }
  // whole numbers with the point left out, or with one after all
  function length(from, to) {
    let v = 0, digits = 0, sign = 1, i = from, point = -1;
    if (b[i] === 45 || b[i] === 43) sign = b[i++] === 45 ? -1 : 1;
    for (; i < to; i++) { if (b[i] === 46 && point < 0) { point = digits; continue; } v = v * 10 + b[i] - 48; digits++; }
    if (digits > 15) throw new Bad(NOT_ONE);
    return sign * unit * (point >= 0 ? v / 10 ** (digits - point) : trailing ? (v * 10 ** Math.max(0, whole + fine - digits)) / 10 ** fine : v / 10 ** fine);
  }
  const string = (from, to) => { let s = ""; for (let i = from; i < to; i += 4096) s += String.fromCharCode(...b.subarray(i, Math.min(to, i + 4096))); return s; };

  let i = 0;
  while (i < b.length && !ended) {
    if (space(b[i]) || b[i] === 42) { i++; continue; }
    if (b[i] === 37) {
      const end = b.indexOf(37, i + 1);
      if (end < 0 || end - i > 4 << 20) throw new Bad(NOT_ONE);
      const all = string(i + 1, end).split("*").map((l) => l.replace(/[\r\n]/g, "").trim()).filter(Boolean);
      if (all[0]?.startsWith("AM")) { if (macros.size > 5_000) throw new Bad(TOO_MUCH); macros.set(all[0].slice(2), all.slice(1)); } else for (const one of all) parameter(one);
      i = end + 1;
      continue;
    }
    // one block, to its star
    const end = b.indexOf(42, i);
    if (end < 0) { if (seen) break; throw new Bad(NOT_ONE); }
    let x = null, y = null, off = 0, offy = 0, does = false, comment = false;
    while (i < end) {
      const c = b[i++];
      if (space(c)) continue;
      const from = i;
      while (i < end && ((b[i] >= 48 && b[i] <= 57) || b[i] === 45 || b[i] === 43 || b[i] === 46)) i++;
      if (c === 88) x = length(from, i); else if (c === 89) y = length(from, i); else if (c === 73) off = length(from, i); else if (c === 74) offy = length(from, i);
      else {
        const n = Number(string(from, Math.min(i, from + 9)));
        if (c === 71) {
          if (n === 4) { comment = true; break; }
          if (n >= 1 && n <= 3) way = n; else if (n === 36) { region = []; ring = null; } else if (n === 37) { close(); for (const r of region ?? []) put({ rings: [r], dark }); region = null; } else if (n === 74) quarter = true; else if (n === 75) quarter = false; else if (n === 70) unit = 25.4; else if (n === 71) unit = 1; else if (n === 90) steady = true; else if (n === 91) steady = false;
        } else if (c === 68) { if (n >= 10) tool = tools.get(n) ?? null; else { op = n; does = true; } } else if (c === 77) { if (n === 2 || n === 0) ended = true; } else if (c !== 78) throw new Bad(NOT_ONE);
      }
    }
    if (comment) { const words = string(i, Math.min(end, i + 300)).trim(); if (words.startsWith("#@! TF.FileFunction,")) said = words.slice(20, 200); } else if (does || x !== null || y !== null) act({ x: x === null ? at.x : steady ? x : at.x + x, y: y === null ? at.y : steady ? y : at.y + y }, off, offy);
    i = end + 1;
  }
  while (open.length) shut(open.at(-1).kind);
  // a layer with nothing on it is one too: it says how its numbers are written
  if (!seen && !tools.size && !given) throw new Bad(NOT_ONE);
  layer.colour = FOR.find(([is]) => is.test(said))?.[1] ?? FOR[ENDS.find(([is]) => is.test(name))?.[1]]?.[1] ?? "#c2c2c2";
  return { plan, layers: null, ground: GROUND, cut: null };
}
