// A table's columns, made and changed where they are pressed: the kinds as a
// menu, and what a kind needs in a small panel. A formula is written with the
// names of columns and kept with their ids, so a new name breaks none
"use strict";

export const KINDS = [["text", "Text", "menu"], ["number", "Number", "all"], ["select", "Select", "label"], ["date", "Date", "clock"], ["checkbox", "Checkbox", "ok"],
  ["formula", "Formula", "code"], ["relation", "Link to another table", "link"], ["rollup", "Sum of linked rows", "team"]];
const WAYS = [["count", "How many"], ["sum", "Sum"], ["min", "Smallest"], ["max", "Largest"], ["list", "List them"]];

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

// ask: the `pages` command; tables(): [{ id, title }] there are; edit(page, edits)
export function fields({ ask, fail, el, menu, popover, edit, tables, toast }) {
  // the panel of a new column (`col` without an id) or of one that is there
  async function panel(anchor, page, col, columns, done) {
    const name = el("c-field", { label: "Name", value: col.name ?? "", maxlength: 80 });
    const wrong = el("c-notice", { tone: "warn", hidden: true });
    const pick = (label, list, value, change) => { const s = el("c-select", { label, options: list.map(([v, t]) => ({ value: v, label: t })), value }); if (change) s.addEventListener("change", change); return s; };
    const more = [], links = columns.filter((c) => c.type === "relation");
    // what each kind keeps besides its name, as it stands in the panel
    let read = () => ({});
    if (col.type === "select") {
      const list = el("c-field", { label: "Options, one on each line", lines: 5, value: (col.options ?? []).join("\n") });
      more.push(list);
      read = () => ({ options: optionsOf(list.value) });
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
      const list = tables();
      if (!list.length) { fail("There is no other table to link to yet"); return; }
      const to = pick("Table", list.map((t) => [t.id, t.title || "Untitled"]), col.target ?? list[0].id);
      more.push(to);
      read = () => ({ target: to.value });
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
    const save = async () => {
      wrong.hidden = true;
      try {
        const { id, ...was } = col;
        const def = { ...was, ...read(), name: name.value.trim() || KINDS.find(([k]) => k === col.type)[1] };
        await ask({ do: "db_edit", page, edits: [{ do: id ? "set_column" : "add_column", column: id ?? columnId(), def }] });
      } catch (e) { wrong.failure = e; wrong.hidden = false; return; }
      p.close();
      done();
    };
    const body = el("form", { className: "dbfield", onsubmit: (e) => { e.preventDefault(); save(); }, onkeydown: (e) => { if (e.key === "Enter" && e.target.matches("input")) { e.preventDefault(); save(); } } },
      name, ...more, wrong, el("c-button", { label: col.id ? "Save" : "Add", onclick: save }));
    const p = await popover(anchor(), { label: col.id ? `Column ${col.name}` : "New column", body, className: "pages-pop" });
    name.input.focus();
    name.input.select();
  }
  return {
    panel,
    // `anchor()`: the button now, for the table is drawn again meanwhile
    add: (anchor, page, columns, done) => menu(anchor(), KINDS.map(([type, label, icon]) => ({ label, icon, onpick: () => panel(anchor, page, { type, name: "" }, columns, done) })), { label: "New column" }),
    // sorted: null, "up" or "down"
    change: (anchor, page, col, columns, { sorted, sort, done }) => menu(anchor(), [
      ...(col.id === "name" ? [] : [{ label: ["select", "formula", "relation", "rollup"].includes(col.type) ? "Change" : "Rename", icon: "pen", onpick: () => panel(anchor, page, col, columns, done) }, "-"]),
      { label: "Sort up", hint: "A to Z", checked: sorted === "up", onpick: () => sort(sorted === "up" ? null : "up") },
      { label: "Sort down", hint: "Z to A", checked: sorted === "down", onpick: () => sort(sorted === "down" ? null : "down") },
      ...(col.id === "name" ? [] : ["-", { label: "Delete", icon: "trash", danger: true, onpick: async () => {
        try { await edit(page, [{ do: "remove_column", column: col.id }]); } catch { return; } // `edit` said why
        done();
        toast(`${col.name} is in Deleted`, "", () => edit(page, [{ do: "put_back_column", column: col.id }]).then(done, () => null)); // `edit` said why
      } }])], { label: col.name }),
  };
}
