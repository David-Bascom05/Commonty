// A plain table in a page: its cells are lines like any other, so what a line
// can do (marks, the bar, undo) a cell can. Its shape is the app's: a row or a
// column added is there once the page is read again
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";

export const cells = (b) => b.table?.rows.flatMap((r) => r.cells) ?? [];
// every line of a page that can be written in, those in a table too
export const lines = (blocks) => blocks.flatMap((b) => [b, ...cells(b)]);

export function place(blocks, cell) {
  for (const b of blocks) for (const [r, row] of (b.table?.rows ?? []).entries()) {
    const c = row.cells.indexOf(cell);
    if (c >= 0) return { b, r, c };
  }
  return null;
}

// Where a key goes from the cell at r, c: a cell, "before" or "behind" the
// table, "row" for a new one, or nothing, when the key is the text's own.
// `at`: where the cursor is in the text
export function step({ rows }, r, c, key, shift, at) {
  const flat = rows.flatMap((x) => x.cells), i = flat.indexOf(rows[r].cells[c]);
  const seek = (by) => { let j = i + by; while (flat[j] && !flat[j].id) j += by; return flat[j]; };
  const up = () => rows.slice(0, r).reverse().map((x) => x.cells[c]).find((x) => x?.id);
  const down = () => rows.slice(r + 1).map((x) => x.cells[c]).find((x) => x?.id);
  switch (key) {
    case "Tab": return shift ? seek(-1) ?? "before" : seek(1) ?? "row";
    case "Enter": return shift ? null : down() ?? "behind";
    case "ArrowUp": return at.first ? up() ?? "before" : null;
    case "ArrowDown": return at.last ? down() ?? "behind" : null;
    case "ArrowLeft": return at.start && !shift ? seek(-1) ?? "before" : null;
    case "ArrowRight": return at.end && !shift ? seek(1) ?? "behind" : null;
    default: return null;
  }
}

// The most a table holds, as the app has it (pages_table.rs)
const MOST = { cols: 100, cells: 5000 };
export const tooMuch = (words, r = 0, c = 0) => {
  const wide = c + Math.max(...words.map((x) => x.length));
  return wide > MOST.cols || wide * (r + words.length) > MOST.cells;
};

// Cells copied from a spreadsheet, or null when it is other text: rows on
// lines, cells between tabs, and one that has either in it stands in quotes.
// `html`: what came with the text. `inside`: into a table, where tabs alone
// say it; on a line of the page it must be a table and nothing beside it
export function sheet(text, html, inside) {
  const rest = html.replace(/<(style|title)\b[\s\S]*?<\/\1>/gi, "").replace(/<table\b[\s\S]*<\/table>/i, "").replace(/<!--[\s\S]*?-->|<[^>]*>|&nbsp;|\s/g, "");
  const sure = /<table\b/i.test(html) && !rest;
  if (!sure && !(inside && text.includes("\t"))) return null;
  const rows = [[]], end = text.replace(/\r\n?/g, "\n").replace(/\n$/, "");
  for (let i = 0; i <= end.length; i++) {
    let word = "", quoted = end[i] === '"' && /^"(?:[^"]|"")*"(?=[\t\n]|$)/.exec(end.slice(i))?.[0];
    if (quoted && !/[\t\n]/.test(quoted)) quoted = null; // the person's own quotes
    if (quoted) { word = quoted.slice(1, -1).replaceAll('""', '"'); i += quoted.length; } else {
      const from = i;
      while (i < end.length && end[i] !== "\t" && end[i] !== "\n") i++;
      word = end.slice(from, i);
    }
    rows.at(-1).push(word);
    if (end[i] === "\n") rows.push([]);
  }
  return rows.length > 1 || rows[0].length > 1 ? rows : null;
}

// Several cells chosen, from the one it began in to another, whichever way
export const spanOf = (a, b) => ({ top: Math.min(a.r, b.r), left: Math.min(a.c, b.c), bottom: Math.max(a.r, b.r), right: Math.max(a.c, b.c) });
// their words, row by row
export const wordsIn = (rows, s) => rows.slice(s.top, s.bottom + 1).map((x) => x.cells.slice(s.left, s.right + 1).map((c) => c.text ?? ""));
// the first row's words in those under it, or the first column's in those beside it: from
// which cell on, and the words; null: there is one row or column only
export function fillOf(rows, s, down) {
  if (down ? s.top === s.bottom : s.left === s.right) return null;
  const words = wordsIn(rows, s);
  return down ? { r: s.top + 1, c: s.left, words: words.slice(1).map(() => words[0]) } : { r: s.top, c: s.left + 1, words: words.map((w) => w.slice(1).map(() => w[0])) };
}
// as a spreadsheet takes them, read again by `sheet`
export const asSheet = (words) => words.map((r) => r.map((w) => (/[\t\n]/.test(w) ? `"${w.replaceAll('"', '""')}"` : w)).join("\t")).join("\n");

// What makes a database of a table: its head as the columns' names, a column of
// numbers alone as numbers, every row in its order. `row()`, `column(i)`: new ids
const NUMBER = /^-?(?:0|[1-9]\d{0,14})(?:\.\d+)?$/; // ("007" is a name, not 7)
export function asDatabase({ rows, cols, header }, row, column) {
  const words = rows.map((r) => cols.map((_, c) => (r.cells[c]?.text ?? "").trim())), head = header ? words.shift() : [];
  const kinds = cols.map((_, c) => { const all = words.map((r) => r[c]).filter(Boolean); return c && all.length && all.every((w) => NUMBER.test(w)) ? "number" : "text"; });
  const ids = cols.map((_, c) => (c ? column(c) : "name"));
  const name = (c) => [...(head[c] || (c ? `Column ${c + 1}` : "Name")).replace(/\s+/g, " ")].slice(0, 80).join("");
  return [
    ...ids.map((id, c) => ({ do: c ? "add_column" : "set_column", column: id, def: { name: name(c), type: kinds[c] } })),
    ...words.flatMap((r) => { const id = row(); return [{ do: "add_row", row: id }, ...r.flatMap((w, c) => (w ? [{ do: "set_cell", row: id, prop: ids[c], value: kinds[c] === "number" ? Number(w) : w }] : []))]; }),
  ];
}

// Where a row or column at `from` stands once it is dropped before `gap`; null: where it was
export const dropped = (from, gap) => (gap === from || gap === from + 1 ? null : gap > from ? gap - 1 : gap);

const FAR = 5;
// where the mouse was: an engine says it moved too when the table did, under it
let mouse = "";

// `line(cell)`: the element a cell is written in. `act(edit, cell)`: an edit of
// the table's shape, then the cursor in the cell that `cell(table)` says.
// `turn(key)`: the head's look on or off. `remove()`: the table goes. `become()`:
// it is a database from now on, where there are any. `menu(at, items, { label })`
// opens one. `sides`: a column can be its head
export function tableEl(b, { line, act, turn, remove, become, menu, sides = true }) {
  const t = b.table, rows = t.rows.length, cols = t.cols.length;
  // the cell the handles are for: under the mouse, or with the cursor
  let at = { r: 0, c: 0 };
  const less = (what, of, n, { r, c }) => (n < 2 ? remove() : act({ do: what, of }, (x) => x.rows[Math.min(r, x.rows.length - 1)]?.cells[Math.min(c, x.cols.length - 1)]));
  // a row or column to its new place; the cursor goes along
  const move = (row, from, gap, { r, c }) => {
    const to = dropped(from, gap), names = row ? t.rows.map((x) => x.id) : t.cols;
    if (to === null || gap < 0 || gap > names.length) return;
    act({ do: row ? "move_row" : "move_col", of: names[from], by: names[gap] ?? names.at(-1), before: gap < names.length }, (n) => n.rows[row ? to : r]?.cells[row ? c : to]);
  };
  const add = (row, before, { r, c }) => act(row ? { do: "add_row", of: t.rows[r].id, before } : { do: "add_col", of: t.cols[c], before },
    (n) => n.rows[row && !before ? r + 1 : r]?.cells[!row && !before ? c + 1 : c]);
  const items = (row, now) => {
    const i = row ? now.r : now.c, n = row ? rows : cols, [back, on, what] = row ? ["above", "below", "row"] : ["left", "right", "column"], key = row ? "header" : "side";
    return [
      { label: `Insert ${back}`, onpick: () => add(row, true, now) }, { label: `Insert ${on}`, onpick: () => add(row, false, now) },
      ...(i > 0 ? [{ label: `Move ${row ? "up" : "left"}`, onpick: () => move(row, i, i - 1, now) }] : []),
      ...(i < n - 1 ? [{ label: `Move ${row ? "down" : "right"}`, onpick: () => move(row, i, i + 2, now) }] : []),
      ...(row || sides ? [{ label: `Header ${what}`, many: true, checked: t[key], onpick: () => turn(key) }] : []),
      { label: `Delete ${what}`, danger: true, onpick: () => less(row ? "delete_row" : "delete_col", row ? t.rows[i].id : t.cols[i], n, now) },
      { heading: "Table" }, ...(become ? [{ label: "Turn into a database", onpick: become }] : []), { label: "Delete table", danger: true, onpick: remove },
    ];
  };
  const scroll = el("div", { className: "ptscroll" }), mark = el("div", { className: "ptdrop", hidden: true });
  const cellAt = (r, c) => scroll.querySelectorAll("tr")[r]?.children[c];
  // pressed: its menu; drawn: the row or column goes to another place
  const grip = (row) => {
    const name = row ? "Row" : "Column";
    const button = el("c-iconbutton", { icon: "grip", variant: "edge", label: name, popup: "menu" });
    const g = el("span", { className: `ptgrip ${row ? "row" : "col"}` }, button);
    let drag = null, was = false;
    const parts = () => (row ? [...scroll.querySelectorAll("tr")] : [...scroll.querySelector("tr").children]).map((x) => x.getBoundingClientRect());
    const stop = () => { drag = null; mark.hidden = true; document.removeEventListener("keydown", escape, true); };
    const escape = (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); stop(); was = true; } };
    g.onpointerdown = (e) => {
      if (e.button) return;
      e.preventDefault(); // (the cursor stays in its cell)
      was = false;
      drag = { from: row ? e.clientY : e.clientX, now: { ...at }, gap: null };
      g.setPointerCapture(e.pointerId);
      document.addEventListener("keydown", escape, true);
    };
    g.onpointermove = (e) => {
      const p = row ? e.clientY : e.clientX;
      if (!drag || drag.gap === null && Math.abs(p - drag.from) < FAR) return;
      const box = scroll.getBoundingClientRect(), all = parts();
      const k = all.findIndex((x) => p < (row ? x.top + x.height / 2 : x.left + x.width / 2));
      drag.gap = k < 0 ? all.length : k;
      const edge = drag.gap < all.length ? all[drag.gap][row ? "top" : "left"] : all.at(-1)[row ? "bottom" : "right"];
      mark.className = `ptdrop ${row ? "row" : "col"}`;
      mark.hidden = false;
      mark.style.setProperty("--at", `${edge - box[row ? "top" : "left"] - 1}px`);
      if (row) { if (p < 90) scrollBy(0, -12); else if (p > innerHeight - 60) scrollBy(0, 12); } else if (p < box.left + 30) scroll.scrollLeft -= 12; else if (p > box.right - 30) scroll.scrollLeft += 12;
    };
    g.onpointerup = () => {
      if (!drag) return;
      const { gap, now } = drag;
      stop();
      was = gap !== null;
      if (was) move(row, row ? now.r : now.c, gap, now);
    };
    g.onpointercancel = stop;
    g.onclick = () => { if (was) { was = false; return; } menu(button, items(row, { ...at }), { label: name }); };
    g.busy = () => Boolean(drag);
    return g;
  };
  const byRow = grip(true), byCol = grip(false);
  const beside = () => {
    const td = cellAt(at.r, at.c);
    if (!td) return;
    byRow.style.top = `${td.offsetTop + td.offsetHeight / 2}px`;
    const x = td.offsetLeft + td.offsetWidth / 2 - scroll.scrollLeft;
    byCol.style.left = `${x}px`;
    byCol.hidden = x < 0 || x > scroll.clientWidth;
  };
  const stand = (r, c) => { if (byRow.busy() || byCol.busy()) return; at = { r, c }; whole.classList.add("on"); beside(); };
  scroll.onscroll = beside;
  watchSizes(beside).observe(scroll);
  scroll.append(el("table", {}, el("tbody", {}, ...t.rows.map((x, r) => el("tr", { dataset: { id: x.id } }, ...x.cells.map((cell, c) => {
    const td = el((t.header && r === 0) || (t.side && c === 0) ? "th" : "td", cell.id ? { dataset: { id: cell.id } } : {});
    td.addEventListener("pointermove", (e) => {
      const was = mouse;
      mouse = `${e.clientX} ${e.clientY}`;
      if (e.pointerType === "mouse" && was && was !== mouse && (at.r !== r || at.c !== c || !whole.classList.contains("on"))) stand(r, c);
    });
    if (!cell.id) return td;
    const text = line(cell);
    text.ariaLabel = `Row ${r + 1}, column ${c + 1}`;
    td.append(text);
    // a press beside the words is one in the cell
    td.onmousedown = (e) => { if (e.target !== td) return; e.preventDefault(); text.focus(); getSelection().selectAllChildren(text); getSelection().collapseToEnd(); };
    td.addEventListener("focusin", () => stand(r, c));
    return td;
  }))))));
  // several cells, chosen by drawing over them, or with Shift: Ctrl+D fills down and Ctrl+R
  // to the right, Delete empties them, copied they are a table
  let from = null, span = null;
  const choose = (to) => {
    span = to && (to.r !== from.r || to.c !== from.c) ? spanOf(from, to) : null;
    whole.classList.toggle("many", Boolean(span));
    for (const [r, tr] of [...scroll.querySelectorAll("tr")].entries()) for (const [c, td] of [...tr.children].entries()) td.classList.toggle("in", Boolean(span) && r >= span.top && r <= span.bottom && c >= span.left && c <= span.right);
    if (span) getSelection().collapseToStart?.();
  };
  const under = (e) => { const td = e.target.closest?.("td, th"); return td && scroll.contains(td) ? { r: td.parentElement.rowIndex, c: td.cellIndex } : null; };
  scroll.addEventListener("pointerdown", (e) => {
    const to = under(e);
    if (e.button || e.pointerType === "touch" || !to) return;
    if (e.shiftKey && whole.contains(document.activeElement)) { e.preventDefault(); from ??= { ...at }; choose(to); return; }
    if (span) choose(null);
    from = to;
  });
  scroll.addEventListener("mousedown", (e) => { if (e.shiftKey && span) e.preventDefault(); });
  scroll.addEventListener("pointermove", (e) => { const to = e.buttons & 1 && from && e.pointerType !== "touch" ? under(e) : null; if (to && (span || to.r !== from.r || to.c !== from.c)) choose(to); });
  const put = (r, c, words) => { const s = span; choose(null); act({ do: "fill", of: t.rows[r].cells[c].id, words }, (n) => n.rows[s.top]?.cells[s.left]); };
  const keys = (e) => {
    if (!span || e.isComposing || ["Shift", "Control", "Meta", "Alt"].includes(e.key)) return;
    const held = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey ? e.key.toLowerCase() : "";
    if (held === "c") return; // (the copy itself comes next)
    const fill = held === "d" || held === "r" ? fillOf(t.rows, span, held === "d") : null;
    const empty = e.key === "Delete" || e.key === "Backspace";
    if (fill || empty || held === "d" || held === "r" || e.key === "Escape") { e.preventDefault(); e.stopPropagation(); }
    if (fill) put(fill.r, fill.c, fill.words);
    else if (empty) put(span.top, span.left, wordsIn(t.rows, span).map((r) => r.map(() => "")));
    else choose(null);
  };
  const copied = (e) => {
    if (!span) return;
    e.preventDefault();
    e.stopPropagation();
    const words = wordsIn(t.rows, span);
    e.clipboardData.setData("text/plain", asSheet(words));
    e.clipboardData.setData("text/html", new XMLSerializer().serializeToString(el("table", {}, ...words.map((r) => el("tr", {}, ...r.map((w) => el("td", { text: w })))))));
  };
  const more = (row) => el("c-iconbutton", { icon: "plus", className: row ? "ptplus row" : "ptplus col", label: row ? "Add a row" : "Add a column",
    onclick: () => act({ do: row ? "add_row" : "add_col" }, row ? (n) => n.rows.at(-1).cells[0] : (n) => n.rows[0]?.cells.at(-1)) });
  const both = el("c-iconbutton", { icon: "plus", className: "ptplus both", label: "Add a row and a column", onclick: () => act([{ do: "add_row" }, { do: "add_col" }], (n) => n.rows.at(-1).cells.at(-1)) });
  const whole = el("div", { className: "ptable", onpointerleave: (e) => {
    if (e.pointerType !== "mouse" || byRow.busy() || byCol.busy()) return;
    // back to the cell with the cursor
    const td = document.activeElement?.closest("td, th");
    if (td && scroll.contains(td)) stand(td.parentElement.rowIndex, td.cellIndex); else whole.classList.remove("on");
  }, onfocusout: (e) => { if (!whole.contains(e.relatedTarget)) { whole.classList.remove("on"); if (span) choose(null); } } }, scroll, more(false), more(true), both, byRow, byCol, mark);
  whole.addEventListener("keydown", keys, true);
  whole.addEventListener("copy", copied, true);
  return whole;
}
