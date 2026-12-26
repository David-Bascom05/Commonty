// An SVG made anew. The file is read into a tree of the elements and
// attributes known here, its styles are set on each (css.js), what it would
// draw is counted, repeats and all, and new drawings are written from the tree
// with names of our own. The browser is given those, as images, and never the
// file: there is nothing in them that was not read here, and only one way to
// read them. As images they run nothing and ask for nothing.
//
// A long drawing is written in slices, each some of it and the next over it,
// so that it is drawn a little at a time and can be stopped (picture.js).
"use strict";

import { Bad, Budget } from "./bytes.js";
import { HANDED, Rules, UNSAFE, declared, plainId, value } from "./css.js";
import { MOST_PIXELS, pictureOf } from "./image.js";

export const MOST_BYTES_SVG = 10 << 20;
const MOST_DRAWN = 150_000; // elements, repeats counted; long ones count more
const SLICE = 3_000; // of them drawn at once
const MOST_AT_ONCE = 25_000; // in one element that can't be cut
const MOST_INSIDE = MOST_PIXELS / 4; // pixels of the pictures in it, decoded on the page
const MOST_WRITTEN = 48 << 20; // characters, all slices
const MOST_DEEP = 200;
const BUSY = "This drawing is too complex to be shown here.";
const DAMAGED = "This SVG file is damaged.";
const SVG = "http://www.w3.org/2000/svg", XLINK = "http://www.w3.org/1999/xlink";
const no = (why = UNSAFE) => { throw new Bad(why); };
const words = (s) => new Set(s.trim().split(/\s+/));

const SHAPES = words("path rect circle ellipse line polyline polygon"), TEXTS = words("text tspan textPath");
const SMOOTH = words("linearGradient radialGradient");
const ASIDE = words("defs symbol linearGradient radialGradient pattern clipPath mask marker filter");
const FILTERS = words(`feBlend feColorMatrix feComponentTransfer feComposite feConvolveMatrix feDiffuseLighting feDisplacementMap feDistantLight feDropShadow feFlood feFuncR feFuncG feFuncB feFuncA
  feGaussianBlur feMerge feMergeNode feMorphology feOffset fePointLight feSpecularLighting feSpotLight feTile feTurbulence`);
const KNOWN = new Set([...SHAPES, ...TEXTS, ...ASIDE, ...FILTERS, ...words("svg g a switch use image stop")]);
const ATTRS = words(`d points x y x1 y1 x2 y2 cx cy r rx ry fx fy fr width height viewBox preserveAspectRatio gradientUnits gradientTransform spreadMethod offset
  patternUnits patternContentUnits patternTransform clipPathUnits maskUnits maskContentUnits filterUnits primitiveUnits markerUnits markerWidth markerHeight refX refY orient
  dx dy rotate textLength lengthAdjust startOffset method spacing side pathLength in in2 result type values tableValues slope intercept amplitude exponent operator k1 k2 k3 k4 mode
  stdDeviation radius scale xChannelSelector yChannelSelector baseFrequency numOctaves seed stitchTiles order kernelMatrix divisor bias targetX targetY edgeMode preserveAlpha
  surfaceScale diffuseConstant specularConstant specularExponent limitingConeAngle azimuth elevation z pointsAtX pointsAtY pointsAtZ`);

const ENTITY = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
function plain(s) {
  if (s.includes("&")) {
    s = s.replace(/&([^;&]{0,12};)?/g, (_, e = "") => {
      const m = /^#(?:x([0-9a-fA-F]{1,6})|(\d{1,7}));$/.exec(e);
      if (!m) return ENTITY[e.slice(0, -1)] ?? no();
      const c = m[1] ? parseInt(m[1], 16) : Number(m[2]);
      return c <= 0x10ffff && !(c >= 0xd800 && c < 0xe000) ? String.fromCodePoint(c) : no();
    });
  }
  // eslint-disable-next-line no-control-regex
  return /[\x00-\x08\x0b\x0c\x0e-\x1f\ufffe\uffff]/.test(s) ? no() : s;
}
const written = (s) => s.replace(/[&<>"\t\n\r]/g, (c) => `&#${c.charCodeAt(0)};`);
const at = (re, s, i) => { re.lastIndex = i; return re.exec(s); };

const TYPE = /<!DOCTYPE\s+[\w:.-]+(?:\s+(?:PUBLIC\s+(?:"[^"<>]*"|'[^'<>]*')\s+|SYSTEM\s+)(?:"[^"<>]*"|'[^'<>]*'))?\s*>/y;
const OPEN = /<([A-Za-z_][\w:.-]*)/y, ATTR = /\s+([A-Za-z_][\w:.-]*)\s*=\s*("[^"<]*"|'[^'<]*')/y, END = /\s*(\/?)>/y, CLOSE = /<\/([A-Za-z_][\w:.-]*)\s*>/y;

// The tree: { tag, in, id, cls, attrs: [[name, text]], refs: [{ name, ref, kind }], own: styles, kids }
function tree(s, budget, depth) {
  const enc = /^\s*<\?xml\s[^>]*?encoding\s*=\s*["']([^"']*)/.exec(s.slice(0, 500));
  if (enc && !/^(utf-?8|us-ascii)$/i.test(enc[1])) no();
  let root = null, i = 0, n = 0, css = "", over = false;
  const stack = []; // { raw, node, ns, text }: node null where it is left out
  const top = () => stack[stack.length - 1];
  const text = (t) => {
    const on = top();
    if (!on) { if (t.trim()) no(DAMAGED); return; }
    if (on.style) css += t; else if (on.node && TEXTS.has(on.node.tag)) on.node.kids.push(t);
  };
  while (i < s.length) {
    const lt = s.indexOf("<", i);
    if (lt !== i) { text(plain(s.slice(i, lt < 0 ? s.length : lt))); if (lt < 0) break; i = lt; }
    if (s.startsWith("<!--", i)) { const e = s.indexOf("-->", i + 4); if (e < 0) no(DAMAGED); i = e + 3; continue; }
    if (s.startsWith("<![CDATA[", i)) { const e = s.indexOf("]]>", i); if (e < 0 || !top()) no(DAMAGED); text(s.slice(i + 9, e)); i = e + 3; continue; }
    if (s.startsWith("<?", i)) { const e = s.indexOf("?>", i); if (e < 0) no(DAMAGED); i = e + 2; continue; }
    if (s[i + 1] === "!") { const m = root ? null : at(TYPE, s, i); if (!m) no(); i = TYPE.lastIndex; continue; }
    if (s[i + 1] === "/") { const m = at(CLOSE, s, i); if (!m || top()?.raw !== m[1]) no(DAMAGED); i = CLOSE.lastIndex; stack.pop(); if (!stack.length) over = true; continue; }
    const m = at(OPEN, s, i);
    if (!m || over) no(DAMAGED);
    i = OPEN.lastIndex;
    if (++n > MOST_DRAWN) no(BUSY);
    const up = top(), attrs = new Map();
    for (let a; (a = at(ATTR, s, i)); i = ATTR.lastIndex) { if (attrs.has(a[1])) no(DAMAGED); attrs.set(a[1], plain(a[2].slice(1, -1))); }
    const e = at(END, s, i);
    if (!e) no(DAMAGED);
    i = END.lastIndex;
    let ns = up?.ns ?? { __proto__: null };
    for (const [k, v] of attrs) if (k === "xmlns" || k.startsWith("xmlns:")) { ns = { ...ns, __proto__: null }; ns[k === "xmlns" ? "" : k.slice(6)] = v; }
    const cut = m[1].indexOf(":"), tag = m[1].slice(cut + 1), is = cut < 0 ? (ns[""] ?? SVG) === SVG : ns[m[1].slice(0, cut)] === SVG;
    const on = { raw: m[1], node: null, ns, style: false, gone: Boolean(up && !up.node) };
    if (!up && (!is || tag !== "svg")) no(DAMAGED);
    if (!on.gone && is) {
      if (tag === "style") on.style = !attrs.get("type") || /^text\/css$/i.test(attrs.get("type").trim());
      else if (KNOWN.has(tag)) {
        on.node = element(tag, attrs, ns, up?.node ?? null, budget, depth);
        if (up) up.node.kids.push(on.node); else root = on.node;
      // what would be missing from the picture, and not only stand still in it
      } else if (tag === "feImage" || (tag === "foreignObject" && up.node.tag !== "switch")) no("This drawing holds parts that can't be shown safely.");
    }
    if (!e[1]) { stack.push(on); if (stack.length > MOST_DEEP) no(BUSY); } else if (!up) over = true;
  }
  if (!root || stack.length) no(DAMAGED);
  return { root, css };
}

function element(tag, attrs, ns, up, budget, depth) {
  const n = { tag, in: up, id: attrs.get("id") ?? null, cls: (attrs.get("class") ?? "").split(/\s+/).filter(Boolean), attrs: [], refs: [], own: new Map(), inline: attrs.get("style") ?? "", kids: [], cost: 1, points: 0 };
  let bytes = 0, href = attrs.get("href") ?? null;
  for (const [k, v] of attrs) {
    if (href === null && k.endsWith(":href") && (ns[k.slice(0, -5)] ?? (k === "xlink:href" ? XLINK : "")) === XLINK) href = v;
    if (k === "xml:space" && (v === "preserve" || v === "default")) { n.attrs.push([k, v]); continue; }
    if (k.includes(":") || k === "style" || k === "class" || k === "id" || k === "href") continue;
    const known = ATTRS.has(k) ? { text: v } : value(k, v);
    if (!known) continue;
    bytes += v.length;
    if (known.ref) n.refs.push({ name: k, ref: known.ref, kind: known.kind, attr: true }); else n.attrs.push([k, known.text]);
    if (k === "numOctaves" && !(Number(v) <= 10)) no(BUSY);
    if (k === "order" && !v.split(/[\s,]+/).every((x) => Number(x) <= 11)) no(BUSY);
    if (k === "d" || k === "points") { let was = false; for (let i = 0; i < v.length; i++) { const c = v.charCodeAt(i), digit = c >= 48 && c <= 57; if (digit && !was) n.points++; was = digit; } }
  }
  if (tag === "line") n.points = 2;
  if (FILTERS.has(tag)) n.cost += 500; // it works on every pixel it covers
  if (href !== null) {
    const h = href.trim();
    if (tag === "image") {
      const data = /^data:(image\/[\w+.-]+)((?:;[\w=.-]+)*),/i.exec(h);
      if (data) { const inner = picture(data, h, budget, depth); n.attrs.push(["href", inner.href]); n.cost += inner.cost; }
    } else if (tag === "use" || tag === "textPath" || SMOOTH.has(tag) || tag === "pattern" || tag === "filter") {
      if (h[0] === "#" && h.length > 1) n.refs.push({ name: "href", ref: plainId(h), kind: tag === "use" ? "use" : "like", attr: true });
    }
  }
  n.cost += bytes / 100;
  return n;
}

const base64 = (b) => { let s = ""; for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000)); return btoa(s); };
export const address = (s) => `data:image/svg+xml;base64,${base64(new TextEncoder().encode(s))}`;
function picture([head, type, form], h, budget, depth) {
  let b;
  try {
    const raw = h.slice(head.length);
    b = /;base64$/i.test(form) ? Uint8Array.from(atob(raw.replace(/\s+/g, "")), (c) => c.charCodeAt(0)) : new TextEncoder().encode(decodeURIComponent(raw));
  } catch { no(); }
  if (/svg/i.test(type)) {
    if (depth >= 3) no(BUSY);
    const one = made(b, budget, depth + 1, true);
    return { href: address(one.slices[0]), cost: one.cost };
  }
  const p = pictureOf(b);
  budget.take(p.w * p.h);
  return { href: `data:${p.type};base64,${base64(p.bytes)}`, cost: 20 };
}

const MM = 96 / 25.4, UNITS = { "": 1, px: 1, mm: MM, cm: MM * 10, in: 96, pt: 96 / 72, pc: 16 };
// a length in px; null for none, or for one that is a share of its place
function px(s) {
  const m = /^\s*\+?(\d*\.?\d+(?:e[-+]?\d+)?|\d+\.)\s*([a-z]*)\s*$/i.exec(s ?? ""), v = m ? Number(m[1]) * (UNITS[m[2].toLowerCase()] ?? NaN) : NaN;
  return v > 0 && v < 1e7 ? v : null;
}

function made(b, budget, depth, whole) {
  if (b.length > MOST_BYTES_SVG) no("This file is too large to be shown here.");
  let s;
  try { s = new TextDecoder("utf-8", { fatal: true }).decode(b); } catch { no(); }
  const { root, css } = tree(s, budget, depth), rules = new Rules(css), ids = new Map();

  // the styles set on each element, and whom it names
  let blends = false;
  const every = [root];
  for (let i = 0; i < every.length; i++) { const n = every[i]; if (n.id !== null && !ids.has(n.id)) ids.set(n.id, n); for (const k of n.kids) if (typeof k !== "string") every.push(k); }
  for (const n of every) {
    if (n.tag === "switch" && n.kids.length > 1) no("This drawing holds parts that can't be shown safely.");
    const strong = new Map();
    for (const [name, v, most] of [...rules.of(n).flatMap((r) => r.set), ...declared(n.inline)]) (most ? strong : n.own).set(name, v);
    for (const [name, v] of strong) n.own.set(name, v);
    // a style stands over the attribute of its name
    n.refs = n.refs.filter((r) => r.name === "href" || !n.own.has(r.name));
    n.attrs = n.attrs.filter(([k]) => !n.own.has(k));
    for (const [name, v] of n.own) if (v.ref) n.refs.push({ name, ref: v.ref, kind: v.kind });
    const has = (name) => n.own.get(name)?.text ?? n.attrs.find(([k]) => k === name)?.[1];
    if (has("mix-blend-mode") && has("mix-blend-mode") !== "normal") blends = true;
    if ((has("filter") ?? "none") !== "none") n.cost += 500 * ((has("filter").match(/\(/g) ?? []).length || 1);
    if ((has("stroke-dasharray") ?? "none") !== "none") n.cost += 50;
    // what holds for all of it at once can't be cut into slices
    n.one = (has("opacity") ?? "1") !== "1" || (has("filter") ?? "none") !== "none" || has("isolation") === "isolate" || n.refs.some((r) => r.name === "mask" || r.name === "filter");
    n.refs = n.refs.map((r) => ({ ...r, to: ids.get(r.ref) ?? null }));
  }

  // What an element stands for: itself, what it holds and what it names, how
  // many shapes that is, and how many points. One that names itself, however
  // far round, is cut there, in the new drawing too
  const on = new Set();
  function count(n, deep) {
    if (n.sum) return n.sum;
    if (deep > MOST_DEEP * 2) no(BUSY);
    on.add(n);
    const sum = { cost: n.cost, shapes: SHAPES.has(n.tag) || n.tag === "text" || n.tag === "image" ? 1 : 0, points: n.points };
    const add = (o, times = 1) => { sum.cost += o.cost * times; if (sum.cost > MOST_DRAWN) no(BUSY); };
    const joined = (o) => { add(o); sum.shapes += o.shapes; sum.points += o.points; };
    for (const k of n.kids) if (typeof k === "string") sum.cost += k.length / 20; else joined(count(k, deep + 1));
    n.refs = n.refs.filter((r) => {
      if (!r.to || on.has(r.to)) return false;
      const o = count(r.to, deep + 1);
      if (r.kind === "use") joined(o);
      // a paint and a marker hold for everything in it that has none of its own
      else if (r.kind === "paint") add(o, SMOOTH.has(r.to.tag) ? 0 : Math.max(1, sum.shapes));
      else if (r.kind === "mark") add(o, Math.max(1, sum.points));
      else add(o);
      return true;
    });
    on.delete(n);
    return (n.sum = sum);
  }
  const { cost } = count(root, 0);

  // written anew
  const names = new Map(), name = (n) => { if (!names.has(n)) names.set(n, `n${names.size}`); return names.get(n); };
  let total = 0;
  const tag = (n, wants, only) => {
    const [t, more] = n.tag === "a" || n.tag === "switch" ? ["g", ""] : n === root ? ["svg", ` xmlns="${SVG}" width="${w}" height="${h}"`] : [n.tag, ""];
    let out = `<${only ? "g" : t}${only ? "" : more}`, style = "";
    for (const [k, v] of n.attrs) if (only ? HANDED.has(k) || k === "xml:space" : n !== root || (k !== "width" && k !== "height" && k !== "x" && k !== "y")) out += ` ${k}="${written(v)}"`;
    for (const [k, v] of n.own) if (v.text && (!only || HANDED.has(k))) style += `${k}:${v.text};`;
    for (const r of n.refs) {
      if (only && !HANDED.has(r.name)) continue;
      wants.add(r.to);
      const v = r.name === "href" ? `#${name(r.to)}` : `url(#${name(r.to)})`;
      if (r.attr) out += ` ${r.name}="${v}"`; else style += `${r.name}:${v};`;
    }
    return `${out}${style ? ` style="${written(style)}"` : ""}`;
  };
  const end = (n) => (n.tag === "a" || n.tag === "switch" ? "</g>" : `</${n.tag}>`);
  const all = (n, wants, id = "") => {
    const inner = n.kids.map((k) => (typeof k === "string" ? written(k) : all(k, wants))).join("");
    return `${tag(n, wants)}${id}>${inner}${end(n)}`;
  };
  // each that is named, once, with what it takes from those it is in
  const aside = (wants) => {
    let out = "";
    for (const n of wants) {
      const ups = [];
      for (let up = n.in; up && up !== root; up = up.in) if (up.own.size || up.attrs.length || up.refs.length) ups.push(up);
      out += `${ups.reverse().map((up) => `${tag(up, wants, true)}>`).join("")}${all(n, wants, ` id="${name(n)}"`)}${"</g>".repeat(ups.length)}`;
      if (out.length > MOST_WRITTEN) no(BUSY);
    }
    return out ? `<defs>${out}</defs>` : "";
  };

  let { w, h } = { w: px(attr(root, "width")), h: px(attr(root, "height")) };
  const view = (attr(root, "viewBox") ?? "").trim().split(/[\s,]+/).map(Number), box = view.length === 4 && view[2] > 0 && view[3] > 0 && Number.isFinite(view[2] * view[3]);
  if (!w && !h) [w, h] = box ? [view[2], view[3]] : [300, 150];
  else if (!w) w = box ? (h * view[2]) / view[3] : h;
  else if (!h) h = box ? (w * view[3]) / view[2] : w;
  if (!(w >= 1e-3 && h >= 1e-3 && w < 1e7 && h < 1e7)) no();

  const slices = [];
  let body = "", wants = new Set(), much = 0, open = [];
  const shut = () => {
    if (!body) return;
    const one = `${tag(root, wants)}>${aside(wants)}${body}${open.map(end).reverse().join("")}</svg>`;
    total += one.length;
    if (total > MOST_WRITTEN) no(BUSY);
    slices.push(one);
    body = "";
    wants = new Set();
    much = 0;
  };
  const walk = (n) => {
    for (const k of n.kids) {
      if (typeof k === "string" || ASIDE.has(k.tag)) continue;
      if (!whole && !blends && (k.tag === "g" || k.tag === "a" || k.tag === "switch") && !k.one && k.sum.cost > SLICE / 4) {
        // in it: closed and opened again wherever a slice ends
        open.push(k);
        if (body) body += `${tag(k, wants)}>`;
        walk(k);
        if (body) body += end(k);
        open.pop();
        continue;
      }
      if (k.sum.cost > MOST_AT_ONCE) no(BUSY);
      if (!body) body = open.map((o) => `${tag(o, wants)}>`).join("");
      body += all(k, wants);
      much += k.sum.cost;
      if (much > SLICE && !whole && !blends) shut();
    }
  };
  walk(root);
  if ((whole || blends) && much > MOST_AT_ONCE) no(BUSY);
  open = [];
  shut();
  if (!slices.length) slices.push(`<svg xmlns="${SVG}" width="${w}" height="${h}"/>`);
  return { w, h, slices, cost };
}
const attr = (n, k) => n.attrs.find(([a]) => a === k)?.[1];

// { w, h, slices, cost }: its size, and the drawings that make it, one over the other
export const svg = (b) => made(b, new Budget(MOST_INSIDE, "This picture is too large to be shown here."), 0, false);
