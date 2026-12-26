// The styles of an SVG, read here and set on each element, so that the drawing
// made anew (svg.js) has no rules left that a browser could read otherwise.
// Only plain rules: what isn't known is left out where it draws nothing, and
// refused where it would change the drawing.
"use strict";

import { Bad, Budget } from "./bytes.js";

export const UNSAFE = "This drawing can't be shown safely.";
const unsafe = () => { throw new Bad(UNSAFE); };
const words = (s) => new Set(s.trim().split(/\s+/));

const PAINT = words("fill stroke"), MARK = words("marker marker-start marker-mid marker-end"), HELD = words("clip-path mask filter");
// those a child takes from what it is in
export const HANDED = words(`fill fill-opacity fill-rule stroke stroke-width stroke-opacity stroke-linecap stroke-linejoin stroke-miterlimit stroke-dasharray stroke-dashoffset
  color visibility font font-family font-size font-weight font-style font-variant font-stretch letter-spacing word-spacing text-anchor writing-mode direction white-space
  clip-rule marker marker-start marker-mid marker-end color-interpolation color-interpolation-filters paint-order shape-rendering text-rendering image-rendering`);
const PROPS = new Set([...HANDED, ...HELD, ...words(`opacity display text-decoration dominant-baseline alignment-baseline baseline-shift stop-color stop-opacity flood-color flood-opacity
  lighting-color vector-effect overflow transform transform-origin transform-box mix-blend-mode isolation`)]);
const COLOURS = words("rgb rgba hsl hsla"), MOVES = words("matrix translate translatex translatey scale scalex scaley rotate skewx skewy");
const EFFECTS = words("blur drop-shadow brightness contrast grayscale hue-rotate invert opacity saturate sepia rgb rgba hsl hsla");

// A property's value as it is written into the new drawing: { text }, or { ref,
// kind } for one that names an element; null for a property that isn't drawn
export function value(name, raw) {
  if (!PROPS.has(name)) return null;
  const v = raw.replace(/\s+/g, " ").trim();
  if (!v) return null;
  if (name === "font-family" || name === "font") {
    if (!/^(?:[-\w.,%/ \u0080-\uffff]|"[-\w. \u0080-\uffff]*"|'[-\w. \u0080-\uffff]*')*$/.test(v) || v.length > 1000) unsafe();
    return { text: v.replaceAll('"', "'") };
  }
  if (/url/i.test(v)) {
    const kind = PAINT.has(name) ? "paint" : MARK.has(name) ? "mark" : HELD.has(name) ? "held" : unsafe();
    const m = /^url\(\s?(["']?)([^"'()\s\\]*)\1\s?\)\s?([-\w#.,%() ]*)$/i.exec(v) ?? unsafe();
    // one of another file is not fetched
    if (m[2][0] !== "#") return m[3] ? value(name, m[3]) : { text: "none" };
    return { ref: plainId(m[2]), kind };
  }
  if (v.length > 5000 || !/^[-+\w.,%#() ]*$/.test(v)) unsafe();
  const known = name === "transform" ? MOVES : name === "filter" ? EFFECTS : COLOURS;
  for (const [, f] of v.matchAll(/([-\w]*)\(/g)) if (!known.has(f.toLowerCase())) unsafe();
  return { text: v };
}
// "#name", and one that can be read in one way only
export function plainId(s) {
  if (!/^#[\w.:\-\u00a1-\uffff]+$/.test(s)) unsafe();
  return s.slice(1);
}

// "a: b; c: d" -> [[name, value, important]], quotes and brackets kept whole
export function declared(s) {
  if (s.includes("\\") || s.includes("/*")) unsafe();
  const out = [];
  let from = 0, quote = "", deep = 0;
  const end = (i) => {
    const one = s.slice(from, i), colon = one.indexOf(":");
    from = i + 1;
    if (colon < 0) { if (one.trim()) unsafe(); return; }
    const name = one.slice(0, colon).trim().toLowerCase();
    let v = one.slice(colon + 1), most = false;
    if (/!\s*important\s*$/i.test(v)) { most = true; v = v.replace(/!\s*important\s*$/i, ""); }
    const got = value(name, v);
    if (got) out.push([name, got, most]);
  };
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (quote) { if (c === quote) quote = ""; } else if (c === '"' || c === "'") quote = c;
    else if (c === "(") deep++; else if (c === ")") deep--;
    else if (c === ";" && !deep) end(i);
  }
  if (quote || deep) unsafe();
  end(s.length);
  return out;
}

const ONE = /^([A-Za-z][\w-]*|\*)?((?:[.#][\w\-\u00a1-\uffff]+)*)$/;
function selector(s) {
  const parts = [];
  let child = false, weight = 0;
  for (const w of s.replace(/>/g, " > ").trim().split(/\s+/)) {
    if (w === ">") { if (child || !parts.length) unsafe(); child = true; continue; }
    const m = ONE.exec(w);
    if (!m || !w) unsafe();
    const names = m[2].match(/[.#][^.#]+/g) ?? [], tag = m[1] && m[1] !== "*" ? m[1] : null;
    weight += names.reduce((n, x) => n + (x[0] === "#" ? 1e6 : 1e3), tag ? 1 : 0);
    parts.push({ tag, ids: names.filter((x) => x[0] === "#").map((x) => x.slice(1)), cls: names.filter((x) => x[0] === ".").map((x) => x.slice(1)), child });
    child = false;
  }
  if (child || !parts.length) unsafe();
  return { parts, weight };
}

const MOST_LOOKS = 5_000_000; // times a rule is held against an element
export class Rules {
  constructor(text) {
    this.by = new Map(); // a rule by the last thing it asks for
    this.looks = new Budget(MOST_LOOKS, "This drawing is too complex to be shown here.");
    if (text.includes("\\")) unsafe();
    const s = text.replace(/\/\*[^]*?\*\//g, " ");
    if (s.includes("/*") || s.includes("<!--")) unsafe();
    let i = 0, order = 0;
    while (i < s.length) {
      const open = s.indexOf("{", i), semi = s.indexOf(";", i), head = /^\s*@/.test(s.slice(i, i + 200));
      if (head) {
        // for other media, fonts and movement: not for a still picture
        if (semi >= 0 && (open < 0 || semi < open)) { i = semi + 1; continue; }
        if (open < 0) unsafe();
        let deep = 1, k = open + 1;
        while (k < s.length && deep) { if (s[k] === "{") deep++; else if (s[k] === "}") deep--; k++; }
        if (deep) unsafe();
        i = k;
        continue;
      }
      if (open < 0) { if (s.slice(i).trim()) unsafe(); break; }
      const close = s.indexOf("}", open), inner = s.slice(open + 1, close);
      if (close < 0 || inner.includes("{")) unsafe();
      const set = declared(inner);
      if (set.length) {
        for (const one of s.slice(i, open).split(",")) {
          if (/:(hover|active|focus|focus-visible|visited)\s*$/.test(one)) continue; // never so in a picture
          const { parts, weight } = selector(one), last = parts[parts.length - 1], key = last.ids.length ? `#${last.ids[0]}` : last.cls.length ? `.${last.cls[0]}` : last.tag ?? "*";
          if (!this.by.has(key)) this.by.set(key, []);
          this.by.get(key).push({ parts, weight, order: order++, set });
        }
      }
      i = close + 1;
    }
  }
  // what holds for an element, the strongest last; `n.in` is what it is in
  of(n) {
    if (!this.by.size) return [];
    const found = [];
    for (const key of [...(n.id ? [`#${n.id}`] : []), ...n.cls.map((c) => `.${c}`), n.tag, "*"]) {
      for (const r of this.by.get(key) ?? []) { this.looks.take(); if (this.holds(r.parts, r.parts.length - 1, n)) found.push(r); }
    }
    return found.sort((a, b) => a.weight - b.weight || a.order - b.order);
  }
  holds(parts, k, n) {
    for (;;) {
      const p = parts[k];
      if ((p.tag && p.tag !== n.tag) || p.ids.some((i) => i !== n.id) || p.cls.some((c) => !n.cls.includes(c))) return false;
      if (!k) return true;
      if (p.child) { n = n.in; k--; if (!n) return false; continue; }
      for (let up = n.in; up; up = up.in) { this.looks.take(); if (this.holds(parts, k - 1, up)) return true; }
      return false;
    }
  }
}
