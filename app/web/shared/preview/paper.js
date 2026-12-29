// A written document in the frame (open.js): its pages one under the other, the
// words as they are written, at the width there is. Made of our own elements
// from what its worker read (read/paper.js), never of the file's.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { where } from "./where.js";

const LONGEST = 20_000; // ms its worker may take for the next picture
const TURN = 12; // ms of making pages at once

adopt("preview-paper", `
.pv-paper { height: min(74vh, 900px); overflow: auto; overscroll-behavior: contain; background: var(--ground); outline: 0; }
:is(.pv.change, .pv.fill) .pv-paper { height: 100%; }
.pv-paper:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-head:has(> .pv-ways[hidden]):has(> .size:empty):has(+ .pv-body > .pv-paper) { display: none; }
.pv-paper .side { box-sizing: border-box; min-width: 100%; width: max-content; padding: var(--s5); display: flex; flex-direction: column; align-items: center; gap: var(--s5); }
.pv-paper .side[hidden] { display: none; }
.pv-paper .sheet { box-sizing: border-box; display: flex; flex-direction: column; background: #fff; color: #000; box-shadow: var(--shadow-card); font-family: var(--sans); content-visibility: auto; }
.pv-paper .main { flex: 1; } .pv-paper :is(.main, .top, .foot, .box, td, li) { min-width: 0; }
.pv-paper .top { margin-bottom: 16px; color: #444; } .pv-paper .foot { margin-top: 16px; color: #444; }
.pv-paper .notes { margin: 24px 0 0; padding: 8px 0 0; border-top: 1px solid #999; list-style: none; }
.pv-paper .notes li { display: flex; gap: 6px; } .pv-paper .notes li > sup { flex: none; font-size: 10px; }
.pv-paper :is(p, h1, h2, h3, h4, h5, h6) { display: block; margin: 0; font-weight: 400; font-size: inherit; line-height: inherit; letter-spacing: 0; color: inherit; white-space: pre-wrap; overflow-wrap: anywhere; tab-size: 48px; min-height: 1.2em; box-sizing: border-box; }
.pv-paper .mark { display: inline-block; text-indent: 0; box-sizing: border-box; padding-right: 6px; white-space: pre; }
.pv-paper .tabbed { display: flex; gap: 6px; align-items: baseline; text-indent: 0; } .pv-paper .tabbed > span { min-width: 0; } .pv-paper .tabbed > .gap { flex: 1; min-width: 12px; } .pv-paper .tabbed > .gap.dots { border-bottom: 1px dotted #666; }
.pv-paper .tabbed.three { display: grid; grid-template-columns: 1fr auto 1fr; } .pv-paper .tabbed.three > :nth-child(3) { text-align: right; }
.pv-paper .serif { font-family: Cambria, Georgia, "Times New Roman", "Liberation Serif", serif; } .pv-paper .mono { font-family: var(--mono); }
.pv-paper a { color: inherit; text-decoration: underline; cursor: pointer; } .pv-paper a:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.pv-paper :is(sup, sub) { line-height: 0; font-size: 0.68em; }
.pv-paper table { border-collapse: collapse; max-width: 100%; } .pv-paper td { padding: 2px 7px; vertical-align: top; text-align: left; overflow-wrap: anywhere; }
.pv-paper canvas { max-width: 100%; vertical-align: bottom; background: var(--grey-bg); } .pv-paper canvas.drawn { background: none; }
.pv-paper canvas.alone { display: block; } .pv-paper canvas.center { margin-inline: auto; } .pv-paper canvas.right { margin-left: auto; }
.pv-paper .box { display: block; margin: 6px 0; padding: 6px 8px; border: 1px solid #bbb; max-width: 100%; box-sizing: border-box; text-indent: 0; }
@media (max-width: 860px) {
  .pv-paper .side { width: auto; padding: var(--s2) 0; gap: var(--s2); align-items: stretch; }
  .pv-paper .sheet { width: auto !important; min-height: 0 !important; padding: 24px 20px !important; }
}
`);

const dark = (c) => { const [r, g, b] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)); return r * 0.3 + g * 0.59 + b * 0.11 < 110; };
const px = (v) => `${Math.round(v * 10) / 10}px`;

export function make({ of, root, body, size, offer, ask, plainly }) {
  const box = el("div", { className: "pv-paper", tabIndex: 0, role: "region", ariaLabel: of.name });
  const sides = {}, queue = [];
  let over = false, asked = 0, late = 0, next = 0, ended = null, way = null;

  // its worker answers one after the other: each has its time from the last
  function due(by) {
    asked += by;
    clearTimeout(late);
    late = asked ? setTimeout(() => plainly("This document takes too long to be shown."), LONGEST) : 0;
  }
  // a picture is there while its place is near the window
  const near = new IntersectionObserver((seen) => {
    for (const { target: c, isIntersecting } of seen) {
      if (isIntersecting && !c.asked) { c.asked = true; const { width: w, height: h } = c.getBoundingClientRect(), k = Math.min(2, window.devicePixelRatio || 1), waits = sides[c.of.side].waits; if (!waits.has(c.of.picture)) { waits.set(c.of.picture, new Set()); due(1); ask({ ...c.of, wide: w * k, high: h * k }); } waits.get(c.of.picture).add(c); } else if (!isIntersecting && c.drawn) { c.asked = c.drawn = false; c.width = c.height = 1; c.classList.remove("drawn"); }
    }
  }, { root: box, rootMargin: "800px" });
  function painted({ side, picture, bitmap }) {
    due(-1);
    const waits = sides[side].waits, all = waits.get(picture) ?? [];
    waits.delete(picture);
    if (!bitmap && !sides[side].left.includes("damaged pictures")) { sides[side].left.push("damaged pictures"); told(); }
    for (const c of all) {
      if (!bitmap) continue;
      const [l, t, r, b] = c.cut ?? [0, 0, 0, 0], w = bitmap.width * (1 - l - r), h = bitmap.height * (1 - t - b);
      c.width = Math.max(1, Math.round(w));
      c.height = Math.max(1, Math.round(h));
      c.getContext("2d").drawImage(bitmap, bitmap.width * l, bitmap.height * t, w, h, 0, 0, c.width, c.height);
      c.drawn = true;
      c.classList.add("drawn");
    }
    bitmap?.close();
  }

  function dressed(s, n, ink) {
    const l = s.looks[n] ?? {}, e = el(l.place === "super" ? "sup" : l.place === "sub" ? "sub" : "span");
    if (l.face) e.className = l.face;
    const c = e.style;
    if (l.size) c.fontSize = px((l.size * 4) / 3 * (l.place ? 0.68 : 1));
    if (l.bold) c.fontWeight = "700";
    if (l.italic) c.fontStyle = "italic";
    if (l.under || l.struck) c.textDecoration = `${l.under ? "underline" : ""} ${l.struck ? "line-through" : ""}`;
    if (l.colour ?? ink) c.color = l.colour ?? ink;
    if (l.mark) { c.background = l.mark; if (!l.colour && dark(l.mark)) c.color = "#fff"; }
    if (l.caps) c.textTransform = "uppercase"; else if (l.small) c.fontVariant = "small-caps";
    return e;
  }
  function jump(s, name) {
    const to = s.names.get(name);
    if (!to) return;
    to.scrollIntoView({ block: "start" });
    // what is far off gets its height only once it is drawn: brought there again
    requestAnimationFrame(() => to.scrollIntoView({ block: "start" }));
  }
  function run(s, r, page, ink) {
    if (r.br) return el("br");
    if (r.tab) return document.createTextNode("\t");
    if (r.box) { const b = el("span", { className: "box" }, ...blocks(s, r.box, page)); if (r.wide) b.style.width = px(r.wide); return b; }
    if (r.picture !== undefined) {
      const c = el("canvas", { role: "img", ariaLabel: r.alt ?? "", className: r.across ? `alone ${r.across}` : "" });
      Object.assign(c, { width: 1, height: 1, of: { side: s.side, picture: r.picture }, cut: r.cut });
      c.style.width = px(r.wide);
      c.style.aspectRatio = `${r.wide} / ${r.high}`;
      near.observe(c);
      return c;
    }
    const e = dressed(s, r.look, ink);
    // a page's number only where the file says where its pages ended
    if (r.field) { e.textContent = s.last ? String(r.field === "page" ? page : s.last) : ""; return e; }
    e.textContent = r.text;
    if (r.note) { const id = `\0note ${r.note}`; s.names.set(`\0from ${r.note}`, e); return linked(e, () => jump(s, id)); }
    if (r.to?.address) { const a = linked(e, () => where(a, r.to.address)); a.title = r.to.address; return a; }
    if (r.to?.name) return linked(e, () => jump(s, r.to.name));
    return e;
  }
  const linked = (e, f) => el("a", { role: "link", tabIndex: 0, onclick: f, onkeydown: (k) => { if (k.key === "Enter") { k.preventDefault(); f(); } } }, e);

  function paragraph(s, b, page, ink) {
    const e = el(b.level ? `h${b.level}` : "p"), c = e.style, own = b.ground && dark(b.ground) ? "#fff" : ink;
    c.fontSize = px((b.size * 4) / 3);
    if (b.across) c.textAlign = b.across;
    // a first line that hangs out, by its mark, is within the paragraph
    const hangs = Math.max(0, -(b.first ?? 0));
    if (b.left || hangs) c.marginLeft = px(Math.min(400, b.left ?? 0) - hangs);
    if (hangs) c.paddingLeft = px(hangs);
    if (b.right) c.marginRight = px(Math.min(300, b.right));
    if (b.first) c.textIndent = px(b.first);
    if (b.above) c.marginTop = px(b.above);
    if (b.below) c.marginBottom = px(b.below);
    c.lineHeight = b.least ? `max(${px(b.least)}, 1.2em)` : String(Math.round((b.line ?? 1) * 122) / 100);
    if (b.ground) c.background = b.ground;
    if (own) c.color = own;
    for (const k of ["left", "right", "top", "bottom"]) if (b[`b-${k}`]) { const [w, how, colour] = b[`b-${k}`]; c[`border-${k}`] = `${w}px ${how} ${colour}`; c[`padding-${k}`] = k === "left" ? px(hangs + 4) : "4px"; }
    if (b.rtl) e.dir = "rtl";
    for (const n of b.names ?? []) if (!s.names.has(n)) s.names.set(n, e);
    const all = b.runs.map((r) => run(s, r, page, own)), tabs = b.runs.filter((r) => r.tab).length;
    if (b.mark) { const m = dressed(s, b.mark.look, own); m.classList.add("mark"); m.textContent = b.mark.text; if (b.first < 0) m.style.minWidth = px(-b.first); all.unshift(m); }
    if (tabs && b.stops) {
      // words at the left, in the middle and at the right of one line
      const parts = [[]];
      const at = b.mark ? 1 : 0, many = b.stops === "three" ? 2 : 1;
      let left = tabs;
      all.forEach((x, i) => { if (i >= at && b.runs[i - at].tab && left-- <= many) parts.push([]); else parts[parts.length - 1].push(x); });
      const spans = parts.map((p) => el("span", {}, ...p));
      e.classList.add("tabbed");
      if (b.stops === "three") { e.classList.add("three"); while (spans.length < 3) spans.push(el("span")); e.append(...spans); } else e.append(spans[0], el("span", { className: `gap${b.stops === "dots" ? " dots" : ""}` }), spans[1]);
    } else e.append(...all);
    return e;
  }
  function table(s, b, page, ink) {
    const e = el("table"), wide = b.widths.reduce((n, w) => n + w, 0);
    if (wide) { e.style.width = `min(100%, ${px(wide)})`; e.append(el("colgroup", {}, ...b.widths.map((w) => { const c = el("col"); c.style.width = `${(w / wide) * 100}%`; return c; }))); }
    if (b.across) e.style.marginInline = b.across === "center" ? "auto" : "auto 0"; else if (b.left > 0) e.style.marginLeft = px(Math.min(400, b.left));
    for (const r of b.rows) {
      const row = el("tr");
      if (r.high) row.style.height = px(r.high);
      for (const cell of r.cells) {
        const d = el("td", { colSpan: cell.columns, rowSpan: cell.rows ?? 1 }), own = cell.ground ? (dark(cell.ground) ? "#fff" : undefined) : ink;
        if (cell.ground) d.style.background = cell.ground;
        if (cell.stands) d.style.verticalAlign = cell.stands === "center" ? "middle" : "bottom";
        for (const k of ["left", "right", "top", "bottom"]) if (cell[`b-${k}`]) d.style[`border-${k}`] = cell[`b-${k}`].map((v, i) => (i ? v : `${v}px`)).join(" ");
        d.append(...blocks(s, cell.blocks, page, own));
        row.append(d);
      }
      e.append(row);
    }
    return e;
  }
  const blocks = (s, list, page, ink) => list.map((b) => (b.is === "table" ? table(s, b, page, ink) : paragraph(s, b, page, ink)));

  function sheet(s, p) {
    const e = el("section", { className: "sheet", ariaLabel: s.last ? `Page ${p.no}` : undefined }), c = e.style, [top, right, bottom, left] = p.margins ?? [76, 76, 76, 76], wide = p.wide ?? 794, high = p.high ?? 1123;
    c.width = px(wide);
    c.minHeight = px(Math.min(high, 3000));
    c.containIntrinsicSize = `auto ${px(wide)} auto ${px(Math.min(high, 3000))}`;
    c.padding = `${px(p.head ? Math.min(top, 48) : top)} ${px(Math.min(right, wide / 3))} ${px(p.foot ? Math.min(bottom, 48) : bottom)} ${px(Math.min(left, wide / 3))}`;
    if (p.head) e.append(el("div", { className: "top" }, ...blocks(s, p.head, p.no)));
    e.append(el("div", { className: "main" }, ...blocks(s, p.blocks, p.no)));
    if (p.notes.length) e.append(el("ol", { className: "notes" }, ...p.notes.map((n) => { const li = el("li", {}, linked(el("sup", { text: n.said || String(n.no) }), () => jump(s, `\0from ${n.no}`)), el("div", {}, ...blocks(s, n.blocks, p.no))); s.names.set(`\0note ${n.no}`, li); return li; })));
    if (p.foot) e.append(el("div", { className: "foot" }, ...blocks(s, p.foot, p.no)));
    return e;
  }

  // the pages that came, a few at a time: the window stays free
  function work() {
    next = 0;
    if (over) return;
    const until = performance.now() + TURN;
    while (queue.length && performance.now() < until) { const [s, p] = queue.shift(); s.node.append(sheet(s, p)); }
    if (queue.length) next = setTimeout(work, 0); else if (ended) { ended("done"); ended = null; }
  }
  function told() {
    const s = sides[way];
    if (!s) return;
    size.textContent = [s.last ? `${s.last.toLocaleString("en")} ${s.last === 1 ? "page" : "pages"}` : "", s.left.length ? `Not shown: ${s.left.join(", ")}` : ""].filter(Boolean).join(". ");
  }

  return {
    asks: true, // its worker is wanted for the pictures further down
    heard(data) {
      if (data.is === "picture") { painted(data); return false; }
      if (data.is === "paper") {
        const s = sides[data.side] = { ...data, names: new Map(), waits: new Map(), node: el("div", { className: "side", hidden: Boolean(way) }) };
        box.append(s.node);
        if (!way) {
          way = data.side;
          body.replaceChildren(box);
          offer([[way, of.change ? (way === "now" ? "After" : "Before") : "Document"]]);
          root.view = { box, get still() { return !asked && !queue.length; } };
        } else offer([["now", "After"], ["old", "Before"]]);
        told();
        return true;
      }
      if (data.is === "pages") { for (const p of data.pages) queue.push([sides[data.side], p]); next ||= setTimeout(work, 0); return true; }
      if (!queue.length) return "done";
      return new Promise((r) => { ended = r; });
    },
    show(to) {
      if (!sides[to] || to === way) return;
      sides[way].top = box.scrollTop;
      way = to;
      for (const [k, s] of Object.entries(sides)) s.node.hidden = k !== way;
      box.scrollTop = sides[way].top ?? 0;
      told();
    },
    leave() { over = true; clearTimeout(next); clearTimeout(late); near.disconnect(); queue.length = 0; for (const s of Object.values(sides)) s.names.clear(); ended?.("done"); box.replaceChildren(); },
  };
}
