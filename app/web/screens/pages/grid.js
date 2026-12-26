// The cells of a database as a grid: where a key goes, and what cells copied
// from a spreadsheet or another table make of it
"use strict";

// a value's colour: that of its place among its column's options
const TONES = ["grey", "blue", "green", "yellow", "red", "purple", "orange", "pink", "brown"];
export const toneOf = (options, value) => TONES[Math.max(0, (options ?? []).indexOf(value)) % TONES.length];

// The cell a key leads to from row r, column c of so many of both: [row, column],
// or null where the key is the field's own. `at`: where the cursor is in its text
export function goes(key, r, c, rows, columns, at) {
  const to = { Enter: [r + 1, c], ArrowDown: [r + 1, c], ArrowUp: [r - 1, c], ArrowLeft: at.start ? [r, c - 1] : null, ArrowRight: at.end ? [r, c + 1] : null }[key];
  return to && to[0] >= 0 && to[0] < rows && to[1] >= 0 && to[1] < columns ? to : null;
}

const pad = (n) => String(n).padStart(2, "0");
// words as a column's value; undefined where they are none
export function valueOf(col, words, linked = []) {
  const w = words.trim();
  if (["formula", "rollup"].includes(col.type)) return undefined;
  if (!w) return null;
  if (col.type === "number") { const n = Number(w.replace(/[\s,$€£%]/g, "")); return Number.isFinite(n) ? n : undefined; }
  if (col.type === "checkbox") return /^(true|yes|x|✓|1|on)$/i.test(w) ? true : /^(false|no|0|off)$/i.test(w) ? false : undefined;
  if (col.type === "date") {
    const d = new Date(/^\d{4}-\d\d-\d\d$/.test(w) ? `${w}T00:00` : w);
    return Number.isNaN(d.getTime()) ? undefined : { date: Date.parse(`${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T00:00:00Z`) };
  }
  if (col.type === "relation") { const ids = w.split(/,\s*/).map((n) => linked.find((o) => o.name === n)?.id).filter(Boolean); return ids.length ? ids : undefined; }
  if (col.type === "select") return w.replace(/,/g, " ").slice(0, 80);
  return w;
}

// Words put into the table from a cell on: the edits, and those that take them
// back. Rows that are not there yet are made; what a column cannot take is
// counted in `left`, and its cell stays as it is
export function filling({ rows, columns, options = {} }, r, c, words, newId) {
  const edits = [], back = [], made = [];
  const wide = columns.slice(c), defs = new Map();
  let left = 0;
  words.forEach((line, i) => {
    const there = rows[r + i], id = there?.id ?? newId();
    if (!there) { made.push(id); edits.push({ do: "add_row", row: id }); back.push({ do: "delete_row", row: id }); }
    line.forEach((w, j) => {
      const col = wide[j], value = col && valueOf(col, w, options[col.id]);
      if (value === undefined) { if (w.trim()) left++; return; }
      const was = there?.cells[col.id] ?? null;
      if (value === null && was === null) return;
      if (col.type === "select" && value !== null) {
        const now = defs.get(col.id) ?? [...(col.options ?? [])];
        if (!now.includes(value)) now.push(value);
        defs.set(col.id, now);
      }
      edits.push({ do: "set_cell", row: id, prop: col.id, value });
      if (there) back.push({ do: "set_cell", row: id, prop: col.id, value: was });
    });
  });
  // a value that is no option yet becomes one first
  const more = [...defs].flatMap(([id, now]) => {
    const { id: _, ...def } = columns.find((x) => x.id === id);
    return now.length > (def.options ?? []).length ? [{ do: "set_column", column: id, def: { ...def, options: now } }] : [];
  });
  return { edits: [...more, ...edits], back, made, left };
}
