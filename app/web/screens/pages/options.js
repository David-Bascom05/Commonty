// The options of a column, changed one at a time: in the column, in every row that
// has one, and in the views that name it
"use strict";

import { kindOf, toneOf } from "./grid.js";

// (one without a colour of its own has that of its place, so the others keep theirs)
const seen = (col) => Object.fromEntries((col.options ?? []).map((o) => [o, toneOf(col, o)]));
// `def`: the column's new settings; cell(v): the cell of a row that has it
function changed(col, rows, o, def, cell) {
  const { id, ...was } = col, many = kindOf(col) === "choices", edits = [{ do: "set_column", column: id, def: { ...was, ...def } }], back = [{ do: "set_column", column: id, def: was }];
  for (const r of rows) {
    const had = r.cells[id];
    if (many ? !had?.includes?.(o) : had !== o) continue;
    const v = many ? [...new Set(had.flatMap((x) => (x === o ? cell : [x])))] : cell[0] ?? null;
    edits.push({ do: "set_cell", row: r.id, prop: id, value: v });
    back.push({ do: "set_cell", row: r.id, prop: id, value: had });
  }
  return { edits, back };
}
const named = (m, from, to) => (m ? Object.fromEntries(Object.entries(m).map(([k, v]) => [k === from ? to : k, v])) : undefined);
const without = (m, o) => (m ? Object.fromEntries(Object.entries(m).filter(([k]) => k !== o)) : undefined);

export function renamed(col, rows, views, from, to) {
  if ((col.options ?? []).includes(to)) throw new Error(`There is already an option "${to}"`);
  const e = changed(col, rows, from, { options: col.options.map((o) => (o === from ? to : o)), colours: named(col.colours, from, to), groups: named(col.groups, from, to) }, [to]);
  // what a view asks for by the old name, it asks for by the new one
  const of = (f) => (f.of ? { ...f, of: f.of.map(of) } : f.prop === col.id && f.value === from ? { ...f, value: to } : f);
  for (const v of views) {
    const set = {}, was = {};
    const put = (k, now) => { if (JSON.stringify(now) !== JSON.stringify(v[k])) { set[k] = now; was[k] = v[k]; } };
    for (const k of ["filter", "paint"]) if (Array.isArray(v[k])) put(k, v[k].map(of));
    if (v.group === col.id) for (const k of ["lanes", "shut"]) if (Array.isArray(v[k])) put(k, v[k].map((x) => (x === from ? to : x)));
    if (Object.keys(set).length) { e.edits.push({ do: "set_view", view: v.id, set }); e.back.push({ do: "set_view", view: v.id, set: was }); }
  }
  return e;
}
export const removed = (col, rows, o) => changed(col, rows, o, { options: col.options.filter((x) => x !== o), colours: without(seen(col), o), groups: without(col.groups, o) }, []);
// by: -1 up, 1 down
export function placed(col, o, by) {
  const options = [...col.options], i = options.indexOf(o);
  options.splice(i, 1);
  options.splice(Math.max(0, i + by), 0, o);
  return changed(col, [], o, { options, colours: seen(col) }, []);
}
