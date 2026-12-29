// Which rows of a table are shown: conditions on its columns, all of which hold.
// One is { prop, how, value }; one still without its value holds nothing back. A group is
// one too, { prop: "name", how: "any" or "all", value: 1, of: [conditions] }: a version
// that knows no groups passes over it and keeps it. In what order the rows stand, and
// which have a colour, is chosen here as well
"use strict";

import { isTime, isWriter, kindOf, typed } from "./grid.js";

const EMPTY = [["empty", "is empty"], ["filled", "is not empty"]];
const HOWS = {
  text: [["has", "contains"], ["is", "is"], ["not", "is not"], ...EMPTY],
  number: [["is", "is"], ["not", "is not"], ["above", "is more than"], ["below", "is less than"], ...EMPTY],
  date: [["is", "is"], ["above", "is after"], ["below", "is before"], ...EMPTY],
  select: [["is", "is"], ["not", "is not"], ...EMPTY],
  relation: [["is", "contains"], ["not", "does not contain"], ...EMPTY],
  checkbox: [["on", "is on"], ["off", "is off"]],
  // worked out: words or a number
  formula: [["has", "contains"], ["above", "is more than"], ["below", "is less than"], ...EMPTY],
};
HOWS.rollup = HOWS.formula;
HOWS.choices = HOWS.relation;
HOWS.id = HOWS.number;
HOWS.madeat = HOWS.changedat = HOWS.date;
// what a field beside it takes
const fieldOf = (col) => (isTime(col) ? "date" : col.type);
// the app finds rows by what is in a cell: who wrote is a name only the window has
export const findable = (columns) => columns.filter((c) => !isWriter(c));
export const howsOf = (type) => HOWS[type] ?? HOWS.text;
export const asks = (how) => !["empty", "filled", "on", "off"].includes(how);

// what a field says, as the cell it is held against
export function valueOf(type, how, text) {
  if (text === "" || text == null) return null;
  if (type === "date") { const date = Date.parse(`${text}T00:00:00Z`); return Number.isNaN(date) ? null : { date }; }
  if (type === "number" || how === "above" || how === "below") { const n = Number(text); return Number.isNaN(n) ? null : n; }
  return text;
}
// and back, for the field
export const textOf = (v) => (v == null ? "" : v.date != null ? new Date(v.date).toISOString().slice(0, 10) : String(v));

// those that hold something back, on the columns there are
export const inForce = (filters, columns) => filters.flatMap((f) => {
  if (f.of) { const of = inForce(f.of, columns); return of.length ? [{ ...f, of }] : []; }
  return columns.some((c) => c.id === f.prop) && (!asks(f.how) || f.value != null) ? [f] : [];
});
export const many = (filters) => filters.reduce((n, f) => n + (f.of ? many(f.of) : 1), 0);
export const group = (how, of) => ({ prop: "name", how, value: 1, of });

// whether a row's cell is what a condition asks for, as the app has it for a filter
export function holds(f, col, v) {
  const none = v == null || v === "" || (Array.isArray(v) && !v.length), text = (x) => (Array.isArray(x) ? x.map(text).join(", ") : x?.name ?? (x?.date != null ? new Date(x.date).toISOString().slice(0, 10) : String(x ?? "")));
  const list = Array.isArray(v) ? v.map((x) => x?.id ?? x) : null, n = (x) => x?.date ?? x, same = list ? list.includes(f.value) : typeof v === "string" && typeof f.value === "string" ? v.toLowerCase() === f.value.toLowerCase() : n(v) === n(f.value);
  return { empty: none, filled: !none, on: v === true, off: v !== true, is: !none && same, not: none || !same, has: !none && text(v).toLowerCase().includes(String(f.value).toLowerCase()),
    above: !none && typeof n(v) === typeof n(f.value) && n(v) > n(f.value), below: !none && typeof n(v) === typeof n(f.value) && n(v) < n(f.value) }[f.how] ?? false;
}
// the colour a view gives a row: that of the first of its conditions that holds
export function paintOf(view, row, columns) {
  return (view.paint ?? []).find((f) => { const c = columns.find((x) => x.id === f.prop); return c && (!asks(f.how) || f.value != null) && holds(f, c, row.cells[c.id]); })?.tone ?? null;
}

// what a new row has from the start, so that it is one of those shown
export function given(filters, columns) {
  const out = [];
  for (const f of inForce(filters, columns)) {
    if (f.of) continue; // one of several would do
    const col = columns.find((c) => c.id === f.prop), type = kindOf(col);
    if (!typed(col) || out.some((x) => x.prop === f.prop)) continue;
    if (f.how === "is") out.push({ prop: f.prop, value: ["relation", "choices"].includes(type) ? [f.value] : f.value });
    if (f.how === "on") out.push({ prop: f.prop, value: true });
  }
  return out;
}

const choice = (el, label, list, value, put) => { const s = el("c-select", { label, bare: true, size: "small", options: list.map(([v, t]) => ({ value: v, label: t })), value }); s.addEventListener("change", () => put(s.value)); return s; };
export const start = (c) => ({ prop: c.id, how: howsOf(kindOf(c))[0][0], value: null });
// the parts of one condition: its column, how, and the value. set(f): it is this now, drawn again
// where the parts are others; done(): only its value changed
function parts(f, { el, columns, options, set, done }) {
  const col = columns().find((c) => c.id === f.prop) ?? columns()[0];
  const list = ["select", "choices"].includes(kindOf(col)) ? (col.options ?? []).map((o) => [o, o]) : col.type === "relation" ? (options()[col.id] ?? []).map((o) => [o.id, o.name || "Untitled"]) : null;
  const kind = fieldOf(col) === "date" ? "date" : col.type === "number" || f.how === "above" || f.how === "below" ? "number" : "text";
  return [choice(el, "Column", columns().map((c) => [c.id, c.name]), col.id, (id) => set({ ...f, ...start(columns().find((c) => c.id === id)) })),
    // the value stays where the field beside it is the same
    choice(el, "Condition", howsOf(kindOf(col)), f.how, (how) => set({ ...f, how, value: !asks(how) || valueOf(fieldOf(col), how, textOf(f.value)) === null ? null : f.value })),
    !asks(f.how) ? null
      : list ? choice(el, "Value", [["", ""], ...list], f.value ?? "", (v) => { f.value = v || null; done(); })
        : el("c-field", { label: "Value", bare: true, type: kind, value: textOf(f.value), maxlength: 200, oninput: (e) => { f.value = valueOf(fieldOf(col), f.how, e.currentTarget.value); done(); } })];
}

// the panel's inside. columns(), options(): the table's now; done(): they changed
export function filterBody(filters, { el, columns, options, done }) {
  // how deep groups go, as in a sentence a person still reads
  const DEEP = 3;
  // `list`: the conditions of the table or of a group; `top`: the group it is, null for the table's
  function block(list, top, deep) {
    const box = el("div", { className: top ? "dbfilters in" : "dbfilters", role: "group", ariaLabel: top ? "Group" : "Filters" });
    const row = (f, i) => {
      const drop = el("c-iconbutton", { icon: "x", size: "small", label: f.of ? "Remove this group" : "Remove this filter", onclick: () => { list.splice(i, 1); done(); draw(Math.max(0, i - 1)); } });
      if (f.of) return el("div", { className: "dbfiltergroup" }, block(f.of, f, deep + 1), drop);
      return el("div", { className: "dbfilter", role: "group", ariaLabel: `Filter ${i + 1}` }, ...parts(f, { el, columns, options, done, set: (x) => { list[i] = x; done(); draw(i); } }), drop);
    };
    // `at`: the one the person is at
    function draw(at) {
      // whether all of them hold or one is enough: the table's own list is all, or one group
      const one = top ?? (list.length === 1 && list[0].of ? list[0] : null), inside = top || !one ? list : one.of;
      const how = inside.length > 1 ? choice(el, "Which must hold", [["all", "All of these hold"], ["any", "Any of these holds"]], one?.how ?? "all", (v) => {
        if (one) one.how = v; else list.splice(0, list.length, group(v, [...list]));
        done();
        draw(0);
      }) : null;
      if (!top && one) { box.replaceChildren(block(one.of, one, deep)); return; }
      const more = el("div", { className: "dbfilteradd" }, el("c-button", { variant: "quiet", size: "small", icon: "plus", label: "Add a filter", onclick: () => { list.push(start(columns()[0])); draw(list.length - 1); } }),
        deep < DEEP ? el("c-button", { variant: "quiet", size: "small", label: "Add a group", onclick: () => { list.push(group("any", [start(columns()[0])])); draw(list.length - 1); } }) : null);
      box.replaceChildren(...[how, ...list.map(row), more].filter(Boolean));
      if (at === undefined) return;
      const on = [...box.children].filter((x) => x.matches(".dbfilter, .dbfiltergroup"))[at];
      (on ? on.querySelector("c-field input") ?? on.querySelector("select") : box.querySelector("button"))?.focus();
    }
    draw();
    return box;
  }
  if (!filters.length) filters.push(start(columns()[0]));
  return block(filters, null, 1);
}

// The order of the rows: by one column, then by the next where those are equal.
// sorts: [{ prop, descending }]
export function sortBody(sorts, { el, columns, done }) {
  const box = el("div", { className: "dbfilters", role: "group", ariaLabel: "Sort" });
  const free = () => columns().filter((c) => !sorts.some((s) => s.prop === c.id));
  const move = (i, to) => { sorts.splice(i + to, 0, ...sorts.splice(i, 1)); done(); draw(); };
  function draw() {
    box.replaceChildren(...sorts.map((s, i) => el("div", { className: "dbfilter", role: "group", ariaLabel: `Sort ${i + 1}` },
      choice(el, "Column", columns().filter((c) => c.id === s.prop || free().includes(c)).map((c) => [c.id, c.name]), s.prop, (id) => { s.prop = id; done(); draw(); }),
      choice(el, "Way", [["up", "Up, A to Z"], ["down", "Down, Z to A"]], s.descending ? "down" : "up", (w) => { s.descending = w === "down"; done(); }),
      i ? el("c-iconbutton", { icon: "arrow", size: "small", className: "up", label: "Before the one above", onclick: () => move(i, -1) }) : null,
      el("c-iconbutton", { icon: "x", size: "small", label: "Remove this sort", onclick: () => { sorts.splice(i, 1); done(); draw(); } }))),
    ...(free().length && sorts.length < 10 ? [el("c-button", { variant: "quiet", size: "small", icon: "plus", label: "Add a sort", onclick: () => { sorts.push({ prop: free()[0].id, descending: false }); done(); draw(); } })] : []));
  }
  if (!sorts.length && columns().length) { sorts.push({ prop: columns()[0].id, descending: false }); done(); }
  draw();
  return box;
}

// Which rows have a colour: the first condition that holds gives its own
export function paintBody(paint, { el, columns, options, done, tones }) {
  const box = el("div", { className: "dbfilters", role: "group", ariaLabel: "Row colours" });
  function draw() {
    box.replaceChildren(...paint.map((f, i) => el("div", { className: "dbfilter", role: "group", ariaLabel: `Colour ${i + 1}` }, ...parts(f, { el, columns, options, done, set: (x) => { paint[i] = x; done(); draw(); } }),
      choice(el, "Colour", tones, f.tone, (t) => { f.tone = t; done(); }),
      el("c-iconbutton", { icon: "x", size: "small", label: "Remove this colour", onclick: () => { paint.splice(i, 1); done(); draw(); } }))),
    el("c-button", { variant: "quiet", size: "small", icon: "plus", label: "Add a colour", onclick: () => { paint.push({ ...start(columns()[0]), tone: tones[0][0] }); draw(); } }));
  }
  if (!paint.length) paint.push({ ...start(columns()[0]), tone: tones[0][0] });
  draw();
  return box;
}
