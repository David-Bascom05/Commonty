// Rows of a table that are ticked, and what is done with all of them at once. While
// any is, a bar with that stands over the table's own
"use strict";

import { kindOf } from "./grid.js";

// the ticked ones once `id` is pressed: with Shift all from the one pressed last on
export function ticks(was, ids, id, { last = null, range = false } = {}) {
  const out = new Set(was), on = !was.has(id), a = ids.indexOf(last), b = ids.indexOf(id);
  const all = range && a >= 0 && b >= 0 ? ids.slice(Math.min(a, b), Math.max(a, b) + 1) : [id];
  for (const x of all) if (on) out.add(x); else out.delete(x);
  return out;
}
// what a column is for all of them where it is the same, else undefined
export function common(rows, col) {
  const all = rows.map((r) => JSON.stringify(r.cells[col.id] ?? null));
  return all.length && all.every((x) => x === all[0]) ? rows[0].cells[col.id] ?? null : undefined;
}
// one value for all of them: the edits, and those that take them back
export function changing(rows, col, value) {
  const other = rows.filter((r) => JSON.stringify(r.cells[col.id] ?? null) !== JSON.stringify(value ?? null));
  const to = (r, v) => ({ do: "set_cell", row: r.id, prop: col.id, value: v ?? (col.type === "relation" ? [] : null) });
  return { edits: other.map((r) => to(r, value)), back: other.map((r) => to(r, r.cells[col.id])) };
}
export const writeable = (columns) => columns.filter((c) => c.id !== "name" && !["formula", "rollup", "unknown"].includes(kindOf(c)));

const many = (n) => (n === 1 ? "1 row" : `${n} rows`);

// state: the table's (`rows`, `columns`, `options`). send(edits): all of them, however many;
// ask: the `pages` command; cellInput(col, row, state): the field of a cell; area(): the table's place
export function ticked({ el, page, state, send, ask, redraw, menu, popover, cellInput, saveCell, toast, fail, area, gone }) {
  let picked = new Set(), last = null;
  const rowsOf = (ids = picked) => state.rows.filter((r) => ids.has(r.id));
  const undo = (edits) => () => send(edits).then(redraw, () => null); // `send` said why

  // a column's value for some rows: chosen here, and put into all of them by the button
  async function change(anchor, rows, col) {
    // (what is told of a file belongs to one row's place)
    let value = common(rows, col), chosen = false;
    const own = { ...state, wraps: null, put: async (v) => { value = v; chosen = true; } };
    const put = async (v) => {
      p.close();
      const { edits, back } = changing(rows, col, v);
      if (!edits.length) return;
      try { await send(edits); } catch { redraw(); return; } // `send` said why
      redraw();
      toast(`${col.name} changed in ${many(edits.length)}`, "", undo(back));
    };
    const field = cellInput(col, { id: "all", cells: { [col.id]: value ?? null } }, own);
    const p = await popover(anchor(), { label: col.name, className: "pages-pop", body: el("form", { className: "dbfield dbchange", onsubmit: (e) => e.preventDefault(), onkeydown: (e) => { if (e.key === "Enter" && e.target.matches("input, textarea")) { e.preventDefault(); done(); } } },
      el("b", { text: col.name }), value === undefined ? el("span", { className: "dbmixed", text: "These rows have different values" }) : null, field,
      el("div", { className: "dbchangego" }, el("c-button", { label: rows.length === 1 ? "Change" : `Change ${many(rows.length)}`, onclick: () => done() }), el("c-button", { label: "Empty", variant: "quiet", onclick: () => put(null) }))) });
    const done = async () => { await saveCell(); if (chosen || value !== undefined) put(value); else p.close(); };
  }
  const columns = (anchor, rows) => {
    const all = writeable(state.columns).filter((c) => kindOf(c) !== "files");
    if (!all.length) { toast("There is no column to change yet"); return; }
    menu(anchor(), all.map((c) => ({ label: c.name, onpick: () => change(anchor, rows, c) })), { label: "Change a column" });
  };
  async function copy(rows) {
    const made = [];
    try { for (const r of rows) made.push((await ask({ do: "duplicate", page, row: r.id })).id); } catch (e) { fail(e); }
    if (!made.length) return;
    state.made.push(...made);
    clear();
    redraw();
    toast(rows.length === 1 ? `${rows[0].cells.name || "Untitled"} is copied` : `${many(made.length)} copied`, "", undo(made.map((row) => ({ do: "delete_row", row }))));
  }
  async function remove(rows) {
    try { await send(rows.map((r) => ({ do: "delete_row", row: r.id }))); } catch { redraw(); return; } // `send` said why
    gone(rows);
    clear();
    redraw();
    toast(`${rows.length === 1 ? rows[0].cells.name || "Untitled" : many(rows.length)} ${rows.length === 1 ? "is" : "are"} in Deleted`, "", undo(rows.map((r) => ({ do: "put_back_row", row: r.id }))));
  }

  const count = el("c-check", { onchange: () => clear(), label: "" });
  const what = el("c-button", { label: "Change", icon: "pen", size: "small", variant: "quiet", onclick: () => columns(() => what, rowsOf()) });
  const bar = el("div", { className: "dbticked", role: "group", ariaLabel: "Ticked rows", hidden: true }, count, what,
    el("c-button", { label: "Duplicate", icon: "copy", size: "small", variant: "quiet", onclick: () => copy(rowsOf()) }),
    el("c-button", { label: "Delete", icon: "trash", size: "small", variant: "quiet", onclick: () => remove(rowsOf()) }));
  // what is on the screen, as it is now
  function say() {
    const place = area();
    bar.hidden = !picked.size;
    bar.parentElement?.classList.toggle("ticking", picked.size > 0);
    place.classList.toggle("ticking", picked.size > 0);
    count.label = `${many(picked.size)} ticked`;
    count.checked = true;
    for (const tr of place.querySelectorAll(".dbtable tbody tr[data-row]")) {
      const on = picked.has(tr.dataset.row), box = tr.querySelector(".dbtick");
      tr.classList.toggle("ticked", on);
      if (box) box.checked = on;
    }
    for (const box of place.querySelectorAll("th .dbtick")) {
      const ids = [...box.closest("table").querySelectorAll("tbody tr[data-row]")].map((tr) => tr.dataset.row), n = ids.filter((id) => picked.has(id)).length;
      box.checked = n > 0 && n === ids.length;
      if (box.input) box.input.indeterminate = n > 0 && n < ids.length;
    }
  }
  function clear() { picked = new Set(); last = null; say(); }
  function press(id, range = false) {
    picked = ticks(picked, [...area().querySelectorAll(".dbtable tbody tr[data-row]")].map((tr) => tr.dataset.row), id, { last, range });
    last = id;
    say();
  }
  return {
    bar, say, clear, press, copy, remove, columns,
    on: () => picked.size > 0,
    // those that are shown no more are not ticked either
    keep: () => { const there = new Set(state.rows.map((r) => r.id)); picked = new Set([...picked].filter((id) => there.has(id))); },
    boxOf: (r) => { let range = false; const b = el("c-check", { className: "dbtick", bare: true, label: `Tick ${r.cells.name || "Untitled"}`, checked: picked.has(r.id), onpointerdown: (e) => { range = e.shiftKey; }, onchange: () => { press(r.id, range); range = false; } }); return b; },
    all: () => { const b = el("c-check", { className: "dbtick", bare: true, label: "Tick all rows", onchange: () => {
      const ids = [...b.closest("table").querySelectorAll("tbody tr[data-row]")].map((tr) => tr.dataset.row), on = b.checked;
      for (const id of ids) if (on) picked.add(id); else picked.delete(id);
      say();
    } }); return b; },
  };
}
