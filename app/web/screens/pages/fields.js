// A table's columns, made and changed where they are pressed: the kinds as a
// menu, and what a kind needs in a small panel. A formula is written with the
// names of columns and kept with their ids, so a new name breaks none
"use strict";

import { isStatus, isWriter, kindOf, typed, madeAs, STAGES, stageOf, toneOf } from "./grid.js";
import { FORMATS, SHOWN } from "./numbers.js";
import { becomes } from "./turned.js";

export const KINDS = [["text", "Text", "menu"], ["number", "Number", "all"], ["select", "Select", "label"], ["status", "Status", "ok"], ["choices", "Several choices", "label"], ["date", "Date", "clock"], ["checkbox", "Checkbox", "ok"],
  ["people", "Person", "person"], ["files", "Files", "file"], ["url", "Web address", "globe"], ["email", "Email", "mail"], ["phone", "Phone", "phone"],
  ["madeat", "Made at", "clock"], ["madeby", "Made by", "person"], ["changedat", "Changed at", "clock"], ["changedby", "Changed by", "person"],
  ["button", "Button", "ok"], ["id", "ID", "all"], ["formula", "Formula", "code"], ["relation", "Link to another table", "link"], ["rollup", "Sum of linked rows", "team"]];
const WAYS = [["count", "How many"], ["sum", "Sum"], ["min", "Smallest"], ["max", "Largest"], ["average", "Average"], ["median", "Median"], ["range", "From smallest to largest"],
  ["list", "List them"], ["unique", "List each once"], ["filled", "How many are filled in"], ["empty", "How many are empty"], ["kinds", "How many different ones"],
  ["full", "Filled in, in percent"], ["bare", "Empty, in percent"], ["ticked", "How many are ticked"], ["share", "Ticked, in percent"]];

const PROP = /prop\(\s*"((?:[^"\\]|\\.)*)"\s*\)/g;
// what the person writes: names; what is kept: ids. `missing`: a name no column has
export function byId(formula, columns) {
  let missing = null;
  const text = formula.replace(PROP, (all, name) => {
    const c = columns.find((x) => x.id === name) ?? columns.find((x) => x.name.toLowerCase() === name.trim().toLowerCase());
    if (!c) missing ??= name;
    return c ? `prop("${c.id}")` : all;
  });
  return { text, missing };
}
export const byName = (formula, columns) => formula.replace(PROP, (all, id) => { const c = columns.find((x) => x.id === id); return c && !/["\\]/.test(c.name) ? `prop("${c.name}")` : all; });

// ids sort in the order they are made in, and behind the ones made before there was one
export const columnId = (now = Date.now(), more = crypto.randomUUID().slice(0, 4)) => `cz${now.toString(36).padStart(9, "0")}${more}`;

export const optionsOf = (text) => [...new Set(text.split(/[\n,]/).map((o) => o.trim()).filter(Boolean))];

const LATER = ["choices", "people", "files", "url", "email", "phone", "button", "madeat", "madeby", "changedat", "changedby"];
// a new column of a kind
export const startOf = (kind) => (kind === "status" ? { type: "select", options: ["Not started", "In progress", "Done"], groups: { "In progress": "doing", Done: "done" } } : LATER.includes(kind) ? { type: "text", as: kind } : kind === "id" ? { type: "number", as: "id" } : { type: kind });

// turn(page, col, start, done): one that becomes another kind. choice(page, col, how, option, ...): one of options.js, whether it is done. ask: the `pages` command; tables(): [{ id, title }] there are; edit(page, edits)
export function fields({ ask, fail, el, menu, popover, picker, edit, tables, toast, turn, choice, valueField }) {
  // the panel of a new column (`col` without an id) or of one that is there
  async function panel(anchor, page, col, columns, done) { // done(id): it is there
    const name = el("c-field", { label: "Name", value: col.name ?? "", maxlength: 80 });
    const wrong = el("c-notice", { tone: "warn", hidden: true });
    const pick = (label, list, value, change) => { const s = el("c-select", { label, options: list.map(([v, t]) => ({ value: v, label: t })), value }); if (change) s.addEventListener("change", change); return s; };
    const more = [], links = columns.filter((c) => c.type === "relation");
    // what each kind keeps besides its name, as it stands in the panel
    // (`beside`: what is said with it and not kept in it)
    let read = () => ({}), beside = () => ({});
    if (isStatus(col)) {
      const lists = STAGES.map(([k, label]) => [k, el("c-field", { label, lines: 3, value: (col.options ?? []).filter((o) => stageOf(col, o) === k).join("\n") })]);
      more.push(...lists.map(([, l]) => l));
      read = () => {
        // (one that is written in two of them is in the first)
        const all = new Map();
        for (const [k, l] of lists) for (const o of optionsOf(l.value)) if (!all.has(o)) all.set(o, k);
        return { options: [...all.keys()], groups: Object.fromEntries([...all].filter(([, k]) => k !== "todo")), ...(col.colours ? { colours: Object.fromEntries(Object.entries(col.colours).filter(([o]) => all.has(o))) } : {}) };
      };
    } else if (["select", "choices"].includes(kindOf(col))) {
      const list = el("c-field", { label: "Options, one on each line", lines: 5, value: (col.options ?? []).join("\n") });
      more.push(list);
      // (a colour goes with its option)
      read = () => {
        const options = optionsOf(list.value), colours = Object.entries(col.colours ?? {}).filter(([o]) => options.includes(o));
        return { options, ...(col.colours ? { colours: Object.fromEntries(colours) } : {}) };
      };
    }
    if (kindOf(col) === "id") {
      const prefix = el("c-field", { label: "Begins with", value: col.prefix ?? "", maxlength: 10, placeholder: "TASK" });
      more.push(prefix);
      read = () => ({ prefix: prefix.value.trim() || undefined });
    }
    if (kindOf(col) === "button") {
      const can = columns.filter((c) => typed(c) && !["relation"].includes(c.type) && kindOf(c) !== "files");
      const sets = (col.sets ?? []).map((x) => ({ ...x })), list = el("div", { className: "dbsets" });
      if (!sets.length) sets.push({ prop: (can.find((c) => isStatus(c)) ?? can.find((c) => c.type === "checkbox") ?? can.at(-1)).id, value: null });
      const draw = () => list.replaceChildren(el("span", { className: "label", text: "When it is pressed, set" }), ...sets.map((x, i) => {
        const c = can.find((k) => k.id === x.prop);
        const which = pick("Column", [...(c ? [] : [[x.prop, "A deleted column"]]), ...can.map((k) => [k.id, k.name])], x.prop, () => { Object.assign(x, { prop: which.value, value: null }); draw(); });
        const day = c?.type === "date" && el("label", { className: "dbboth" }, el("c-tick", { checked: Boolean(x.value?.today), label: "The day it is pressed", onchange: (e) => { x.value = e.currentTarget.checked ? { today: true } : null; draw(); } }), el("span", { text: "The day it is pressed" }));
        return el("div", { className: "dbset" }, which, day || null, c && !x.value?.today ? valueField(page, c, x.value ?? null, (v) => { x.value = v; }) : null,
          sets.length > 1 ? el("c-iconbutton", { icon: "x", size: "small", label: "Remove", onclick: () => { sets.splice(i, 1); draw(); } }) : null);
      }), el("c-button", { variant: "quiet", size: "small", icon: "plus", label: "Set another", disabled: sets.length >= 10, onclick: () => { sets.push({ prop: can[0].id, value: null }); draw(); } }));
      draw();
      more.push(list);
      read = () => ({ sets });
    }
    if (kindOf(col) === "number") {
      const format = pick("Format", FORMATS, col.format ?? ""), of = el("c-field", { label: "Full at", type: "number", value: String(col.whole ?? ""), placeholder: "100", hidden: !col.show });
      const show = pick("Show as", SHOWN, col.show ?? "", () => { of.hidden = !show.value; });
      more.push(format, show, of);
      read = () => ({ format: format.value || undefined, show: show.value || undefined, whole: show.value && Number(of.value) > 0 ? Number(of.value) : undefined });
    }
    if (col.type === "formula") {
      const others = columns.filter((c) => c.id !== col.id);
      const text = el("c-field", { label: "Formula", lines: 2, value: byName(col.formula ?? "", columns), placeholder: 'prop("Cost") * 2' });
      const put = pick("Put in a column", [["", ""], ...others.map((c) => [c.name, c.name])], "", () => {
        if (!put.value) return;
        const i = text.input, at = i.selectionEnd ?? text.value.length, add = `prop("${put.value}")`;
        text.value = text.value.slice(0, i.selectionStart ?? at) + add + text.value.slice(at);
        put.value = "";
        i.focus();
      });
      more.push(text, put);
      read = () => {
        const { text: kept, missing } = byId(text.value, columns);
        if (missing !== null) throw new Error(`No column is called "${missing}"`);
        return { formula: kept };
      };
    }
    if (col.type === "relation") {
      const list = tables(page);
      if (!list.length) { fail("There is no other table to link to yet"); return; }
      const named = (id) => list.find((t) => t.id === id)?.title || "Untitled";
      // the column that leads back, where there is one
      const back = col.back && await ask({ do: "db_read", page: col.target, inside: true }).then((d) => d.columns.find((c) => c.id === col.back && c.back === col.id && c.target === page), (e) => { fail(e); return null; });
      const theirs = el("c-field", { label: "Its name there", value: back?.name ?? named(page), maxlength: 80 });
      const both = el("c-tick", { checked: Boolean(back), label: "Show it in the other table too", onchange: () => say() }), words = el("span");
      const to = pick("Table", list.map((t) => [t.id, t.title || "Untitled"]), col.target ?? list[0].id, () => say());
      const say = () => { words.textContent = `Show it in ${named(to.value)} too`; theirs.hidden = !both.checked || Boolean(back && to.value === col.target); };
      say();
      more.push(to, el("label", { className: "dbboth" }, both, words), theirs);
      read = () => ({ target: to.value });
      beside = () => (!both.checked ? (col.back ? { there: false } : {}) : back && to.value === col.target ? {} : { there: theirs.value.trim() || named(page), back: columnId() });
    }
    if (col.type === "rollup") {
      if (!links.length) { fail("Add a column that links to another table first"); return; }
      const what = pick("Column", [], ""), way = pick("As", WAYS, col.fn ?? "count");
      const of = pick("Linked by", links.map((c) => [c.id, c.name]), col.relation ?? links[0].id, () => there().catch(fail));
      const there = async () => {
        const link = links.find((c) => c.id === of.value);
        const d = await ask({ do: "db_read", page: link.target, inside: true });
        what.options = d.columns.map((c) => ({ value: c.id, label: c.name }));
        what.value = d.columns.some((c) => c.id === col.prop) ? col.prop : "name";
      };
      try { await there(); } catch (e) { fail(e); return; }
      more.push(of, what, way);
      read = () => ({ relation: of.value, prop: what.value, fn: way.value });
    }
    const about = el("c-field", { label: "Description", lines: 2, value: col.about ?? "", maxlength: 500 });
    const save = async () => {
      wrong.hidden = true;
      let made;
      try {
        const { id, ...was } = col;
        const def = { ...was, ...read(), about: about.value.trim() || undefined, name: name.value.trim() || KINDS.find(([k]) => k === madeAs(col))[1] };
        made = id ?? columnId();
        await ask({ do: "db_edit", page, edits: [{ do: id ? "set_column" : "add_column", column: made, def, ...beside() }] });
      } catch (e) { wrong.failure = e; wrong.hidden = false; return; }
      p.close();
      done(made);
    };
    const body = el("form", { className: "dbfield", onsubmit: (e) => { e.preventDefault(); save(); }, onkeydown: (e) => { if (e.key === "Enter" && e.target.matches("input")) { e.preventDefault(); save(); } } },
      name, ...more, about, wrong, el("c-button", { label: col.id ? "Save" : "Add", onclick: save }));
    const p = await popover(anchor(), { label: col.id ? `Column ${col.name}` : "New column", body, className: "pages-pop" });
    name.input.focus();
    name.input.select();
  }
  // an option is chosen, then what is to become of it
  async function options(anchor, page, col, done) {
    const list = await picker();
    list(anchor(), { label: `Options of ${col.name}`, items: (col.options ?? []).map((o) => ({ value: o, label: o, mark: () => el("span", { className: `dbdot bg-${toneOf(col, o)}` }) })), none: "No options yet", onpick: async (o) => {
      const name = el("c-field", { label: "Name", value: o, maxlength: 80 }), i = col.options.indexOf(o);
      // (words, for a comma parts the options of a cell that has several)
      const named = () => name.value.replace(/,/g, " ").trim();
      const act = async (how, ...a) => { p.close(); if (await choice(page, col, how, o, ...a)) done(); };
      const tone = async (t) => {
        p.close();
        const { id, ...def } = col, { [o]: was, ...rest } = col.colours ?? {};
        try { await edit(page, [{ do: "set_column", column: id, def: { ...def, colours: t ? { ...rest, [o]: t } : rest } }]); } catch { return; } // `edit` said why
        done();
      };
      const p = await popover(anchor(), { label: o, className: "pages-pop", body: el("form", { className: "dbfield", onsubmit: (e) => { e.preventDefault(); if (named() && named() !== o) act("renamed", named()); else p.close(); } },
        name, el("c-tones", { label: "Colour", kind: "behind", value: col.colours?.[o] ?? "", onchange: (e) => tone(e.detail) }),
        el("div", { className: "dboption" },
          el("c-button", { variant: "quiet", size: "small", label: "Move up", disabled: i === 0, onclick: () => act("placed", -1) }),
          el("c-button", { variant: "quiet", size: "small", label: "Move down", disabled: i === col.options.length - 1, onclick: () => act("placed", 1) }),
          el("c-button", { variant: "quiet", size: "small", label: "Delete", onclick: () => act("removed") }),
          el("c-button", { size: "small", type: "submit", label: "Save" }))) });
    } });
  }
  return {
    panel, options,
    // `anchor()`: the button now, for the table is drawn again meanwhile
    add: (anchor, page, columns, done) => menu(anchor(), KINDS.map(([type, label, icon]) => ({ label, icon, onpick: () => panel(anchor, page, { ...startOf(type), name: "" }, columns, done) })), { label: "New column" }),
    // sorted: null, "up" or "down"; filter: one on it; more: what else can be done with it in this view
    change: (anchor, page, col, columns, { sorted, sort, filter, done, more = [] }) => menu(anchor(), [
      ...(col.id === "name" || col.unknown ? [] : [{ label: "Change", icon: "pen", onpick: () => panel(anchor, page, col, columns, done) },
        ...(becomes(col).length ? [{ label: "Turn into", icon: "swap", onpick: () => menu(anchor(), KINDS.filter(([k]) => becomes(col).includes(k)).map(([k, label, icon]) => ({ label, icon, onpick: () => turn(page, col, startOf(k), label, done) })), { label: `Turn ${col.name} into` }) }] : []),
        ...(["select", "choices"].includes(kindOf(col)) ? [{ label: "Options", icon: "label", onpick: () => options(anchor, page, col, done) }] : []), "-"]),
      { label: "Sort up", hint: "A to Z", checked: sorted === "up", onpick: () => sort(sorted === "up" ? null : "up") },
      { label: "Sort down", hint: "Z to A", checked: sorted === "down", onpick: () => sort(sorted === "down" ? null : "down") },
      ...(filter && !col.unknown && !isWriter(col) ? [{ label: "Filter", icon: "filter", onpick: filter }] : []),
      ...(more.length ? ["-", ...more] : []),
      ...(col.id === "name" ? [] : ["-", { label: "Delete", icon: "trash", danger: true, onpick: async () => {
        try { await edit(page, [{ do: "remove_column", column: col.id }]); } catch { return; } // `edit` said why
        done();
        toast(`${col.name} is in Deleted`, "", () => edit(page, [{ do: "put_back_column", column: col.id }]).then(done, () => null)); // `edit` said why
      } }])], { label: col.name }),
  };
}
