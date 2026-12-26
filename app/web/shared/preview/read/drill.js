// Where a board is drilled and milled (Excellon, .drl) as a plan: a layer for
// each tool. Written from what is published of the format, and from the notes
// the programs that write it leave in their files.
"use strict";

import { Bad } from "./bytes.js";
import { GROUND } from "./board.js";
import { Plan, arc } from "./plan.js";

const NOT_ONE = "This isn't a drill file this can read.", TOO_MUCH = "This drawing has more in it than can be shown here.";
const COLOURS = ["#c2c200", "#4fcbcb", "#ce7d2c", "#7fc87f", "#db628b", "#a7a5c6", "#e8b2a7", "#5994dc", "#f2eda1", "#d864ff", "#8fd14f", "#ff8f8f", "#4d7fc4", "#e0a63a", "#9fe3d6", "#c98bd9"];
const UP = [1, 0, 0, -1, 0, 0], TAU = Math.PI * 2, HOLES = 1_000_000;

export function drill(b) {
  const plan = new Plan(), sizes = new Map(), holes = new Map(), used = [];
  let unit = 25.4, whole = 2, fine = 4, leading = false, head = true, tool = null, at = [0, 0], down = false, way = 0, steady = true, count = 0, given = false, known = false, left = 0;

  const length = (text) => {
    if (text.includes(".")) return Number(text) * unit;
    const minus = text[0] === "-", digits = text.replace(/^[+-]/, "");
    // the zeros after it are left out, or those before it
    return ((minus ? -1 : 1) * Number(leading ? digits.padEnd(whole + fine, "0") : digits) * unit) / 10 ** fine;
  };
  const spot = (x, y) => [x === undefined ? (steady ? at[0] : 0) : length(x), y === undefined ? (steady ? at[1] : 0) : length(y)].map((v, i) => (steady ? v : at[i] + v));
  function line(pts) {
    if (tool === null || !sizes.has(tool)) { left++; return; }
    if (++count > HOLES) throw new Bad(TOO_MUCH);
    if (!holes.has(tool)) { holes.set(tool, 0); used.push(tool); }
    holes.set(tool, holes.get(tool) + 1);
    plan.layer(`${sizes.get(tool).toFixed(4)}`).line(pts, sizes.get(tool), { t: UP });
    plan.end();
  }
  function measure(l) {
    const metric = /METRIC|M71/.test(l);
    unit = metric ? 1 : 25.4;
    if (!given) [whole, fine] = metric ? [3, 3] : [2, 4];
    if (/,LZ/.test(l)) leading = true; else if (/,TZ/.test(l)) leading = false;
    const m = /,(0+)\.(0+)/.exec(l);
    if (m) { whole = m[1].length; fine = m[2].length; given = true; }
  }

  for (let i = 0, end; i < b.length; i = end + 1) {
    end = b.indexOf(10, i);
    if (end < 0) end = b.length;
    if (end - i > 2000) throw new Bad(NOT_ONE);
    const l = String.fromCharCode(...b.subarray(i, end)).trim().toUpperCase();
    if (!l) continue;
    if (l[0] === ";") { const m = /FILE_FORMAT=(\d):(\d)/.exec(l); if (m) { whole = Number(m[1]); fine = Number(m[2]); given = true; } continue; }
    if (l === "M48") { known = true; continue; }
    if (/^(INCH|METRIC|M71$|M72$)/.test(l)) { measure(l); known = true; continue; }
    if (l === "%" || l === "M95") { head = false; continue; }
    if (l === "M30" || l === "M00") break;
    let m = /^T(\d{1,4})/.exec(l);
    if (m) {
      const size = /C([\d.]+)/.exec(l), n = Number(m[1]);
      if (size) { if (sizes.size > 1_000 || !Number.isFinite(Number(size[1]))) throw new Bad(NOT_ONE); sizes.set(n, Number(size[1]) * unit); }
      // T0 puts the tool away
      if (!size || !head) tool = n || null;
      continue;
    }
    if (l === "G90" || l === "G91") { steady = l === "G90"; continue; }
    if (l === "G05" || l === "G81") { way = 0; down = false; continue; }
    if (l === "M15") { down = true; continue; }
    if (l === "M16" || l === "M17") { down = false; continue; }
    m = /^R(\d{1,6})(?:X([+-]?[\d.]+))?(?:Y([+-]?[\d.]+))?$/.exec(l);
    if (m) {
      const dx = m[2] ? length(m[2]) : 0, dy = m[3] ? length(m[3]) : 0;
      for (let k = Number(m[1]); k > 0; k--) { at = [at[0] + dx, at[1] + dy]; line([...at]); }
      continue;
    }
    m = /^(?:G0?([0-3]))?(?:X([+-]?[\d.]+))?(?:Y([+-]?[\d.]+))?(?:A([\d.]+))?(?:I([+-]?[\d.]+))?(?:J([+-]?[\d.]+))?(?:G85(?:X([+-]?[\d.]+))?(?:Y([+-]?[\d.]+))?)?$/.exec(l);
    if (!m || (m[1] === undefined && m[2] === undefined && m[3] === undefined)) { if (!known && !head) throw new Bad(NOT_ONE); continue; }
    if (m[1] !== undefined) way = m[1] === "0" ? 4 : Number(m[1]); // 4: moving only, 0: drilling
    if (m[2] === undefined && m[3] === undefined) continue;
    const from = at;
    at = spot(m[2], m[3]);
    if (![...at].every(Number.isFinite)) throw new Bad(NOT_ONE);
    if (l.includes("G85")) { const a = at; at = spot(m[7], m[8]); line([...a, ...at]); } else if (way === 0) line([...at]);
    else if (way === 4 || !down) continue;
    else if (way === 1) line([...from, ...at]);
    else line(bend(from, at, way === 3, m[4] && length(m[4]), m[5] && length(m[5]), m[6] && length(m[6])));
  }
  if (!known) throw new Bad(NOT_ONE);
  plan.left += left;
  // the same width under two numbers is one row, the smallest first
  const rows = new Map();
  for (const n of used) { const k = sizes.get(n).toFixed(4); rows.set(k, (rows.get(k) ?? 0) + holes.get(n)); }
  const layers = [...rows].sort((a, b_) => a[0] - b_[0]).map(([name, n], i) => {
    const l = plan.layer(name);
    l.colour = COLOURS[i % COLOURS.length];
    return { name, label: `${Number(Number(name).toFixed(3))} mm, ${n.toLocaleString("en")}`, colour: l.colour };
  });
  return { plan, layers, ground: GROUND, cut: null };
}

function bend([ax, ay], [bx, by], left, r, i, j) {
  let cx = ax + (i ?? 0), cy = ay + (j ?? 0);
  if (r) {
    // the shorter way round
    const dx = bx - ax, dy = by - ay, d = Math.hypot(dx, dy), high = Math.sqrt(Math.max(0, r * r - (d * d) / 4)) * (left ? 1 : -1);
    if (!d) return [ax, ay];
    cx = (ax + bx) / 2 - (dy / d) * high; cy = (ay + by) / 2 + (dx / d) * high;
  }
  const from = Math.atan2(ay - cy, ax - cx);
  let sweep = Math.atan2(by - cy, bx - cx) - from;
  if (left) { while (sweep <= 1e-9) sweep += TAU; } else while (sweep >= -1e-9) sweep -= TAU;
  const out = arc(cx, cy, Math.hypot(ax - cx, ay - cy), from, sweep);
  out[out.length - 2] = bx; out[out.length - 1] = by;
  return out;
}
