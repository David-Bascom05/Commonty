// A column that becomes one of another kind: what its cells are then
"use strict";

import { kindOf, namesOf, valueOf } from "./grid.js";

// the kinds a column can become, and those that can: what is worked out, linked rows, people
// and files are nothing words can be turned into
const TO = ["text", "number", "select", "choices", "date", "checkbox", "url", "email", "phone"];
export const becomes = (col) => (TO.includes(kindOf(col)) || ["people", "files"].includes(kindOf(col)) ? TO.filter((k) => k !== kindOf(col)) : []);

// a cell in words, as the next kind reads it
export function worded(v) {
  if (v == null || v === false) return "";
  if (v === true) return "Yes";
  if (typeof v === "number") return String(v);
  if (v.date != null) return new Date(v.date).toISOString().slice(0, 10);
  return namesOf(v).join(", ");
}

const MOST = 100; // options a column can have
// `start`: the new kind as a column without a name. The edits, those that take them back,
// and how many cells hold something the new kind cannot: they are emptied
export function turned(col, start, rows) {
  const { id, type, as, options, colours, format, show, whole, ...rest } = col, def = { ...rest, ...start }, to = { ...def, id };
  const edits = [], back = [];
  let left = 0;
  const now = rows.map((r) => {
    const had = r.cells[id] ?? null, words = worded(had);
    let v = kindOf(to) === "checkbox" && typeof had === "number" ? had !== 0 : valueOf(to, words);
    if (v === undefined) { v = null; left++; }
    if (JSON.stringify(v) !== JSON.stringify(had)) {
      edits.push({ do: "set_cell", row: r.id, prop: id, value: v });
      back.push({ do: "set_cell", row: r.id, prop: id, value: had });
    }
    return v;
  });
  if (["select", "choices"].includes(kindOf(to))) {
    def.options = [...new Set([...(options ?? []), ...now.flat().filter(Boolean)])];
    if (kindOf(to) === "choices") def.options = [...new Set(def.options.flatMap((o) => valueOf(to, o) ?? []))];
    if (def.options.length > MOST) throw new Error(`${col.name} has more than ${MOST} different values: too many to choose from`);
    const kept = Object.entries(colours ?? {}).filter(([o]) => def.options.includes(o));
    if (kept.length) def.colours = Object.fromEntries(kept);
  }
  const { id: _, ...was } = col;
  return { edits: [{ do: "set_column", column: id, def }, ...edits], back: [{ do: "set_column", column: id, def: was }, ...back], left };
}
