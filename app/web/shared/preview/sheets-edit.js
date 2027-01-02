// Cells changed in a spreadsheet shown (sheets.js): one is chosen by a press or
// the arrows, typed in where it stands or in the line above, and goes to the app,
// which holds the file (docs/design/sheets-edit.md). The file is written by Save alone;
// what is not saved, a cell half typed too, the app keeps on this device till then.
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/check.js";
import "../../kit/field.js";
import { swatch } from "../../kit/colour.js";
import "../../kit/iconbutton.js";
import { contextMenu, menuButton } from "../../kit/menu.js";
import "../../kit/notice.js";
import { popover } from "../../kit/popover.js";
import { adopt } from "../../kit/style.js";
import "../../kit/search.js";
import "../../kit/toolbar.js";
import { regional } from "./read/format.js";
import { closed, fixes, takes } from "./read/typed.js";

const COPIED = 50_000, FILLED = 100_000; // cells taken to the clipboard at once; put in at once
// what cells are coloured with: greys, then each hue strong and light
const COLOURS = [["Black", "#000000"], ["Dark gray", "#595959"], ["Gray", "#a6a6a6"], ["Light gray", "#d9d9d9"], ["White", "#ffffff"], ["Brown", "#7f4f24"],
  ["Red", "#c00000"], ["Orange", "#e36c09"], ["Yellow", "#ffc000"], ["Green", "#2e7d32"], ["Blue", "#1f5fbf"], ["Purple", "#7030a0"],
  ["Light red", "#f8cbcb"], ["Light orange", "#fbe0c8"], ["Light yellow", "#fff2b3"], ["Light green", "#d3ebd3"], ["Light blue", "#cfe0f7"], ["Light purple", "#e4d3f0"]];
const NUMBERS = [["General", "general"], ["Number", "number", "1,234.50"], ["Percent", "percent", "12.50%"], ["Dollars", "dollars", "$1,234.50"], ["Euros", "euros", "€1,234.50"], ["Pounds", "pounds", "£1,234.50"],
  ["Date", "date"], ["Time", "time", "18:30"], ["Text", "text"], null, ["One decimal more", "more"], ["One decimal fewer", "fewer"]];
const LINED = [["Bottom border", "bottom"], ["Top border", "top"], ["Left border", "left"], ["Right border", "right"], null, ["No border", "none"], ["All borders", "all"], ["Outside borders", "outside"], ["Thick outside borders", "thick"]];
const POINTS = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72], LARGEST = 409; // of letters, as Excel offers them; the most it takes
const LISTED = 300; // values of a column listed at once
const REACH = 6; // px around the corner of what is chosen, where it is drawn on
const CHARTS = [["Columns", "columns"], ["Bars", "bars"], ["Lines", "lines"], ["Area", "areas"], ["Pie", "pie"], ["Doughnut", "ring"], ["Scatter", "dots"]];
const WIDE = 480, HIGH = 288, LEAST = 40; // px of a chart, as Excel makes one; the smallest it can be pulled to
const PAGE = 0.9; // of what is in view, for Page Down

adopt("preview-sheets-edit", `
.pv-line { flex: none; display: flex; align-items: flex-start; gap: var(--s2); padding: 6px var(--s3); border-bottom: 1px solid var(--line); background: var(--bar); color: var(--ink); }
.pv-line .name { flex: none; min-width: 52px; padding: 6px 0; font: 500 var(--t-sm)/20px var(--mono); text-align: center; color: var(--ink-3); }
.pv-line textarea { flex: 1; min-width: 0; box-sizing: border-box; height: 34px; max-height: 120px; padding: 6px 10px; resize: none; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--paper); color: var(--ink); font: var(--t-sm)/20px var(--sans); }
.pv-line textarea:focus { outline: 2px solid var(--focus); outline-offset: -1px; }
.pv-line textarea:read-only { color: var(--ink-3); background: none; }
.pv-find { flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: var(--s2) var(--s3); padding: 6px var(--s3); border-bottom: 1px solid var(--line); background: var(--bar); }
.pv-find[hidden] { display: none; }
.pv-find .part { display: flex; align-items: center; gap: var(--s2); max-width: 100%; } .pv-find .part > :not(c-field) { flex: none; } .pv-find c-field { flex: 0 1 200px; min-width: 0; }
.pv-find [role=status] { min-width: 80px; color: var(--ink-3); font-size: var(--t-sm); }
.pv-find .up .icon { transform: rotate(180deg); }
.pv-looks { flex: none; padding: 4px var(--s3); border-bottom: 1px solid var(--line); background: var(--bar); }
.pv-colours { display: grid; grid-template-columns: repeat(6, auto); gap: 8px; justify-content: start; }
@media (pointer: coarse) { .pv-colours { gap: 14px; } .pv-colours .c-swatch { width: 32px; height: 32px; } }
.pv-filter, .pv-notes { width: min(300px, calc(100vw - 32px)); }
.pv-filter .all { margin: 0 -4px; padding: 0 4px; max-height: min(260px, 40vh); overflow: auto; overscroll-behavior: contain; }
.pv-filter c-check span { overflow-wrap: anywhere; }
.pv-filter .more { color: var(--ink-3); font-size: var(--t-sm); }
.pv-filter .ends { display: flex; flex-wrap: wrap; gap: var(--s2); justify-content: flex-end; }
.pv-line-said:not(:empty) { flex: none; padding: 8px var(--s3); border-bottom: 1px solid var(--line); background: var(--paper); font-size: var(--t-sm); }
.pv-sheet.may .over { cursor: cell; user-select: none; -webkit-user-select: none; }
.pv-sheet .sel { pointer-events: none; z-index: 2; border: 1px solid var(--focus); }
.pv-sheet .sel::before { content: ""; position: absolute; inset: 0; background: var(--focus); opacity: .1; }
.pv-sheet .point { pointer-events: none; z-index: 2; border: 2px dashed var(--focus); }
.pv-sheet .guide { pointer-events: none; place-self: start; position: relative; z-index: 5; background: var(--focus); } .pv-sheet .guide.across { width: 2px; } .pv-sheet .guide.down { height: 2px; }
.pv-sheet .grip { pointer-events: none; z-index: 3; border: 1px solid var(--paper); background: var(--focus); }
@media (pointer: coarse) { .pv-sheet .grip { display: none; } }
.pv-sheet .draws { cursor: crosshair; }
.pv-sheet .wider .h { cursor: col-resize; } .pv-sheet .higher .h { cursor: row-resize; }
.pv-sheet .cur { pointer-events: none; z-index: 2; border: 2px solid var(--focus); }
.pv-sheet .room { flex: 1; min-height: 0; display: grid; grid-template: 100% / 100%; overflow: hidden; }
.pv-sheet .room > * { grid-area: 1 / 1; min-width: 0; min-height: 0; }
.pv-sheet .room > textarea { place-self: start; position: relative; z-index: 4; box-sizing: border-box; margin: 0; padding: 1px 2px; resize: none; overflow: hidden; border: 2px solid var(--focus); border-radius: 0; outline: 0; background: #fff; color: #000; line-height: 1.25; user-select: text; -webkit-user-select: text; }
@media (pointer: coarse) { .pv-line textarea { font-size: 16px; height: 44px; padding: 11px 10px; } .pv-line .name { padding: 12px 0; } }
`);

// the order this region writes a day in
const ORDER = (() => { const s = regional().replace(/[^mdy]/g, "").replace(/(.)\1+/g, "$1"); return ["mdy", "dmy"].includes(s) ? s : "ymd"; })();
// this moment here, in days from 1900 as Excel counts them
const moment = () => { const d = new Date(); return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()) / 864e5 + 25_569; };

/// Cells as programs put them on the clipboard: lines and tabs, one with either in quotes
export function cellsOf(text) {
  const rows = [[]], s = text.replace(/\r\n?/g, "\n").replace(/\n$/, "");
  for (let i = 0; ;) {
    let cell = "";
    if (s[i] === '"' && /^"(?:[^"]|"")*"(?=[\t\n]|$)/.test(s.slice(i))) {
      const m = /^"((?:[^"]|"")*)"/.exec(s.slice(i));
      cell = m[1].replaceAll('""', '"');
      i += m[0].length;
    } else { const m = /^[^\t\n]*/.exec(s.slice(i, i + 40_000)); cell = m[0]; i += cell.length; }
    rows[rows.length - 1].push(cell);
    if (i >= s.length) return rows;
    if (s[i] === "\n") rows.push([]); else if (s[i] !== "\t") continue;
    i++;
  }
}

/// `of.edit(ask)` asks the app; `ask` the worker. Of the sheet drawn `view` tells: `sheet()` what is
/// shown, `name()`, `letters(c)`, `hit(e)` the cell under the pointer, `rect(r, c, r2, c2)` where cells stand in
/// `over`, `reveal(r, c)`, `redraw()`, `font(r, c)`, `go(name)` another sheet
export function editing({ of, ask, body, root, tools, over, tabs, view }) {
  let at = null, session = null, summed = null, ended = false; // at: { r, c, r2, c2 }, chosen from and to
  let now = null; // what is being typed: { was, bar, moves }
  let known = { text: "", fixed: null, key: "" }, state = { undo: false, redo: false, unsaved: false, stale: 0, kept: 0 };
  let busy = 0, asked = 0, words = null, dragging = false, then = null; // then: chosen once its sheet is there
  // while rows or columns may come or go no cell is typed in: it could be another by then. `sent`: files given to the worker, `laid` the one drawn
  let shifts = 0, sent = 0, laid = 0, refused = 0;
  const moving = () => shifts > 0 || laid < sent;
  // `written`: what the app has of the cell being typed in, null: nothing; `unkept`: why it can't keep what is
  // not saved; `back`: what it kept when the file was open last; `drawn_now`: told when a sheet is laid out
  let written = null, halfway = 0, unkept = null, back = null, asked_back = false, gone = false, drawn_now = null;
  let taken = null; // copied here: { text, rows, columns }; the app holds the cells themselves

  const icon = (label, sign, f) => el("c-iconbutton", { label, icon: sign, onclick: f, disabled: true });
  const undoes = icon("Undo", "undo", () => step("undo")), redoes = icon("Redo", "redo", () => step("redo"));
  const saves = el("c-button", { label: "Save", variant: "primary", size: "small", disabled: true, onclick: save });
  const finds = icon("Find and replace", "search", () => { if (finder.hidden) seek(); else unseek(); });
  finds.disabled = false;
  tools.append(finds, undoes, redoes, saves);
  // how the cells chosen look; what the first one has already is down
  let has = { style: -1, look: {} };
  const tool = (label, sign, f) => el("c-iconbutton", { label, icon: sign, size: "small", onclick: f, disabled: true });
  const mark = (label, sign, k, short) => tool(`${label} (Ctrl+${short})`, sign, () => dress({ [k]: !has.look[k] }));
  const marks = { bold: mark("Bold", "bold", "bold", "B"), italic: mark("Italic", "italic", "italic", "I"), under: mark("Underline", "underline", "under", "U") };
  const colours = (label, sign, k, none) => {
    const b = tool(label, sign, () => {
      let shown = null;
      const give = (c) => { shown.close(); dress({ [k]: c }); };
      shown = popover(b, { label, body: [el("div", { className: "pv-colours" }, ...COLOURS.map(([name, c]) => swatch(c, 1, { ariaLabel: name, title: name, onclick: () => give(c) }))), el("c-button", { label: none, variant: "secondary", size: "small", onclick: () => give("") })] });
    });
    return b;
  };
  const ink = colours("Text color", "text", "colour", "Automatic"), ground = colours("Fill color", "highlighter", "ground", "No fill");
  const SIDES = [["Left", "left"], ["Center", "center"], ["Right", "right"]], sides = tool("Align", "align-left"), numbers = el("c-button", { label: "Format", variant: "quiet", size: "small", disabled: true });
  // the one that is on, picked again, is taken off: numbers go right again, words left
  menuButton(sides, () => SIDES.map(([label, across]) => ({ label, icon: `align-${across}`, checked: has.look.across === across, onpick: () => dress({ across: has.look.across === across ? "" : across }) })));
  menuButton(numbers, () => NUMBERS.map((n) => (n ? { label: n[0], hint: n[2], onpick: () => dress({ numbers: n[1] }) } : "-")));
  const letters_ = el("c-button", { label: "Text size", variant: "quiet", size: "small", disabled: true }), borders = el("c-button", { label: "Borders", variant: "quiet", size: "small", disabled: true });
  menuButton(letters_, () => [...POINTS.map((n) => ({ label: String(n), checked: (has.look.size ?? 11) === n, onpick: () => dress({ size: n }) })), "-", { label: "Other size…", onpick: other }]);
  menuButton(borders, () => LINED.map((n) => (n ? { label: n[0], onpick: () => dress({ borders: n[1] }) } : "-")));
  function other() {
    const field = el("c-field", { label: "Size in points", type: "number", inputmode: "decimal", min: 1, max: LARGEST, step: "any", value: String(has.look.size ?? 11) });
    let shown = null;
    const give = () => {
      const n = field.value === "" ? NaN : Number(field.value);
      if (!(n >= 1 && n <= LARGEST)) { field.error = `A number from 1 to ${LARGEST}.`; return; }
      shown.close();
      dress({ size: Math.round(n * 2) / 2 });
    };
    field.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); give(); } });
    shown = popover(letters_, { label: "Text size", body: [field, el("c-button", { label: "Apply", variant: "primary", size: "small", onclick: give })] });
  }
  const lines = el("c-button", { label: "Rows and columns", variant: "quiet", size: "small", disabled: true });
  menuButton(lines, () => [...LINES(), "-", ...FREEZE()]);
  const sorts = el("c-button", { label: "Sort", variant: "quiet", size: "small", disabled: true });
  menuButton(sorts, () => [["A to Z, smallest first", false], ["Z to A, largest first", true]].map(([label, down]) => ({ label, onpick: () => sort(down) })));
  // the rows around the cell chosen, or those chosen, by its column. What is chosen stays so
  function sort(down) {
    if (!at) return;
    end(true);
    const [t, l, b, r] = area(), all = t === 0 && b >= view.sheet().shown - 1;
    changes({ do: "sort", area: [t, l, all ? 1_048_575 : b, r], column: at.c, down }, null, [at.r, at.c, at.r2, at.c2]);
    over.focus({ preventScroll: true });
  }
  const filters = el("c-button", { label: "Filter", variant: "quiet", size: "small", disabled: true, onclick: filter });
  let filtering = null, list = null; // the worker's answer waited for; the list that is open
  const lists = (what) => new Promise((got, no) => { filtering = { got, no }; ask({ no: view.sheet().no, ...what }); });
  // the values of the column chosen, each to be ticked: the rows of the others are hidden
  function filter() {
    if (list) { list.close(); return; }
    if (!at || moving()) return;
    end(true);
    tell(null);
    const column = at.c, [t, l, b, r] = area(), sheet = view.name(), chosen = [t, l, t === 0 && b >= view.sheet().shown - 1 ? 1_048_575 : b, r];
    turn(async () => {
      const { area } = await asks({ do: "filtering", sheet, area: chosen, column });
      let values = [], why = null;
      try { ({ values } = await lists({ filter: { area, column } })); } catch (e) { why = e; }
      if (ended || view.name() !== sheet || at?.c !== column) return;
      const on = view.sheet().filtered?.some((c) => c >= area[1] && c <= area[3]), ticked = new Set(values.filter((v) => v.on));
      // one that can't be read can still be taken off
      if (why && !on) throw why;
      const box = el("div", { className: "all" }), more = el("div", { className: "more" }), label = (v) => v.text || "Empty cells";
      const all = el("c-check", { label: "All", onchange: (e) => { for (const v of found()) if (e.detail) ticked.add(v); else ticked.delete(v); fill(); } });
      let words = "";
      const found = () => values.filter((v) => label(v).toLowerCase().includes(words));
      const counts = () => { const f = found(), n = f.filter((v) => ticked.has(v)).length; all.checked = n > 0 && n === f.length; all.some = n > 0 && n < f.length; apply.disabled = !ticked.size; };
      const fill = () => {
        const f = found();
        box.replaceChildren(...f.slice(0, LISTED).map((v) => el("c-check", { label: label(v), checked: ticked.has(v), onchange: (e) => { if (e.detail) ticked.add(v); else ticked.delete(v); counts(); } })));
        more.textContent = f.length ? (f.length > LISTED ? `${(f.length - LISTED).toLocaleString("en")} more. Search to find them.` : "") : "Nothing found.";
        counts();
      };
      const give = (column, wanted) => { list.close(); changes({ do: "filter", filter: { area, column, wanted } }, null, [at.r, at.c, at.r2, at.c2]); over.focus({ preventScroll: true }); };
      const off = () => el("c-button", { label: "Show all rows", variant: "secondary", size: "small", onclick: () => give(null, null) });
      const apply = el("c-button", { label: "Apply", variant: "primary", size: "small", onclick: () => give(column, ticked.size === values.length ? null : [...ticked]) });
      list = popover(filters, { label: `Filter by column ${view.letters(column)}`, className: "pv-filter", onclose: () => { list = null; }, body: why ? [el("div", { text: why.message }), off()] : [
        el("c-search", { label: "Search values", size: "small", oninput: (e) => { if (typeof e.detail !== "string") return; words = e.detail.toLowerCase(); fill(); } }), all, box, more,
        el("div", { className: "ends" }, ...(on ? [off()] : []), apply)] });
      if (!why) fill();
    });
  }
  // how wide columns are and how high rows, and which are hidden
  const sizes = el("c-button", { label: "Width and height", variant: "quiet", size: "small", disabled: true });
  menuButton(sizes, () => SIZES());
  const px = (n, column) => (column ? view.sheet().lefts : view.sheet().tops)[n + 1] - (column ? view.sheet().lefts : view.sheet().tops)[n];
  // from and to, with those hidden right beside them: the first ones of a sheet can't be chosen
  function beside(from, to, column) {
    const most = (column ? view.sheet().lefts.length - 1 : view.sheet().shown) - 1;
    while (from > 0 && !px(from - 1, column)) from--;
    while (to < most && !px(to + 1, column)) to++;
    return [from, to];
  }
  function SIZES() {
    const [t, l, b, r] = joined(), all = [l === 0 && r >= view.sheet().lefts.length - 2, t === 0 && b >= view.sheet().shown - 1];
    const part = (column, from, to) => {
      const many = to > from, one = column ? "column" : "row", [a, z] = beside(from, to, column), gone = Array.from({ length: z - a + 1 }, (_, i) => a + i).some((n) => !px(n, column));
      return [{ label: `${column ? "Column width" : "Row height"}…`, onpick: () => size_of(column, from, to) },
        { label: many ? `Fit ${one}s to their contents` : `Fit ${one} to its contents`, onpick: () => fit(column, from, to) },
        { label: many ? `Hide ${one}s` : `Hide ${one}`, onpick: () => size({ columns: column, sizes: [[from, to, null]], hidden: true }) },
        ...(gone ? [{ label: column ? "Show hidden columns" : "Show hidden rows", onpick: () => size({ columns: column, sizes: [[a, z, null]], hidden: false }) }] : [])];
    };
    return [...(all[0] && !all[1] ? [] : part(true, l, r)), ...(all[0] === all[1] ? ["-"] : []), ...(all[1] && !all[0] ? [] : part(false, t, b))];
  }
  function size(what) {
    end(true);
    changes({ do: "size", ...what }, null, at && [at.r, at.c, at.r2, at.c2]);
    over.focus({ preventScroll: true });
  }
  const fit = (columns, from, to) => size(columns ? { columns, fits: [from, to] } : { columns, sizes: [[from, to, null]], hidden: null });
  // in what Excel counts them: a width in digits, a height in points
  function size_of(columns, from, to) {
    const had = new Set(Array.from({ length: to - from + 1 }, (_, i) => px(from + i, columns))), one = had.size === 1 ? [...had][0] : null;
    const said = one === null ? "" : columns ? Math.max(0, Math.round((Math.round(one / view.by()) - 5) / 7 * 100) / 100) : Math.round(one * 75) / 100, most = columns ? 255 : 409.5;
    const field = el("c-field", { label: columns ? "Width in characters" : "Height in points", type: "number", inputmode: "decimal", min: 0, max: most, step: "any", value: String(said) });
    let shown = null;
    const give = () => {
      const n = field.value === "" ? NaN : Number(field.value);
      if (!(n >= 0 && n <= most)) { field.error = `A number from 0 to ${most}.`; return; }
      shown.close();
      size(n === 0 ? { columns, sizes: [[from, to, null]], hidden: true } : { columns, sizes: [[from, to, columns ? n * 7 + 5 : n * 4 / 3]], hidden: null });
    };
    field.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); give(); } });
    shown = popover(sizes, { label: columns ? "Column width" : "Row height", body: [field, el("c-button", { label: "Apply", variant: "primary", size: "small", onclick: give })] });
  }
  // the side of a column pulled, or of a row: a line shows where it goes. All those chosen with it are as wide then
  const guide = el("div", { className: "guide", hidden: true });
  let pulled = null; // { n, column, was, from, to }
  function pull(e) {
    const b = over.getBoundingClientRect(), { column, was, from } = pulled, p = column ? e.clientX : e.clientY;
    pulled.to = Math.max(0, Math.round(was + p - from));
    pulled.moved ||= Math.abs(p - from) > 2;
    const stands = (column ? from - b.left : from - b.top) + pulled.to - was;
    guide.className = `guide ${column ? "across" : "down"}`;
    guide.style.cssText = column ? `left: ${stands}px; height: ${over.clientHeight}px` : `top: ${stands}px; width: ${over.clientWidth}px`;
    guide.hidden = !pulled.moved;
  }
  // with those chosen whole, if it is one of them
  function with_it(n, column) {
    const s = view.sheet(), whole = at && (column ? top() === 0 && bottom() >= s.shown - 1 : left() === 0 && right() >= s.lefts.length - 2), [a, z] = at ? (column ? [left(), right()] : [top(), bottom()]) : [];
    return whole && n >= a && n <= z ? [a, z] : [n, n];
  }
  function let_go(gives) {
    const { n, column, to, moved } = pulled;
    pulled = null;
    guide.hidden = true;
    if (gives && moved) { const w = with_it(n, column); size(to < 3 ? { columns: column, sizes: [[...w, null]], hidden: true } : { columns: column, sizes: [[...w, column ? to / view.by() : to]], hidden: null }); }
  }
  // cells made one, and apart again
  const merges = el("c-button", { label: "Merge", variant: "quiet", size: "small", disabled: true });
  menuButton(merges, () => {
    const [t, l, b, r] = joined(), all = view.sheet().merged.filter((m) => m[0] <= b && m[2] >= t && m[1] <= r && m[3] >= l), some = all.length > 0;
    // (several cells, that are not one already)
    const many = (t !== b || l !== r) && all[0]?.join() !== [t, l, b, r].join();
    const go = (label, how) => ({ label, onpick: () => merge(how) });
    return [...(many ? [go("Merge and center", "center"), go("Merge cells", "one"), ...(r > l && b > t ? [go("Merge each row", "rows")] : [])] : []), ...(some ? [...(many ? ["-"] : []), go("Unmerge", "apart")] : []),
      ...(many || some ? [] : [{ label: "Choose more than one cell first", disabled: true }])];
  });
  function merge(how) {
    if (!at || moving()) return;
    end(true);
    const [t, l, b, r] = joined(), s = view.sheet(), one = how === "center" || how === "one";
    changes({ do: "merge", area: [t, l, b >= s.shown - 1 ? 1_048_575 : b, r >= s.lefts.length - 2 ? 16_383 : r], how }, null, one ? [t, l, t, l] : [t, l, b, r]);
    over.focus({ preventScroll: true });
  }
  // rows above and columns before a cell stand still
  function FREEZE() {
    const { r, c } = at, [fr, fc] = view.sheet().frozen, go = (label, rows, columns) => ({ label, onpick: () => freeze(rows, columns) });
    return [go("Freeze first row", 1, 0), go("Freeze first column", 0, 1),
      ...(r > 0 && c > 0 ? [go(`Freeze above and left of ${view.letters(c)}${r + 1}`, r, c)] : r > 1 ? [go(`Freeze above row ${r + 1}`, r, 0)] : c > 1 ? [go(`Freeze left of column ${view.letters(c)}`, 0, c)] : []),
      ...(fr || fc ? [go("Unfreeze", 0, 0)] : [])];
  }
  function freeze(rows, columns) {
    if (!at || moving()) return;
    end(true);
    changes({ do: "freeze", rows, columns }, null, [at.r, at.c, at.r2, at.c2]);
    if (!view.stands(rows, columns)) tells = "Saved with the file, but this window is too small for all of them to stand still.";
    over.focus({ preventScroll: true });
  }
  // charts: one made of the cells chosen, and one chosen itself. `picked`: { id, box }, box: where it is on its way to, in px of the sheet
  let picked = null, held = null, nudged = 0, fresh = null;
  const draws = el("c-button", { label: "Chart", variant: "quiet", size: "small", disabled: true });
  menuButton(draws, () => [...(at ? CHARTS.map(([label, kind]) => ({ label, onpick: () => chart(kind) })) : []), ...(at && view.charts().length ? ["-"] : []),
    ...(view.charts().length ? [{ label: "Select next chart", onpick: () => { const all = view.charts().filter((c) => c.id); picks(all[(all.findIndex((c) => c.id === picked?.id) + 1) % all.length]?.id, true); over.focus({ preventScroll: true }); } }] : []), ...(picked ? ["-", ...CHART()] : [])]);
  const marked = () => view.charts().find((c) => c.id === picked?.id);
  // of the chart chosen: the kind it is drawn as, none where several are drawn in one
  function kinded({ is }) {
    const [g] = is.groups;
    return is.groups.length > 1 ? "" : g.kind === "bar" ? (g.lying ? "bars" : "columns") : { line: "lines", area: "areas" }[g.kind] ?? g.kind;
  }
  function CHART() {
    const one = marked(), is = one && kinded(one);
    return [...(one ? [...CHARTS.map(([label, kind]) => ({ label, checked: kind === is, onpick: () => { if (kind !== is) charts({ do: "chartKind", kind }); } })), "-", { label: "Chart title…", onpick: titles }] : []), { label: "Delete chart", danger: true, onpick: () => { ungrab(false); charts({ do: "chartDelete" }); } }];
  }
  function charts(what) {
    if (!picked || moving()) return;
    ungrab(true);
    changes({ ...what, chart: picked.id }, null, false);
    over.focus({ preventScroll: true });
  }
  function titles() {
    const one = marked(), was = one?.is.title ?? "", field = el("c-field", { label: "Title", value: was, maxlength: 255 });
    let shown = null;
    const give = () => { shown.close(); if (field.value.trim() !== was.trim()) charts({ do: "chartTitle", text: field.value.trim() }); };
    field.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); give(); } });
    shown = popover(draws, { label: "Chart title", body: [field, el("c-button", { label: "Apply", variant: "primary", size: "small", onclick: give })] });
    field.input?.select();
  }
  function chart(kind) {
    if (!at || moving()) return;
    end(true);
    const s = view.sheet(), a = joined(), [x, y, w, h] = view.seen(), wide = s.lefts.length - 1, [all, down] = ends();
    const size = [Math.min(WIDE, Math.max(LEAST, w - 16)), Math.min(HIGH, Math.max(LEAST, h - 16))], past = view.edge_of(Math.min(wide, Math.max(s.columns, a[3] + 1))) + 16;
    // beside all that is filled, so that it hides nothing; where that is far off, or the sheet ends, in the middle of the window
    const box = past < x + w * 3 && past + size[0] <= all ? [past, Math.max(y, s.tops[Math.min(a[0], s.shown)]) + 8, ...size] : [x + (w - size[0]) / 2, y + (h - size[1]) / 2, ...size];
    // below a chart that is there, in line with it
    for (const [p, q, m, n] of view.charts().map(view.lies).sort((a, b) => a[1] - b[1])) if (box[0] < p + m && box[0] + box[2] > p && box[1] < q + n && box[1] + box[3] > q) { box[0] = Math.max(box[0], p); box[1] = q + n + 12; }
    box[0] = Math.max(0, Math.min(box[0], all - box[2])); box[1] = Math.max(0, Math.min(box[1], down - box[3]));
    changes({ do: "chart", area: [a[0], a[1], a[2] >= s.shown - 1 ? 1_048_575 : a[2], a[3] >= wide - 1 ? 16_383 : a[3]], kind, place: view.corners(box.map(Math.round)) }, null, false);
    over.focus({ preventScroll: true });
  }
  // how far the sheet goes here, in px
  const ends = () => { const s = view.sheet(); return [view.edge_of(s.lefts.length - 1), s.tops[s.shown]]; };
  function picks(id, shows = false) {
    const one = view.charts().find((c) => c.id === id);
    if (!one) return;
    end(true);
    if (picked?.id !== id) { ungrab(true); picked = { id, box: null }; at = then = null; words = null; asked++; known = { text: "", fixed: null, key: "" }; line.value = ""; line.readOnly = true; downs(); name.textContent = "Chart"; }
    if (shows) { const [x, y, w, h] = view.lies(one), [sx, sy, sw, sh] = view.seen(); over.scrollLeft += Math.min(x - sx, Math.max(0, x + w + 8 - sx - sw)); over.scrollTop += Math.min(y - sy, Math.max(0, y + h + 8 - sy - sh)); }
    view.redraw();
  }
  // pressed: it goes with the pointer, or the side that is pulled does. A finger scrolls until it is chosen
  function grabs(e, one) {
    if (e.button || moving() || (e.pointerType === "touch" && picked?.id !== one.id)) return;
    picks(one.id);
    clearTimeout(nudged);
    nudged = 0;
    held = { way: e.target.dataset.way ?? "", x: e.clientX + over.scrollLeft, y: e.clientY + over.scrollTop, was: picked.box ?? view.lies(one), moved: Boolean(picked.box) };
    over.setPointerCapture?.(e.pointerId);
  }
  // a place `by` px from where it was, its sides pulled or all of it moved, within the sheet
  function placed([x, y, w, h], way, dx, dy) {
    const [all, down] = ends(), k = (n, a, b) => Math.max(a, Math.min(b, n));
    if (!way) return [k(x + dx, 0, all - w), k(y + dy, 0, down - h), w, h].map(Math.round);
    let [a, b, c, d] = [x, y, x + w, y + h];
    if (way.includes("w")) a = k(a + dx, 0, c - LEAST); if (way.includes("e")) c = k(c + dx, a + LEAST, all);
    if (way.includes("n")) b = k(b + dy, 0, d - LEAST); if (way.includes("s")) d = k(d + dy, b + LEAST, down);
    return [a, b, c - a, d - b].map(Math.round);
  }
  function grab_to(e) {
    const dx = e.clientX + over.scrollLeft - held.x, dy = e.clientY + over.scrollTop - held.y;
    held.moved ||= Math.abs(dx) + Math.abs(dy) > 3;
    if (held.moved) { picked.box = placed(held.was, held.way, dx, dy); view.redraw(); }
  }
  // what it was pulled to is done, or let go of
  function ungrab(gives) {
    clearTimeout(nudged);
    const goes = picked?.box && (held?.moved || nudged);
    held = null;
    nudged = 0;
    if (!goes) return;
    if (gives) changes({ do: "chartPut", chart: picked.id, place: view.corners(picked.box) }, null, false); else { picked.box = null; view.redraw(); }
  }
  // the arrows move it, with Shift its last corner. It is written once they rest
  function nudge([down, right], sizes) {
    const one = view.charts().find((c) => c.id === picked.id);
    if (!one || moving()) return;
    picked.box = placed(picked.box ?? view.lies(one), sizes ? "se" : "", right * 10, down * 10);
    clearTimeout(nudged);
    nudged = setTimeout(() => ungrab(true), 500);
    view.redraw();
  }
  // the sheets of the file, by their names
  const sheets = el("c-button", { label: "Sheets", variant: "quiet", size: "small" });
  menuButton(sheets, () => TABS(view.name()));
  const adds = el("c-iconbutton", { label: "Add sheet", icon: "plus", size: "small", onclick: () => tab({ do: "add", sheet: view.names().at(-1) }) });
  function tab(what) {
    if (!view.sheet()) return;
    end(true);
    changes(what);
    over.focus({ preventScroll: true });
  }
  function TABS(sheet) {
    const all = view.names(), i = all.indexOf(sheet);
    return [{ label: "Add sheet", onpick: () => tab({ do: "add", sheet }) }, { label: "Rename…", onpick: () => rename(sheet) },
      { label: "Move left", disabled: i === 0, onpick: () => tab({ do: "move", sheet, before: all[i - 1] }) }, { label: "Move right", disabled: i === all.length - 1, onpick: () => tab({ do: "move", sheet, before: all[i + 2] ?? null }) }, "-",
      { label: "Delete sheet", danger: true, disabled: all.length === 1, onpick: () => tab({ do: "delete", sheet }) }];
  }
  function rename(sheet) {
    const field = el("c-field", { label: "Name", value: sheet, maxlength: 31 });
    let shown = null;
    const give = () => {
      const name = field.value.trim();
      if (!name) { field.error = "A sheet needs a name."; return; }
      shown.close();
      if (name !== sheet) tab({ do: "rename", sheet, name });
    };
    field.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); give(); } });
    shown = popover(sheets, { label: "Rename sheet", body: [field, el("c-button", { label: "Rename", variant: "primary", size: "small", onclick: give })] });
    field.input?.select();
  }
  contextMenu(tabs, (e) => { const b = e.target.closest("button"), i = b ? [...tabs.querySelectorAll("button")].indexOf(b) : -1; return i < 0 || !view.sheet() || moving() ? null : TABS(view.names()[i]); });
  const notes = el("c-button", { label: "Note", variant: "quiet", size: "small", disabled: true });
  menuButton(notes, NOTES);
  const looks = el("c-toolbar", { className: "pv-looks", label: "How cells look", items: [...Object.values(marks), letters_, null, ink, ground, borders, null, sides, merges, null, numbers, null, sorts, filters, draws, notes, null, lines, sizes, sheets] });
  // the note of the cell chosen
  function NOTES() {
    const n = noted();
    return n?.[3] ? [{ label: "This conversation can only be changed in Excel", disabled: true }] : [{ label: n ? "Edit note…" : "Add note…", hint: "Shift+F2", onpick: writes }, ...(n ? [{ label: "Delete note", danger: true, onpick: () => remark("") }] : [])];
  }
  function noted() { const [r, c] = merged(at.r, at.c) ?? [at.r, at.c]; return view.notes().find((n) => n[0] === r && n[1] === c); }
  function writes() {
    if (!at || moving()) return;
    end(true);
    const n = noted(), was = n?.[2] ?? "";
    if (n?.[3]) return;
    view.noted();
    const field = el("c-field", { label: `Note on ${view.letters(at.c)}${at.r + 1}`, value: was, lines: 5, maxlength: 32_767 });
    let shown = null;
    const give = () => { shown.close(); if (field.value.trimEnd() !== was.trimEnd()) remark(field.value); else over.focus({ preventScroll: true }); };
    field.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.isComposing) { e.preventDefault(); give(); } });
    shown = popover(notes, { label: "Note", className: "pv-notes", body: [field, el("c-button", { label: "Apply", variant: "primary", size: "small", onclick: give })] });
  }
  function remark(text) {
    if (!at || moving()) return;
    end(true);
    changes({ do: "note", row: at.r, column: at.c, text }, null, [at.r, at.c, at.r2, at.c2]);
    over.focus({ preventScroll: true });
  }
  // rows or columns put in beside those chosen, or those taken out. A row chosen whole offers no columns
  function LINES() {
    const [t, l, b, r] = joined(), s = view.sheet(), rows = b - t + 1, columns = r - l + 1, all = [l === 0 && r >= s.lefts.length - 2, t === 0 && b >= s.shown - 1];
    const n = (n, one) => (n === 1 ? one : `${n.toLocaleString("en")} ${one}s`), go = (label, columns, at, count, gone = false) => ({ label, danger: gone, onpick: () => shift({ columns, at, count, gone }) });
    return [...(all[1] && !all[0] ? [] : [go(`Insert ${n(rows, "row")} above`, false, t, rows), go(`Insert ${n(rows, "row")} below`, false, b + 1, rows), go(`Delete ${n(rows, "row")}`, false, t, rows, true)]),
      ...(all[0] === all[1] ? ["-"] : []),
      ...(all[0] && !all[1] ? [] : [go(`Insert ${n(columns, "column")} left`, true, l, columns), go(`Insert ${n(columns, "column")} right`, true, r + 1, columns), go(`Delete ${n(columns, "column")}`, true, l, columns, true)])];
  }
  function shift(what) {
    if (!at) return;
    end(true);
    // those put in are chosen, or what is there now
    const { columns, count, gone } = what, s = view.sheet(), a = [top(), left(), bottom(), right()], to = what.at + (gone ? 0 : count - 1);
    if (columns) { [a[1], a[3]] = [what.at, to]; } else { [a[0], a[2]] = [what.at, to]; }
    if (a[3] >= s.lefts.length - 2 && !columns) a[3] = Infinity;
    if (a[2] >= s.shown - 1 && columns) a[2] = Infinity;
    changes({ do: "lines", ...what }, null, a);
    over.focus({ preventScroll: true });
  }
  // cells made one count as one
  function joined() {
    const a = area();
    // (one that is taken in may reach to the next)
    for (let was = ""; was !== a.join();) {
      was = a.join();
      for (const [t, l, b, r] of view.sheet().merged.filter((m) => m[0] <= a[2] && m[2] >= a[0] && m[1] <= a[3] && m[3] >= a[1])) { a[0] = Math.min(a[0], t); a[1] = Math.min(a[1], l); a[2] = Math.max(a[2], b); a[3] = Math.max(a[3], r); }
    }
    return a;
  }
  function downs() {
    for (const [k, b] of Object.entries(marks)) { b.disabled = !at; b.pressed = Boolean(at && has.look[k]); }
    for (const b of [letters_, ink, ground, borders, sides, merges, numbers, sorts, filters, notes, lines, sizes]) b.disabled = !at;
    draws.disabled = !at && !view.charts().length;
    sides.icon = `align-${["center", "right"].includes(has.look.across) ? has.look.across : "left"}`;
  }
  function dress(what) {
    if (!at) return;
    end(true);
    changes({ do: "dress", area: joined(), look: what, now: moment() });
    over.focus({ preventScroll: true });
  }
  const name = el("span", { className: "name" });
  // a cell holds several lines and grows with them, which no field of the kit does
  const line = el("textarea", { rows: 1, ariaLabel: "Contents of the cell", readOnly: true, spellcheck: false }); // the kit has none that grows with its lines
  const cell = el("textarea", { rows: 1, ariaLabel: "Cell", hidden: true, spellcheck: false }); // stands in the sheet itself, as the cell looks
  const said = el("div", { className: "pv-line-said" });
  const bar = el("div", { className: "pv-line" }, name, line);

  const tell = (failure) => said.replaceChildren(...(failure ? [el("c-notice", { failure: String(failure.message ?? failure) })] : []));
  const note = (text) => said.replaceChildren(el("c-notice", { text }));
  const results = (n) => (n === 1 ? "1 result is" : `${n.toLocaleString("en")} results are`);
  function buttons() {
    undoes.disabled = !state.undo || !!now;
    redoes.disabled = !state.redo || !!now;
    saves.disabled = !(state.unsaved || (now && typed() !== now.was)) || busy > 0;
    if (now && !halfway && typed() !== (written ?? now.was)) halfway = setTimeout(keeps, 400);
  }

  // one after the other, as they were asked
  let last = Promise.resolve();
  const turn = (f) => { busy++; buttons(); last = last.then(f).catch((e) => { if (!ended) tell(e); }).finally(() => { busy--; if (!ended) buttons(); }); return last; };
  const summing = () => new Promise((got) => { summed = got; ask({ sum: true }); });
  async function opened() {
    session ??= (async () => { const out = await of.edit({ do: "open", sum: await summing() }); back = out.back; return out.session; })();
    const id = await session;
    if (ended) throw new Error("closed");
    return id;
  }
  async function asks(what) { const session = await opened(); return of.edit({ ...what, session }); }

  // a cell half typed goes to the app too, which keeps it on this device
  function keeps() {
    clearTimeout(halfway);
    halfway = 0;
    if (!now) return;
    const text = typed(), { r, c } = at, sheet = view.name(), mine = now;
    last = last.then(async () => {
      if (ended || now !== mine) return;
      const out = await asks({ do: "typing", sheet, row: r, column: c, text });
      if (now === mine) written = text;
      lets(out);
    }).catch((e) => { if (!ended) lets({ unkept: String(e.message ?? e) }); });
  }
  // it is in the cell by now, or let go
  function kept_no_more() {
    clearTimeout(halfway);
    halfway = 0;
    if (written === null) return;
    written = null;
    last = last.then(() => (ended ? null : asks({ do: "typing", sheet: view.name(), row: 0, column: 0, text: null }))).catch((e) => console.warn("sheets:", String(e)));
  }
  function lets(out) {
    const was = unkept;
    unkept = out.unkept ?? null;
    if (Boolean(unkept) !== Boolean(was)) note_stale();
  }
  // what was not saved when the file was open last is here again
  function restore() {
    shifts++;
    turn(async () => {
      try {
        if (!(await of.edit({ do: "kept" }))) return;
        await opened();
        if (!back) return;
        if (back.waits) { tells = "What you did here last time is kept, but the version of the file it was done on can't be reached now. Open the file again when you are online to have it back."; note_stale(); return; }
        const { typing, ...out } = back;
        if (out.file) { const laid_out = new Promise((got) => { drawn_now = got; }); heard(out, false); await laid_out; } else { state = out; unkept = out.unkept ?? null; }
        if (out.unsaved || typing || out.short) {
          tells = out.short && !out.unsaved && !typing ? "What you did here last time could not be brought back." : out.short ? "Not all of what you did here last time could be brought back. What could is not saved yet." : out.moved ? "This file has changed since. What you did here last time is put into it as it is now, and not saved yet. Look it over first."
            : out.beside ? "What you did here last time is back, and not saved yet. This file was changed elsewhere since: Save keeps both versions." : "What you did here last time is back, and not saved yet.";
          note_stale();
        }
        if (!typing || ended || !view.names().includes(typing.sheet)) return;
        if (view.name() !== typing.sheet) { const there = new Promise((got) => { drawn_now = got; }); view.go(typing.sheet); await there; }
        const { sheet, row: r, column: c, text } = typing, got = await asks({ do: "look", sheet, row: r, column: c, order: ORDER, now: moment() });
        if (ended || got.fixed || view.name() !== sheet) return;
        choose(r, c);
        asked++;
        known = { key: `${sheet} ${r} ${c}`, text: got.text, fixed: null };
        line.readOnly = false;
        written = text;
        shifts--;
        try { begin(text, false); } finally { shifts++; }
      } finally { shifts--; }
    });
  }
  let tells = "";
  function heard(out, go, area) {
    if (ended) return;
    state = out;
    unkept = out.unkept ?? null;
    // rows and columns came or went: the cells it was kept to may be others by now
    if (!finder.hidden) { if (out.file && within) unseek(false); else { clearTimeout(soon); soon = setTimeout(search, 250); } }
    if (out.file) {
      sent++;
      taken = words = null;
      known = { text: "", fixed: null, key: "" };
      const on = go && out.at ? out.at[0] : view.name();
      ask({ no: view.sheet().no, put: { file: out.file, on, sheets: out.sheets, styles: out.styles } });
      then = null;
      if (area !== false && out.at?.[0] === on) { const [, r, c] = out.at; then = area ?? [r, c, r, c]; }
      note_stale();
      return;
    }
    if (Object.keys(out.sheets).length) ask({ no: view.sheet().no, put: { sheets: out.sheets, styles: out.styles } });
    words = null;
    known.key = "";
    if (go && out.at) { const [sheet, r, c] = out.at; if (view.go(sheet)) choose(r, c); else then = [r, c, r, c]; }
    look();
    note_stale();
  }
  function note_stale() {
    const kept = state.kept ?? 0, none = state.stale - kept;
    const says = [unkept ? `If the app closes now, what is not saved is lost: ${unkept.replace(/[.\s]*$/, ".")}` : "", tells,
      none ? `${results(none)} not worked out here, shown as “?”.` : "", kept ? `${results(kept)} not worked out here, shown in gray as last saved.` : "",
      state.stale ? `Excel works ${state.stale === 1 ? "it" : "them"} out when it opens the file.` : ""].filter(Boolean);
    if (says.length) note(says.join(" "));
    else said.replaceChildren();
  }

  // what is chosen
  const top = () => Math.min(at.r, at.r2), left = () => Math.min(at.c, at.c2), bottom = () => Math.max(at.r, at.r2), right = () => Math.max(at.c, at.c2);
  const merged = (r, c) => view.sheet().merged.find((m) => r >= m[0] && r <= m[2] && c >= m[1] && c <= m[3]);
  function choose(r, c, on = false, shows = true) {
    if (picked) { ungrab(true); picked = null; }
    const s = view.sheet(), k = (n, most) => Math.max(0, Math.min(most - 1, n));
    r = k(r, s.shown); c = k(c, s.lefts.length - 1);
    if (on && at) Object.assign(at, { r2: r, c2: c });
    else { const m = merged(r, c); if (m) [r, c] = m; at = { r, c, r2: r, c2: c }; }
    if (shows) view.reveal(r, c);
    view.redraw();
    if (on || now || !shows) view.noted(); else view.noted(at.r, at.c);
    look();
  }
  function look() {
    downs();
    if (!at) { if (!picked) name.textContent = ""; return; }
    const { r, c } = at, one = `${view.letters(c)}${r + 1}`, sheet = view.name(), key = `${sheet} ${r} ${c}`;
    name.textContent = top() === bottom() && left() === right() ? one : `${view.letters(left())}${top() + 1}:${view.letters(right())}${bottom() + 1}`;
    const cells = (bottom() - top() + 1) * (right() - left() + 1), wants = [top(), left(), bottom(), right()];
    if (cells <= COPIED && words?.of !== wants.join()) { words = { of: wants.join(), text: null }; ask({ no: view.sheet().no, words: wants }); } else if (cells > COPIED) words = null;
    if (key === known.key) return;
    known = { key, text: "", fixed: null, wait: true };
    if (!now) { line.value = ""; line.readOnly = true; }
    const mine = ++asked;
    turn(async () => {
      if (mine !== asked) return;
      const got = await asks({ do: "look", sheet, row: r, column: c, order: ORDER, now: moment() });
      if (mine !== asked || ended) return;
      known = { key, text: got.text, fixed: got.fixed };
      if (got.style !== undefined) { has = { ...has, style: got.style }; ask({ look: got.style }); }
      if (now) return;
      line.value = got.text;
      line.readOnly = Boolean(got.fixed);
      line.title = got.fixed ?? "";
      grows();
    });
  }
  const grows = () => { line.style.height = ""; if (line.scrollHeight > line.offsetHeight) line.style.height = `${line.scrollHeight + 2}px`; };

  // typing. `moves`: the arrows go on to the next cell, as after a letter typed on a chosen one
  const typed = () => (now.bar ? line.value : cell.value);
  function begin(text, moves) {
    if (moving()) return;
    if (now || !at || known.fixed) { if (known.fixed) tell(known.fixed); return; }
    now = { was: known.text, bar: false, moves };
    view.noted();
    Object.assign(at, { r2: at.r, c2: at.c });
    cell.value = line.value = text;
    cell.hidden = false;
    view.redraw();
    place();
    cell.focus({ preventScroll: true });
    cell.setSelectionRange(text.length, text.length);
    buttons();
  }
  // cells pressed while a formula is typed go into it: `now.point` those last put in, taken for others until something is typed
  const field = () => (now.bar ? line : cell);
  function pointing() {
    if (!now) return null;
    const t = field(), p = now.point, i = t.selectionStart;
    if (p && i === p.to && t.selectionEnd === i && t.value.slice(p.from, p.to) === p.text) return p;
    return takes(t.value, i) ? { from: i, to: t.selectionEnd } : null;
  }
  // `whole`: "row" or "column", all of those from r, c to r2, c2
  function point(r, c, r2 = r, c2 = c, whole = null) {
    const p = pointing(), t = field();
    if (!p) return;
    const [a, b] = [Math.min(r, r2), Math.max(r, r2)], [m, n] = [Math.min(c, c2), Math.max(c, c2)], one = (r, c) => `${view.letters(c)}${r + 1}`;
    const text = whole === "row" ? `${a + 1}:${b + 1}` : whole === "column" ? `${view.letters(m)}:${view.letters(n)}` : a === b && m === n ? one(a, m) : `${one(a, m)}:${one(b, n)}`;
    t.setRangeText(text, p.from, p.to, "end");
    now.point = { from: p.from, to: p.from + text.length, text, r, c, r2, c2, whole };
    t.dispatchEvent(new Event("input"));
    view.reveal(whole === "column" ? view.first()[0] : r2, whole === "row" ? view.first()[1] : c2);
    view.redraw();
  }
  function point_at(e, on) {
    const hit = view.hit(e), head = hit ? null : view.head(e), p = now.point;
    if (hit) { const [r, c] = merged(...hit) ?? hit; if (on && p && !p.whole) point(p.r, p.c, ...hit); else point(r, c); }
    else if (head) { const whole = head[1] ? "column" : "row", n = head[0], from = on && p?.whole === whole ? (head[1] ? p.c : p.r) : n; if (head[1]) point(0, from, 0, n, whole); else point(from, 0, n, 0, whole); }
  }
  const change = () => { if (!at || now) return; if (known.wait) last.then(() => { if (at && !now && !ended) begin(known.text, false); }); else begin(known.text, false); };
  function place() {
    if (!now || now.bar || !at) return;
    const m = merged(at.r, at.c), { x, y, w, h } = view.rect(at.r, at.c, m?.[2] ?? at.r, m?.[3] ?? at.c), font = view.font(at.r, at.c), s = cell.style;
    s.font = font.css;
    const lines = cell.value.split("\n"), wide = Math.max(...lines.map((l) => font.wide(l))) + 12;
    s.left = `${x - 1}px`; s.top = `${y - 1}px`;
    s.width = `${Math.max(w + 1, Math.min(wide, over.clientWidth - x))}px`;
    s.height = "0"; // to know how high its lines are
    s.height = `${Math.max(h + 1, cell.scrollHeight + 4)}px`;
  }
  function end(keep) {
    if (!now) return;
    const text = typed(), { was } = now, back = now.bar ? line : cell;
    now = null;
    cell.hidden = true;
    view.redraw();
    if (document.activeElement === back || document.activeElement === document.body) over.focus({ preventScroll: true });
    if (keep && text !== was) set([[at.r, at.c, closed(text)]]); else line.value = known.text;
    kept_no_more();
    grows();
    buttons();
  }
  function set(cells) {
    if (cells.length) changes({ do: "set", cells, order: ORDER }, cells.length === 1 && cells[0][2].startsWith("=") ? cells[0] : null);
  }
  // `sum`: a formula typed, [row, column, text]: one that is refused goes back into its cell, to be put right
  function changes(what, sum = null, goes = null) {
    const sheet = view.name(), tabbed = ["add", "rename", "move", "delete"].includes(what.do), charting = what.do.startsWith("chart"), shifting = tabbed || charting || ["lines", "sort", "filter", "size", "merge", "freeze", "note"].includes(what.do), so_far = refused;
    if (moving()) return;
    if (shifting) shifts++;
    tells = "";
    tell(null);
    // of a large file it takes seconds, in which nothing can be typed
    const long = shifting ? setTimeout(() => { if (!ended) note(charting ? "The chart is being changed." : what.do === "note" ? "The note is being changed." : what.do === "merge" ? "The cells are being merged." : what.do === "freeze" ? "The sheet is being changed." : tabbed ? "The sheets are being changed." : what.do === "sort" ? "The rows are being sorted." : what.do === "filter" ? "The rows are being filtered." : what.do === "size" ? "The rows and columns are being changed." : "The rows and columns are being moved."); }, 700) : 0;
    turn(async () => {
      // what was typed just before was refused and is to be put right first: nothing moves under it
      if (shifting && refused !== so_far) { clearTimeout(long); shifts--; return; }
      // which rows are hidden the worker knows, by how the cells read
      try {
        if (what.fits) {
          const { fits, ...rest } = what, { fits: all } = await lists({ fits });
          // one with nothing in it stays as it is
          if (!all.length) { look(); return; }
          what = { ...rest, sizes: all.map(([c, texts]) => [c, c, Math.max(...texts.map(([t, l]) => view.needs(t, l)))]).sort((a, b) => a[0] - b[0]), hidden: null };
        }
        if (what.filter) what = { do: "filter", ...(await lists({ filter: what.filter })).ask }; const out = await asks({ do: what.do, sheet, ...what, now: moment() });
        // what was filled is chosen, unless something else is by now
        if (out.area && !now && at && view.name() === sheet && joined().join() === what.area.join()) { const [t, l, b, r] = out.area; at = { r: t, c: l, r2: b, c2: r }; known.key = ""; view.redraw(); }
        if (out.lost) tells = out.lost === 1 ? "What was in 1 other cell is gone. Undo brings it back." : `What was in ${out.lost.toLocaleString("en")} other cells is gone. Undo brings it back.`;
        if (out.chart) fresh = out.chart; else if (what.do === "chartDelete" && picked?.id === what.chart) { picked = null; name.textContent = ""; }
        heard(out, tabbed, goes);
      } catch (e) {
        refused++;
        if (picked?.box) { picked.box = null; view.redraw(); }
        known.key = "";
        if (sum && !now && !ended && at && view.name() === sheet) { choose(sum[0], sum[1]); last.then(() => { if (!now && !ended && at && at.r === sum[0] && at.c === sum[1]) begin(sum[2], false); }); } else look();
        throw e;
      } finally { clearTimeout(long); if (shifting) shifts--; }
    });
  }
  const area = () => [top(), left(), bottom(), right()];
  // the first row chosen into the others, or the row above into the one; or columns so
  function fill(across) {
    const [t, l, b, r] = area(), one = across ? l === r : t === b, from = across ? [t, one ? l - 1 : l, b, r] : [one ? t - 1 : t, l, b, r];
    if (from[0] >= 0 && from[1] >= 0) changes({ do: "fill", area: from, across });
  }
  // words found on this sheet: in what cells hold, as typed, and in what they show. `within`: only among the
  // cells that were chosen; hidden ones are neither found nor changed
  let hits = null, sought = 0, within = null, soon = 0;
  const wanted = el("c-field", { label: "Find", placeholder: "Find", bare: true, maxlength: 255 }), instead = el("c-field", { label: "Replace with", placeholder: "Replace with", bare: true });
  const cased = el("c-check", { label: "Match case", onchange: () => search() }), entire = el("c-check", { label: "Whole cell", onchange: () => search() });
  const tally = el("span", { role: "status" });
  const ups = el("c-iconbutton", { label: "Previous match", icon: "down", size: "small", className: "up", onclick: () => hop(-1) }), nexts = el("c-iconbutton", { label: "Next match", icon: "down", size: "small", onclick: () => hop(1) });
  const once = el("c-button", { label: "Replace", variant: "secondary", size: "small", onclick: () => replace(false) }), every = el("c-button", { label: "Replace all", variant: "secondary", size: "small", onclick: () => replace(true) });
  const finder = el("div", { className: "pv-find", hidden: true, role: "search", ariaLabel: "Find and replace",
    oninput: (e) => { if (wanted.contains(e.target)) { clearTimeout(soon); soon = setTimeout(search, 250); } },
    onkeydown: (e) => {
      if (e.isComposing) return;
      const does = e.key === "Escape" ? () => unseek() : e.key === "Enter" && wanted.contains(e.target) ? () => hop(e.shiftKey ? -1 : 1) : e.key === "Enter" && instead.contains(e.target) ? () => replace(false) : (e.ctrlKey || e.metaKey) && /^[fh]$/i.test(e.key) ? seek : null;
      if (does) { e.preventDefault(); does(); }
      e.stopPropagation();
    } },
    el("div", { className: "part" }, wanted, ups, nexts, tally), el("div", { className: "part" }, instead, once, every), el("div", { className: "part" }, cased, entire), el("c-iconbutton", { label: "Close", icon: "x", size: "small", onclick: () => unseek() }));
  const here = () => hits?.all.findIndex(([r, c]) => at && r === at.r && c === at.c) ?? -1;
  function counts() {
    const n = hits?.all.length ?? 0, i = here(), where = within ? ` in ${view.letters(within[1])}${within[0] + 1}:${view.letters(within[3])}${within[2] + 1}` : "";
    tally.textContent = !hits ? "" : !n ? `Nothing found${where}` : `${i < 0 ? "" : `${(i + 1).toLocaleString("en")} of `}${n.toLocaleString("en")}${hits.more ? " or more" : ""}${i < 0 ? " found" : ""}${where}`;
    ups.disabled = nexts.disabled = once.disabled = !n;
    every.disabled = !hits?.held.size;
  }
  function seek() {
    if (!view.sheet()) return;
    end(true);
    if (finder.hidden) { within = at && (top() !== bottom() || left() !== right()) && joined().join() !== [...(merged(at.r, at.c) ?? [])].join() ? joined() : null; finder.hidden = false; finds.pressed = true; search(); }
    wanted.focus();
    wanted.input?.select();
  }
  function unseek(focus = true) { finder.hidden = true; finds.pressed = false; hits = within = null; sought++; clearTimeout(soon); soon = 0; if (focus) over.focus({ preventScroll: true }); }
  function search() {
    clearTimeout(soon);
    soon = 0;
    const mine = ++sought, what = wanted.value;
    if (finder.hidden) return last;
    if (!what) { hits = null; counts(); return last; }
    return turn(async () => {
      if (mine !== sought || ended || moving()) return;
      const how = { what, case: cased.checked, whole: entire.checked }, sheet = view.name();
      const [held, shown] = await Promise.all([asks({ do: "find", sheet, ...how, order: ORDER, now: moment() }), new Promise((got) => { finding = got; ask({ no: view.sheet().no, find: how }); })]);
      if (mine !== sought || ended || view.name() !== sheet) return;
      const s = view.sheet(), seen = ([r, c]) => r < s.shown && c < s.lefts.length - 1 && s.tops[r + 1] > s.tops[r] && s.lefts[c + 1] > s.lefts[c] && (!within || (r >= within[0] && r <= within[2] && c >= within[1] && c <= within[3]));
      const all = new Map(), of = held.cells.filter(seen);
      for (const x of [...of, ...shown.filter(seen)]) all.set(x.join(), x);
      hits = { all: [...all.values()].sort((a, b) => a[0] - b[0] || a[1] - b[1]), held: new Map(of.map((x) => [x.join(), x])), more: held.more, how };
      counts();
    });
  }
  let finding = null;
  function hop(way) {
    if (soon || !hits) { search().then(() => { if (hits) goes_on(way); }); } else goes_on(way);
  }
  function goes_on(way) {
    const { all } = hits, i = here();
    if (!all.length) return;
    // from the cell chosen on, and round again
    const next = i >= 0 ? (i + way + all.length) % all.length : ((k) => (way > 0 ? (k < 0 ? 0 : k) : ((k < 0 ? all.length : k) - 1 + all.length) % all.length))(all.findIndex(([r, c]) => at && (r > at.r || (r === at.r && c > at.c))));
    choose(...all[next]);
    counts();
  }
  function replace(all) {
    if (!hits || moving()) return;
    const i = here(), one = hits.all[i];
    if (!all && !one) { hop(1); return; }
    if (!all && !hits.held.has(one.join())) { note("This cell shows these words, but what is typed in it is something else. Change it in the line above the sheet."); return; }
    const cells = all ? [...hits.held.values()] : [one], { how } = hits, sheet = view.name(), n = (k) => `${k.toLocaleString("en")} ${k === 1 ? "cell" : "cells"}`;
    tell(null);
    turn(async () => {
      let out;
      try { out = await asks({ do: "replace", sheet, cells, ...how, with: instead.value, order: ORDER, now: moment() }); } catch (e) { throw new Error(`Nothing was replaced. ${e.message ?? e}`); }
      if (ended) return;
      const [done, left] = out.replaced;
      heard(out, false);
      if (all || left) note(`${done || !left ? `Replaced in ${n(done)}. ` : ""}${left ? `${n(left)} can't be changed: protected, or part of a table's headings, a pivot table or a formula over several cells.` : ""}`.trim());
      search().then(() => { if (!all && hits && !left) { const k = hits.all.findIndex(([r, c]) => r > one[0] || (r === one[0] && c > one[1])); if (hits.all.length) { choose(...hits.all[k < 0 ? 0 : k]); counts(); } } });
    });
  }

  // the corner of what is chosen, pulled over the cells beside it, one way: `to` is what would be filled
  let drawn = null, rolls = 0;
  const grips = (e) => { const [, , r, c] = at ? joined() : [], k = at && !moving() && e.pointerType !== "touch" ? view.corner(r, c) : null, b = over.getBoundingClientRect(); return Boolean(k) && Math.abs(e.clientX - b.left - k[0]) <= REACH && Math.abs(e.clientY - b.top - k[1]) <= REACH; };
  function draw_to(e) {
    const b = over.getBoundingClientRect(), s = view.sheet(), [t, l, z, r] = drawn.from, x = e.clientX - b.left, y = e.clientY - b.top, box = view.rect(t, l, z, r);
    const inside = { clientX: Math.max(b.left + 60, Math.min(b.left + over.clientWidth - 3, e.clientX)), clientY: Math.max(b.top + 30, Math.min(b.top + over.clientHeight - 3, e.clientY)) }, hit = view.hit(inside);
    if (!hit) return;
    // the way it is pulled further
    const down = Math.max(y - box.y - box.h, box.y - y, 0), across = Math.max(x - box.x - box.w, box.x - x, 0);
    drawn.to = !down && !across ? [t, l, z, r] : down >= across ? [Math.min(t, hit[0]), l, Math.max(z, Math.min(s.shown - 1, hit[0])), r] : [t, Math.min(l, hit[1]), z, Math.max(r, hit[1])];
    drawn.e = { clientX: e.clientX, clientY: e.clientY };
    // past the window's edge the sheet goes along
    const [dy, dx] = [y > over.clientHeight ? 1 : y < 22 ? -1 : 0, x > over.clientWidth ? 1 : x < 0 ? -1 : 0];
    if ((dy || dx) && !rolls) rolls = setInterval(() => { if (!drawn) return; const p = drawn.e, q = over.getBoundingClientRect(); over.scrollTop += (p.clientY > q.top + over.clientHeight) * 40 - (p.clientY < q.top + 22) * 40; over.scrollLeft += (p.clientX > q.left + over.clientWidth) * 60 - (p.clientX < q.left) * 60; draw_to(p); }, 50);
    else if (!dy && !dx) { clearInterval(rolls); rolls = 0; }
    view.redraw();
  }
  function drawn_to(e) {
    const { from, to } = drawn;
    drawn = null;
    clearInterval(rolls);
    rolls = 0;
    view.redraw();
    if (e && to.join() !== from.join()) changes({ do: "series", area: from, to, other: e.ctrlKey || e.metaKey });
  }
  function step(way) { end(true); ungrab(true); tells = ""; tell(null); shifts++; turn(async () => { try { heard(await asks({ do: way }), true); } finally { shifts--; } }); }
  function save() {
    end(true);
    ungrab(true);
    turn(async () => {
      if (!state.unsaved) return;
      let out;
      try { out = await asks({ do: "save" }); } catch (e) { throw new Error(`Not saved. ${e.message ?? e}`); }
      state = { ...state, unsaved: false };
      unkept = null;
      tells = "";
      if (ended) return;
      if (out.beside) note("Another device changed this file too. Both versions are kept in Files."); else note_stale();
    });
  }

  // each cell chosen that can be typed in: of those made one, the first; none that a filter hides
  function chosen(f) {
    const out = [], s = view.sheet(), rows = Math.min(bottom(), s.rows - 1), columns = Math.min(right(), s.columns - 1);
    for (let r = top(); r <= rows; r++) if (!(s.filtered?.length && s.tops[r + 1] === s.tops[r])) for (let c = left(); c <= columns; c++) { const m = merged(r, c); if ((!m || (m[0] === r && m[1] === c)) && out.push(f(r, c)) > FILLED) return null; }
    return out;
  }
  function clear() { const all = chosen((r, c) => [r, c, ""]); if (all) set(all); else tell("That is more cells than can be changed at once."); }
  const plain = (text) => text.replace(/\r\n?/g, "\n").replace(/\n$/, "");
  function paste(text) {
    // copied here, and nothing since: the cells themselves, with their formulas and looks
    if (taken && plain(text) === plain(taken.text)) {
      const times = (all, one) => (all % one || taken.cut ? 1 : all / one), [t, l, b, r] = area(), s = view.sheet();
      changes({ do: "paste", area: [t, l, b, r] });
      at = { r: t, c: l, r2: Math.min(s.shown - 1, t + taken.rows * times(b - t + 1, taken.rows) - 1), c2: Math.min(s.lefts.length - 2, l + taken.columns * times(r - l + 1, taken.columns) - 1) };
      view.redraw();
      return;
    }
    let rows = cellsOf(text);
    const s = view.sheet(), out = [];
    // one is put into every cell chosen
    if (rows.length === 1 && rows[0].length === 1) rows = Array.from({ length: Math.min(bottom() - top() + 1, FILLED) }, () => Array(right() - left() + 1).fill(rows[0][0]));
    const wide = Math.max(...rows.map((l) => l.length));
    if (rows.length * wide > FILLED) { tell("That is more cells than can be changed at once."); return; }
    rows.forEach((l, i) => l.forEach((t, j) => { const r = top() + i, c = left() + j, m = merged(r, c); if (!m || (m[0] === r && m[1] === c)) out.push([r, c, t]); }));
    at = { r: top(), c: left(), r2: Math.min(s.shown - 1, top() + rows.length - 1), c2: Math.min(s.lefts.length - 2, left() + wide - 1) };
    set(out);
    view.redraw();
  }

  // the arrows go over cells made one, and over rows and columns that are hidden
  function move(dr, dc, on) {
    const s = view.sheet();
    let r = on ? at.r2 : at.r, c = on ? at.c2 : at.c;
    const m = merged(r, c);
    if (m && !on) { if (dr > 0) r = m[2]; if (dc > 0) c = m[3]; }
    const hidden = () => s.tops[r + 1] === s.tops[r] || s.lefts[c + 1] === s.lefts[c];
    do { r += dr; c += dc; } while (r > 0 && c > 0 && r < s.shown - 1 && c < s.lefts.length - 2 && hidden());
    choose(r, c, on);
  }
  const ARROWS = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };
  function keys(e) {
    const { key } = e, mod = e.ctrlKey || e.metaKey, s = view.sheet();
    if (e.isComposing || !s) return;
    const done = () => { e.preventDefault(); e.stopPropagation(); };
    if (mod && !e.altKey && /^[zys]$/i.test(key)) { done(); if (key.toLowerCase() === "s") save(); else step(key.toLowerCase() === "y" || e.shiftKey ? "redo" : "undo"); return; }
    if (mod && !e.altKey && !e.shiftKey && /^[fh]$/i.test(key)) { done(); seek(); return; }
    if (now) {
      if (key === "Escape") { done(); end(false); }
      else if (key === "Enter" && e.altKey) { done(); const t = now.bar ? line : cell; t.setRangeText("\n", t.selectionStart, t.selectionEnd, "end"); t.dispatchEvent(new Event("input", { bubbles: true })); }
      else if (key === "Enter") { done(); end(true); move(e.shiftKey ? -1 : 1, 0); }
      else if (key === "Tab") { done(); end(true); move(0, e.shiftKey ? -1 : 1); }
      else if (key === "F4" && !mod) { const t = field(), f = fixes(t.value, t.selectionStart); done(); if (f) { t.setRangeText(f[2], f[0], f[1], "end"); if (now.point) now.point = { ...now.point, to: f[0] + f[2].length, text: f[2] }; t.dispatchEvent(new Event("input")); } }
      // from the cell typed in, or the one last put in, to the next
      else if (ARROWS[key] && now.moves && !mod && pointing()) { done(); const p = now.point && pointing() === now.point ? now.point : null, k = (n, most) => Math.max(0, Math.min(most - 1, n)), r = k((p ? p.r2 : at.r) + ARROWS[key][0], s.shown), c = k((p ? p.c2 : at.c) + ARROWS[key][1], s.lefts.length - 1); if (p && e.shiftKey) point(p.r, p.c, r, c); else point(r, c); }
      else if (ARROWS[key] && now.moves && !mod && !e.shiftKey) { done(); end(true); move(...ARROWS[key]); }
      else e.stopPropagation();
      return;
    }
    if (drawn) { if (key === "Escape") { done(); drawn_to(null); } return; }
    if (e.target !== over) return;
    if (at && mod && !e.altKey && !e.shiftKey && /^[biu]$/i.test(key)) { done(); const k = { b: "bold", i: "italic", u: "under" }[key.toLowerCase()]; dress({ [k]: !has.look[k] }); return; }
    if (picked) {
      if (key === "Delete" || key === "Backspace") { done(); CHART().at(-1).onpick(); } else if (key === "Escape") { done(); if (held || nudged) ungrab(false); else { picked = null; name.textContent = ""; downs(); view.redraw(); } } else if (ARROWS[key] && !mod) { done(); nudge(ARROWS[key], e.shiftKey); }
      return;
    }
    if (!at) { if (ARROWS[key] && !mod) { done(); choose(...view.first()); } return; }
    const pages = Math.max(1, Math.floor((over.clientHeight / 20) * PAGE));
    if (ARROWS[key] && !mod) { done(); move(...ARROWS[key], e.shiftKey); }
    else if (key === "Enter") { done(); move(e.shiftKey ? -1 : 1, 0); }
    else if (key === "Tab") { if (e.shiftKey ? at.c > 0 : at.c < s.lefts.length - 2) { done(); move(0, e.shiftKey ? -1 : 1); } }
    else if (key === "PageDown" || key === "PageUp") { done(); choose((e.shiftKey ? at.r2 : at.r) + (key === "PageDown" ? pages : -pages), e.shiftKey ? at.c2 : at.c, e.shiftKey); }
    else if (key === "Home") { done(); choose(mod ? 0 : e.shiftKey ? at.r2 : at.r, 0, e.shiftKey); }
    else if (key === "End") { done(); choose(mod ? s.rows - 1 : e.shiftKey ? at.r2 : at.r, s.columns - 1, e.shiftKey); }
    else if (key === "F2") { done(); if (e.shiftKey) writes(); else change(); }
    else if (key === "Delete" || key === "Backspace") { done(); clear(); }
    else if (mod && !e.shiftKey && !e.altKey && /^[dr]$/i.test(key)) { done(); fill(key.toLowerCase() === "r"); }
    else if (mod && key.toLowerCase() === "a") { done(); choose(0, 0); choose(s.rows - 1, s.columns - 1, true); }
    // the letter itself goes into the cell
    else if (key.length === 1 && !mod && !e.altKey) { e.stopPropagation(); begin("", true); if (!now) e.preventDefault(); }
  }

  const press = (e) => {
    if (e.button || e.target.closest?.(".room > textarea")) return;
    const hit = view.hit(e), head = hit ? null : view.head(e);
    if (!hit && !head) return;
    if (hit && !pointing() && grips(e)) { end(true); const a = joined(); drawn = { from: a, to: a, e }; over.setPointerCapture?.(e.pointerId); return; }
    const edge = head && e.pointerType !== "touch" && !pointing() ? view.edge(e) : null;
    if (edge) { end(true); if (!moving()) { const [n, column, was] = edge; pulled = { n, column, was, to: was, from: column ? e.clientX : e.clientY, moved: false }; over.setPointerCapture?.(e.pointerId); } return; }
    if (pointing()) { point_at(e, e.shiftKey); dragging = e.pointerType === "mouse" && "point"; if (dragging) over.setPointerCapture?.(e.pointerId); return; }
    end(true);
    if (head) line_of(head, e.shiftKey); else choose(...hit, e.shiftKey);
    dragging = e.pointerType === "mouse" && (head ? (head[1] ? "column" : "row") : "cell");
    if (dragging) over.setPointerCapture?.(e.pointerId);
  };
  // a row chosen whole, or a column; `on`: from the one chosen to it
  function line_of([n, column], on) {
    const s = view.sheet(), from = on && at ? (column ? at.c : at.r) : n;
    if (column) { choose(0, from, false, false); Object.assign(at, { r: 0, c: from }); choose(s.shown - 1, n, true, false); } else { choose(from, 0, false, false); Object.assign(at, { r: from, c: 0 }); choose(n, s.lefts.length - 2, true, false); }
  }
  // a finger scrolls: what it taps is chosen
  let tapped = "";
  over.addEventListener("pointerdown", (e) => { if (e.pointerType !== "touch" && !e.target.closest("a")) press(e); });
  // what is typed in keeps the keys while cells are pressed for it
  over.addEventListener("mousedown", (e) => { if ((dragging === "point" || pointing()) && (view.hit(e) || view.head(e))) e.preventDefault(); });
  over.addEventListener("pointermove", (e) => {
    if (held) { grab_to(e); return; }
    if (pulled) { pull(e); return; }
    if (drawn) { draw_to(e); return; }
    over.classList.toggle("draws", !dragging && Boolean(view.sheet()) && !pointing() && grips(e));
    const edge = !dragging && e.pointerType !== "touch" && view.sheet() && !pointing() ? view.edge(e) : null;
    over.classList.toggle("wider", Boolean(edge?.[1]));
    over.classList.toggle("higher", Boolean(edge && !edge[1]));
  });
  over.addEventListener("pointermove", (e) => { if (dragging === "point") { const p = now?.point, hit = p && !p.whole ? view.hit(e) : null; if (p?.whole ? view.head(e) : hit && (hit[0] !== p.r2 || hit[1] !== p.c2)) point_at(e, true); } else if (dragging && dragging !== "cell") { const head = view.head(e); if (head && head[1] === (dragging === "column") && head[0] !== (head[1] ? at.c2 : at.r2)) line_of(head, true); } else if (dragging) { const hit = view.hit(e); if (hit && (hit[0] !== at.r2 || hit[1] !== at.c2)) choose(...hit, true); } });
  for (const kind of ["pointerup", "pointercancel"]) over.addEventListener(kind, (e) => { dragging = false; if (held) ungrab(kind === "pointerup"); if (pulled) let_go(kind === "pointerup"); if (drawn) drawn_to(kind === "pointerup" ? e : null); });
  over.addEventListener("click", (e) => { if (e.pointerType !== "touch" || e.target.closest("a")) return; const typing = Boolean(now); press(e); if (typing && now) return; const key = `${at?.r} ${at?.c}`; if (tapped === key) change(); tapped = key; });
  over.addEventListener("dblclick", (e) => { if (!now && view.sheet() && grips(e)) { changes({ do: "series", area: joined(), to: null, other: false }); return; } const edge = now ? null : view.edge(e); if (edge) { fit(edge[1], ...with_it(edge[0], edge[1])); return; } if (!now && view.hit(e)) change(); });
  // a press on what is chosen keeps it; anywhere else chooses there first
  contextMenu(over, (e) => {
    if (e.target.closest("a") || !view.sheet() || moving()) return null;
    const on = e.target.closest(".chart");
    if (on) picks(on.dataset.chart);
    if (on || (picked && e.button !== 2 && e.pointerType !== "touch")) return picked ? CHART() : null;
    if (e.button === 2 || e.pointerType === "touch") {
      const hit = view.hit(e), head = hit ? null : view.head(e);
      if (!hit && !head) return null;
      const inside = (r, c) => at && r >= top() && r <= bottom() && c >= left() && c <= right();
      end(true);
      if (hit && !inside(...hit)) choose(...hit);
      if (head && !(head[1] ? inside(0, head[0]) && inside(view.sheet().shown - 1, head[0]) : inside(head[0], 0) && inside(head[0], view.sheet().lefts.length - 2))) line_of(head, false);
    }
    if (!at) return null;
    const s = view.sheet(), whole = (top() === 0 && bottom() >= s.shown - 1) !== (left() === 0 && right() >= s.lefts.length - 2);
    return whole ? [...LINES(), "-", ...SIZES()] : [...LINES(), ...(top() === bottom() && left() === right() ? ["-", ...NOTES()] : [])];
  });
  over.addEventListener("copy", (e) => lift(e, false));
  over.addEventListener("cut", (e) => lift(e, true));
  over.addEventListener("paste", (e) => { if (!at || now) return; e.preventDefault(); const t = e.clipboardData.getData("text/plain"); if (t) paste(t); });
  function lift(e, gone) {
    if (!at || now || moving()) return;
    e.preventDefault();
    if (!words?.text && words?.text !== "") { tell(words ? "One moment: these cells are still being read." : "That is more cells than can be copied at once."); return; }
    e.clipboardData.setData("text/plain", words.text);
    const mine = taken = { text: words.text, rows: bottom() - top() + 1, columns: right() - left() + 1, cut: gone }, what = { do: "copy", sheet: view.name(), area: area(), cut: gone };
    turn(async () => { try { await asks(what); } catch (e) { if (taken === mine) taken = null; throw e; } });
    if (gone) clear();
  }
  body.addEventListener("keydown", keys);
  line.addEventListener("focus", () => { if (now || line.readOnly || !at || moving()) return; now = { was: known.text, bar: true, moves: false }; buttons(); });
  line.addEventListener("input", () => { grows(); buttons(); if (now?.point) view.redraw(); });
  cell.addEventListener("input", () => { line.value = cell.value; place(); grows(); buttons(); if (now?.point) view.redraw(); });
  for (const t of [line, cell]) t.addEventListener("blur", () => { if (now && (now.bar ? line : cell) === t && document.hasFocus()) end(true); });
  // with the app at its end, only what it could not keep
  root.holds = (ending) => (ending ? Boolean(unkept) || Boolean(nudged) || busy > 0 || Boolean(now && typed() !== (written ?? now.was)) : state.unsaved || Boolean(now && typed() !== now.was));
  root.flush = () => { if (nudged) ungrab(true); if (now && typed() !== (written ?? now.was)) keeps(); return last; };
  root.discard = () => { gone = true; };

  return {
    looks, bar, said, finder, cell, guide, adds, place,
    /// what of the choice is drawn: [class, r, c, r2, c2]
    /// a change is on its way: to the app, or from there to what is drawn
    moving,
    picks, grabs, picked: () => picked?.id, box: (id) => (picked?.id === id ? picked.box : null),
    /// the charts are there, or there anew
    charted() {
      const id = fresh;
      fresh = null;
      if (picked && !held && !nudged) picked.box = null;
      if (picked && !view.charts().some((c) => c.id === picked.id)) { picked = null; name.textContent = ""; }
      if (id) picks(id, true);
      downs();
    },
    /// typed in, or cells or a chart on their way
    busy: () => Boolean(now || drawn || pulled || held || dragging),
    typing: (r, c) => Boolean(now && !now.bar && at?.r === r && at.c === c),
    marks() {
      if (!at) return [];
      const m = merged(at.r, at.c), one = ["cur", at.r, at.c, m?.[2] ?? at.r, m?.[3] ?? at.c];
      const p = pointing() === now?.point ? now?.point : null, s = view.sheet();
      if (p) return [one, ["point", p.whole === "column" ? 0 : Math.min(p.r, p.r2), p.whole === "row" ? 0 : Math.min(p.c, p.c2), p.whole === "column" ? s.shown - 1 : Math.max(p.r, p.r2), p.whole === "row" ? s.lefts.length - 2 : Math.max(p.c, p.c2)]];
      const [, , r, c] = joined(), grip = now || c >= s.lefts.length - 1 ? [] : [["grip", r, c, r, c]], to = drawn && drawn.to !== drawn.from ? [["point", ...drawn.to]] : [];
      return [...(top() === bottom() && left() === right() ? [] : [["sel", top(), left(), bottom(), right()]]), one, ...grip, ...to];
    },
    /// what the worker says: true where it was for this
    heard(data) {
      if (data.is === "sum") { summed?.(data.sum); return true; }
      if (data.is === "look") { if (has.style === data.style) { has.look = data.look; downs(); } return true; }
      if (data.is === "told" && data.showing) { finding?.(data.showing); finding = null; return true; }
      if (data.is === "told") { const f = filtering; filtering = null; if (data.why) f?.no(new Error(data.why)); else f?.got(data); return true; }
      if (data.is === "words") { if (words?.of === data.of) words.text = data.text; return true; }
      return false;
    },
    /// a sheet is laid out
    laid(files) {
      laid = files;
      if (!asked_back) { asked_back = true; restore(); }
      drawn_now?.();
      drawn_now = null;
      if (!finder.hidden) search();
      if (moving() || !then) return;
      const [r, c, r2, c2] = then;
      then = null;
      choose(r, c);
      if (r2 !== r || c2 !== c) choose(r2, c2, true, false);
    },
    /// another sheet: nothing is chosen on it
    left() { end(true); ungrab(true); picked = fresh = null; hits = within = null; sought++; counts(); at = then = null; known = { text: "", fixed: null, key: "" }; line.value = ""; line.readOnly = true; name.textContent = ""; words = null; asked++; has = { style: -1, look: {} }; downs(); },
    /// not saved: the page is not to be given up for one slow answer
    holds: () => root.holds?.() ?? false,
    leave() { ended = true; clearInterval(rolls); clearTimeout(soon); clearTimeout(halfway); clearTimeout(nudged); session?.then(async (id) => { await last; if (gone) await of.edit({ do: "discard", session: id }); await of.edit({ do: "close", session: id }); }).catch((e) => console.warn("sheets:", String(e))); },
  };
}
