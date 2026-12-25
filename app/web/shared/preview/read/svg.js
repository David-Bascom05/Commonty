// An SVG made ready to be drawn as an image. As one it runs no script and
// fetches nothing (the browser's rule for images), so what is left to refuse
// is a drawing that takes for ever: a few elements that repeat each other can
// stand for billions. What it would draw is counted here, repeats and all,
// and nothing of it is put into the page.
"use strict";

import { Bad, Budget, num } from "./bytes.js";
import { Tags, unescaped } from "./xml.js";
import { MOST_PIXELS, pictureOf } from "./image.js";

export const MOST_BYTES_SVG = 10 << 20;
const MOST_DRAWN = 150_000; // elements, repeats counted; long ones count more
const MOST_DEEP = 200;
const BUSY = "This drawing is too complex to be shown here.";
const DAMAGED = "This SVG file is damaged.";
const utf8 = new TextDecoder(), ascii = new TextEncoder();
const FILTERS = /^fe[A-Z]/;
const MM = 96 / 25.4, UNITS = { px: 1, mm: MM, cm: MM * 10, in: 96, pt: 96 / 72, pc: 16 };

// a length in px; null for none, or for one that is a share of its place
function px(s) {
  const b = ascii.encode((s ?? "").trim()), v = num(b, 0, b.length), unit = utf8.decode(b.subarray(num.end)).toLowerCase();
  return v > 0 && v < 1e7 && (!unit || UNITS[unit]) ? v * (UNITS[unit] ?? 1) : null;
}
// CSS may write any letter as \41: read as the browser reads it
const css = (s) => (s.includes("\\") ? s.replace(/\\([0-9a-f]{1,6})\s?|\\(.)/gi, (_, h, c) => (h ? String.fromCodePoint(Math.min(0x10ffff, parseInt(h, 16)) || 0xfffd) : c)) : s);
function* named(s) {
  for (const [, id] of css(s).matchAll(/url\(\s*["']?\s*#([^"')]*)/gi)) yield id.trim();
}
const SMOOTH = new Set(["linearGradient", "radialGradient"]);

// Pictures inside the drawing, by the same limits: decoded, or a drawing again
function inside(s, budget, depth) {
  let cost = 0;
  for (const [, type, form, data] of s.matchAll(/data:([\w/+.-]*)((?:;[\w=.-]*)*),([^"')\s]*(?:\s+[A-Za-z0-9+/=]+)*)/gi)) {
    if (!/^image\//i.test(type)) continue;
    let b;
    try {
      const whole = /;base64$/i.test(form);
      const raw = decodeURIComponent(data);
      b = whole ? Uint8Array.from(atob(raw.replace(/\s/g, "")), (c) => c.charCodeAt(0)) : ascii.encode(raw);
    } catch { continue; /* not one the browser reads either */ }
    if (/svg/i.test(type)) { if (depth > 3) throw new Bad(BUSY); cost += read(b, budget, depth + 1).cost; continue; }
    let p;
    try { p = pictureOf(b); } catch (e) { if (e instanceof Bad) continue; throw e; }
    budget.take(p.w * p.h);
  }
  return cost;
}

function read(b, budget, depth) {
  const tags = new Tags(b, ["svg", "style", "linearGradient", "radialGradient"], { doctype: true });
  // elements in order: what each is, which hold it, whom it names
  const kids = [[]], refs = [[]], own = [0], soft = [false], ids = new Map(), stack = [0], loose = [];
  let root = null, text = -1;
  while (tags.next()) {
    if (text >= 0) { loose.push(unescaped(utf8.decode(b.subarray(text, tags.from)))); text = -1; }
    if (tags.close) { if (stack.length > 1) stack.pop(); continue; }
    if (!root) {
      if (tags.name !== "svg") throw new Bad(DAMAGED);
      const at = (k) => { const a = tags.attr(k); return a < 0 ? null : [tags.keys[a], tags.keys[a + 3] + 1]; };
      root = { w: px(tags.text("width")), h: px(tags.text("height")), box: (tags.text("viewBox") ?? "").split(/[\s,]+/).filter(Boolean).map(Number), cut: [at("width"), at("height")].filter(Boolean), end: tags.at - (tags.empty ? 2 : 1) };
    }
    const me = own.length, local = tags.whole();
    if (me > MOST_DRAWN) throw new Bad(BUSY);
    let bytes = 0;
    const to = [];
    let cost = 1;
    for (let a = 0; a < tags.n * 4; a += 4) {
      const v0 = tags.keys[a + 2], v1 = tags.keys[a + 3];
      bytes += v1 - v0;
      const key = tags.keyAt(a);
      if (key === "id") { const id = tags.valueAt(a); if (!ids.has(id)) ids.set(id, me); continue; }
      // what can name another element, or hold a picture
      let hash = false, call = false;
      for (let i = v0; i < v1; i++) { const c = b[i]; if (c === 35 || c === 38 || c === 92) hash = true; if (c === 40 || c === 58) call = true; }
      if (!hash && !call) continue;
      const v = tags.valueAt(a);
      if (/data:/i.test(v)) cost += inside(css(v), budget, depth);
      if (v.trim()[0] === "#") to.push(v.trim().slice(1));
      if (v.includes(";")) for (const one of v.split(";")) if (one.trim()[0] === "#") to.push(one.trim().slice(1));
      to.push(...named(v));
    }
    // a filter works on every pixel it covers
    cost += bytes / 100 + (FILTERS.test(local) ? 500 : 0);
    own.push(cost); refs.push(to); kids.push([]);
    soft.push(SMOOTH.has(tags.name));
    kids[stack[stack.length - 1]].push(me);
    if (tags.name === "style" && !tags.empty) text = tags.at;
    if (!tags.empty) { stack.push(me); if (stack.length > MOST_DEEP) throw new Bad(BUSY); }
  }
  if (!root) throw new Bad(DAMAGED);

  // What an element stands for: itself, what it holds, and what it names. One
  // that names itself, however far round, the browser does not draw
  const sum = new Float64Array(own.length).fill(-1);
  const count = (from) => {
    const work = [[from, 0, 0]], on = new Set([from]);
    while (work.length) {
      const top = work[work.length - 1], [me] = top, inner = kids[me], names = refs[me];
      if (top[1] < inner.length + names.length) {
        const i = top[1]++, next = i < inner.length ? inner[i] : ids.get(names[i - inner.length]);
        if (next === undefined || on.has(next)) continue;
        if (i >= inner.length && soft[next]) { top[2]++; continue; }
        if (sum[next] >= 0) { top[2] += sum[next]; continue; }
        if (work.length > MOST_DEEP * 4) throw new Bad(BUSY);
        on.add(next);
        work.push([next, 0, 0]);
        continue;
      }
      sum[me] = own[me] + top[2];
      on.delete(me);
      work.pop();
      if (work.length) work[work.length - 1][2] += sum[me];
      if (sum[me] > MOST_DRAWN) throw new Bad(BUSY);
    }
    return sum[from];
  };
  let cost = count(0);
  // a style's rules may hold for every element
  for (const s of loose) {
    cost += inside(css(s), budget, depth);
    for (const id of named(s)) { const to = ids.get(id); if (to !== undefined && !soft[to]) cost += count(to) * own.length; }
  }
  if (cost > MOST_DRAWN) throw new Bad(BUSY);
  return { root, cost };
}

// { w, h, svg }: its size, and the file with that size on it, as every browser
// needs to draw it larger or smaller
export function svg(b) {
  if (b.length > MOST_BYTES_SVG) throw new Bad("This file is too large to be shown here.");
  // a style from elsewhere in the file's own addresses would not be counted
  if (/<\?xml-stylesheet|data:\s*text\/css/i.test(utf8.decode(b))) throw new Bad("This SVG file can't be shown here.");
  if (b[0] === 0xef && b[1] === 0xbb && b[2] === 0xbf) b = b.subarray(3);
  const { root } = read(b, new Budget(MOST_PIXELS, "This picture is too large to be shown here."), 0);
  const [, , bw, bh] = root.box, box = root.box.length === 4 && bw > 0 && bh > 0 && Number.isFinite(bw * bh);
  let { w, h } = root;
  if (!w && !h) [w, h] = box ? [bw, bh] : [300, 150];
  else if (!w) w = box ? (h * bw) / bh : h;
  else if (!h) h = box ? (w * bh) / bw : w;
  const parts = [], size = ascii.encode(` width="${w}" height="${h}"`);
  let at = 0;
  for (const [from, to] of root.cut.sort((p, q) => p[0] - q[0])) { parts.push(b.subarray(at, from)); at = to; }
  parts.push(b.subarray(at, root.end), size, b.subarray(root.end));
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let n = 0;
  for (const p of parts) { out.set(p, n); n += p.length; }
  return { w, h, svg: out };
}
