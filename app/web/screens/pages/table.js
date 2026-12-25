// A plain table in a page: its cells are lines like any other, so what a line
// can do (marks, the bar, undo) a cell can. Its shape is the app's: a row or a
// column added is there once the page is read again
"use strict";

import { el } from "../../kit/dom.js";
import { menu } from "./menus.js";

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

// `line(cell)`: the element a cell is written in. `act(edit, cell)`: an edit of
// the table's shape, then the cursor in the cell that `cell(table)` says.
// `turn(key)`: the head's look on or off. `remove()`: the table goes
export function tableEl(b, { line, act, turn, remove }) {
  const t = b.table;
  let at = { r: t.rows.length - 1, c: 0 };
  const row = (before) => act({ do: "add_row", of: t.rows[at.r]?.id, before }, (n) => n.rows[before ? at.r : at.r + 1]?.cells[at.c]);
  const col = (before) => act({ do: "add_col", of: t.cols[at.c], before }, (n) => n.rows[at.r]?.cells[before ? at.c : at.c + 1]);
  const less = (what, of, n) => (n < 2 ? remove() : act({ do: what, of }, (x) => x.rows[Math.min(at.r, x.rows.length - 1)]?.cells[Math.min(at.c, x.cols.length - 1)]));
  const more = el("c-iconbutton", { icon: "more", size: "small", label: "Row and column", popup: "menu", className: "small", onclick: () => menu(more, [
    { heading: "Row" }, { label: "Insert above", onpick: () => row(true) }, { label: "Insert below", onpick: () => row(false) },
    { label: "Delete row", danger: true, onpick: () => less("delete_row", t.rows[at.r].id, t.rows.length) },
    { heading: "Column" }, { label: "Insert left", onpick: () => col(true) }, { label: "Insert right", onpick: () => col(false) },
    { label: "Delete column", danger: true, onpick: () => less("delete_col", t.cols[at.c], t.cols.length) },
    { heading: "Table" }, { label: "Header row", many: true, checked: t.header, onpick: () => turn("header") }, { label: "Header column", many: true, checked: t.side, onpick: () => turn("side") },
    { label: "Delete table", danger: true, onpick: remove },
  ], { label: "Table", align: "end" }) });
  const aside = el("div", { className: "ptmore" }, more);
  const grid = el("table", {}, el("tbody", {}, ...t.rows.map((x, r) => el("tr", { dataset: { id: x.id } }, ...x.cells.map((cell, c) => {
    const td = el((t.header && r === 0) || (t.side && c === 0) ? "th" : "td", cell.id ? { dataset: { id: cell.id } } : {});
    if (!cell.id) return td;
    const text = line(cell);
    text.ariaLabel = `Row ${r + 1}, column ${c + 1}`;
    td.append(text);
    // a press beside the words is one in the cell
    td.onmousedown = (e) => { if (e.target !== td) return; e.preventDefault(); text.focus(); getSelection().selectAllChildren(text); getSelection().collapseToEnd(); };
    td.addEventListener("focusin", () => { at = { r, c }; aside.replaceChildren(more); more.style.setProperty("--row", `${td.parentElement.offsetTop}px`); });
    return td;
  })))));
  const last = (what, cell) => el("c-button", { label: what === "add_row" ? "Row" : "Column", icon: "plus", variant: "quiet", size: "tiny", onclick: () => act({ do: what }, cell) });
  return el("div", { className: "ptable" }, el("div", { className: "ptscroll" }, grid), aside, el("div", { className: "ptadds" },
    last("add_row", (n) => n.rows.at(-1).cells[0]), last("add_col", (n) => n.rows[0]?.cells.at(-1))));
}
