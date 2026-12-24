// Pages (docs/design/pages.md, Editor): the page tree as the left sidebar
// (Private, one section per space, Shared with me) and the page beside it:
// a title and a list of blocks, each one short run of text in an editable
// element of its own. The window holds a mirror of the open page; every edit
// is applied to it at once and sent to the app in one `pages` command per
// animation frame. Nothing here holds a key or a document: the app does
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { ready as photosReady, screenUrl, tileUrl } from "../photos/photos.js";
import { invoke, go, fail, $, phone } from "../../app.js";
import { currentSpace } from "../../space.js";

const ask = (action) => invoke("pages", { action });

// the block kinds the slash menu offers, and the Markdown shortcut typed for each
export const KINDS = [
  { type: "text", label: "Text", hint: "" },
  { type: "h1", label: "Heading 1", hint: "# " },
  { type: "h2", label: "Heading 2", hint: "## " },
  { type: "h3", label: "Heading 3", hint: "### " },
  { type: "bullet", label: "Bulleted list", hint: "- " },
  { type: "number", label: "Numbered list", hint: "1. " },
  { type: "todo", label: "To-do", hint: "[] " },
  { type: "quote", label: "Quote", hint: "> " },
  { type: "code", label: "Code", hint: "```" },
  { type: "divider", label: "Divider", hint: "---" },
  { type: "file", label: "File from Files", hint: "" },
  { type: "photo", label: "Photo from Photos", hint: "" },
  { type: "pagelink", label: "Link to page", hint: "" },
  { type: "toc", label: "Table of contents", hint: "" },
  { type: "callout", label: "Callout", hint: "" },
];

// "## title" typed at the start of a block: its kind and what is left
export function shortcut(text) {
  for (const k of KINDS) {
    if (!k.hint || k.type === "divider") continue;
    if (text.startsWith(k.hint) && (k.type !== "code" || text === k.hint)) return { type: k.type, rest: text.slice(k.hint.length) };
  }
  if (/^\d+\. /.test(text)) return { type: "number", rest: text.replace(/^\d+\. /, "") };
  if (text === "---") return { type: "divider", rest: "" };
  return null;
}

// Edits wait here until the command has kept them: one leaves the queue only when its call
// answered, so a call that fails (locked, a full disk) loses none. What is typed meanwhile
// joins the end, and the order is the order typed. The screen says "not saved" until they are
let queue = [];
let running = null;
let retryTimer = null;
let notSaved = null;
let shown = null;
// edits not yet kept: waiting in the queue, on their way, or waiting to be tried again
function waiting() { return queue.length > 0 || running !== null || retryTimer !== null || notSaved !== null; }

function send(edit) {
  queue.push({ page: shown, edit });
  if (!running && !retryTimer) requestAnimationFrame(flush);
}

// the window of "not saved yet", while edits wait on a failed call
function showUnsaved() {
  for (const x of document.querySelectorAll(".punsaved")) x.remove();
  const root = document.querySelector(".pages-screen");
  if (notSaved === null || !root) return;
  root.append(el("div", { className: "punsaved", role: "alert", text: `These changes are not saved yet (${notSaved}). Trying again…` }));
}

// Sends what waits, one page's edits at a time, and resolves when the queue is empty or a call failed (retried in a moment)
function flush() {
  if (running) return running;
  const mine = (async () => {
    while (queue.length) {
      const page = queue[0].page;
      let n = 0;
      while (n < queue.length && queue[n].page === page) n++;
      const edits = queue.slice(0, n).map((q) => q.edit);
      try { await ask({ do: "edit", page, edits }); } catch (e) {
        // an edit the command refuses (a block that is not there, a type it does not know) is not kept by
        // trying again: it is dropped, said, and the page drawn again from what the command holds, so that
        // the edits typed after it are not stuck behind it. What waits and tries again is what could not
        // be kept (locked, the disk)
        if (!/^(locked|Pages is busy|could not keep the change)/.test(String(e))) {
          queue.splice(0, n);
          fail(e);
          if (!queue.length && notSaved === null && shown === page) go("pages", { page });
          continue;
        }
        notSaved = String(e);
        showUnsaved();
        retryTimer ??= setTimeout(() => { retryTimer = null; flush(); }, 2000);
        return;
      }
      // kept: these leave the queue, and what came after them stays
      queue.splice(0, n);
    }
    if (notSaved !== null) { notSaved = null; showUnsaved(); }
  })();
  running = mine;
  // cleared once it has settled, never before `running` is set (an empty queue settles at once)
  mine.finally(() => { if (running === mine) running = null; });
  return mine;
}

// ---- databases: the table view ----

const COLUMN_TYPES = [["text", "Text"], ["number", "Number"], ["checkbox", "Checkbox"], ["select", "Select"], ["date", "Date"], ["formula", "Formula"], ["relation", "Relation"], ["rollup", "Rollup"]];
const newId = () => crypto.randomUUID().replace(/-/g, "").slice(0, 12);
const dayOf = (c) => (c && c.date != null ? new Date(c.date).toISOString().slice(0, 10) : "");

async function dbEdit(page, edits) {
  try { await ask({ do: "db_edit", page, edits }); } catch (e) { fail(e); throw e; }
}

function cellInput(page, col, row, state) {
  const cell = row.cells[col.id];
  if (col.type === "rollup") return el("span", { className: "dbval", text: Array.isArray(cell) ? cell.join(", ") : cell == null ? "" : String(cell) });
  if (col.type === "relation") {
    // the other database's rows, any number of them chosen
    const s = el("select", { multiple: true, ariaLabel: col.name, className: "dbrel",
      onchange: () => {
        const value = [...s.selectedOptions].map((o) => o.value);
        row.cells[col.id] = value;
        dbEdit(page, [{ do: "set_cell", row: row.id, prop: col.id, value }]).catch(() => {});
      } },
    ...(state.options?.[col.id] ?? []).map((o) => el("option", { value: o.id, text: o.name || "Untitled", selected: (cell ?? []).includes(o.id) })));
    return s;
  }
  const save = (value) => { row.cells[col.id] = value; dbEdit(page, [{ do: "set_cell", row: row.id, prop: col.id, value }]).catch(() => {}); };
  if (col.type === "formula") return el("span", { className: "dbval", text: cell == null ? "" : String(cell?.date != null ? dayOf(cell) : cell) });
  if (col.type === "checkbox") return el("input", { type: "checkbox", checked: Boolean(cell), ariaLabel: col.name, onchange: (e) => save(e.target.checked) });
  if (col.type === "select") {
    const s = el("select", { ariaLabel: col.name, onchange: () => save(s.value || null) }, el("option", { value: "", text: "" }),
      ...(col.options ?? []).map((o) => el("option", { value: o, text: o })));
    s.value = cell ?? "";
    return s;
  }
  const kind = col.type === "number" ? "number" : col.type === "date" ? "date" : "text";
  const i = el("input", { type: kind, ariaLabel: col.name, value: kind === "date" ? dayOf(cell) : (cell ?? ""),
    onchange: () => {
      const v = i.value;
      save(v === "" ? null : kind === "number" ? Number(v) : kind === "date" ? { date: Date.parse(`${v}T00:00:00Z`) } : v);
    } });
  return i;
}

async function databaseView(page, spaces) {
  const state = { sort: null, find: "", mode: "table" };
  const holder = el("div", { className: "dbwrap" });
  const draw = async () => {
    const d = await ask({ do: "db_read", page, sort: state.sort, find: state.find, group: state.mode === "board" ? state.group : undefined });
    state.options = d.options ?? {};
    shown = page;
    const head = el("tr", {}, ...d.columns.map((c) => el("th", { scope: "col" },
      el("button", { type: "button", className: "dbsort", title: "Sort",
        onclick: () => { state.sort = state.sort?.prop === c.id && !state.sort.descending ? { prop: c.id, descending: true } : { prop: c.id, descending: false }; draw(); } },
      c.name, state.sort?.prop === c.id ? el("span", { className: "arrow", text: state.sort.descending ? "↓" : "↑", ariaHidden: "true" }) : null),
      c.id === "name" ? null : el("button", { type: "button", className: "dbx", ariaLabel: `Remove ${c.name}`, onclick: async () => { await dbEdit(page, [{ do: "remove_column", column: c.id }]); draw(); } }, icon("x", 12)))),
    el("th", {}, el("button", { type: "button", className: "plain-btn", onclick: () => addColumn(page, d.columns, draw) }, icon("plus", 14), "Column")));
    const body = d.rows.map((r) => el("tr", {}, ...d.columns.map((c) => el("td", {}, cellInput(page, c, r, state))),
      el("td", {}, el("button", { type: "button", className: "dbx", ariaLabel: "Delete row", onclick: async () => { await dbEdit(page, [{ do: "delete_row", row: r.id }]); draw(); } }, icon("trash", 14)))));
    const selects = d.columns.filter((c) => c.type === "select");
    if (state.mode === "board" && !state.group) { state.group = selects[0]?.id; if (state.group) return draw(); state.mode = "table"; }
    const board = state.mode === "board" ? boardView(page, d, state, draw)
      : state.mode === "list" ? listView(page, d, draw)
        : state.mode === "gallery" ? galleryView(page, d, draw)
          : state.mode === "calendar" ? calendarView(page, d, state, draw)
            : state.mode === "timeline" ? timelineView(page, d, draw) : null;
    holder.replaceChildren(
      el("div", { className: "dbbar" },
        el("span", { className: "dbmodes", role: "group", ariaLabel: "View" },
          ...[["table", "Table"], ["board", "Board"], ["list", "List"], ["gallery", "Gallery"], ["calendar", "Calendar"], ["timeline", "Timeline"]].map(([m, t]) => el("button", { type: "button", className: "plain-btn", ariaPressed: String(state.mode === m),
            title: m === "board" && !selects.length ? "Add a Select column to group a board by" : (m === "calendar" || m === "timeline") && !d.columns.some((c) => c.type === "date") ? "Add a Date column to place rows in time" : t,
            disabled: (m === "board" && !selects.length) || ((m === "calendar" || m === "timeline") && !d.columns.some((c) => c.type === "date")),
            onclick: () => { state.mode = m; draw(); } }, t))),
        el("input", { type: "search", className: "dbfind", placeholder: "Search rows", ariaLabel: "Search rows", value: state.find,
          oninput: (e) => { state.find = e.target.value; clearTimeout(state.t); state.t = setTimeout(draw, 200); } }),
        el("button", { type: "button", className: "plain-btn", onclick: async () => { await dbEdit(page, [{ do: "add_row", row: newId() }]); draw(); } }, icon("plus", 14), "New row")),
      board ?? el("div", { className: "dbscroll" }, el("table", { className: "dbtable" }, el("thead", {}, head), el("tbody", {}, ...body))),
      ...(d.rows.length ? [] : [el("div", { className: "empty", text: state.find ? "No row matches" : "No rows yet" })]));
    return d;
  };
  const d = await draw();
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title", dataset: { placeholder: "Untitled" }, textContent: d.title,
    oninput: () => { send({ do: "set_title", page, title: plain(title) }); const n = tree.find((x) => x.id === page); if (n) { n.title = plain(title); document.querySelector(".pt.on .label").textContent = n.title || "Untitled"; } } });
  const node = tree.find((n) => n.id === page);
  const where = spaces.find((s) => s.id === node?.section)?.title ?? { private: "Private", shared: "Shared with me" }[node?.section] ?? "";
  return el("article", { className: "pbody pwide" }, el("div", { className: "crumbs" }, el("span", { text: where }),
    el("span", { className: "crumb-acts" },
      el("button", { type: "button", className: "plain-btn", onclick: () => movePage(page) }, icon("folder", 14), "Move"),
      el("button", { type: "button", className: "plain-btn", onclick: () => deletePage(page) }, icon("trash", 14), "Delete"))),
  iconPicker(page, d.icon ?? ""), title, holder);
}

const openRow = (page, d, r, redraw) => {
  const body = el("div", { className: "dbform" }, ...d.columns.map((c) => el("label", { className: "rowfield" }, el("span", { text: c.name }), cellInput(page, c, r, { options: d.options }))));
  const p = popup({ title: r.cells.name || "Untitled", className: "pages-pop", body, onclose: redraw });
  return p;
};

// the list: one line a row, its Name and its other cells beside it
function listView(page, d, redraw) {
  const rest = d.columns.filter((c) => c.id !== "name");
  const show = (c, v) => (v == null || v === "" ? "" : c.type === "checkbox" ? (v ? "✓" : "") : c.type === "date" ? dayOf(v) : String(v));
  return el("div", { className: "dblist" }, ...d.rows.map((r) => el("button", { type: "button", className: "dbrow", onclick: () => openRow(page, d, r, redraw) },
    el("b", { text: r.cells.name || "Untitled" }), (() => { const t = rest.map((c) => show(c, r.cells[c.id])).filter(Boolean).join(" · "); return el("span", { className: "rest", text: t, title: t }); })())));
}

// the gallery: a card a row, its first few cells on it
function galleryView(page, d, redraw) {
  const rest = d.columns.filter((c) => c.id !== "name").slice(0, 3);
  return el("div", { className: "gallery" }, ...d.rows.map((r) => el("button", { type: "button", className: "gcard", onclick: () => openRow(page, d, r, redraw) },
    el("b", { text: r.cells.name || "Untitled" }),
    ...rest.map((c) => el("span", { className: "gline" }, el("i", { text: c.name }), c.type === "date" ? dayOf(r.cells[c.id]) : String(r.cells[c.id] ?? ""))))));
}

// the calendar: a month, each row on the day of its Date column
function calendarView(page, d, state, redraw) {
  const col = d.columns.find((c) => c.id === state.dateCol && c.type === "date") ?? d.columns.find((c) => c.type === "date");
  state.dateCol = col.id;
  state.month ??= new Date().toISOString().slice(0, 7);
  const [yr, mo] = state.month.split("-").map(Number);
  const first = new Date(Date.UTC(yr, mo - 1, 1));
  const days = new Date(Date.UTC(yr, mo, 0)).getUTCDate();
  const lead = (first.getUTCDay() + 6) % 7;
  const step = (n) => { const x = new Date(Date.UTC(yr, mo - 1 + n, 1)); state.month = x.toISOString().slice(0, 7); redraw(); };
  const on = (day) => d.rows.filter((r) => dayOf(r.cells[col.id]) === `${state.month}-${String(day).padStart(2, "0")}`);
  const cells = [...Array(lead).fill(null), ...Array.from({ length: days }, (_, i) => i + 1)];
  // whole weeks: the last one is filled out, or the grid's lines show through where days are missing
  while (cells.length % 7) cells.push(null);
  return el("div", { className: "cal" },
    el("div", { className: "calbar" },
      el("button", { type: "button", className: "plain-btn", ariaLabel: "Previous month", onclick: () => step(-1) }, "‹"),
      el("b", { text: first.toLocaleString(undefined, { month: "long", year: "numeric", timeZone: "UTC" }) }),
      el("button", { type: "button", className: "plain-btn", ariaLabel: "Next month", onclick: () => step(1) }, "›")),
    el("div", { className: "calgrid" },
      ...["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((n) => el("div", { className: "calh", text: n })),
      ...cells.map((day) => day === null ? el("div", { className: "calday blank" }) : el("div", { className: `calday${on(day).length ? " has" : ""}` },
        el("button", { type: "button", className: "calnum", ariaLabel: `Add a row on day ${day}`, text: String(day),
          onclick: async () => {
            const id = newId();
            await dbEdit(page, [{ do: "add_row", row: id }, { do: "set_cell", row: id, prop: col.id, value: { date: Date.UTC(yr, mo - 1, day) } }]);
            redraw();
          } }),
        ...on(day).map((r) => el("button", { type: "button", className: "calrow", text: r.cells.name || "Untitled", title: r.cells.name || "Untitled", onclick: () => openRow(page, d, r, redraw) }))))));
}

// the timeline: a bar a row, from its first Date column to its second (or a day)
function timelineView(page, d, redraw) {
  const dates = d.columns.filter((c) => c.type === "date");
  const [from, to] = [dates[0], dates[1] ?? dates[0]];
  const DAY = 86_400_000, PX = 32;
  const spans = d.rows.map((r) => {
    const a = r.cells[from.id]?.date;
    const b = r.cells[to.id]?.date ?? a;
    return a == null ? { r, none: true } : { r, a: Math.min(a, b ?? a), b: Math.max(a, b ?? a) };
  });
  const dated = spans.filter((s) => !s.none);
  if (!dated.length) return el("div", { className: "empty", text: `Give a row a ${from.name} date to place it` });
  const lo = Math.min(...dated.map((s) => s.a)) - 2 * DAY;
  const hi = Math.max(...dated.map((s) => s.b)) + 3 * DAY;
  const days = Math.min(Math.round((hi - lo) / DAY), 2000);
  const ticks = Array.from({ length: days }, (_, i) => new Date(lo + i * DAY)).filter((t) => t.getUTCDate() === 1 || t.getTime() === lo);
  return el("div", { className: "tl" },
    el("div", { className: "tlhead", style: `width:${days * PX}px` },
      ...ticks.map((t) => el("span", { className: "tltick", style: `left:${Math.round((t.getTime() - lo) / DAY) * PX}px`, text: t.toLocaleDateString(undefined, { month: "short", year: "numeric", timeZone: "UTC" }) }))),
    ...dated.map(({ r, a, b }) => el("div", { className: "tlrow", style: `width:${days * PX}px` },
      el("button", { type: "button", className: "tlbar", title: `${dayOf({ date: a })} to ${dayOf({ date: b })}`,
        style: `left:${Math.round((a - lo) / DAY) * PX}px;width:${(Math.round((b - a) / DAY) + 1) * PX}px`, onclick: () => openRow(page, d, r, redraw) },
      ),
      // the name beside its bar: a one-day bar is too small to hold it
      el("span", { className: "tllabel", style: `left:${(Math.round((b - lo) / DAY) + 1) * PX + 6}px`, text: r.cells.name || "Untitled" }))),
    ...(spans.some((s) => s.none) ? [el("p", { className: "tlnone", text: `${spans.filter((s) => s.none).length} row(s) have no ${from.name} date and are not shown` })] : []));
}

// the board: a column for each value of the Select column, a card for each row; a card moves by its own menu
function boardView(page, d, state, redraw) {
  const col = d.columns.find((c) => c.id === state.group);
  const byId = new Map(d.rows.map((r) => [r.id, r]));
  const keys = [...(col.options ?? []), null];
  const lanes = keys.map((k) => ({ key: k, rows: (d.groups.find((g) => (g.key ?? null) === k)?.rows ?? []) }));
  const move = async (row, value) => { await dbEdit(page, [{ do: "set_cell", row, prop: col.id, value }]); redraw(); };
  return el("div", { className: "board" },
    el("label", { className: "boardby" }, "Group by ", el("select", { ariaLabel: "Group by", onchange: (e) => { state.group = e.target.value; redraw(); } },
      ...d.columns.filter((c) => c.type === "select").map((c) => el("option", { value: c.id, text: c.name, selected: c.id === state.group })))),
    el("div", { className: "lanes" }, ...lanes.map((l) => el("section", { className: "lane", ariaLabel: l.key ?? "No value" },
      el("h3", { text: l.key ?? "No value" }),
      ...l.rows.map((id) => {
        const r = byId.get(id);
        const s = el("select", { ariaLabel: "Move card", onchange: () => move(id, s.value || null) }, el("option", { value: "", text: "No value" }),
          ...(col.options ?? []).map((o) => el("option", { value: o, text: o })));
        s.value = r.cells[col.id] ?? "";
        return el("div", { className: "card-b" }, el("b", { text: r.cells.name || "Untitled" }), s);
      }),
      el("button", { type: "button", className: "plain-btn", onclick: async () => {
        const id = newId();
        await dbEdit(page, [{ do: "add_row", row: id }, ...(l.key ? [{ do: "set_cell", row: id, prop: col.id, value: l.key }] : [])]);
        redraw();
      } }, icon("plus", 14), "New")))));
}

function addColumn(page, columns, redraw) {
  const name = el("input", { type: "text", ariaLabel: "Column name", placeholder: "Name", maxLength: 80, autofocus: true });
  const type = el("select", { ariaLabel: "Type" }, ...COLUMN_TYPES.map(([v, t]) => el("option", { value: v, text: t })));
  const formula = el("input", { type: "text", ariaLabel: "Formula", placeholder: 'prop("cost") * 2', hidden: true });
  const options = el("input", { type: "text", ariaLabel: "Options", placeholder: "Options, comma separated", hidden: true });
  const target = el("select", { ariaLabel: "Database", hidden: true }, ...tree.filter((n) => n.kind === "database").map((n) => el("option", { value: n.id, text: n.title || "Untitled" })));
  const through = el("select", { ariaLabel: "Relation", hidden: true }, ...columns.filter((c) => c.type === "relation").map((c) => el("option", { value: c.id, text: c.name })));
  const prop = el("input", { type: "text", ariaLabel: "Column id to read", placeholder: "Column id to read (name for the Name column)", value: "name", hidden: true });
  const fn = el("select", { ariaLabel: "Roll up as", hidden: true }, ...["count", "sum", "min", "max", "list"].map((f) => el("option", { value: f, text: f })));
  type.onchange = () => {
    formula.hidden = type.value !== "formula"; options.hidden = type.value !== "select";
    target.hidden = type.value !== "relation";
    for (const x of [through, prop, fn]) x.hidden = type.value !== "rollup";
  };
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const make = el("button", { type: "button", className: "c-btn primary", text: "Add column", onclick: async () => {
    const def = { name: name.value.trim(), type: type.value };
    if (type.value === "formula") def.formula = formula.value;
    if (type.value === "relation") def.target = target.value;
    if (type.value === "rollup") Object.assign(def, { relation: through.value, prop: prop.value.trim(), fn: fn.value });
    if (type.value === "select") def.options = options.value.split(",").map((o) => o.trim()).filter(Boolean);
    try { await ask({ do: "db_edit", page, edits: [{ do: "add_column", column: `c${newId()}`, def }] }); p.close(); redraw(); }
    catch (e) { problem.text = String(e); problem.hidden = false; }
  } });
  const p = popup({ title: "New column", className: "pages-pop small", body: el("div", { className: "dbform" }, name, type, formula, options, target, through, prop, fn, problem),
    foot: [el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), make] });
}

const PRIVATE_SECTION = "private";
const SECTIONS = [["private", "Private"], ["space", null], ["shared", "Shared with me"]];

let tree = [];
// kept files this build could not read, set aside by the app: said under the tree
let unreadable = [];
// the pages deleted and not yet deleted for good (each with what is under it): they can come back
let trash = [];
// what the app could not take from another device's objects, said under the tree
let problems = [];
let shortcuts = true;
let open = new Set();

function childrenOf(parent, section) {
  return tree.filter((n) => (n.parent ?? null) === parent && (parent !== null || n.section === section));
}

function sideRow(n, depth, page, redraw) {
  const kids = childrenOf(n.id, n.section);
  const isOpen = open.has(n.id);
  const row = el("div", { className: `pt${n.id === page ? " on" : ""}`, role: "treeitem", draggable: n.section !== "shared",
    ondragstart: (e) => { e.dataTransfer.setData("text/x-commonty-page", n.id); e.dataTransfer.effectAllowed = "move"; },
    ondragover: (e) => { if (e.dataTransfer.types.includes("text/x-commonty-page")) { e.preventDefault(); row.classList.add("over"); } },
    ondragleave: () => row.classList.remove("over"),
    ondrop: async (e) => {
      row.classList.remove("over");
      const id = e.dataTransfer.getData("text/x-commonty-page");
      if (!id || id === n.id) return;
      e.preventDefault();
      try { await ask({ do: "move_page", page: id, parent: n.id }); open.add(n.id); go("pages", { page }); } catch (err) { fail(err); }
    }, ariaLevel: String(depth + 1),
    ariaExpanded: kids.length ? String(isOpen) : undefined, ariaCurrent: n.id === page ? "page" : undefined },
  el("button", { type: "button", className: "twist", ariaLabel: isOpen ? "Collapse" : "Expand", hidden: !kids.length,
    onclick: () => { isOpen ? open.delete(n.id) : open.add(n.id); redraw(); } }, icon("back", 14)),
  el("button", { type: "button", className: "ptname", style: `--depth:${depth}`, onclick: () => go("pages", { page: n.id }) },
    n.icon ? el("span", { className: "emoji", text: n.icon, ariaHidden: "true" }) : icon(n.kind === "database" ? "all" : "file", 16), el("span", { className: "label", text: n.title || "Untitled", title: n.title || "Untitled" })),
  el("button", { type: "button", className: "ptadd", ariaLabel: `Add a page inside ${n.title || "Untitled"}`,
    onclick: () => newPage(n.id, n.section) }, icon("plus", 14)));
  return [row, ...(isOpen ? kids.flatMap((k) => sideRow(k, depth + 1, page, redraw)) : [])];
}

async function newPage(parent, section, kind = "page") {
  try {
    const r = await ask({ do: "add_page", parent, section, kind });
    open.add(parent);
    go("pages", { page: r.id, focus: true });
  } catch (e) { fail(e); }
}

function sidebar(page, spaces) {
  const nav = el("nav", { className: "side pages-side", ariaLabel: "Pages" });
  const draw = () => {
    const parts = [];
    // in a shared space the sidebar holds that space's pages alone, never the person's own
    const here = currentSpace();
    const inSpace = Boolean(here?.id);
    for (const [key, name] of inSpace ? [["space", null]] : SECTIONS) {
      const groups = key === "space" ? (inSpace ? [[here.id, here.title]] : spaces.map((s) => [s.id, s.title])) : [[key, name]];
      for (const [section, title] of groups) {
        const top = childrenOf(null, section);
        if (key === "shared" && !top.length) continue;
        parts.push(el("div", { className: "pgroup" },
          el("div", { className: "pghead",
            ondragover: (e) => { if (key !== "shared" && e.dataTransfer.types.includes("text/x-commonty-page")) e.preventDefault(); },
            ondrop: async (e) => {
              const id = e.dataTransfer.getData("text/x-commonty-page");
              const n = tree.find((x) => x.id === id);
              if (!id || key === "shared" || !n || n.section !== section) return;
              e.preventDefault();
              try { await ask({ do: "move_page", page: id }); go("pages", { page }); } catch (err) { fail(err); }
            } }, el("span", { text: title }),
            key === "shared" || inSpace ? null : el("span", { className: "pgacts" },
              el("button", { type: "button", className: "ptadd shown", ariaLabel: `New database in ${title}`, title: "New database",
                onclick: () => newPage(null, section, "database") }, icon("all", 14)),
              el("button", { type: "button", className: "ptadd shown", ariaLabel: `New page in ${title}`, title: "New page",
                onclick: () => newPage(null, section) }, icon("plus", 14)))),
          el("div", { role: "tree", ariaLabel: title },
            ...(top.length ? top.flatMap((n) => sideRow(n, 0, page, draw)) : [el("span", { className: "none", text: inSpace ? "Pages in a shared space are not available yet" : "No pages yet" })]))));
      }
    }
    // deleted pages: back where they were, or deleted for good
    const bin = trash.length ? [el("details", { className: "ptrash" },
      el("summary", { text: `Trash (${trash.length})` }),
      ...trash.map((t) => el("div", { className: "ptrashrow" },
        el("span", { className: "label", text: t.title || "Untitled", title: t.title || "Untitled" }),
        el("button", { type: "button", className: "plain-btn", ariaLabel: `Restore ${t.title || "Untitled"}`, onclick: async () => {
          try { await ask({ do: "restore_page", page: t.id }); go("pages", { page: t.id }); } catch (e) { fail(e); }
        } }, "Restore"),
        el("button", { type: "button", className: "plain-btn", ariaLabel: `Delete ${t.title || "Untitled"} for good`, onclick: () => confirmPopup({
          title: "Delete for good", text: `Delete "${t.title || "Untitled"}" and the pages inside it for good? This cannot be undone.`, yes: "Delete for good",
          onyes: async () => { try { await ask({ do: "purge_page", page: t.id }); } catch (e) { fail(e); throw e; } go("pages", { page }); } }) }, "Delete for good"))),
      el("button", { type: "button", className: "plain-btn", onclick: () => confirmPopup({
        title: "Empty the trash", text: "Delete everything in the trash for good? This cannot be undone.", yes: "Empty the trash",
        onyes: async () => { try { await ask({ do: "empty_trash" }); } catch (e) { fail(e); throw e; } go("pages", { page }); } }) }, "Empty the trash"))] : [];
    const lost = unreadable.length ? [el("div", { className: "plost", role: "alert" },
      el("b", { text: "Something kept on this device could not be read" }),
      el("p", { text: "Pages started without it. It is kept aside, not deleted, and nothing was written over it." }),
      ...unreadable.map((t) => el("p", { className: "plostwhat", text: t })))] : [];
    const said = problems.length ? [el("details", { className: "psaid" },
      el("summary", { text: `${problems.length} change${problems.length === 1 ? "" : "s"} from another device could not be taken` }),
      ...problems.map((t) => el("p", { text: t })))] : [];
    nav.replaceChildren(...parts, ...(inSpace ? [] : [importer(PRIVATE_SECTION)]), ...bin, ...lost, ...said);
  };
  draw();
  return nav;
}

// a page saved as a file: Markdown, the person's to keep
async function exportPage(page, format = "markdown") {
  try {
    const r = await ask({ do: "export", page, format });
    const blob = r.base64 !== undefined
      ? new Blob([Uint8Array.from(atob(r.base64), (c) => c.charCodeAt(0))], { type: "application/pdf" })
      : new Blob([r.text], { type: format === "html" ? "text/html" : "text/markdown" });
    const url = URL.createObjectURL(blob);
    const a = el("a", { href: url, download: r.name });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
  } catch (e) { fail(e); }
}

async function copyPage(page) {
  try { go("pages", { page: (await ask({ do: "duplicate", page })).id }); } catch (e) { fail(e); }
}

// the page's icon: an emoji the person types, kept with the page
function iconPicker(page, current) {
  const field = el("input", { className: "picon", value: current, maxLength: 8, placeholder: "☺", ariaLabel: "Page icon", autocomplete: "off",
    onchange: () => {
      const v = field.value.trim();
      const n = tree.find((x) => x.id === page);
      if (n) n.icon = v;
      send({ do: "set_icon", icon: v });
      const row = document.querySelector(".pt.on .ptname");
      if (row) row.firstChild.replaceWith(v ? el("span", { className: "emoji", text: v, ariaHidden: "true" }) : icon("file", 16));
    } });
  return field;
}

// the page's past: when it changed, how it looked then, and putting it back
async function historyPopup(page) {
  try { await flush(); } catch { /* shown by flush */ }
  let h;
  try { h = await ask({ do: "history", page }); } catch (e) { fail(e); return; }
  const preview = el("div", { className: "hpreview" }, el("div", { className: "empty", text: "Pick a time to see the page then" }));
  const list = el("div", { className: "hlist" });
  let chosen = null;
  const restore = el("button", { type: "button", className: "c-btn primary", text: "Put the page back to this", disabled: true, onclick: async () => {
    try { await ask({ do: "history_restore", page, peer: chosen.peer, counter: chosen.counter }); p.close(); go("pages", { page }); } catch (e) { fail(e); }
  } });
  list.replaceChildren(...(h.versions.length ? h.versions.map((v, i) => el("button", { type: "button", className: "hitem", ariaPressed: "false",
    onclick: async (ev) => {
      // the button, taken before the wait: an event's `currentTarget` is gone after it
      const here = ev.currentTarget;
      try {
        const r = await ask({ do: "history_view", page, peer: v.peer, counter: v.counter });
        chosen = v;
        restore.disabled = false;
        for (const b of list.children) b.ariaPressed = "false";
        here.ariaPressed = "true";
        preview.replaceChildren(...(r.blocks.length ? r.blocks.map((b) => el("p", { className: `hblock ${b.type}`, text: b.type === "divider" ? "———" : (b.text || " ") })) : [el("div", { className: "empty", text: "The page was empty" })]));
      } catch (e) { fail(e); }
    } }, el("b", { text: new Date(v.at * 1000).toLocaleString() }), el("span", { text: `${v.count} edit${v.count === 1 ? "" : "s"}${i === 0 ? " · now" : ""}` })))
    : [el("div", { className: "empty", text: "No history yet" })]));
  const p = popup({ title: "Page history", className: "pages-pop", body: el("div", { className: "hwrap" }, list, preview),
    foot: [el("button", { type: "button", className: "c-btn quiet", text: "Close", onclick: () => p.close() }), restore] });
}

// the page's comment threads, in a panel beside the page
async function commentsPanel(page) {
  document.querySelector(".cpanel")?.remove();
  const panel = el("aside", { className: "cpanel", ariaLabel: "Comments" });
  const draw = async () => {
    let l;
    try { l = await ask({ do: "comment_list", page }); } catch (e) { fail(e); return; }
    const reply = (t) => {
      const box = el("textarea", { rows: 2, ariaLabel: "Reply", placeholder: "Reply…", maxLength: 10000 });
      return el("div", { className: "creply" }, box, el("button", { type: "button", className: "plain-btn", onclick: async () => {
        if (!box.value.trim()) return;
        try { await ask({ do: "comment_reply", page, thread: t.id, text: box.value }); draw(); } catch (e) { fail(e); }
      } }, "Reply"));
    };
    const fresh = el("textarea", { rows: 3, ariaLabel: "New comment", placeholder: "Add a comment…", maxLength: 10000 });
    panel.replaceChildren(
      el("div", { className: "chead" }, el("h2", { text: "Comments" }),
        el("button", { type: "button", className: "dbx", ariaLabel: "Close comments", onclick: () => panel.remove() }, icon("x", 14))),
      el("div", { className: "cnew" }, fresh, el("button", { type: "button", className: "plain-btn", onclick: async () => {
        if (!fresh.value.trim()) return;
        try { await ask({ do: "comment_add", page, text: fresh.value }); draw(); } catch (e) { fail(e); }
      } }, "Comment")),
      ...l.threads.map((t) => el("section", { className: `cthread${t.resolved ? " resolved" : ""}` },
        ...t.replies.map((r) => el("p", { className: "cmsg" }, el("b", { text: r.mine ? "You" : `Device ${String(r.device).slice(0, 4)}` }),
          el("span", { className: "cat", text: new Date(r.at).toLocaleString() }), el("span", { className: "ctext", text: r.text }))),
        t.resolved ? null : reply(t),
        el("button", { type: "button", className: "plain-btn", onclick: async () => { try { await ask({ do: "comment_resolve", page, thread: t.id, resolved: !t.resolved }); draw(); } catch (e) { fail(e); } } },
          icon("check", 14), t.resolved ? "Reopen" : "Resolve"))));
  };
  document.querySelector(".pages-screen").append(panel);
  draw();
}

// a page and what is under it, after asking
function deletePage(page) {
  const n = tree.find((x) => x.id === page);
  confirmPopup({ title: "Delete page", text: `Move "${n?.title || "Untitled"}" and the pages inside it to the trash? It can be brought back from there.`, yes: "Move to trash",
    onyes: async () => {
      try { await ask({ do: "delete_page", page }); } catch (e) { fail(e); throw e; }
      go("pages", { page: n?.parent ?? undefined });
    } });
}

// where a page can go: the top of its section, or inside any page of that section but itself and what is
// under it (as a drag does, where there is no drag: a phone). A list in a popup, each place with its depth
function movePage(page) {
  const n = tree.find((x) => x.id === page);
  if (!n) return;
  const under = new Set([page]);
  for (let grew = true; grew;) { grew = false; for (const x of tree) if (!under.has(x.id) && under.has(x.parent)) { under.add(x.id); grew = true; } }
  const rows = [];
  const walk = (parent, depth) => {
    for (const x of tree.filter((t) => t.section === n.section && (t.parent ?? null) === parent && !under.has(t.id))) {
      rows.push([x, depth]);
      walk(x.id, depth + 1);
    }
  };
  walk(null, 0);
  const choose = async (parent) => {
    try { await ask({ do: "move_page", page, ...(parent ? { parent } : {}) }); } catch (e) { fail(e); return; }
    if (parent) open.add(parent);
    p.close();
    go("pages", { page });
  };
  const here = (n.parent ?? null);
  const item = (label, parent, depth, icon_) => el("button", { type: "button", className: "hitem mvto", style: `--depth:${depth}`, disabled: parent === here,
    ariaLabel: `Move to ${label}`, onclick: () => choose(parent) }, el("b", { text: label, title: label }), parent === here ? el("span", { text: "Where it is now" }) : null);
  const body = el("div", { className: "hlist mvlist" }, item("Top level", null, 0), ...rows.map(([x, d]) => item(x.title || "Untitled", x.id, d + 1)));
  const p = popup({ title: `Move "${n.title || "Untitled"}"`, className: "pages-pop", body });
}

// a Markdown file made into a new page
function importer(section) {
  const pick = el("input", { type: "file", accept: ".md,.markdown,.txt,text/markdown,text/plain", hidden: true, ariaLabel: "Markdown file",
    onchange: async () => {
      const f = pick.files[0];
      if (!f) return;
      try {
        if (f.size > 5_000_000) throw new Error("That file is too large for a page");
        const r = await ask({ do: "import", section, markdown: await f.text() });
        go("pages", { page: r.id });
      } catch (e) { fail(e); }
    } });
  // a folder of Markdown files (Obsidian, Logseq, an unzipped Notion export)
  const folder = el("input", { type: "file", hidden: true, webkitdirectory: true, ariaLabel: "Folder of Markdown files",
    onchange: async () => {
      try {
        const md = [...folder.files].filter((f) => /\.(md|markdown|html?)$/i.test(f.name)).slice(0, 2000);
        if (!md.length) throw new Error("No Markdown or HTML files in that folder");
        const files = await Promise.all(md.map(async (f) => ({ path: f.webkitRelativePath || f.name, text: await f.text() })));
        const r = await ask({ do: "import_folder", section, files });
        go("pages", { page: r.id });
      } catch (e) { fail(e); }
      folder.value = "";
    } });
  // an Evernote export (.enex)
  const enex = el("input", { type: "file", accept: ".enex", hidden: true, ariaLabel: "Evernote export",
    onchange: async () => {
      const f = enex.files[0];
      if (!f) return;
      try {
        if (f.size > 20_000_000) throw new Error("That export is too large");
        const r = await ask({ do: "import_enex", section, xml: await f.text() });
        go("pages", { page: r.id });
      } catch (e) { fail(e); }
      enex.value = "";
    } });
  return el("div", { className: "pimport" }, pick, folder, enex,
    el("button", { type: "button", className: "plain-btn", onclick: () => pick.click() }, icon("upload", 14), "Import Markdown"),
    el("button", { type: "button", className: "plain-btn", onclick: () => folder.click() }, icon("folder", 14), "Import a folder"),
    el("button", { type: "button", className: "plain-btn", onclick: () => enex.click() }, icon("upload", 14), "Import Evernote"));
}

// ---- the page's blocks ----

function blockEl(b, mirror, index, focusAt) {
  if (b.type === "photo") {
    // the picture is made once the photos' address is known (a page's code never assigns `.src`)
    const holder = el("span", { className: "pphotoslot" });
    if (b.photo) photosReady().then(() => { holder.replaceChildren(el("img", { className: "pphoto", alt: "", decoding: "async", loading: "lazy", src: screenUrl(b.photo) })); })
      .catch(() => { holder.replaceChildren(el("span", { className: "empty", text: "This photo is not available" })); });
    return el("div", { className: "blk photocard", dataset: { id: b.id } },
      b.photo ? holder : el("span", { className: "empty", text: "No photo chosen" }),
      el("button", { type: "button", className: "plain-btn", onclick: () => pickPhoto(b, mirror) }, b.photo ? "Change" : "Choose photo"),
      el("button", { type: "button", className: "dbx", ariaLabel: "Remove", onclick: () => {
        mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
        send({ do: "delete_block", block: b.id });
        redrawBlocks(mirror, null, 0);
      } }, icon("x", 12)));
  }
  if (b.type === "toc") {
    // the page's headings, each a way to it; kept up to date as they are typed (`refreshToc`)
    const nav = el("nav", { className: "ptoc", ariaLabel: "Table of contents" });
    fillToc(nav, mirror);
    return el("div", { className: "blk tocblk", dataset: { id: b.id } }, nav,
      el("button", { type: "button", className: "dbx", ariaLabel: "Remove", onclick: () => {
        mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
        send({ do: "delete_block", block: b.id });
        redrawBlocks(mirror, null, 0);
      } }, icon("x", 12)));
  }
  if (b.type === "pagelink") {
    // a link to another page: its title as it is now, or that it is gone
    return el("div", { className: "blk filecard linkcard", dataset: { id: b.id } },
      el("button", { type: "button", className: "fcard", disabled: !b.page || b.gone, onclick: () => go("pages", { page: b.page }) },
        icon("file", 18), el("span", { className: "fname", text: !b.page ? "No page chosen" : b.gone ? "This page is gone" : b.text || "Untitled", title: b.text ?? "" })),
      el("button", { type: "button", className: "plain-btn", onclick: () => pickPage(b, mirror) }, b.page ? "Change" : "Choose page"),
      el("button", { type: "button", className: "dbx", ariaLabel: "Remove", onclick: () => {
        mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
        send({ do: "delete_block", block: b.id });
        redrawBlocks(mirror, null, 0);
      } }, icon("x", 12)));
  }
  if (b.type === "file") {
    return el("div", { className: "blk filecard", dataset: { id: b.id } },
      el("button", { type: "button", className: "fcard", disabled: !b.name, onclick: () => go("file", { name: b.name, namespace: b.namespace ?? null }) },
        icon("file", 18), el("span", { className: "fname", text: b.name ? b.name.slice(b.name.lastIndexOf("/") + 1) : "No file chosen", title: b.name ?? "" })),
      el("button", { type: "button", className: "plain-btn", onclick: () => pickFile(b, mirror) }, b.name ? "Change" : "Choose file"),
      el("button", { type: "button", className: "dbx", ariaLabel: "Remove", onclick: () => {
        mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
        send({ do: "delete_block", block: b.id });
        redrawBlocks(mirror, null, 0);
      } }, icon("x", 12)));
  }
  if (b.type === "divider") return el("hr", { className: "blk divider", dataset: { id: b.id }, tabIndex: 0 });
  const text = el("div", { className: `txt ${b.type}`, contentEditable: "plaintext-only", spellcheck: true,
    role: "textbox", ariaLabel: KINDS.find((k) => k.type === b.type)?.label ?? "Text", ariaMultiline: "true",
    dataset: { placeholder: b.type === "text" ? "Type / for commands" : "" } });
  paintText(text, b);
  const mark = b.type === "bullet" ? el("span", { className: "mark", text: "•", ariaHidden: "true" })
    : b.type === "number" ? el("span", { className: "mark", text: `${numberAt(mirror, index)}.`, ariaHidden: "true" })
      : b.type === "todo" ? el("input", { type: "checkbox", className: "tick", checked: Boolean(b.checked), ariaLabel: "Done",
        onchange: (e) => { b.checked = e.target.checked; send({ do: "set_prop", block: b.id, key: "checked", value: b.checked }); } })
        : null;
  // where there is no keyboard shortcut (a touch screen), two buttons move the block
  const moves = el("span", { className: "bmv" },
    ...[[-1, "Move block up", "↑"], [1, "Move block down", "↓"]].map(([dir, label, glyph]) => el("button", { type: "button", className: "bmvb", ariaLabel: label, title: label, text: glyph,
      onmousedown: (e) => e.preventDefault(), onclick: () => moveBlock(mirror, b, dir, selection(text)) })));
  const row = el("div", { className: `blk ${b.type}`, dataset: { id: b.id } }, mark, text, moves);
  text.addEventListener("input", () => onInput(b, text, mirror, row));
  text.addEventListener("keydown", (e) => onKey(e, b, text, mirror, focusAt));
  return row;
}

// a block's text, its marked runs as elements (the mark's name a class)
const MARK_TAGS = { bold: "b", italic: "i", underline: "u", strike: "s", code: "code" };
function paintText(text, b) {
  if (!b.spans) { text.textContent = b.text ?? ""; return; }
  text.replaceChildren(...b.spans.map((sp) => {
    let node = document.createTextNode(sp.text);
    for (const m of sp.marks) { const w = document.createElement(MARK_TAGS[m] ?? "span"); w.append(node); node = w; }
    return node;
  }));
}

// where the selection is in a block's text, in UTF-16 units
function selection(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode) || !text.contains(sel.focusNode)) return null;
  const r = sel.getRangeAt(0);
  const upTo = (node, off) => { const x = document.createRange(); x.selectNodeContents(text); x.setEnd(node, off); return x.toString().length; };
  return { start: upTo(r.startContainer, r.startOffset), end: upTo(r.endContainer, r.endOffset) };
}

// whether every character in start..end already carries `key`
function covered(b, start, end, key) {
  let at = 0;
  for (const sp of b.spans ?? [{ text: b.text ?? "", marks: [] }]) {
    const to = at + sp.text.length;
    if (to > start && at < end && !sp.marks.includes(key)) return false;
    at = to;
  }
  return end > start;
}

const MARK_KEYS = { b: "bold", i: "italic", u: "underline", e: "code" };

// Ctrl or Cmd with B, I, U, E (code) or Shift+X (strike) on the selected text
async function toggleMark(e, b, text, mirror) {
  const key = e.shiftKey && e.key.toLowerCase() === "x" ? "strike" : e.shiftKey ? null : MARK_KEYS[e.key.toLowerCase()];
  if (!key) return false;
  e.preventDefault();
  const sel = selection(text);
  if (!sel || sel.start === sel.end) return true;
  const refresh = async () => {
    await flush();
    try {
      const data = await ask({ do: "read", page: shown });
      for (const nb of data.blocks) { const mine = mirror.blocks.find((x) => x.id === nb.id); if (mine) mine.spans = nb.spans; }
    } catch (err) { fail(err); }
  };
  // what the block carries now (typing since the last read may have changed it)
  await refresh();
  const on = !covered(b, sel.start, sel.end, key);
  send({ do: "mark", block: b.id, start: sel.start, end: sel.end, key, on });
  await refresh();
  redrawBlocks(mirror, b.id, sel);
  return true;
}

function numberAt(mirror, i) {
  let n = 1;
  for (let j = i - 1; j >= 0 && mirror.blocks[j].type === "number"; j--) n++;
  return n;
}

function plain(t) { return t.textContent.replace(/\u200b/g, ""); }

function onInput(b, text, mirror, row) {
  let value = plain(text);
  const s = b.type === "text" && shortcuts ? shortcut(value) : null;
  if (s) {
    b.type = s.type;
    value = s.rest;
    send({ do: "set_type", block: b.id, type: s.type });
    send({ do: "set_text", block: b.id, text: value });
    b.text = value;
    redrawBlocks(mirror, b.id, value.length);
    return;
  }
  b.text = value;
  b.spans = undefined;
  send({ do: "set_text", block: b.id, text: value });
  if (/^h[123]$/.test(b.type)) refreshToc(mirror);
  if (b.type !== "code" && value.startsWith("/")) slash(text, b, mirror, value.slice(1));
  else closeSlash();
}

function caret(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode)) return text.textContent.length;
  const r = sel.getRangeAt(0).cloneRange();
  r.selectNodeContents(text);
  r.setEnd(sel.anchorNode, sel.anchorOffset);
  return r.toString().length;
}

// the headings of a page as a list, each one a button that takes the caret to it
function fillToc(nav, mirror) {
  const heads = mirror.blocks.filter((x) => /^h[123]$/.test(x.type) && (x.text ?? "").trim());
  nav.replaceChildren(...(heads.length ? heads.map((h) => el("button", { type: "button", className: `ptocitem ${h.type}`, text: h.text, title: h.text,
    onclick: () => { const t = document.querySelector(`.pages-screen [data-id="${CSS.escape(h.id)}"] .txt`); t?.focus(); t?.scrollIntoView({ block: "center" }); } }))
    : [el("span", { className: "empty", text: "Headings will be listed here" })]));
}
function refreshToc(mirror) {
  for (const nav of document.querySelectorAll(".pages-screen .ptoc")) fillToc(nav, mirror);
}

// a block one place up or down: the page here and in the command, the caret where it was
function moveBlock(mirror, b, dir, sel) {
  const i = mirror.blocks.indexOf(b);
  const j = i + dir;
  if (i < 0 || j < 0 || j >= mirror.blocks.length) return;
  mirror.blocks.splice(i, 1);
  mirror.blocks.splice(j, 0, b);
  send({ do: "move_block", block: b.id, after: mirror.blocks[j - 1]?.id ?? null });
  redrawBlocks(mirror, b.id, sel ?? 0);
}

function onKey(e, b, text, mirror, focusAt) {
  const i = mirror.blocks.indexOf(b);
  if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
    e.preventDefault();
    moveBlock(mirror, b, e.key === "ArrowUp" ? -1 : 1, selection(text));
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey) { toggleMark(e, b, text, mirror); return; }
  if (menu && ["ArrowDown", "ArrowUp", "Enter", "Escape"].includes(e.key)) { menuKey(e); return; }
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    const at = caret(text);
    // an empty list item or quote ends the list
    if (!b.text && b.type !== "text" && b.type !== "code") {
      b.type = "text";
      send({ do: "set_type", block: b.id, type: "text" });
      redrawBlocks(mirror, b.id, 0);
      return;
    }
    const rest = (b.text ?? "").slice(at);
    const keep = (b.text ?? "").slice(0, at);
    const type = ["bullet", "number", "todo"].includes(b.type) ? b.type : "text";
    const nb = { id: `new-${crypto.randomUUID()}`, type, text: rest };
    b.text = keep;
    mirror.blocks.splice(i + 1, 0, nb);
    send({ do: "split", block: b.id, at, new: nb.id, type });
    redrawBlocks(mirror, nb.id, 0);
  } else if (e.key === "Backspace" && caret(text) === 0 && !getSelection().toString()) {
    if (b.type !== "text") {
      e.preventDefault();
      b.type = "text";
      send({ do: "set_type", block: b.id, type: "text" });
      redrawBlocks(mirror, b.id, 0);
    } else if (i > 0 && mirror.blocks[i - 1].type !== "divider") {
      e.preventDefault();
      const prev = mirror.blocks[i - 1];
      const at = (prev.text ?? "").length;
      prev.text = (prev.text ?? "") + (b.text ?? "");
      mirror.blocks.splice(i, 1);
      send({ do: "merge", block: b.id, into: prev.id });
      redrawBlocks(mirror, prev.id, at);
    }
  } else if (e.key === "ArrowUp" && i > 0 && !text.previousSibling && caretOnFirstLine(text)) {
    e.preventDefault();
    focusAt(mirror.blocks[i - 1].id, "end");
  } else if (e.key === "ArrowDown" && i < mirror.blocks.length - 1 && caretOnLastLine(text)) {
    e.preventDefault();
    focusAt(mirror.blocks[i + 1].id, 0);
  }
}

const caretOnFirstLine = (t) => caret(t) <= (t.textContent.indexOf("\n") < 0 ? t.textContent.length : t.textContent.indexOf("\n"));
const caretOnLastLine = (t) => caret(t) > t.textContent.lastIndexOf("\n");

// the account's files, to choose one to embed
// the pages there are, to link one: a search over their titles
function pickPage(b, mirror) {
  const find = el("input", { type: "search", ariaLabel: "Search pages", placeholder: "Search pages", autofocus: true });
  const list = el("div", { className: "fpick" });
  const draw = () => {
    const q = find.value.trim().toLowerCase();
    const hits = tree.filter((t) => (t.title || "Untitled").toLowerCase().includes(q) && t.id !== mirror.id).slice(0, 100);
    list.replaceChildren(...(hits.length ? hits.map((t) => el("button", { type: "button", className: "fcard", ariaLabel: `Link to ${t.title || "Untitled"}`, onclick: () => {
      b.page = t.id;
      b.text = t.title || "";
      b.gone = false;
      send({ do: "set_prop", block: b.id, key: "page", value: t.id });
      p.close();
      redrawBlocks(mirror, null, 0);
    } }, icon("file", 16), el("span", { className: "fname", text: t.title || "Untitled", title: t.title || "Untitled" }))) : [el("div", { className: "empty", text: "No page matches" })]));
  };
  find.oninput = draw;
  const p = popup({ title: "Link to a page", className: "pages-pop", body: el("div", { className: "dbform" }, find, list) });
  draw();
}

async function pickFile(b, mirror) {
  let things;
  try { things = await invoke("list_things"); } catch (e) { fail(e); return; }
  const find = el("input", { type: "search", ariaLabel: "Search files", placeholder: "Search files", autofocus: true });
  const list = el("div", { className: "fpick" });
  const draw = () => {
    const q = find.value.trim().toLowerCase();
    const hits = things.filter((t) => !t.name.startsWith(".commonty/") && t.name.toLowerCase().includes(q)).slice(0, 100);
    list.replaceChildren(...(hits.length ? hits.map((t) => el("button", { type: "button", className: "fcard", onclick: () => {
      b.name = t.name;
      b.namespace = t.namespace ?? null;
      send({ do: "set_prop", block: b.id, key: "name", value: t.name });
      send({ do: "set_prop", block: b.id, key: "namespace", value: b.namespace });
      p.close();
      redrawBlocks(mirror, null, 0);
    } }, icon("file", 16), el("span", { className: "fname", text: t.name, title: t.name }))) : [el("div", { className: "empty", text: "No file matches" })]));
  };
  find.oninput = draw;
  const p = popup({ title: "Choose a file", className: "pages-pop", body: el("div", { className: "dbform" }, find, list) });
  draw();
}

// the person's photos, newest first, to choose one to embed
async function pickPhoto(b, mirror) {
  let open;
  try { await photosReady(); open = await invoke("photos", { action: { do: "open", view: "timeline", dpr: devicePixelRatio } }); } catch (e) { fail(e); return; }
  const entries = (open.first?.entries ?? []).filter((e) => e.id).slice(0, 120);
  const grid = el("div", { className: "ppick" }, ...(entries.length ? entries.map((e) => el("button", { type: "button", className: "ppicktile", ariaLabel: "Use this photo", onclick: () => {
    b.photo = e.id;
    send({ do: "set_prop", block: b.id, key: "photo", value: e.id });
    p.close();
    redrawBlocks(mirror, null, 0);
  } }, el("img", { src: tileUrl(e.id), alt: "", loading: "lazy" }))) : [el("div", { className: "empty", text: "No photos yet" })]));
  const p = popup({ title: "Choose a photo", className: "pages-pop", body: grid });
}

// ---- the slash menu ----

let menu = null;
let menuAt = 0;
let menuState = null;
function closeSlash() { menu?.remove(); menu = null; menuState = null; }
function slash(text, b, mirror, query) {
  const hits = KINDS.filter((k) => k.label.toLowerCase().includes(query.toLowerCase()));
  if (!hits.length) { closeSlash(); return; }
  menuAt = Math.min(menuAt, hits.length - 1);
  menuState = { hits, b, mirror };
  menu?.remove();
  menu = el("div", { className: "slash", role: "listbox", ariaLabel: "Block types" },
    ...hits.map((k, i) => el("button", { type: "button", role: "option", ariaSelected: String(i === menuAt),
      onmousedown: (e) => { e.preventDefault(); pick(k); } }, el("span", { text: k.label }), el("kbd", { text: k.hint }))));
  text.closest(".blk").append(menu);
}
function menuKey(e) {
  e.preventDefault();
  const { hits } = menuState;
  if (e.key === "Escape") { closeSlash(); return; }
  if (e.key === "Enter") { pick(hits[menuAt]); return; }
  menuAt = (menuAt + (e.key === "ArrowDown" ? 1 : -1) + hits.length) % hits.length;
  [...menu.children].forEach((c, i) => { c.ariaSelected = String(i === menuAt); });
}
function pick(k) {
  const { b, mirror } = menuState;
  closeSlash();
  menuAt = 0;
  b.text = "";
  send({ do: "set_text", block: b.id, text: "" });
  if (k.type === "divider") {
    b.type = "divider";
    send({ do: "set_type", block: b.id, type: "divider" });
    const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
    mirror.blocks.splice(mirror.blocks.indexOf(b) + 1, 0, nb);
    send({ do: "add_block", after: b.id, new: nb.id, type: "text" });
    redrawBlocks(mirror, nb.id, 0);
    return;
  }
  b.type = k.type;
  send({ do: "set_type", block: b.id, type: k.type });
  if (k.type === "file") pickFile(b, mirror);
  if (k.type === "photo") pickPhoto(b, mirror);
  if (k.type === "pagelink") pickPage(b, mirror);
  redrawBlocks(mirror, b.id, 0);
}

// ---- drawing ----

// where a place in `was` is in `now`, when another person's typing changed it: a change before the place moves it, one
// after leaves it, and one around it puts it at the change
function shift(was, now, at) {
  let pre = 0;
  while (pre < was.length && pre < now.length && was[pre] === now[pre]) pre++;
  let suf = 0;
  while (suf < was.length - pre && suf < now.length - pre && was[was.length - 1 - suf] === now[now.length - 1 - suf]) suf++;
  if (at <= pre) return at;
  if (at >= was.length - suf) return at + (now.length - was.length);
  return pre + Math.min(at - pre, now.length - pre - suf);
}

// Another person typing on the page (their changes come in with the app's sync, which the live change feed
// starts): the open page asks the app every few seconds for one number, how many objects from other devices
// it has taken in (a counter in memory: no box, no disk, no page is read), and only when that moved reads the
// page and takes the change in without moving the caret, the selection or what this person typed and has not
// yet been kept. It asks nothing while the window is hidden (and at once when it is shown again), while edits
// wait to be kept, or a word is being composed: the answer would be about a page that is about to change
function watchOthers(page, mirror, rev, count, title, body, focusAt) {
  let composing = false;
  body.addEventListener("compositionstart", () => { composing = true; });
  body.addEventListener("compositionend", () => { composing = false; });
  // what the app had taken in when this page was read
  let seen = count;
  let checking = false;
  // Is there something new from another device? One number from the app, and only when it moved is the page
  // (and the list of pages) read again
  const check = async () => {
    if (!body.isConnected || shown !== page) { stop(); return; }
    if (document.hidden || composing || waiting() || checking) return;
    checking = true;
    let fresh;
    try {
      const n = (await ask({ do: "remote" })).n;
      if (seen === null) { seen = n; return; }
      if (n === seen) return;
      await refreshTree(page);
      fresh = await ask({ do: "read", page, since: rev });
      seen = n;
    } catch { return; } finally { checking = false; }
    // what was typed while the answer came is not in it: look again next time
    if (fresh.same || waiting() || !body.isConnected || shown !== page) return;
    rev = fresh.rev;
    const at = document.activeElement;
    const mine = at?.closest?.("[data-id]");
    const focusId = at && body.contains(at) ? mine?.dataset.id : null;
    const sel = focusId ? selection(mine.querySelector(".txt")) : null;
    const was = focusId ? mirror.blocks.find((b) => b.id === focusId)?.text ?? "" : "";
    if (fresh.title !== mirror.title) {
      const hadTitle = at === title;
      const c = hadTitle ? selection(title) : null;
      const old = mirror.title;
      mirror.title = fresh.title ?? "";
      title.textContent = mirror.title;
      const n = tree.find((x) => x.id === page);
      if (n) { n.title = mirror.title; const l = document.querySelector(".pt.on .label"); if (l) l.textContent = mirror.title || "Untitled"; }
      if (hadTitle && c) {
        const r = document.createRange();
        const p = Math.min(shift(old, mirror.title, c.end), mirror.title.length);
        if (title.firstChild) { r.setStart(title.firstChild, p); r.collapse(true); const s = getSelection(); s.removeAllRanges(); s.addRange(r); }
      }
    }
    mirror.blocks = fresh.blocks.map((b) => ({ ...b }));
    const now = focusId ? mirror.blocks.find((b) => b.id === focusId)?.text : undefined;
    drawBlocks(mirror);
    if (focusId && now !== undefined) {
      focusAt(focusId, sel ? { start: Math.min(shift(was, now, sel.start), now.length), end: Math.min(shift(was, now, sel.end), now.length) } : "end");
    } else if (focusId) {
      // the block the caret was in is gone: the one before it, or the first
      const i = Math.max(0, mirror.blocks.findIndex((b) => b.id === focusId) - 1);
      if (mirror.blocks[i]) focusAt(mirror.blocks[i].id, "end");
    }
  };
  // Told by the app when a sync took something in (`commonty-changed`, naming "pages"): look at once. A slow
  // check besides, for a signal that did not come; none while the window is hidden, and a look when it is shown
  const SLOW = 30_000;
  let timer = null;
  const loop = () => { timer = document.hidden ? null : setTimeout(async () => { await check(); loop(); }, SLOW); };
  const shownAgain = () => { if (!document.hidden) { check(); if (timer === null) loop(); } };
  const stop = () => {
    clearTimeout(timer);
    timer = null;
    document.removeEventListener("visibilitychange", shownAgain);
    if (checkNow === check) checkNow = null;
  };
  checkNow = check;
  document.addEventListener("visibilitychange", shownAgain);
  loop();
}

// the open page's look at what other devices wrote, for the app's word that something came in
let checkNow = null;

// the list of pages read again when another device changed it: drawn anew only when it is not what is shown
async function refreshTree(page) {
  const o = await ask({ do: "open" });
  const inSpace = Boolean(currentSpace()?.id);
  const next = inSpace ? o.tree.filter((n) => n.section === currentSpace().id) : o.tree;
  if (JSON.stringify(next) === JSON.stringify(tree)) return;
  tree = next;
  trash = (o.trash ?? []).filter((t) => !inSpace || t.section === currentSpace().id);
  document.querySelector(".pages-screen > .pages-side")?.replaceWith(sidebar(page, o.spaces ?? []));
}

let drawBlocks = () => {};
function redrawBlocks(mirror, focus, at) { drawBlocks(mirror, focus, at); }

function pageView(page, data, spaces) {
  const mirror = { id: page, title: data.title ?? "", blocks: data.blocks.map((b) => ({ ...b })) };
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title",
    dataset: { placeholder: "Untitled" }, textContent: mirror.title,
    oninput: () => { mirror.title = plain(title); send({ do: "set_title", page, title: mirror.title });
      const n = tree.find((x) => x.id === page); if (n) { n.title = mirror.title; document.querySelector(".pt.on .label").textContent = mirror.title || "Untitled"; } },
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); body.querySelector(".txt")?.focus(); } } });
  const body = el("div", { className: "blocks", ariaLabel: "Page" });
  const focusAt = (id, where) => {
    const t = body.querySelector(`[data-id="${CSS.escape(id)}"] .txt`);
    if (!t) return;
    t.focus();
    if (where && typeof where === "object") {
      const find = (n) => { const w = document.createTreeWalker(t, NodeFilter.SHOW_TEXT); let left = n; for (let x = w.nextNode(); x; x = w.nextNode()) { if (left <= x.length) return [x, left]; left -= x.length; } return [t, t.childNodes.length]; };
      const r = document.createRange();
      r.setStart(...find(where.start));
      r.setEnd(...find(where.end));
      const s = getSelection();
      s.removeAllRanges();
      s.addRange(r);
      return;
    }
    const r = document.createRange();
    r.selectNodeContents(t);
    const n = where === "end" ? t.textContent.length : where;
    const node = t.firstChild;
    if (node) { r.setStart(node, Math.min(n, node.length)); r.collapse(true); } else r.collapse(true);
    const sel = getSelection();
    sel.removeAllRanges();
    sel.addRange(r);
  };
  drawBlocks = (m, focus, at) => {
    body.replaceChildren(...m.blocks.map((b, i) => blockEl(b, m, i, focusAt)));
    if (focus) focusAt(focus, at);
  };
  drawBlocks(mirror);
  watchOthers(page, mirror, data.rev, data.remote ?? null, title, body, focusAt);
  // clicking the empty space under the last block adds one
  const tail = el("button", { type: "button", className: "tail", ariaLabel: "Add a block",
    onclick: () => {
      const last = mirror.blocks.at(-1);
      if (last && last.type === "text" && !last.text) { focusAt(last.id, 0); return; }
      const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
      mirror.blocks.push(nb);
      send({ do: "add_block", after: last?.id ?? null, new: nb.id, type: "text" });
      drawBlocks(mirror, nb.id, 0);
    } });
  const node = tree.find((n) => n.id === page);
  const where = spaces.find((s) => s.id === node?.section)?.title ?? { private: "Private", shared: "Shared with me" }[node?.section] ?? "";
  return el("article", { className: "pbody" },
    el("div", { className: "crumbs" }, el("span", { text: where }),
      // on a phone the actions are this button's menu
      el("button", { type: "button", className: "plain-btn crumb-more", ariaLabel: "Page actions", ariaHasPopup: "menu", ariaExpanded: "false",
        onclick: (e) => { const c = e.currentTarget.closest(".crumbs"); const on = c.classList.toggle("open"); e.currentTarget.ariaExpanded = String(on); } }, icon("more", 16)),
      el("span", { className: "crumb-acts", onclick: (e) => { if (e.target.closest("button")) { const c = e.currentTarget.closest(".crumbs"); c.classList.remove("open"); c.querySelector(".crumb-more").ariaExpanded = "false"; } } },
        el("button", { type: "button", className: "plain-btn", onclick: () => exportPage(page) }, icon("down", 14), "Export"),
        el("button", { type: "button", className: "plain-btn", onclick: () => exportPage(page, "pdf") }, "PDF"),
        el("button", { type: "button", className: "plain-btn", onclick: () => exportPage(page, "html") }, "HTML"),
        el("button", { type: "button", className: "plain-btn", onclick: () => historyPopup(page) }, icon("clock", 14), "History"),
        el("button", { type: "button", className: "plain-btn", onclick: () => commentsPanel(page) }, icon("reply", 14), "Comments"),
        el("button", { type: "button", className: "plain-btn", onclick: () => copyPage(page) }, icon("copy", 14), "Duplicate"),
        el("button", { type: "button", className: "plain-btn", onclick: () => movePage(page) }, icon("folder", 14), "Move"),
        el("button", { type: "button", className: "plain-btn", onclick: () => deletePage(page) }, icon("trash", 14), "Delete"))),
    iconPicker(page, data.icon ?? ""), title, body, tail);
}

// the screen drawn now, for the header's back arrow
let root = null;

export const pages = {
  frame: "app",
  service: "Pages",
  placeholder: "Search pages",
  render(p) {
    // on a phone the page tree and a page are two screens: the tree when no page is asked for, the page
    // (with the header's back arrow to the tree) when one is
    const reading = Boolean(p.page || p.query);
    const wrap = el("div", { className: `pages-screen${reading ? " reading" : ""}` }, el("nav", { className: "side pages-side" }),
      el("div", { className: "pmain" }, el("div", { className: "empty", text: "Loading…" })));
    if (phone.matches) $("header").update({ sub: reading });
    const main_ = wrap.querySelector(".pmain");
    root = wrap;
    // edits still waiting on a failed call: the notice is there again on a screen drawn anew
    setTimeout(showUnsaved, 0);
    ask({ do: "open" }).then(async (o) => {
      const inSpace = Boolean(currentSpace()?.id);
      // a shared space shows only its own pages; the person's own are not in it
      tree = inSpace ? o.tree.filter((n) => n.section === currentSpace().id) : o.tree;
      problems = o.problems ?? [];
      unreadable = o.unreadable ?? [];
      trash = (o.trash ?? []).filter((t) => !inSpace || t.section === currentSpace().id);
      shortcuts = o.prefs?.shortcuts !== false;
      const spaces = o.spaces ?? [];
      if (p.query) {
        wrap.firstChild.replaceWith(sidebar(null, spaces));
        const r = await ask({ do: "search", query: p.query });
        // in a shared space, only that space's pages are found
        if (inSpace) r.hits = r.hits.filter((h) => h.section === currentSpace().id);
        wrap.querySelector(".pmain").replaceChildren(el("div", { className: "psearch" },
          el("h1", { text: `Pages matching "${p.query}"` }),
          ...(r.hits.length ? r.hits.map((h) => el("button", { type: "button", className: "phit", onclick: () => go("pages", { page: h.id }) },
            icon("file", 16), el("span", { className: "what" }, el("b", { text: h.title || "Untitled" }), el("span", { text: h.snippet, title: h.snippet }))))
            : [el("div", { className: "empty", text: "No page matches" })])));
        return;
      }
      // a phone's list of pages is only the list
      if (phone.matches && !reading) {
        wrap.firstChild.replaceWith(sidebar(null, spaces));
        main_.replaceChildren();
        return;
      }
      const page = (inSpace ? tree.find((n) => n.id === p.page)?.id ?? null : p.page) ?? (inSpace ? null : o.last) ?? tree.find((n) => !n.parent)?.id ?? null;
      for (let n = tree.find((x) => x.id === page); n?.parent; n = tree.find((x) => x.id === n.parent)) open.add(n.parent);
      wrap.firstChild.replaceWith(sidebar(page, spaces));
      const main = wrap.querySelector(".pmain");
      if (!page) {
        main.replaceChildren(inSpace
          ? el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: `No pages in ${currentSpace().title} yet` }), el("span", { text: "Pages in a shared space are not available yet." }))
          : el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: "No pages yet" }),
            el("c-button", { label: "New page", onclick: () => newPage(null, "private") })));
        return;
      }
      shown = page;
      if (tree.find((n) => n.id === page)?.kind === "database") {
        main.replaceChildren(await databaseView(page, spaces));
        return;
      }
      const data = await ask({ do: "read", page });
      main.replaceChildren(pageView(page, data, spaces));
      if (p.focus) main.querySelector(".ptitle").focus();
    }).catch((e) => {
      wrap.querySelector(".pmain").replaceChildren(el("div", { className: "empty", text: "Pages could not be read" }));
      fail(e);
    });
    return wrap;
  },
  // the app's word that a sync took something in (app.js, `commonty-changed`): the open page looks at once
  changed(services) {
    if (services.includes("pages")) checkNow?.();
  },
  leave() { closeSlash(); root = null; $("header").update({ sub: false }); },
  // on a phone, from a page back to the list of pages
  back() {
    if (!root?.classList.contains("reading")) return false;
    go("pages");
    return true;
  },
  // the header's search: the pages that hold the words
  onSearch(text) { go("pages", { query: text }); },
};

export const screens = { pages };
