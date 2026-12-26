// Which rows of a table are shown: conditions on its columns, all of which hold.
// One is { prop, how, value }; one still without its value holds nothing back
"use strict";

import { kindOf } from "./grid.js";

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
export const inForce = (filters, columns) => filters.filter((f) => columns.some((c) => c.id === f.prop) && (!asks(f.how) || f.value != null));

// what a new row has from the start, so that it is one of those shown
export function given(filters, columns) {
  const out = [];
  for (const f of inForce(filters, columns)) {
    const type = kindOf(columns.find((c) => c.id === f.prop));
    if (["formula", "rollup", "unknown"].includes(type) || out.some((x) => x.prop === f.prop)) continue;
    if (f.how === "is") out.push({ prop: f.prop, value: ["relation", "choices"].includes(type) ? [f.value] : f.value });
    if (f.how === "on") out.push({ prop: f.prop, value: true });
  }
  return out;
}

// the panel's inside. columns(), options(): the table's now; done(): they changed
export function filterBody(filters, { el, columns, options, done }) {
  const box = el("div", { className: "dbfilters" });
  const start = (c) => ({ prop: c.id, how: howsOf(kindOf(c))[0][0], value: null });
  const row = (f, i) => {
    const col = columns().find((c) => c.id === f.prop) ?? columns()[0];
    const pick = (label, list, value, put) => { const s = el("c-select", { label, bare: true, size: "small", options: list.map(([v, t]) => ({ value: v, label: t })), value }); s.addEventListener("change", () => { put(s.value); done(); }); return s; };
    const set = (value) => { f.value = value; };
    const list = ["select", "choices"].includes(kindOf(col)) ? (col.options ?? []).map((o) => [o, o]) : col.type === "relation" ? (options()[col.id] ?? []).map((o) => [o.id, o.name || "Untitled"]) : null;
    const kind = col.type === "date" ? "date" : col.type === "number" || f.how === "above" || f.how === "below" ? "number" : "text";
    const value = !asks(f.how) ? null
      : list ? pick("Value", [["", ""], ...list], f.value ?? "", (v) => set(v || null))
        : el("c-field", { label: "Value", bare: true, type: kind, value: textOf(f.value), maxlength: 200, oninput: (e) => { set(valueOf(col.type, f.how, e.currentTarget.value)); done(); } });
    return el("div", { className: "dbfilter", role: "group", ariaLabel: `Filter ${i + 1}` },
      pick("Column", columns().map((c) => [c.id, c.name]), col.id, (id) => { filters[i] = start(columns().find((c) => c.id === id)); draw(i); }),
      pick("Condition", howsOf(kindOf(col)), f.how, (how) => {
        // the value stays where the field beside it is the same
        if (!asks(how) || valueOf(col.type, how, textOf(f.value)) === null) f.value = null;
        f.how = how;
        draw(i);
      }),
      value,
      el("c-iconbutton", { icon: "x", size: "small", label: "Remove this filter", onclick: () => { filters.splice(i, 1); done(); draw(Math.max(0, i - 1)); } }));
  };
  // `at`: the one the person is at
  function draw(at) {
    box.replaceChildren(...filters.map(row), el("c-button", { variant: "quiet", size: "small", icon: "plus", label: "Add a filter", onclick: () => { filters.push(start(columns()[0])); draw(filters.length - 1); } }));
    if (at === undefined) return;
    const on = box.querySelectorAll(".dbfilter")[at];
    (on ? on.querySelector("c-field input") ?? on.querySelector("select") : box.querySelector("button"))?.focus();
  }
  if (!filters.length) filters.push(start(columns()[0]));
  draw();
  return box;
}
