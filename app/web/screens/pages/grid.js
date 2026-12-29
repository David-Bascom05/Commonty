// The cells of a database as a grid: where a key goes, and what cells copied
// from a spreadsheet or another table make of it
"use strict";

// what a column is. The later kinds are text to a version without them (`as`); one
// that is not known here is only read
export const kindOf = (col) => (col.unknown ? "unknown" : ["text", "number"].includes(col.type) && col.as ? col.as : col.type);
// whether a person writes its cells
export const typed = (col) => !["formula", "rollup", "id", "button", "unknown"].includes(kindOf(col)) && !stamped(col);
// when a row was made or changed last, and by whom: said by the table's history, kept nowhere
export const isTime = (col) => ["madeat", "changedat"].includes(kindOf(col));
export const isWriter = (col) => ["madeby", "changedby"].includes(kindOf(col));
export const stamped = (col) => isTime(col) || isWriter(col);
// who wrote (`{ peer, page, mine }`) as a person in a cell. nameOf(page, peer): { name, me }, or nothing yet
export function writersIn(d, nameOf) {
  for (const c of d.columns.filter(isWriter)) for (const r of d.rows) {
    const v = r.cells[c.id];
    if (v?.peer == null) continue;
    const who = nameOf(v.page, v.peer), me = v.mine || who?.me;
    r.cells[c.id] = [{ id: me ? "me" : who?.name ?? "?", name: me ? "You" : who?.name ?? "Someone else" }];
  }
  return d;
}
export const numbered = (col, n) => (typeof n === "number" ? `${col.prefix ? `${col.prefix}-` : ""}${n}` : "");
// A status is a select whose options stand in three groups (`groups`: of an option, "doing" or
// "done"). One that is in none, or in one of a later version, is still to do
export const STAGES = [["todo", "To do"], ["doing", "In progress"], ["done", "Complete"]];
export const isStatus = (col) => kindOf(col) === "select" && Boolean(col.groups);
export const stageOf = (col, option) => { const g = Object.hasOwn(col.groups ?? {}, option) ? col.groups[option] : ""; return STAGES.some(([k]) => k === g) ? g : "todo"; };
// the kind as a person chose it
export const madeAs = (col) => (isStatus(col) ? "status" : kindOf(col));
// where a cell with a web address leads, or null: a site's bare name does too
export function addressIn(text) {
  const t = String(text ?? "").trim(), to = /^https?:\/\//i.test(t) ? t : /^[\w-]+(\.[\w-]+)*\.[a-z]{2,}([/?#:]\S*)?$/i.test(t) ? `https://${t}` : "";
  try { return to && !/\s/.test(to) ? new URL(to).href : null; } catch { return null; }
}
// what stands behind the words of a cell, in the cell
export function joined(d) {
  for (const r of d.rows) Object.assign(r.cells, r.with);
  return d;
}
// the names in a cell of people or files: words where they stand for nothing
export const namesOf = (v) => (Array.isArray(v) ? v.map((x) => x?.name ?? String(x)) : v == null || v === "" ? [] : [String(v)]);

// a value's colour: the one chosen for it, or that of its place among its column's options
const TONES = ["grey", "blue", "green", "yellow", "red", "purple", "orange", "pink", "brown"];
export const toneOf = (col, value) => (col.colours && Object.hasOwn(col.colours, value) && TONES.includes(col.colours[value]) ? col.colours[value] : TONES[Math.max(0, (col.options ?? []).indexOf(value)) % TONES.length]);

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
  if (!typed(col)) return undefined;
  if (!w) return null;
  if (col.type === "number") { const n = Number(w.replace(/[\s,$€£%]/g, "")); return Number.isFinite(n) ? n : undefined; }
  if (col.type === "checkbox") return /^(true|yes|x|✓|1|on)$/i.test(w) ? true : /^(false|no|0|off)$/i.test(w) ? false : undefined;
  if (col.type === "date") {
    const d = new Date(/^\d{4}-\d\d-\d\d$/.test(w) ? `${w}T00:00` : w);
    return Number.isNaN(d.getTime()) ? undefined : { date: Date.parse(`${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T00:00:00Z`) };
  }
  if (col.type === "relation") { const ids = w.split(/,\s*/).map((n) => linked.find((o) => o.name === n)?.id).filter(Boolean); return ids.length ? ids : undefined; }
  if (kindOf(col) === "choices") return [...new Set(w.split(",").map((o) => o.trim().slice(0, 80).trim()).filter(Boolean))];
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
      if (["select", "choices"].includes(kindOf(col)) && value !== null) {
        const now = defs.get(col.id) ?? [...(col.options ?? [])];
        for (const o of [value].flat()) if (!now.includes(o)) now.push(o);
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
