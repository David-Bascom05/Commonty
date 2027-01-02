// A spreadsheet in the frame (open.js): its sheets as tabs, cells as Excel shows
// them, rows and columns that stand still. Its worker holds the file; only the
// cells in view are on the page.
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { adopt } from "../../kit/style.js";
import "../../kit/tabs.js";
import { editing } from "./sheets-edit.js";
import { noting } from "./sheets-notes.js";
import { format, general } from "./read/format.js";
import { draw as paint, plot, pointed } from "./read/plot.js";
import { where } from "./where.js";

const HEAD = 26, ROWS = 64, COLUMNS = 32; // px of the letters over the columns; of what is asked for at once
const KEPT = 60; // of those kept
const LONGEST = 20_000; // ms its worker may take for the next cells
const PT = 13 / 11; // px of our letters for a point: Excel's 11 are the page's 13
const NEAR = 4; // px from the side of a row or column, where it is pulled
const NOTE = 7; // px of the corner that says a cell has a note
const GRIP = 7; // px of the corner that cells are drawn on by
const CELL = 3; // px beside a cell's words

adopt("preview-sheets", `
.pv-sheet { display: flex; flex-direction: column; height: min(70vh, 760px); }
:is(.pv.change, .pv.fill) .pv-sheet { height: 100%; }
.pv-sheet .over { flex: 1; min-height: 0; overflow: auto; overscroll-behavior: contain; background: var(--paper); font-size: 13px; color: #000; }
.pv-sheet .over:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-sheet .in { display: grid; }
.pv-sheet .pane { position: relative; display: grid; grid-template: 100% / 100%; overflow: hidden; background: var(--paper); }
.pv-sheet .pane.up { position: sticky; top: 0; z-index: 2; } .pv-sheet .pane.side { position: sticky; left: 0; z-index: 2; } .pv-sheet .pane.up.side { z-index: 3; }
.pv-sheet .pane.up { border-bottom: 1px solid var(--edge); } .pv-sheet .pane.side { border-right: 1px solid var(--edge); }
/* each from the pane's corner, by its left and top: part of the sheet that scrolls, not something laid over the page */
.pv-sheet .pane > * { grid-area: 1 / 1; place-self: start; position: relative; box-sizing: border-box; min-width: 0; }
.pv-sheet .h { display: grid; place-items: center; background: var(--bar); color: var(--ink-4); font: 12px var(--sans); border: 0 solid var(--line); border-width: 0 1px 1px 0; overflow: hidden; user-select: none; }
.pv-sheet.may .h { cursor: pointer; }
.pv-sheet .l { background: var(--line-soft); }
.pv-sheet .found { background: var(--mark); }
.pv-sheet .c { display: flex; align-items: flex-end; padding: 0 ${CELL}px 1px; line-height: 1.25; }
.pv-sheet .c > :is(span, a) { flex: none; } .pv-sheet .c > span, .pv-sheet .c > a > span { display: block; white-space: pre; overflow: hidden; text-overflow: ellipsis; }
.pv-sheet .c.full { overflow: hidden; } .pv-sheet .c.wrap > :is(span, a) { flex: 0 1 auto; max-width: 100%; } .pv-sheet .c.wrap > span, .pv-sheet .c.wrap > a > span { white-space: pre-wrap; overflow-wrap: break-word; }
.pv-sheet .c.long { z-index: 1; } .pv-sheet .note { z-index: 1; background: var(--danger); clip-path: polygon(0 0, 100% 0, 100% 100%); pointer-events: none; }
.pv-sheet .chart { z-index: 2; cursor: default; } .pv-sheet .chart canvas { display: block; width: 100%; height: 100%; }
.pv-sheet .chart .say { position: absolute; max-width: 240px; padding: 4px 8px; border-radius: var(--r-sm); background: var(--ink); color: var(--paper); font: var(--t-sm)/1.35 var(--sans); pointer-events: none; overflow-wrap: anywhere; }
.pv-sheet .chart .say[hidden] { display: none; }
.pv-sheet.may .chart { cursor: move; } .pv-sheet .chart.on { touch-action: none; } .pv-sheet .chart.on::after { content: ""; position: absolute; inset: 0; border: 2px solid var(--focus); pointer-events: none; }
.pv-sheet .chart.on { display: grid; grid-template: 100% / 100%; } .pv-sheet .chart.on > :is(canvas, .hold) { grid-area: 1 / 1; }
.pv-sheet .hold { display: none; place-self: center; position: relative; width: 10px; height: 10px; box-sizing: border-box; border: 1px solid var(--paper); background: var(--focus); z-index: 1; } .pv-sheet .chart.on .hold { display: block; }
.pv-sheet .hold[data-way^=n] { align-self: start; } .pv-sheet .hold[data-way^=s] { align-self: end; } .pv-sheet .hold[data-way$=w] { justify-self: start; } .pv-sheet .hold[data-way$=e] { justify-self: end; }
.pv-sheet .hold:is([data-way=n], [data-way=s]) { cursor: ns-resize; } .pv-sheet .hold:is([data-way=e], [data-way=w]) { cursor: ew-resize; }
.pv-sheet .hold:is([data-way=nw], [data-way=se]) { cursor: nwse-resize; } .pv-sheet .hold:is([data-way=ne], [data-way=sw]) { cursor: nesw-resize; }
@media (pointer: coarse) { .pv-sheet .hold { width: 24px; height: 24px; border-width: 6px; } .pv-sheet .hold:is([data-way=n], [data-way=s], [data-way=e], [data-way=w]) { visibility: hidden; } }
.pv-sheet .c a { color: inherit; cursor: pointer; }
.pv-sheets { flex: none; box-sizing: border-box; padding: 0 var(--s4); gap: var(--s5); border: 0; border-top: 1px solid var(--line); background: var(--bar); }
.pv-sheets button { font-size: var(--t-sm); margin: 0; }
.pv-tabs { flex: none; display: flex; align-items: center; gap: var(--s2); padding-right: var(--s3); border-top: 1px solid var(--line); background: var(--bar); }
.pv-tabs .pv-sheets { flex: 0 1 auto; width: auto; min-width: 0; border: 0; padding-right: 0; }
`);

const count = (n, one, many) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;
function letters(c) { let s = ""; for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; }
// how far down in `a`, sorted, `x` stands
function find(a, x) { let lo = 0, hi = a.length - 1; while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (a[mid] <= x) lo = mid; else hi = mid - 1; } return lo; }

export function make({ of, root, body, size, tools, offer, ask, plainly }) {
  let books = null, files = 0, by = 1, side = "now", at = null, wants = "", lefts = null, first = 0, frozen = [0, 0], soon = 0, asked = 0, late = 0, sized = null, drawnAs = "", found = null, charts = [];
  const looks = { old: new Map(), now: new Map() }, kept = new Map(), used = new Set(), chosen = {}, places = new Map();
  const pane = (name) => el("div", { className: `pane ${name}` });
  const panes = [[pane("up side"), pane("up")], [pane("side"), pane("")]]; // [above or below][beside or not]
  const inner = el("div", { className: "in" }, ...panes.flat());
  const over = el("div", { className: "over", tabIndex: 0, role: "region", ariaLabel: of.name, onscroll: () => { edit?.place(); notes.place(); later(); } }, inner);
  const tabs = el("c-tabs", { className: "pv-sheets", ariaLabel: "Sheets", onchange: (e) => { edit?.left(); pick(Number(e.detail)); } });
  const view = {
    sheet: () => at, name: () => books?.[side].names[at.no], letters, redraw: () => { drawnAs = ""; later(); },
    // where it is in the window of the sheet: what stands still does not scroll
    rect(r, c, r2, c2) {
      const [fr, fc] = frozen, x = first + lefts[c] - (c < fc ? 0 : over.scrollLeft), y = HEAD + at.tops[r] - (r < fr ? 0 : over.scrollTop);
      return { x, y, w: lefts[c2 + 1] - lefts[c], h: at.tops[r2 + 1] - at.tops[r] };
    },
    // the column whose right side the pointer is at, up among the letters, or the row whose bottom: [which, whether it is a column, its px]
    edge(e) {
      const h = this.head(e), b = over.getBoundingClientRect();
      if (!h) return null;
      const [n, column] = h, a = column ? lefts : at.tops, still = frozen[column ? 1 : 0], scrolled = column ? over.scrollLeft : over.scrollTop;
      const p = (column ? e.clientX - b.left - first : e.clientY - b.top - HEAD) + (n < still ? 0 : scrolled);
      if (a[n + 1] - p <= NEAR) return [n, column, a[n + 1] - a[n]];
      let k = n - 1;
      while (k >= 0 && a[k + 1] === a[k]) k--;
      return k >= 0 && p - a[n] < NEAR ? [k, column, a[k + 1] - a[k]] : null;
    },
    // px here for one of the file's, across
    by: () => by,
    // how wide a cell must be for these words, in the file's px
    needs: (text, l) => Math.ceil((wide(text, fontOf(l)) + 2 * CELL + 2 + (l.indent ?? 0) * 9) / by) + 1,
    // the row whose number is pressed, or the column whose letter: [which, whether it is a column]
    head(e) {
      const b = over.getBoundingClientRect(), { tops, shown } = at, [fr, fc] = frozen;
      let x = e.clientX - b.left - first, y = e.clientY - b.top - HEAD;
      if (x >= over.clientWidth - first || y >= over.clientHeight - HEAD || (x < 0) === (y < 0)) return null;
      if (y < 0) { if (x >= lefts[fc]) x += over.scrollLeft; return x < lefts[at.lefts.length - 1] ? [find(lefts, x), true] : null; }
      if (y >= tops[fr]) y += over.scrollTop;
      return y < tops[shown] ? [find(tops, y), false] : null;
    },
    hit(e) {
      const b = over.getBoundingClientRect(), { tops, shown } = at, columns = at.lefts.length - 1, [fr, fc] = frozen;
      let x = e.clientX - b.left - first, y = e.clientY - b.top - HEAD;
      if (x < 0 || y < 0 || x >= over.clientWidth - first || y >= over.clientHeight - HEAD) return null;
      if (x >= lefts[fc]) x += over.scrollLeft;
      if (y >= tops[fr]) y += over.scrollTop;
      return x >= lefts[columns] || y >= tops[shown] ? null : [find(tops, y), find(lefts, x)];
    },
    // where the corner of a cell is in the window of the sheet, if it can be seen
    corner(r, c) {
      const { x, y, w, h } = this.rect(r, c, r, c), [fr, fc] = frozen;
      return (r < fr || y + h > HEAD + at.tops[fr]) && (c < fc || x + w > first + lefts[fc]) ? [x + w, y + h] : null;
    },
    first: () => [frozen[0] || find(at.tops, over.scrollTop), frozen[1] || find(lefts, over.scrollLeft)],
    reveal(r, c) {
      const { tops } = at, [fr, fc] = frozen, w = over.clientWidth - first, h = over.clientHeight - HEAD;
      if (r >= fr) over.scrollTop = Math.max(Math.min(over.scrollTop, tops[r] - tops[fr]), tops[r + 1] - h);
      if (c >= fc) over.scrollLeft = Math.max(Math.min(over.scrollLeft, lefts[c] - lefts[fc]), lefts[c + 1] - w);
    },
    font(r, c) {
      let look = 0;
      for (const cells of kept.values()) { const one = cells?.find((x) => x.r === r && x.c === c); if (one) { ({ look } = one); break; } }
      const css = fontOf(looks[side].get(look) ?? {});
      return { css, wide: (text) => wide(text, css) };
    },
    names: () => books[side].names,
    // the charts of this sheet, and where one lies in px of the sheet; the corners of such a place in the file's cells and px
    charts: () => charts, lies,
    edge_of: (c) => lefts[c],
    // whether so many rows and columns can stand still here: past most of the window nothing would be left to scroll
    stands: (r, c) => still({ tops: at.tops, frozen: [r, c] }).join() === `${r},${c}`,
    corners([x, y, w, h]) {
      const at_ = (x, y) => { const c = Math.min(find(lefts, x), lefts.length - 2), r = Math.min(find(at.tops, y), at.shown - 1); return [c, (x - lefts[c]) / by, r, y - at.tops[r]]; };
      return [...at_(x, y), ...at_(x + w, y + h)];
    },
    // what of the sheet is in the window, past what stands still
    seen: () => [lefts[frozen[1]] + over.scrollLeft, at.tops[frozen[0]] + over.scrollTop, over.clientWidth - first - lefts[frozen[1]], over.clientHeight - HEAD - at.tops[frozen[0]]],
    go(name) { const no = books[side].names.indexOf(name); if (no >= 0 && no !== at.no) { edit.left(); pick(no); } return no === at.no; },
    notes: () => at?.notes ?? [], noted: (...a) => notes.shows(...a),
  };
  const notes = noting({ over, view, typing: () => edit?.busy() });
  const edit = of.edit && !of.change ? editing({ of, ask, body, root, tools, over, tabs, view }) : null;
  const box = el("div", { className: `pv-sheet${edit ? " may" : ""}` }, ...(edit ? [edit.looks, edit.finder, edit.bar, edit.said, el("div", { className: "room" }, over, edit.cell, edit.guide), el("div", { className: "pv-tabs" }, tabs, edit.adds)] : [over, tabs]));
  over.addEventListener("pointerdown", () => { for (const s of over.querySelectorAll(".chart .say")) s.hidden = true; }, true);
  const later = () => { soon ||= requestAnimationFrame(() => { soon = 0; draw(); }); };

  // its worker answers one after the other: each has its time from the last
  function due(by) {
    asked += by;
    clearTimeout(late);
    late = asked ? setTimeout(() => { if (edit?.holds()) due(0); else plainly("This spreadsheet takes too long to be shown."); }, LONGEST) : 0;
  }
  const pen = document.createElement("canvas").getContext("2d"), wides = new Map();
  function wide(text, font) {
    const key = `${font} ${text}`;
    let w = wides.get(key);
    if (w === undefined) { pen.font = font; w = pen.measureText(text).width; if (wides.size > 20_000) wides.clear(); wides.set(key, w); }
    return w;
  }
  let family = "";
  const fontOf = (l) => `${l.italic ? "italic " : ""}${l.bold ? "700 " : ""}${(l.size ?? 11) * PT}px ${family}`;

  function pick(no) {
    chosen[side] = no;
    if (at) places.set(`${at.side} ${at.no}`, [over.scrollLeft, over.scrollTop]);
    tabs.active = String(no);
    wants = `${side} ${no}`;
    if (at?.side === side && at.no === no) return;
    due(1);
    ask({ side, no });
  }
  // more than half the window that stands still leaves too little that moves
  const told = (sheet) => {
    const rows = count(sheet.rows, "row", "rows"), less = sheet.shown < sheet.rows ? `, the first ${sheet.shown.toLocaleString("en")} shown` : "";
    size.textContent = `${rows}${less}, ${count(sheet.columns, "column", "columns")}${sheet.filtered?.length ? `. Filtered by ${sheet.filtered.map(letters).join(", ")}` : ""}${sheet.left.length ? `. Not shown: ${[...new Set(sheet.left)].join(", ")}` : ""}`;
  };
  const still = ({ tops, frozen: [r, c] }) => [tops[r] > (over.clientHeight || 500) * 0.6 ? 0 : r, lefts[c] > (over.clientWidth || 700) * 0.6 ? 0 : c];
  function lay(sheet) {
    at = sheet;
    notes.shows();
    kept.clear();
    drawnAs = "";
    family = getComputedStyle(over).fontFamily;
    // widths are told in the digits of Excel's letters, 7 px each: as many of ours
    by = Math.max(1, wide("0", `13px ${family}`) / 7);
    lefts = Float64Array.from(sheet.lefts, (x) => Math.round(x * by));
    first = Math.max(34, String(sheet.shown).length * 8 + 14);
    const { tops } = sheet;
    frozen = still(sheet);
    const x = first + lefts[frozen[1]], y = HEAD + tops[frozen[0]];
    inner.style.gridTemplate = `${y}px ${tops[sheet.shown] - tops[frozen[0]]}px / ${x}px ${lefts[lefts.length - 1] - lefts[frozen[1]]}px`;
    inner.style.width = `${first + lefts[lefts.length - 1]}px`;
    told(sheet);
    [over.scrollLeft, over.scrollTop] = places.get(`${sheet.side} ${sheet.no}`) ?? [0, 0];
    charts = [];
    if (sheet.charts) drawings();
    // the row a search found, a third down
    if (found?.no === sheet.no && !found.been) { found.been = true; over.scrollTop = tops[Math.min(found.r, sheet.shown)] - tops[frozen[0]] - over.clientHeight / 3; }
    root.view = { box: over, sheet: sheet.no, get still() { return !asked && !soon && !edit?.moving(); } };
    edit?.laid(sheet.files);
    draw();
  }

  const drawings = () => { due(1); ask({ side: at.side, no: at.no, charts: true }); };
  // where a chart lies on its sheet, in px here
  function lies({ from, to, size }) {
    const x = (c, off) => { const k = Math.min(c, lefts.length - 2); return Math.min(lefts[k + 1], lefts[k] + off * by); }, y = (r, off) => { const k = Math.min(r, at.shown - 1); return Math.min(at.tops[k + 1], at.tops[k] + off); };
    const left = x(from[0], from[1]), top = y(from[2], from[3]);
    return [left, top, (to ? x(to[0], to[1]) : left + size[0] * by) - left, (to ? y(to[2], to[3]) : top + size[1]) - top].map(Math.round);
  }
  // WebKitGTK leaves a canvas blank on the screen that was drawn on the graphics card
  // before it was in the page, though its own pixels are right: this one stays in memory
  const IN_MEMORY = { willReadFrequently: true };
  // drawn once for each pane it is seen in, and again only when what it shows is another
  function drawing(one, up, side_, w, h) {
    const key = `${up}${side_} ${w} ${h} ${devicePixelRatio}`, had = one.made ??= new Map();
    if (had.has(key)) return had.get(key);
    const dense = Math.min(devicePixelRatio || 1, 4096 / w, 4096 / h), canvas = el("canvas", { width: Math.max(1, Math.round(w * dense)), height: Math.max(1, Math.round(h * dense)) }), g = canvas.getContext("2d", IN_MEMORY), formats = new Map();
    const { out, hits } = plot(one.is, w, h, { wide: (text, px) => wide(text, `${px}px ${family}`), written: (code) => { if (!formats.has(code)) formats.set(code, format(code, one.from1904)); return (v) => formats.get(code)?.(v)?.text.replaceAll("\0", " ").trim(); } });
    if (g) { g.scale(dense, dense); paint(g, out, family); }
    const say = el("div", { className: "say", hidden: true }), names = one.is.groups.flatMap((g) => g.series.map((s) => s.name)).slice(0, 20).join(", ");
    const e = el("div", { className: "chart", role: "img", ariaLabel: one.about || `Chart${one.is.title ? `: ${one.is.title}` : ""}. ${names}` }, canvas, say);
    const point = (p) => { const b = e.getBoundingClientRect(), x = p.clientX - b.left, y = p.clientY - b.top, t = pointed(hits, x, y); say.hidden = !t; if (!t) return; say.textContent = t.say; say.style.left = `${Math.max(0, Math.min(x + 12, w - say.offsetWidth - 4))}px`; say.style.top = `${y + 14 + say.offsetHeight > h ? Math.max(0, y - say.offsetHeight - 8) : y + 14}px`; };
    e.addEventListener("pointermove", point);
    if (edit && one.id) {
      e.dataset.chart = one.id;
      e.append(...["nw", "n", "ne", "e", "se", "s", "sw", "w"].map((way) => { const h = el("div", { className: "hold" }); h.dataset.way = way; return h; }));
      e.addEventListener("click", (p) => { p.stopPropagation(); edit.picks(one.id); });
      e.addEventListener("dblclick", (p) => p.stopPropagation());
    }
    e.addEventListener("pointerdown", (p) => { point(p); p.stopPropagation(); if (one.id) edit?.grabs(p, one); }); // the cells under it are not what is meant
    e.addEventListener("pointerleave", (p) => { if (p.pointerType !== "touch") say.hidden = true; }); // a finger lifted leaves what it asked for
    if (had.size > 8) had.clear();
    had.set(key, e);
    return e;
  }

  const again = (from, left) => { due(1); ask({ side: at.side, no: at.no, block: [from, Math.min(at.shown, from + ROWS), left, Math.min(at.lefts.length - 1, left + COLUMNS)] }); };
  function cellsOf(from, left) {
    const key = `${from} ${left}`, had = kept.get(key);
    kept.delete(key);
    kept.set(key, had ?? null);
    used.add(key);
    if (had === undefined) again(from, left);
    if (kept.size > KEPT) kept.delete(kept.keys().next().value);
    return had ?? [];
  }

  // a cell's elements, and how many columns its words take: words that run on have one of their own, as wide as they go
  function made(cell) {
    const l = looks[at.side].get(cell.look) ?? {}, columns = at.lefts.length - 1, across = cell.over?.[1] ?? 1;
    const w = lefts[Math.min(columns, cell.c + across)] - lefts[cell.c], h = at.tops[Math.min(at.shown, cell.r + (cell.over?.[0] ?? 1))] - at.tops[cell.r];
    if (!w || !h) return null;
    const e = el("div", { className: "c" }), s = e.style;
    if (l.ground || cell.over) s.background = l.ground ?? "#fff"; // one cell of several has no lines in it
    const [end, foot] = (cell.rim ?? []).map((n) => looks[at.side].get(n)), edge = { left: l.left, right: end ? end.right : l.right, top: l.top, bottom: foot ? foot.bottom : l.bottom };
    for (const [k, b] of Object.entries(edge)) if (b) s[`border-${k}`] = `${b[0]}px ${b[1]} ${b[2]}`;
    s.width = `${w}px`;
    s.height = `${h}px`;
    let spans = across, on = null;
    if (cell.text) {
      const font = fontOf(l), room = w - 2 * CELL - 1 - (l.indent ?? 0) * 9;
      let { text } = cell, full = l.wrap || Boolean(cell.over);
      let how = l.across && l.across !== "over" ? l.across : l.across === "over" || cell.middle ? "center" : cell.number !== undefined ? "right" : "left", most = room;
      if (!l.wrap && cell.number === undefined) text = text.replace(/\s*\n\s*/g, " "); // on one line, as the cell says
      const parts = text.split("\0");
      if (cell.number !== undefined) {
        // as many digits as there is room for, else none: a number cut would be another
        if (typeof cell.number === "number") { for (let n = 11; n > 0 && wide(text, font) > room; n--) text = general(cell.number, n); }
        if (text === "\0#" || wide(parts.length > 1 && typeof cell.number !== "number" ? parts.join("") : text, font) > room) { text = "#".repeat(Math.max(1, Math.min(200, Math.floor(room / wide("#", font))))); parts.length = 1; how = "left"; }
        full = true;
      } else if (!full && cell.room && (how === "left" || l.across === "over")) {
        const needs = wide(text, font);
        if (l.across === "over") spans += cell.room; else while (needs > lefts[Math.min(columns, cell.c + spans)] - lefts[cell.c] - 2 * CELL && spans <= cell.room) spans++;
        most = lefts[Math.min(columns, cell.c + spans)] - lefts[cell.c] - 2 * CELL;
        if (spans > 1) { on = el("div", { className: "c long" }); on.style.width = `${lefts[Math.min(columns, cell.c + spans)] - lefts[cell.c]}px`; on.style.height = `${h}px`; }
      }
      const to = on ?? e, s = to.style;
      const said = el("span", { text });
      if (full) to.classList.add("full");
      if (l.wrap && cell.number === undefined) to.classList.add("wrap"); else said.style.maxWidth = `${Math.max(0, most)}px`;
      if (parts.length > 1 && cell.text.includes("\0") && (text === cell.text || cell.number === undefined)) { said.replaceChildren(el("span", { text: parts[0] }), el("span", { text: parts.slice(1).join("") })); said.style.cssText = "display: flex; justify-content: space-between; width: 100%"; }
      if (l.across === "over" && spans > 1) { said.style.width = `${most}px`; said.style.textAlign = "center"; how = "left"; }
      s.font = font;
      s.lineHeight = "1.25";
      if (l.colour || cell.colour) s.color = cell.colour ?? l.colour;
      if (l.under || l.struck) said.style.textDecoration = `${l.under ? "underline" : ""} ${l.struck ? "line-through" : ""}`;
      if (l.indent) s[how === "right" ? "paddingRight" : "paddingLeft"] = `${CELL + l.indent * 9}px`;
      s.justifyContent = { left: "flex-start", center: "center", right: "flex-end" }[how];
      if (l.wrap) said.style.textAlign = how;
      if (l.down) s.alignItems = l.down === "top" ? "flex-start" : "center";
      if (cell.stale || cell.kept) s.color = "#6b7280";
      to.title = cell.stale ? "Not worked out here: Excel does when it opens the file" : cell.kept ? "As last saved. It is not worked out here: Excel does when it opens the file" : cell.text.replaceAll("\0", " ").trim();
      if (cell.link) { const a = el("a", { role: "link", tabIndex: 0, onclick: () => where(a, cell.link), onkeydown: (k) => { if (k.key === "Enter") { k.preventDefault(); where(a, cell.link); } } }, said); to.append(a); to.title = cell.link; } else to.append(said);
    }
    return { e, on, spans };
  }

  function draw() {
    if (!at || !box.isConnected) return;
    const { tops, shown } = at, columns = at.lefts.length - 1, [fr, fc] = frozen;
    const top = tops[fr] + over.scrollTop, left = lefts[fc] + over.scrollLeft;
    const r0 = Math.max(fr, find(tops, top)), r1 = Math.min(shown, find(tops, top + over.clientHeight - HEAD - tops[fr]) + 1);
    const c0 = Math.max(fc, find(lefts, left)), c1 = Math.min(columns, find(lefts, left + over.clientWidth - first - lefts[fc]) + 1);
    const as = [r0, r1, c0, c1].join();
    if (as === drawnAs) return;
    drawnAs = as;
    used.clear();
    const rows = [[0, fr], [r0, r1]], cols = [[0, fc], [c0, c1]], out = [[[], []], [[], []]], lines = [[[], []], [[], []]];
    const put = (up, by, e, x, y, w, h) => { e.style.left = `${x - (by ? lefts[fc] : -first)}px`; e.style.top = `${y - (up ? tops[fr] : -HEAD)}px`; if (w !== undefined) { e.style.width = `${w}px`; e.style.height = `${h}px`; } return e; };
    for (const up of [0, 1]) {
      for (const by of [0, 1]) {
        const [a, z] = rows[up], [m, n] = cols[by], line = lines[up][by];
        if (found?.no === at.no && found.r >= a && found.r < z && m < n) line.push(put(up, by, el("div", { className: "found" }), lefts[m], tops[found.r], lefts[n] - lefts[m], tops[found.r + 1] - tops[found.r]));
        if (a >= z || m >= n || !at.lines) continue;
        for (let r = a; r < z; r++) if (tops[r + 1] > tops[r]) line.push(put(up, by, el("div", { className: "l" }), lefts[m], tops[r + 1] - 1, lefts[n] - lefts[m], 1));
        for (let c = m; c < n; c++) if (lefts[c + 1] > lefts[c]) line.push(put(up, by, el("div", { className: "l" }), lefts[c + 1] - 1, tops[a], 1, tops[z] - tops[a]));
      }
    }
    // the numbers beside, the letters above
    const head = (text, up, by, x, y, w, h) => { const e = el("div", { className: "h", text }); e.style.cssText = `left: ${x}px; top: ${y}px; width: ${w}px; height: ${h}px`; out[up][by].push(e); };
    cols.forEach(([m, n], by) => { for (let c = m; c < n; c++) if (lefts[c + 1] > lefts[c]) head(letters(c), 0, by, by ? lefts[c] - lefts[fc] : first + lefts[c], 0, lefts[c + 1] - lefts[c], HEAD); });
    rows.forEach(([a, z], up) => { for (let r = a; r < z; r++) if (tops[r + 1] > tops[r]) head(String(r + 1), up, 0, 0, up ? tops[r] - tops[fr] : HEAD + tops[r], first, tops[r + 1] - tops[r]); });
    head("", 0, 0, 0, 0, first, HEAD);
    // each cell once, in every pane it reaches into
    const seen = new Set();
    for (const [a, z] of rows) {
      for (const [m, n] of cols) {
        if (a >= z || m >= n) continue;
        for (let b = Math.floor(a / ROWS) * ROWS; b < z; b += ROWS) for (let k = Math.floor(m / COLUMNS) * COLUMNS; k < n; k += COLUMNS) {
          for (const cell of cellsOf(b, k)) {
            const name = cell.r * 16_384 + cell.c, down = cell.over?.[0] ?? 1, reach = cell.over?.[1] ?? 1 + (cell.room ?? 0);
            if (seen.has(name)) continue;
            seen.add(name);
            if (!rows.some(([x, y]) => cell.r < y && cell.r + down > x) || !cols.some(([x, y]) => cell.c < y && cell.c + reach > x)) continue;
            // the words of the one typed in give way to what is typed: a long one would stand out beside it
            const drawn = edit?.typing(cell.r, cell.c) ? { ...cell, text: "" } : cell, spans = made(drawn)?.spans;
            if (!spans) continue;
            for (const up of [0, 1]) for (const by of [0, 1]) {
              const [x, y] = rows[up], [s, t] = cols[by];
              if (cell.r < y && cell.r + down > x && cell.c < t && cell.c + spans > s) { const { e, on } = made(drawn); for (const one of [e, on]) if (one) out[up][by].push(put(up, by, one, lefts[cell.c], tops[cell.r])); }
            }
          }
        }
      }
    }
    // the corner of a cell that has a note, over the words in it
    for (const [r, c] of at.notes) {
      if (r >= shown || c >= columns || tops[r + 1] === tops[r]) continue;
      const m = at.merged.find((m) => m[0] === r && m[1] === c), end = lefts[Math.min(columns, (m?.[3] ?? c) + 1)];
      for (const up of [0, 1]) for (const by of [0, 1]) { const [a, z] = rows[up], [k, n] = cols[by]; if (r >= a && r < z && end > lefts[k] && end <= lefts[n] && lefts[c + 1] > lefts[c]) out[up][by].push(put(up, by, el("div", { className: "note" }), end - NOTE - 1, tops[r], NOTE, NOTE)); }
    }
    // charts over the cells, each in every pane it reaches into
    for (const one of charts) {
      const [x, y, w, h] = edit?.box(one.id) ?? lies(one);
      if (w < 8 || h < 8) continue;
      for (const up of [0, 1]) for (const by_ of [0, 1]) {
        const [a, z] = rows[up], [m, n] = cols[by_];
        if (a < z && m < n && y < tops[z] && y + h > tops[a] && x < lefts[n] && x + w > lefts[m]) { const e = drawing(one, up, by_, w, h); e.classList.toggle("on", Boolean(one.id) && edit?.picked() === one.id); out[up][by_].push(put(up, by_, e, x, y, w, h)); }
      }
    }
    // the corner stands 2 px out of its cell, but not out of its pane: where what stays in sight ends, or the sheet
    const past = (next, end) => (next === end ? 0 : 2);
    for (const [name, r, c, r2, c2] of edit?.marks() ?? []) {
      if (r2 >= shown || c2 >= columns) continue;
      for (const up of [0, 1]) for (const by of [0, 1]) {
        const [a, z] = rows[up], [m, n] = cols[by];
        if (name === "grip") { if (r >= a && r < z && c >= m && c < n) out[up][by].push(put(up, by, el("div", { className: name }), lefts[c + 1] - GRIP + past(c + 1, by ? columns : n), tops[r + 1] - GRIP + past(r + 1, up ? shown : z), GRIP, GRIP)); } else if (r < z && r2 >= a && c < n && c2 >= m) out[up][by].push(put(up, by, el("div", { className: name }), lefts[c] - 1, tops[r] - 1, lefts[c2 + 1] - lefts[c] + 1, tops[r2 + 1] - tops[r] + 1));
      }
    }
    for (const up of [0, 1]) for (const by of [0, 1]) panes[up][by].replaceChildren(...lines[up][by], ...out[up][by]);
  }

  const taps = (now) => { const { names, first: active } = books[now]; tabs.tabs = names.map((label, i) => ({ key: String(i), label: label || `Sheet ${i + 1}` })); chosen[now] ??= active; tabs.active = String(chosen[now]); };
  return {
    asks: true, // its worker is wanted for as long as it is shown
    heard(data) {
      if (data.is === "cells") {
        due(-1);
        for (const [n, l] of data.looks) looks[data.side].set(n, l);
        if (at && data.side === at.side && data.no === at.no && kept.has(data.key)) { kept.set(data.key, data.cells); drawnAs = ""; later(); }
        return false;
      }
      if (data.is === "charts") { due(-1); if (at && data.side === at.side && data.no === at.no) { charts = data.charts.map((c) => ({ ...c, from1904: data.from1904 })); edit?.charted(); drawnAs = ""; later(); } return false; }
      if (edit?.heard(data)) return false;
      if (data.is === "changed") {
        if (data.no !== at?.no) return false;
        // what was drawn stays until it comes anew; more rows or columns are laid out
        for (const key of [...kept.keys()]) if (!used.has(key)) kept.delete(key);
        if (data.grown) { places.set(`${at.side} ${at.no}`, [over.scrollLeft, over.scrollTop]); wants = `${side} ${data.no}`; due(1); ask({ side, no: data.no }); return false; }
        Object.assign(at, { rows: data.rows, columns: data.columns });
        told(at);
        for (const key of kept.keys()) again(...key.split(" ").map(Number));
        if (at.charts) drawings();
        return false;
      }
      // the file read anew: no look of the one before is one of its
      if (data.is === "sheet" && data.sheet.files > files) {
        ({ files } = data.sheet);
        looks.now.clear();
        due(1);
        if (at) places.set(`${at.side} ${at.no}`, [over.scrollLeft, over.scrollTop]);
        // its sheets may be others, or in another order: each is known by its name, one named anew by its place
        const { names, no, was } = data.sheet, old = books.now.names, now = (i) => { const k = names.indexOf(old[i]); return k < 0 && names.length === old.length ? i : k; };
        const stood = old.map((_, i) => [now(i), places.get(`now ${i}`)]);
        old.forEach((_, i) => places.delete(`now ${i}`));
        for (const [i, p] of stood) if (i >= 0 && p) places.set(`now ${i}`, p);
        // (another one was picked meanwhile)
        const picked = wants === `now ${was}` ? no : now(chosen.now);
        books.now.names = names;
        chosen.now = picked < 0 ? no : picked;
        wants = `now ${chosen.now}`;
        taps("now");
        if (chosen.now !== no) { due(1); ask({ side, no: chosen.now }); }
      }
      if (data.is === "sheet") { due(-1); if (wants === `${data.sheet.side} ${data.sheet.no}`) lay(data.sheet); return false; }
      books = data;
      side = data.sheet.side;
      body.replaceChildren(box);
      taps(side);
      wants = `${side} ${data.sheet.no}`;
      const no = of.found?.row ? books[side].names.indexOf(of.found.sheet) : -1;
      if (no >= 0) found = { no, r: of.found.row - 1 };
      lay(data.sheet);
      if (no >= 0 && no !== data.sheet.no) pick(no);
      sized = watchSizes(() => {
        if (!at || !over.clientWidth) return;
        if (still(at).join() === frozen.join()) { draw(); return; }
        places.set(`${at.side} ${at.no}`, [over.scrollLeft, over.scrollTop]);
        lay(at);
      });
      sized.observe(over);
      offer(data.old && data.now ? [["now", "After"], ["old", "Before"]] : [[side, of.change ? (data.old ? "Before" : "After") : "Sheet"]]);
      return "done";
    },
    show(next) {
      if (next === side || !books[next]) return;
      side = next;
      taps(side);
      pick(chosen[side]);
    },
    leave() { notes.shows(); edit?.leave(); cancelAnimationFrame(soon); clearTimeout(late); sized?.disconnect(); kept.clear(); wides.clear(); at = null; for (const p of panes.flat()) p.replaceChildren(); },
  };
}
