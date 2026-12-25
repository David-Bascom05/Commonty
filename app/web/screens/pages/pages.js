// Pages (docs/design/pages.md, Editor): the page tree as the left sidebar
// (Private, one section per space, Shared with me) and the page beside it:
// a title and a list of blocks, each one short run of text in an editable
// element of its own. The window holds a mirror of the open page; every edit
// is applied to it at once and sent to the app in one `pages` command per
// animation frame. Nothing here holds a key or a document: the app does
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { ready as photosReady, screenUrl, tileUrl } from "../photos/photos.js";
import "../../shared/kit/tick.js";
import { invoke, go, here, fail, size, toast } from "../../app.js";
import { currentSpace } from "../../space.js";
import { hold, tell } from "../../leaving.js";
import { cell as cellOf } from "./cell.js";
import { sender, unsaved } from "./edits.js";
import { exportPage } from "./export.js";
import { filterBody, given, inForce } from "./filter.js";
import { columnId, fields } from "./fields.js";
import { files, isOwn } from "./files.js";
import { emojiFor, iconButton, ownFor, pickEmoji } from "../../shared/emoji/picker.js";
import { ownImage, picture } from "../../shared/emoji/own.js";
import { COLOURS, KINDS, LINES, TURNS, found, inCell, shortcut } from "./kinds.js";
import { around, carried, cut, marked, under, runsOf, toTell, turned, typed } from "./marks.js";
import { asked, commandAsked, emojiAsked, linkOf, pageIn, pagesFor } from "./links.js";
import { pageMenu } from "./menu.js";
import { menu as openMenu } from "./menus.js";
import { moved, parted, turns } from "./take.js";
import { asDatabase, lines, place, sheet, step as cellStep, tableEl, tooMuch } from "./table.js";
import { handle } from "./handle.js";
import { behind, beside, depths, folded, moved as placed, numbers, over, shifted } from "./nest.js";
import { steps } from "./undo.js";

const ask = (action) => invoke("pages", { action });

// edits go one command per animation frame, for the page they were made on
let shown = null;
let framed = false;
// pages as the window has them, kept while the app has not got their edits
const mirrors = new Map();
// why this device can change no page now, and what of the window's is not saved
let held = null;
let standing = { waiting: 0, unwritten: false, why: "", aside: [] };
let holding = 0;
let drawn = {};
const edits = sender(async (command) => {
  const r = await ask(command);
  // something went into a block of its own: it is shown
  if (r.put) takeLater();
  return r;
}, (now) => {
  if (standing.waiting && !now.waiting) held = null;
  standing = now;
  tell(invoke, fail);
  drawHeld();
});
// what the app asks about before it locks, closes or quits
export const holds = () => edits.holds() || cells.under > 0 || cells.refused;
hold("pages", holds);
const flush = () => edits.flush();
// before a lock or the end: everything typed goes to the app now, not in a frame
// (a window that is hidden gets none), the cell still open too
export const sendNow = async () => {
  cells.refused = false;
  const cell = saveCell();
  await flush();
  cells.refused = (await cell) === false;
};
window.addEventListener("commonty-locked", () => {
  edits.empty(); cells.open = null; cells.refused = false; mirrors.clear(); reads.forget();
  tree = []; problems = []; deleted = {}; drawn = {}; held = null; view = redrawTable = null; came.length = 0; insets.clear();
});

const step = steps();
function send(edit, was, apart) {
  sendTo(shown, { ...edit, step: step.of(shown, edit, was) }, was, apart);
}
function sendTo(page, edit, was, apart) {
  edits.push(page, edit, mirrors.get(page)?.drawn, was, apart);
  if (framed) return;
  framed = true;
  requestAnimationFrame(() => { framed = false; flush(); });
}

function heldLine() {
  const text = unsaved(standing, held);
  const { aside } = standing;
  return el("div", { className: "pheld", role: "status", hidden: !text && !aside.length },
    ...(text ? [el("p", { text })] : []),
    ...aside.map((a) => el("p", {}, `This could not be saved (${a.why})`, ...(a.text ? [": ", el("q", { text: a.text })] : []))),
    ...(aside.length ? [el("p", { text: "If you lock or close the app, it is gone." })] : []),
    ...(aside.length ? [el("button", { type: "button", className: "plain-btn", onclick: async () => {
      try { await navigator.clipboard.writeText(aside.map((a) => a.text).filter(Boolean).join("\n")); edits.drop(); } catch { fail("Could not copy"); }
    } }, icon("copy", 14), "Copy and close")] : []));
}
function drawHeld() {
  document.querySelector(".pages-screen .pheld")?.replaceWith(heldLine());
  clearTimeout(holding);
  if (held) holding = setTimeout(lookHeld, 3000);
}
async function lookHeld() {
  if (!document.querySelector(".pages-screen")) return;
  const now = await ask({ do: "behind" }).catch(() => null);
  if (now) held = now.behind;
  // the pages as they were read, never under the person's hands
  if (!held && !edits.pending() && here() === "pages" && !document.activeElement?.matches("input, textarea, [contenteditable]")) go("pages", drawn);
  else drawHeld();
}

// ---- what came from another device, into the open page ----

// the page on the screen: its mirror, title and icon field
let view = null;
let redrawTable = null;
// a word an input method has not finished is never redrawn
let composing = false;
let late = false;

const reads = turns();
// `on`: the drawing the window still shows of it. Asked in turn (`reads`), and
// waited for however long it takes: one given up could still reach the app after
// a newer one, which would lose the drawing it gave. A lock ends the wait
const readPage = (page, on, at) => ask({ do: "read", page, window: true, on, at, keep: edits.pages() });

// the cursor or the selection, and the block it is in
function cursor() {
  const block = document.activeElement?.closest(".pages-screen .blocks [data-id]")?.dataset.id;
  const text = block && rowOf(block);
  return text ? { block, ...selection(text) } : undefined;
}

function takeLater() {
  late = true;
  if (!composing) setTimeout(() => { if (late) takeIn(); }, 300);
}
const takeIn = () => reads.again(readNew);
async function readNew() {
  late = false;
  const v = view;
  if (!v?.title.isConnected) return;
  // what the person typed goes first
  if (composing || edits.waits(v.mirror.id)) { takeLater(); return; }
  const made = edits.made();
  const at = cursor();
  const data = await readPage(v.mirror.id, v.mirror.drawn, at).catch(() => null);
  if (!data || !v.title.isConnected) return;
  if (composing || edits.made() !== made || JSON.stringify(cursor()) !== JSON.stringify(at)) { takeLater(); return; }
  drawTaken(v, data);
  // more of it once the window has moved on from the older drawing
  if (data.more) takeLater();
}

// `paint` puts `now` where `was` stood; the cursor keeps its place in the text
// `to`: where the app found the cursor again
function repaint(text, was, now, paint, to) {
  const at = text.contains(document.activeElement) ? selection(text) : null;
  paint();
  if (at) select(text, to ?? moved(at, was, now));
}

// (a table has lines in it that are not its own)
const rowOf = (id) => [...document.querySelectorAll(`.pages-screen .blocks [data-id="${CSS.escape(id)}"] .txt`)].find((t) => t.closest("[data-id]").dataset.id === id);
function drawTaken({ mirror, title, icon: field }, data) {
  const now = data.title ?? "";
  if (now !== mirror.title) repaint(title, mirror.title, now, () => { title.textContent = now; });
  field.show(data.icon ?? "");
  Object.assign(mirror, { title: now, icon: data.icon, drawn: data.drawn });
  const shape = (b) => JSON.stringify([b.id, b.type, b.checked, b.name, b.namespace, b.photo, b.title, b.icon, b.tone, b.depth, b.inline, b.kind, CARDS.includes(b.type) && Boolean(b.text),
    b.table && [b.table.header, b.table.side, b.table.cols, b.table.rows.map((r) => [r.id, r.cells.map((c) => c.id)])]]);
  const words = (b) => JSON.stringify([b.text ?? "", b.spans?.map((x) => [x.text, [...x.marks].sort(), x.color, x.highlight, x.link, x.emoji, x.page, x.title, x.icon, x.gone])]);
  const same = mirror.blocks.map(shape).join() === data.blocks.map(shape).join();
  // the block with the cursor, where it stands once the rest is redrawn
  const on = document.activeElement?.closest(".pages-screen .blocks [data-id]")?.dataset.id;
  const at = on && rowOf(on) ? selection(rowOf(on)) : null;
  const had = new Map(lines(mirror.blocks).map((b) => [b.id, b]));
  let place = null;
  mirror.blocks = data.blocks.map(function joined(nb) {
    if (nb.table) for (const r of nb.table.rows) r.cells = r.cells.map(joined);
    const b = nb.id && had.get(nb.id);
    if (!b) return { ...nb };
    const was = b.text ?? "", changed = words(b) !== words(nb), text = rowOf(b.id);
    Object.assign(b, { spans: undefined, checked: undefined, table: undefined, icon: undefined, tone: undefined, depth: undefined, inline: undefined }, nb);
    if (same && changed && text) repaint(text, was, b.text ?? "", () => paintText(text, b), data.at);
    if (b.id === on && at) place = data.at ?? moved(at, was, b.text ?? "");
    return b;
  });
  if (same) { drawContents(mirror); return; }
  closeSlash();
  redrawBlocks(mirror, place && on, place);
}

// Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y: the last step this device made in the open
// page is taken back, or made again. The app does it, then the page is read
function turnBack(kind) {
  const v = view;
  // (not while another time of the page is looked at)
  if (!v?.title.isConnected || composing || pastShown()) return;
  closeSlash();
  step.cut();
  reads.next(async () => {
    await flush();
    // (what waits goes first; the line above the page says why it does)
    if (!v.title.isConnected || edits.waits(v.mirror.id)) return;
    const made = edits.made();
    const r = await ask({ do: kind, page: v.mirror.id, each: true });
    // (undone, but not on the disk yet: it goes there with the next edit)
    if (r.wait || r.unwritten) fail(r.wait ?? r.unwritten);
    if (!r.did) return;
    const data = await readPage(v.mirror.id, v.mirror.drawn);
    if (!v.title.isConnected) return;
    // typed meanwhile: that goes first
    if (composing || edits.made() !== made) { takeLater(); return; }
    drawTaken(v, data);
    const n = tree.find((x) => x.id === v.mirror.id);
    if (n) { n.title = v.mirror.title; sideName(v.mirror.title); }
    if (r.pages) await pages.changed(["pages"]);
    if (r.at) v.focusAt(r.at.block, r.at);
    if (data.more) takeLater();
  }).catch(fail);
}
// An edit of a table's shape, which the app makes: then the page is read, and
// the cursor goes where `to` says
function shaped(edit, to) {
  const v = view;
  closeSlash();
  step.cut();
  send(edit);
  step.cut();
  reads.next(async () => {
    await flush();
    if (!v.title.isConnected || edits.waits(v.mirror.id)) return;
    const made = edits.made();
    const data = await readPage(v.mirror.id, v.mirror.drawn);
    if (!v.title.isConnected) return;
    if (composing || edits.made() !== made) { takeLater(); return; }
    drawTaken(v, data);
    const cell = to(v.mirror.blocks.find((b) => b.id === edit.block)?.table ?? { rows: [], cols: [] }, v.mirror.blocks);
    if (cell?.id) v.focusAt(cell.id, "end");
    if (data.more) takeLater();
  }).catch(fail);
}

// in the page, or with nothing chosen on it; a field of its own keeps its own undo
const onPage = (e) => !e || e === document.body || (e.closest(".pages-screen .pbody") && !e.matches("input:not([type=checkbox]), textarea"));
document.addEventListener("keydown", (e) => {
  if (!view?.title.isConnected || !(e.ctrlKey || e.metaKey) || e.altKey || !onPage(document.activeElement)) return;
  const key = e.key.toLowerCase();
  const kind = key === "z" ? (e.shiftKey ? "redo" : "undo") : key === "y" && !e.shiftKey ? "redo" : null;
  if (!kind) return;
  e.preventDefault();
  turnBack(kind);
});

// ---- databases: the table view ----

const newId = () => crypto.randomUUID().replace(/-/g, "").slice(0, 12);
const dayOf = (c) => (c && c.date != null ? new Date(c.date).toISOString().slice(0, 10) : "");

async function dbEdit(page, edits) {
  try { await ask({ do: "db_edit", page, edits }); } catch (e) { fail(e); throw e; }
}

// the cell with text that is not sent yet, and the saves under way. A field that is
// taken out of the page does not say in every engine what was typed: it is asked
const cells = { open: null, made: 0, under: 0, saved: null, refused: false };
const saveCell = () => cells.open?.();

// a select's new option, named beside the cell it is for
const NEW = "\n";
async function newOption(anchor, page, col, done) {
  const { popover } = await import("../../kit/popover.js");
  const name = el("c-field", { label: "New option", maxlength: 80 });
  const add = async () => {
    const o = name.value.trim().replace(/,/g, " ");
    if (!o) return;
    const { id, ...def } = col;
    const options = [...new Set([...(col.options ?? []), o])];
    try { await dbEdit(page, [{ do: "set_column", column: id, def: { ...def, options } }]); } catch { return; } // `dbEdit` said why
    col.options = options;
    p.close();
    done(o);
  };
  const p = popover(anchor, { label: "New option", className: "pages-pop", body: el("div", { className: "dbfield", onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); add(); } } }, name, el("c-button", { label: "Add", onclick: add })) });
  name.input.focus();
}

function cellInput(page, col, row, state) {
  const cell = row.cells[col.id];
  // `put`: a saved value back into the field
  let put = () => {};
  const keep = cellOf(cell, (value) => ask({ do: "db_edit", page, edits: [{ do: "set_cell", row: row.id, prop: col.id, value }] }),
    (value) => { row.cells[col.id] = value; put(value); }, fail);
  const save = (value, text) => {
    row.cells[col.id] = value;
    cells.made++;
    cells.under++;
    const kept = keep(value, text || `${col.name} emptied`).finally(() => { if (!--cells.under) cells.saved = null; });
    cells.saved = Promise.all([cells.saved, kept]);
    return kept;
  };
  if (col.type === "rollup") return el("span", { className: "dbval", text: Array.isArray(cell) ? cell.join(", ") : cell == null ? "" : String(cell) });
  if (col.type === "relation") {
    // the other database's rows, any number of them chosen
    const s = el("select", { multiple: true, ariaLabel: col.name, className: "dbrel",
      onchange: () => {
        const on = [...s.selectedOptions];
        save(on.map((o) => o.value), on.map((o) => o.text).join(", "));
      } },
    ...(state.options?.[col.id] ?? []).map((o) => el("option", { value: o.id, text: o.name || "Untitled", selected: (cell ?? []).includes(o.id) })));
    put = (v) => { for (const o of s.options) o.selected = (v ?? []).includes(o.value); };
    return s;
  }
  if (col.type === "formula") return el("span", { className: "dbval", text: cell == null ? "" : String(cell?.date != null ? dayOf(cell) : cell) });
  if (col.type === "checkbox") {
    const c = el("c-tick", { checked: Boolean(cell), label: col.name, onchange: () => save(c.checked, `${col.name} ${c.checked ? "on" : "off"}`) });
    put = (v) => { c.checked = Boolean(v); };
    return c;
  }
  if (col.type === "select") {
    const s = el("select", { ariaLabel: col.name, onchange: (e) => {
      if (s.value !== NEW) { save(s.value || null, s.value); return; }
      // (nothing is chosen yet: the cell stays as it is, for the panel beside it)
      e.stopPropagation();
      s.value = row.cells[col.id] ?? "";
      newOption(s, page, col, (o) => { s.lastChild.before(el("option", { value: o, text: o })); s.value = o; s.dispatchEvent(new Event("change", { bubbles: true })); });
    } }, el("option", { value: "", text: "" }), ...(col.options ?? []).map((o) => el("option", { value: o, text: o })), el("option", { value: NEW, text: "New option…" }));
    put = (v) => { s.value = v ?? ""; };
    put(cell);
    return s;
  }
  const kind = col.type === "number" ? "number" : col.type === "date" ? "date" : "text";
  let had;
  const take = () => {
    if (cells.open === take) cells.open = null;
    const v = i.value;
    if (v === had) return true;
    had = v;
    return save(v === "" ? null : kind === "number" ? Number(v) : kind === "date" ? { date: Date.parse(`${v}T00:00:00Z`) } : v, v);
  };
  const i = el("input", { type: kind, ariaLabel: col.name, oninput: () => { cells.open = take; bare(); }, onchange: take });
  // WebKit writes today into a date field that has none
  const bare = () => i.classList.toggle("nodate", kind === "date" && !i.value);
  // (not over what has been typed since)
  put = (v) => { if (cells.open === take) { had = undefined; return; } i.value = kind === "date" ? dayOf(v) : (v ?? ""); had = i.value; bare(); };
  put(cell);
  return i;
}

// the table of a page that is one, with its bar. `inside`: it stands in another
// page, which stays the one looked at, and shows its first rows
const INSIDE_MOST = 100;
function databaseBox(page, inside = false) {
  // made: rows made since what is shown was last chosen: they stay in sight
  const state = { sort: null, find: "", filters: [], made: [], columns: [], mode: "table" };
  const holder = el("div", { className: "dbwrap" });
  const modes = el("span", { className: "dbmodes", role: "group", ariaLabel: "View" });
  const area = el("div");
  const read = async () => {
    await cells.saved;
    return ask({ do: "db_read", page, inside, sort: state.sort, find: state.find, filter: inForce(state.filters, state.columns), also: state.made, group: state.mode === "board" ? state.group : undefined });
  };
  // every redraw comes through here. A cell someone is in stays as it is (WebKit
  // drops what is typed in a field that is replaced, without a word): drawn once it is left
  let owed = false, reading = false;
  const inCell = () => area.contains(document.activeElement) && document.activeElement.matches("td input, td select");
  const draw = async () => {
    owed = true;
    if (reading) return;
    reading = true;
    try {
      while (owed && !inCell() && holder.isConnected) {
        owed = false;
        const made = cells.made, d = await read();
        // read before something was saved: once more
        if (inCell() || made !== cells.made) owed = true; else show(d);
      }
    } catch (e) { fail(e); } finally { reading = false; }
  };
  area.addEventListener("focusout", () => { saveCell(); if (owed) setTimeout(draw); });
  // what is worked out follows what is typed
  area.addEventListener("change", () => { if (area.querySelector(".dbval")) setTimeout(draw); });
  // a new row, with the cursor in its name
  const addRow = async () => {
    const row = newId();
    try { await dbEdit(page, [{ do: "add_row", row }, ...given(state.filters, state.columns).map((x) => ({ do: "set_cell", row, ...x }))]); } catch { return; } // `dbEdit` said why
    state.made.push(row);
    await draw();
    area.querySelector(`tr[data-row="${row}"] input`)?.focus();
  };
  // (a table has its own, under its last row)
  const top = el("button", { type: "button", className: "plain-btn", onclick: addRow }, icon("plus", 14), "New row");
  const show = (d) => {
    top.hidden = state.mode === "table" && !state.find;
    state.options = d.options ?? {};
    state.columns = d.columns;
    const on = inForce(state.filters, d.columns).length;
    filter.label = on ? `Filter: ${on}` : "Filter";
    filter.classList.toggle("on", on > 0);
    const more = inside && state.mode === "table" ? d.rows.length - INSIDE_MOST : 0;
    if (more > 0) d.rows = d.rows.slice(0, INSIDE_MOST);
    const sorted = (c) => (state.sort?.prop !== c.id ? null : state.sort.descending ? "down" : "up");
    const heads = (id) => area.querySelector(`th[data-column="${CSS.escape(id)}"] button`) ?? area;
    const head = el("tr", {}, ...d.columns.map((c) => el("th", { scope: "col", dataset: { column: c.id } },
      el("button", { type: "button", className: "dbsort", ariaHasPopup: "menu",
        onclick: () => columnsOf.change(() => heads(c.id), page, c, d.columns, { sorted: sorted(c), done: draw, sort: (way) => { state.sort = way && { prop: c.id, descending: way === "down" }; draw(); } }) },
      c.name, sorted(c) ? el("span", { className: "arrow", text: sorted(c) === "down" ? "↓" : "↑", ariaHidden: "true" }) : null))),
    el("th", { dataset: { column: "" } }, el("button", { type: "button", className: "plain-btn", ariaHasPopup: "menu", onclick: () => columnsOf.add(() => heads(""), page, d.columns, draw) }, icon("plus", 14), "Column")));
    const body = d.rows.map((r) => el("tr", { dataset: { row: r.id } }, ...d.columns.map((c) => el("td", {}, c.id !== "name" ? cellInput(page, c, r, state) : el("div", { className: "dbname" }, cellInput(page, c, r, state),
      el("c-iconbutton", { icon: "full", size: "small", label: `Open ${r.cells.name || "Untitled"}`, onclick: () => openRow(page, r) })))),
      el("td", {}, el("button", { type: "button", className: "dbx", ariaLabel: "Delete row", onclick: () => dropRow(page, r, draw) }, icon("trash", 14)))));
    const selects = d.columns.filter((c) => c.type === "select");
    if (state.mode === "board" && !state.group) { state.group = selects[0]?.id; if (state.group) { owed = true; return; } state.mode = "table"; }
    const board = state.mode === "board" ? boardView(page, d, state, draw)
      : state.mode === "list" ? listView(page, d, draw)
        : state.mode === "gallery" ? galleryView(page, d, draw)
          : state.mode === "calendar" ? calendarView(page, d, state, draw)
            : state.mode === "timeline" ? timelineView(page, d, draw) : null;
    modes.replaceChildren(
      ...[["table", "Table"], ["board", "Board"], ["list", "List"], ["gallery", "Gallery"], ["calendar", "Calendar"], ["timeline", "Timeline"]].map(([m, t]) => el("button", { type: "button", className: "plain-btn", ariaPressed: String(state.mode === m),
        title: m === "board" && !selects.length ? "Add a Select column to group a board by" : (m === "calendar" || m === "timeline") && !d.columns.some((c) => c.type === "date") ? "Add a Date column to place rows in time" : t,
        disabled: (m === "board" && !selects.length) || ((m === "calendar" || m === "timeline") && !d.columns.some((c) => c.type === "date")),
        onclick: () => { state.mode = m; draw(); } }, t)));
    area.replaceChildren(
      board ?? el("div", { className: "dbscroll" }, el("table", { className: "dbtable" }, el("thead", {}, head), el("tbody", {}, ...body))),
      // the next row, where it will stand
      ...(state.mode === "table" && !state.find && !(more > 0) ? [el("c-button", { className: "dbnext", variant: "quiet", size: "small", icon: "plus", label: "New row", onclick: addRow })] : []),
      ...(d.rows.length || (state.mode === "table" && !state.find && !on) ? [] : [el("div", { className: "empty", text: state.find || on ? "No row matches" : "No rows yet" })]),
      ...(more > 0 ? [el("c-button", { variant: "quiet", size: "small", label: `${more} more`, onclick: () => stepInto(page, shown) })] : []),
      ...(d.deleted ? [el("button", { type: "button", className: "plain-btn", onclick: () => deletedInTable(page, draw) }, icon("trash", 14), "Deleted")] : []));
  };
  // another choice of rows, shown once the typing pauses
  const chosen = () => { state.made = []; clearTimeout(state.t); state.t = setTimeout(draw, 200); };
  const filter = el("c-button", { className: "dbfilterbtn", variant: "quiet", size: "small", icon: "filter", label: "Filter", onclick: async () => {
    const { popover } = await import("../../kit/popover.js");
    const p = popover(filter, { label: "Filter", className: "pages-pop", body: filterBody(state.filters, { el, columns: () => state.columns, options: () => state.options, done: chosen }) });
    p?.el.querySelector("c-field input")?.focus(); // (closed by a second press: none)
  } });
  // the bar is not drawn again: the search field keeps the focus while it finds
  holder.append(
    el("div", { className: "dbbar" }, modes,
      el("input", { type: "search", className: "dbfind", placeholder: "Search rows", ariaLabel: "Search rows",
        oninput: (e) => { state.find = e.target.value; chosen(); } }),
      filter,
      top),
    area);
  return { holder, draw, first: async () => { const d = await read(); show(d); return d; } };
}

async function dropRow(page, r, redraw) {
  try { await dbEdit(page, [{ do: "delete_row", row: r.id }]); } catch { return; } // `dbEdit` said why
  redraw();
  toast(`${r.cells.name || "Untitled"} is in Deleted`, "", () => dbEdit(page, [{ do: "put_back_row", row: r.id }]).then(redraw, () => null)); // `dbEdit` said why
}

async function databaseView(page, wrap) {
  const { holder, draw, first } = databaseBox(page);
  const d = await first();
  // the person may be on another page by now
  if (wrap.isConnected) redrawTable = () => { if (holder.isConnected) draw(); };
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title", dataset: { placeholder: "Untitled" }, textContent: d.title,
    oninput: () => { send({ do: "set_title", page, title: plain(title) }); const n = tree.find((x) => x.id === page); if (n) { n.title = plain(title); sideName(n.title); } } });
  return el("article", { className: "pbody pwide" }, iconPicker(page, d.icon ?? ""), title, holder);
}

// a row is a page: its fields stand under its title, and below them what is written in it
async function openRow(page, r) {
  try {
    await saveCell();
    const { id } = await ask({ do: "open_row", page, row: r.id });
    if (!tree.some((n) => n.id === id)) hear(await ask({ do: "open" }));
    stepInto(id, shown, null, !r.cells.name);
  } catch (e) { fail(e); }
}
// its fields; `draw` reads them again, not under someone's hands
function rowFields({ db, id }) {
  const box = el("div", { className: "prow", role: "group", ariaLabel: "Fields" });
  let owed = false;
  const busy = () => box.contains(document.activeElement) && document.activeElement.matches("input, select");
  const draw = async () => {
    owed = true;
    await cells.saved;
    const made = cells.made, d = await ask({ do: "db_read", page: db, row: id, inside: true });
    if (!d.rows.length) return;
    // what is worked out follows all the same
    if (busy()) {
      for (const c of d.columns.filter((x) => x.type === "formula" || x.type === "rollup")) box.querySelector(`[data-column="${CSS.escape(c.id)}"] .dbval`)?.replaceWith(cellInput(db, c, d.rows[0], {}));
      return;
    }
    if (made !== cells.made) { setTimeout(draw); return; }
    owed = false;
    box.replaceChildren(...d.columns.filter((c) => c.id !== "name").map((c) => el("label", { className: "rowfield", dataset: { column: c.id } }, el("span", { text: c.name }), cellInput(db, c, d.rows[0], { options: d.options }))),
      el("button", { type: "button", className: "plain-btn", onclick: (e) => { const b = e.currentTarget; columnsOf.add(() => b, db, d.columns, draw); } }, icon("plus", 14), "Column"));
  };
  box.addEventListener("focusout", () => { saveCell(); if (owed) setTimeout(() => draw().catch(fail)); });
  // (one that is worked out follows what is typed)
  box.addEventListener("change", () => setTimeout(() => draw().catch(fail)));
  draw().catch(fail);
  return { box, draw: () => draw().catch(fail) };
}

// the list: one line a row, its Name and its other cells beside it
function listView(page, d, redraw) {
  const rest = d.columns.filter((c) => c.id !== "name");
  const show = (c, v) => (v == null || v === "" ? "" : c.type === "checkbox" ? (v ? "✓" : "") : c.type === "date" ? dayOf(v) : String(v));
  return el("div", { className: "dblist" }, ...d.rows.map((r) => el("button", { type: "button", className: "dbrow", onclick: () => openRow(page, r) },
    el("b", { text: r.cells.name || "Untitled" }), el("span", { className: "rest", text: rest.map((c) => show(c, r.cells[c.id])).filter(Boolean).join(" · ") }))));
}

// the gallery: a card a row, its first few cells on it
function galleryView(page, d, redraw) {
  const rest = d.columns.filter((c) => c.id !== "name").slice(0, 3);
  return el("div", { className: "gallery" }, ...d.rows.map((r) => el("button", { type: "button", className: "gcard", onclick: () => openRow(page, r) },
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
  // whole weeks: the last one is filled too
  const cells = [...Array(lead).fill(null), ...Array.from({ length: days }, (_, i) => i + 1), ...Array((7 - (lead + days) % 7) % 7).fill(null)];
  const names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
  return el("div", { className: "cal" },
    el("div", { className: "calbar" },
      el("button", { type: "button", className: "plain-btn", ariaLabel: "Previous month", onclick: () => step(-1) }, "‹"),
      el("b", { text: first.toLocaleString(undefined, { month: "long", year: "numeric", timeZone: "UTC" }) }),
      el("button", { type: "button", className: "plain-btn", ariaLabel: "Next month", onclick: () => step(1) }, "›")),
    el("div", { className: "calgrid" },
      ...names.map((n) => el("div", { className: "calh", text: n })),
      ...cells.map((day) => day === null ? el("div", { className: "calday blank" }) : el("div", { className: "calday" },
        el("button", { type: "button", className: "calnum", ariaLabel: `Add a row on day ${day}`, text: String(day),
          onclick: async () => {
            const id = newId();
            await dbEdit(page, [{ do: "add_row", row: id }, { do: "set_cell", row: id, prop: col.id, value: { date: Date.UTC(yr, mo - 1, day) } }]);
            redraw();
          } }),
        // on a phone, where the month is a list
        el("span", { className: "calwd", ariaHidden: "true", text: names[(lead + day - 1) % 7] }),
        ...on(day).map((r) => el("button", { type: "button", className: "calrow", title: r.cells.name || "", text: r.cells.name || "Untitled", onclick: () => openRow(page, r) }))))));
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
      // a bar of a few days has no room for a name: beside it
      el("button", { type: "button", className: `tlbar${b - a < 5 * DAY ? " short" : ""}`, title: `${dayOf({ date: a })} to ${dayOf({ date: b })}`,
        style: `left:${Math.round((a - lo) / DAY) * PX}px;width:${(Math.round((b - a) / DAY) + 1) * PX}px`, onclick: () => openRow(page, r) },
      el("span", { text: r.cells.name || "Untitled" })))),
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
        return el("div", { className: "card-b" }, el("button", { type: "button", className: "cardname", text: r.cells.name || "Untitled", onclick: () => openRow(page, r) }), s);
      }),
      el("button", { type: "button", className: "plain-btn", onclick: async () => {
        const id = newId();
        await dbEdit(page, [{ do: "add_row", row: id }, ...(l.key ? [{ do: "set_cell", row: id, prop: col.id, value: l.key }] : [])]);
        redraw();
      } }, icon("plus", 14), "New")))));
}

const columnsOf = fields({ ask, fail, el, menu: openMenu, edit: dbEdit, toast, tables: () => tree.filter((n) => n.kind === "database"),
  popover: (...a) => import("../../kit/popover.js").then((m) => m.popover(...a)) });

const PRIVATE_SECTION = "private";
const SECTIONS = [["private", "Private"], ["space", null], ["shared", "Shared with me"]];

let tree = [];
// what the app could not take from another device's objects, said under the tree
let problems = [];
// how many deleted pages each section has
let deleted = {};
let shortcuts = true;
// the icons chosen last on this device
let recent = [];
let open = new Set();

function childrenOf(parent, section) {
  return tree.filter((n) => !n.row && (n.parent ?? null) === parent && (parent !== null || n.section === section));
}

function sideRow(n, depth, page, redraw) {
  const kids = childrenOf(n.id, n.section);
  const isOpen = open.has(n.id);
  const row = el("div", { className: `pt${n.id === page ? " on" : ""}`, role: "treeitem", dataset: { page: n.id }, draggable: n.section !== "shared",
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

async function newPage(parent, section) {
  try {
    const r = await ask({ do: "add_page", parent, section });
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
              el("button", { type: "button", className: "ptadd shown", ariaLabel: `New page in ${title}`, title: "New page",
                onclick: () => newPage(null, section) }, icon("plus", 14)))),
          el("div", { role: "tree", ariaLabel: title },
            ...(top.length ? top.flatMap((n) => sideRow(n, 0, page, draw)) : [el("span", { className: "none", text: inSpace ? "Pages in a shared space are not available yet" : held ? "Not read yet" : "No pages yet" })])),
          deleted[section] ? el("button", { type: "button", className: "plain-btn", onclick: () => deletedPages(section) }, icon("trash", 14), "Deleted") : null));
      }
    }
    const said = problems.length ? [el("details", { className: "psaid" },
      el("summary", { text: `${problems.length} change${problems.length === 1 ? "" : "s"} from another device could not be taken` }),
      ...problems.map((t) => el("p", { text: t })))] : [];
    nav.replaceChildren(...parts, ...said);
  };
  draw();
  return nav;
}

// a page saved as a file (export.js)
function exportPopup(page) {
  const under = (id) => tree.filter((n) => n.parent === id).reduce((n, k) => n + 1 + under(k.id), 0);
  exportPage(page, { ask, ready: flush, fail, toast, inside: under(page), pictureOf: async (file) => { await readEmoji(file); return drawnEmoji.get(file); } });
}

async function copyPage(page) {
  try { go("pages", { page: (await ask({ do: "duplicate", page })).id }); } catch (e) { fail(e); }
}

// the page's icon, kept with the page
function iconPicker(page, current) {
  return iconButton({ current, used: () => [...new Set([...recent, ...tree.map((n) => n.icon).filter(Boolean)])], choose: (v) => {
    if (v) used(v);
    const n = tree.find((x) => x.id === page);
    if (n) n.icon = v;
    if (mirrors.has(page)) mirrors.get(page).icon = v;
    send({ do: "set_icon", icon: v });
    const row = document.querySelector(".pt.on .ptname");
    if (row) row.firstChild.replaceWith(v ? el("span", { className: "emoji", text: v, ariaHidden: "true" }) : icon(n?.kind === "database" ? "all" : "file", 16));
  } });
}

// the page's past, in a bar beside it: { panel, shut, past } while it is open
let past = null;
async function historyBar(page) {
  await flush();
  const live = document.querySelector(".pages-screen .pbody");
  if (shown !== page || !live) return;
  if (past?.panel.isConnected) { past.shut(); return; }
  document.querySelector(".cpanel")?.remove();
  const { history } = await import("./past.js");
  past = history(page, { ask, fail, live, draw: (lines) => pastEl(page, lines), gone: () => { past = null; }, copied: () => toast("Copied"),
    put: (words) => { go("pages", { page }); toast(words, "", () => turnBack("undo")); } });
  document.querySelector(".pages-screen").append(past.panel);
}
const pastShown = () => Boolean(past?.panel.isConnected && past.past());
// The page with the lines of another time, drawn as the page is: only read, and
// copied from. `lines`: [{ b, how }]
const focusNone = () => null;
function pastEl(page, lines) {
  const of = (gone) => ({ id: page, blocks: lines.filter((x) => (x.how === "gone") === gone).map((x) => (x.b.inline ? { ...x.b, inline: false } : x.b)) });
  const kept = of(false), gone = of(true), at = { true: 0, false: 0 };
  const rows = lines.map(({ b, how }) => {
    const on = how === "gone" ? gone : kept, i = at[how === "gone"]++, row = blockEl(on.blocks[i], on, i, focusNone);
    if (how) { row.classList.add(`h${how}`); row.prepend(el("span", { className: "hsaid", text: `${{ new: "New", changed: "Changed", gone: "Taken out" }[how]}: ` })); }
    return row;
  });
  const deep = depths(lines.map((x) => x.b));
  rows.forEach((r, i) => { if (deep[i]) r.classList.add(`in${deep[i]}`); });
  const n = tree.find((x) => x.id === page);
  const body = el("div", { className: "blocks", ariaLabel: "The page then" }, ...rows);
  for (const x of [body, ...body.querySelectorAll("*")]) {
    delete x.dataset.id;
    if (x.isContentEditable || x.contentEditable === "plaintext-only") { x.contentEditable = "false"; x.role = null; x.dataset.placeholder = ""; }
    if (/^(BUTTON|INPUT|SELECT|C-.*)$/.test(x.tagName)) x.inert = true;
  }
  // nothing in it is pressed; words can be chosen, films and sounds played
  for (const type of ["click", "pointerdown", "mousedown", "keydown", "input", "beforeinput", "change", "paste", "drop"]) {
    body.addEventListener(type, (e) => { if (!e.target.closest("video, audio")) { e.stopPropagation(); if (type === "click") e.preventDefault(); } }, true);
  }
  // (in its own size, so that the title stays where it is)
  const head = iconButton({ current: n?.icon ?? "", used: () => [], choose: () => null });
  head.inert = true;
  if (!n?.icon) head.classList.add("pthenbare");
  return el("article", { className: "pbody pthen" }, head, el("h1", { className: "ptitle", text: n?.title || "Untitled" }), body);
}

// the page's comment threads, in a panel beside the page
async function commentsPanel(page) {
  past?.shut();
  document.querySelector(".cpanel")?.remove();
  const panel = el("aside", { className: "cpanel", ariaLabel: "Comments",
    onkeydown: (e) => { if (e.key === "Escape") { e.stopPropagation(); panel.remove(); } } });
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
  return draw();
}

const copyAddress = (page) => navigator.clipboard.writeText(linkOf(page)).then(() => toast("Link copied"), () => fail("Could not copy"));
// what can be done with a page, and who has it
function menuOf(page, spaces) {
  const node = tree.find((n) => n.id === page);
  const space = spaces.find((s) => s.id === node?.section)?.title;
  const words = node?.kind !== "database";
  return pageMenu([
    { note: space ? `Shared with ${space}` : node?.section === "shared" ? "Shared with you" : "Private", icon: space || node?.section === "shared" ? "team" : "lock" }, "-",
    words && { label: "Undo", icon: "undo", run: () => turnBack("undo") },
    words && { label: "Redo", icon: "redo", run: () => turnBack("redo") },
    words && { label: "Comments", icon: "comment", run: () => commentsPanel(page) },
    words && { label: "History", icon: "clock", run: () => historyBar(page) },
    !node?.row && { label: "Duplicate", icon: "copy", run: () => copyPage(page) },
    { label: "Copy link", icon: "clip", run: () => copyAddress(page) },
    words && { label: "Export", icon: "file", run: () => exportPopup(page) },
    node?.section === PRIVATE_SECTION && { label: "Import", icon: "upload", run: () => importMenu(PRIVATE_SECTION, document.querySelector(".pmenu-open")) },
    "-",
    { label: "Delete", icon: "trash", danger: true, run: () => deletePage(page) }]);
}

// a page and what is under it: no question, for it can be put back
async function deletePage(page) {
  const n = tree.find((x) => x.id === page);
  try { await flush(); await ask({ do: "delete_page", page }); } catch (e) { fail(e); return; }
  go("pages", { page: n?.parent ?? undefined });
  inDeleted(n?.title, page);
}
const inDeleted = (title, page) => toast(`${title || "Untitled"} is in Deleted`, "", async () => {
  try { await ask({ do: "put_back", page }); go("pages", { page }); } catch (e) { fail(e); }
});

// what was deleted, each with its way back: { icon, title, more, back }
function goneList(title, list) {
  const p = popup({ title, className: "pages-pop small", body: el("div", { className: "pgone" }, ...list.map((g) => el("div", { className: "pgonerow" }, g.icon,
    el("span", { className: "what" }, el("b", { text: g.title || "Untitled" }), g.more ? el("span", { text: g.more }) : null),
    el("button", { type: "button", className: "c-btn quiet", text: "Put back", ariaLabel: `Put back ${g.title || "Untitled"}`, onclick: async (e) => {
      const b = e.currentTarget;
      b.disabled = true;
      try { await g.back(); } catch (err) { b.disabled = false; fail(err); return; }
      p.close();
    } })))) });
}
async function deletedPages(section) {
  try {
    const { pages: list } = await ask({ do: "deleted", section });
    goneList("Deleted pages", list.map((g) => ({ title: g.title,
      icon: g.icon ? el("span", { className: "emoji", text: g.icon, ariaHidden: "true" }) : icon(g.kind === "database" ? "all" : "file", 16),
      more: [new Date(g.at * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" }), g.inside ? `${g.inside} page${g.inside === 1 ? "" : "s"} inside` : ""].filter(Boolean).join(" · "),
      back: async () => { await ask({ do: "put_back", page: g.id }); go("pages", { page: g.id }); } })));
  } catch (e) { fail(e); }
}
async function deletedInTable(page, redraw) {
  try {
    const d = await ask({ do: "db_deleted", page });
    const back = (edit) => async () => { await ask({ do: "db_edit", page, edits: [edit] }); redraw(); };
    goneList("Deleted in this table", [
      ...d.columns.map((c) => ({ title: c.name, more: "Column", icon: icon("all", 16), back: back({ do: "put_back_column", column: c.id }) })),
      ...d.rows.map((r) => ({ title: r.name, more: "Row", icon: icon("file", 16), back: back({ do: "put_back_row", row: r.id }) }))]);
  } catch (e) { fail(e); }
}

// a Markdown file, a folder of them or an Evernote export made into new pages
function importMenu(section, anchor) {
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
  openMenu(anchor, [
    { label: "Markdown file", icon: "file", onpick: () => pick.click() },
    { label: "Folder", hint: "Obsidian, Logseq, Notion", icon: "folder", onpick: () => folder.click() },
    { label: "Evernote export", hint: ".enex", icon: "file", onpick: () => enex.click() }], { label: "Import", align: "end" });
}

// ---- the page's blocks ----

// Kinds without a text of their own. One has words all the same where another
// device wrote in the line it was made of: they stand under it, and are typed
// on there
const CARDS = ["divider", "photo", "file", "page", "table", "toc"];
function blockEl(b, mirror, index, focusAt) {
  const row = rowEl(b, mirror, index, focusAt);
  if (!CARDS.includes(b.type) || !b.text) return row;
  delete row.dataset.id;
  return el("div", { className: "blk cardwords", dataset: { id: b.id } }, row, textEl(b, mirror, focusAt));
}
function textEl(b, mirror, focusAt) {
  const kind = CARDS.includes(b.type) ? "text" : b.type;
  const text = el("div", { className: `txt ${kind}`, contentEditable: "plaintext-only", spellcheck: true,
    role: "textbox", ariaLabel: KINDS.find((k) => k.type === kind)?.label ?? "Text", ariaMultiline: "true",
    dataset: { placeholder: b.type === "text" ? "Type / for commands" : "" } });
  paintText(text, b);
  text.addEventListener("input", () => onInput(b, text, mirror));
  text.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey) markKey(e, b, text);
    if (/^(Arrow|Home|End|Page|Enter|Backspace|Delete)/.test(e.key)) next = null;
  });
  text.addEventListener("keydown", (e) => onKey(e, b, text, mirror, focusAt));
  text.addEventListener("pointerdown", () => { next = null; });
  text.addEventListener("click", (e) => { const to = e.target.closest("a")?.dataset.to; if (to && getSelection().isCollapsed) ask({ do: "open_link", url: to }).catch(fail); });
  // from an Edit menu, or a keyboard that has the keys itself
  text.addEventListener("beforeinput", (e) => {
    const key = { formatBold: "bold", formatItalic: "italic", formatUnderline: "underline", formatStrikeThrough: "strike" }[e.inputType];
    if (key) { e.preventDefault(); toggleMark(key, b, text); return; }
    // over or behind marks WebKit writes the letters into an element with a look
    // of its own: in such a line they are put in here
    if (e.inputType !== "insertText" || !e.data || composing || e.isComposing || !styled.has(text)) return;
    const at = selection(text), was = plain(text);
    if (!at) return;
    e.preventDefault();
    text.textContent = was.slice(0, at.start) + e.data + was.slice(at.end);
    select(text, { start: at.start + e.data.length, end: at.start + e.data.length });
    onInput(b, text, mirror);
  });
  return text;
}
const pageIcon = (n, size = 16) => (n.icon ? el("span", { className: "emoji", text: n.icon, ariaHidden: "true" }) : icon(n.kind === "database" ? "all" : "file", size));

// ---- pages inside a page ----

// where the person came from, each with the place it is left at
const came = [];
function stepInto(page, from, block, focus = false) {
  came.push({ page: from, block, top: document.getElementById("view").scrollTop });
  if (came.length > 50) came.shift();
  go("pages", { page, focus });
}
function stepBack() {
  let to = came.pop();
  while (to && !tree.some((n) => n.id === to.page)) to = came.pop();
  if (!to) return false;
  go("pages", { page: to.page, at: to });
  return true;
}
window.addEventListener("keydown", (e) => { if (e.altKey && e.key === "ArrowLeft" && here() === "pages" && stepBack()) e.preventDefault(); });

// "/page" and "/database": made first, so that a refusal leaves the line as it
// was. A page is stepped into, a table stands where it was asked for
async function pageInside(b, mirror, kind) {
  let id;
  try { id = (await ask({ do: "add_page", parent: mirror.id, section: tree.find((n) => n.id === mirror.id)?.section, kind })).id; } catch (e) { fail(e); return; }
  if (shown !== mirror.id) return;
  const at = mirror.blocks.indexOf(b), next = mirror.blocks[at + 1];
  send({ do: "move_block", block: `page:${id}`, after: b.id });
  if (b.depth) send({ do: "set_prop", block: `page:${id}`, key: "depth", value: b.depth });
  // the line the command was typed in goes on under it when there is none
  if (next) send({ do: "delete_block", block: b.id });
  else { sendText(b, ""); send({ do: "set_type", block: b.id, type: "text" }); send({ do: "move_block", block: b.id, after: `page:${id}` }); }
  if (kind === "database") {
    send({ do: "set_prop", block: `page:${id}`, key: "inline", value: true });
    // three rows to write in at once
    await dbEdit(id, [0, 1, 2].map(() => ({ do: "add_row", row: newId() }))).catch(() => null); // `dbEdit` said why, the table is there
  }
  await flush();
  open.add(mirror.id);
  if (kind === "database") {
    await pages.changed(["pages"]);
    await takeIn();
    if (shown === mirror.id) view?.focusAt(`page:${id}`, 0);
    return;
  }
  stepInto(id, mirror.id, next?.id ?? b.id, true);
}

// a plain table becomes a database in its place. That is whole before the table
// goes, which undo brings back
const AT_ONCE = 1500; // edits in one call (the app takes 2,000)
async function becomeDatabase(b, mirror) {
  let id, whole = false;
  try {
    await flush();
    id = (await ask({ do: "add_page", parent: mirror.id, section: tree.find((n) => n.id === mirror.id)?.section, kind: "database" })).id;
    // (one moment for all: their ids stand in the table's order)
    const now = Date.now();
    const all = asDatabase(b.table, newId, (c) => columnId(now, String(c).padStart(4, "0")));
    for (let i = 0; i < all.length; i += AT_ONCE) await ask({ do: "db_edit", page: id, edits: all.slice(i, i + AT_ONCE) });
    whole = true;
  } catch (e) { fail(e); }
  // (nor one where the person has gone on, or another device took the table out)
  if (!whole || shown !== mirror.id || !view?.mirror.blocks.some((x) => x.id === b.id)) {
    if (id) await ask({ do: "delete_page", page: id }).catch(fail);
    return;
  }
  send({ do: "move_block", block: `page:${id}`, after: b.id });
  if (b.depth) send({ do: "set_prop", block: `page:${id}`, key: "depth", value: b.depth });
  send({ do: "set_prop", block: `page:${id}`, key: "inline", value: true });
  // a step of its own: undone, the table is back and the database stays
  step.cut();
  send({ do: "delete_block", block: b.id });
  step.cut();
  await flush();
  open.add(mirror.id);
  await pages.changed(["pages"]);
  await takeIn();
  if (shown === mirror.id) view?.focusAt(`page:${id}`, 0);
}

// the page goes to Deleted, with its way back there
async function removeLine(b, mirror) {
  mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
  send({ do: "delete_block", block: b.id });
  redrawBlocks(mirror, null, 0);
  await flush();
  toast(`${b.title || "Untitled"} is in Deleted`, "", async () => {
    try { await ask({ do: "put_back", page: b.page }); } catch (e) { fail(e); return; }
    if (here() === "pages") { pages.changed(["pages"]); if (shown === mirror.id) takeIn(); }
  });
  if (here() === "pages" && shown === mirror.id) pages.changed(["pages"]);
}

// the pages that link to this one
// the open page's name in the sidebar (a row's page is not in it)
function sideName(title) {
  const l = document.querySelector(".pt.on .label");
  if (l) l.textContent = title || "Untitled";
}
async function linkedFrom(page, into) {
  const r = await ask({ do: "links_to", page }).catch(() => null); // the page is whole without it
  if (!r?.pages.length || !into.isConnected && shown !== page) return;
  into.replaceChildren(el("h2", { text: "Linked from" }), ...r.pages.map((n) => el("button", { type: "button", className: "phit", onclick: () => stepInto(n.id, page) }, // the whole row opens it
    pageIcon(n), el("span", { className: "what" }, el("b", { text: n.title || "Untitled" }), el("span", { text: n.text })))));
}

// the pages this one is in, the outermost first
function pathOf(page) {
  const up = [];
  for (let n = tree.find((x) => x.id === page); n?.parent; ) { n = tree.find((x) => x.id === n.parent); if (n) up.unshift(n); }
  return up.length ? el("nav", { className: "ppath", ariaLabel: "This page is in" }, ...up.flatMap((n) => [
    el("c-button", { variant: "quiet", icon: n.icon ? "" : n.kind === "database" ? "all" : "file", label: `${n.icon ? `${n.icon} ` : ""}${n.title || "Untitled"}`, onclick: () => go("pages", { page: n.id }) }), el("i", { text: "/", ariaHidden: "true" })])) : null;
}

// ---- a table that stands in a page (its line has `inline`) ----

// those of the open page: each is made once, and goes along when the lines are
// drawn again
const insets = new Map();
function insetEl(b, mirror, focusAt) {
  const had = insets.get(b.page);
  if (had) { had.says(b, mirror); return had.row; }
  const { holder, draw, first } = databaseBox(b.page, true);
  let now = b, on = mirror;
  const go = (to) => { const next = on.blocks[near(on, on.blocks.indexOf(now), to)]; if (next) focusAt(next.id, to < 0 ? "end" : 0); };
  const title = el("div", { className: "pititle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "The table's title", dataset: { placeholder: "Untitled" }, textContent: b.title,
    oninput: () => {
      const was = now.title, to = plain(title);
      now.title = to;
      const n = tree.find((x) => x.id === now.page);
      if (n) n.title = to;
      const side = document.querySelector(`.pages-side [data-page="${CSS.escape(now.page)}"] .label`);
      if (side) side.textContent = to || "Untitled";
      sendTo(now.page, { do: "set_title", page: now.page, title: to }, was);
    },
    onkeydown: (e) => {
      const to = { ArrowUp: -1, ArrowDown: 1 }[e.key];
      if (to) { e.preventDefault(); go(to); }
      if (e.key === "Enter") { e.preventDefault(); holder.querySelector("td input, td select")?.focus(); }
    } });
  const more = el("c-iconbutton", { icon: "more", size: "small", label: "Table", popup: "menu", onclick: () => openMenu(more, [
    { label: "Open as a page", icon: "full", onpick: () => stepInto(now.page, on.id, now.id) },
    { label: "Show as a line", icon: "minus", onpick: () => { insets.delete(now.page); setInline(now, on, false); } },
    { label: "Delete", icon: "trash", danger: true, onpick: () => { insets.delete(now.page); removeLine(now, on); } }]) });
  const row = el("div", { className: "blk pinset", dataset: { id: b.id } }, el("div", { className: "pihead" }, title, more), holder);
  insets.set(b.page, { row, draw, says: (x, m) => { now = x; on = m; row.className = "blk pinset"; row.dataset.id = x.id; if (plain(title) !== x.title) title.textContent = x.title; } });
  first().catch(fail);
  return row;
}
function setInline(b, mirror, on) {
  b.inline = on;
  send({ do: "set_prop", block: b.id, key: "inline", value: on });
  redrawBlocks(mirror, b.id, 0);
}

function rowEl(b, mirror, index, focusAt) {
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
  if (b.type === "file" && isOwn(b.name)) return own.card(b, mirror);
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
  if (b.type === "table") {
    const remove = () => {
      const last = mirror.blocks.length === 1;
      if (last) addLine(mirror, 0);
      mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
      send({ do: "delete_block", block: b.id });
      redrawBlocks(mirror, (mirror.blocks[index] ?? mirror.blocks.at(-1)).id, 0);
    };
    return el("div", { className: "blk tablecard", dataset: { id: b.id } }, tableEl(b, {
      line: (c) => textEl(c, mirror, focusAt), act: (edit, to) => shaped({ ...edit, block: b.id }, to), remove, become: () => becomeDatabase(b, mirror),
      turn: (key) => { b.table[key] = !b.table[key]; send({ do: "set_prop", block: b.id, key, value: b.table[key] }); redrawBlocks(mirror, null, 0); } }));
  }
  if (b.type === "toc") {
    return el("div", { className: "blk ptoccard", dataset: { id: b.id } }, contents(mirror),
      el("c-iconbutton", { icon: "x", size: "small", label: "Remove", onclick: () => {
        mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
        send({ do: "delete_block", block: b.id });
        redrawBlocks(mirror, null, 0);
      } }));
  }
  if (b.type === "page" && b.inline) return insetEl(b, mirror, focusAt);
  if (b.type === "page") {
    return el("div", { className: "blk pline", dataset: { id: b.id } },
      el("button", { type: "button", className: "pinside", onclick: () => stepInto(b.page, mirror.id, b.id), onkeydown: (e) => { // the whole line opens it
        const to = { ArrowUp: -1, ArrowDown: 1 }[e.key];
        if (to) { e.preventDefault(); const next = mirror.blocks[near(mirror, index, to)]; if (next) focusAt(next.id, to < 0 ? "end" : 0); }
        // a key held down from the line below stops here
        if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); if (!e.repeat) removeLine(b, mirror); }
      } }, pageIcon(b, 18), el("span", { text: b.title || "Untitled" })),
      b.kind === "database" ? el("c-iconbutton", { icon: "down", size: "small", label: "Show the table here", onclick: () => setInline(b, mirror, true) }) : null,
      el("c-iconbutton", { className: "dbx", size: "small", icon: "x", label: `Delete ${b.title || "Untitled"}`, onclick: () => removeLine(b, mirror) }));
  }
  if (b.type === "divider") return el("hr", { className: "blk divider", dataset: { id: b.id }, tabIndex: 0 });
  const mark = b.type === "bullet" ? el("span", { className: "mark", text: "•", ariaHidden: "true" })
    : b.type === "number" ? el("span", { className: "mark", text: `${numbers(mirror.blocks)[index]}.`, ariaHidden: "true" })
      : b.type === "todo" ? tickEl(b, focusAt)
      : b.type === "toggle" ? foldEl(b, mirror)
        : null;
  if (b.type === "callout") {
    const set = (key, value) => { b[key] = value; send({ do: "set_prop", block: b.id, key, value }); };
    const row = el("div", { dataset: { id: b.id } });
    const look = () => { row.className = `blk callout bg-${b.tone || "grey"} ${/\bin\d/.exec(row.className) ?? ""}`; };
    look();
    const tone = el("c-iconbutton", { icon: "tone", size: "small", label: "Colour", popup: "dialog", onclick: async () => {
      const { popover } = await import("../../kit/popover.js");
      const p = popover(tone, { label: "Colour", body: el("c-tones", { label: "Behind", kind: "behind", value: b.tone || "", onchange: (e) => { p.close(); set("tone", e.detail || null); look(); } }) });
    } });
    row.append(iconButton({ what: "Callout icon", current: b.icon ?? "", used: () => recent, choose: (v) => set("icon", v || null) }), textEl(b, mirror, focusAt), tone);
    return row;
  }
  return el("div", { className: `blk ${b.type}`, dataset: { id: b.id } }, mark, textEl(b, mirror, focusAt));
}

// the page's headings, each a way to it
function contents(mirror) {
  const heads = mirror.blocks.filter((x) => /^h[123]$/.test(x.type) && x.text?.trim());
  const top = Math.min(...heads.map((x) => Number(x.type[1])));
  return el("nav", { className: "ptoc", ariaLabel: "Contents" }, ...(heads.length ? heads.map((x) => el("button", { type: "button", className: `d${Number(x.type[1]) - top}`, text: x.text,
    onclick: () => { const t = rowOf(x.id); t?.scrollIntoView({ block: "center" }); view.focusAt(x.id, "end"); } })) : [el("p", { className: "empty", text: "The page's headings will stand here" })]));
}
function drawContents(mirror) {
  for (const n of document.querySelectorAll(".pages-screen .ptoc")) n.replaceWith(contents(mirror));
}

// The box is part of its line: a click on it leaves the cursor in the line, and
// Enter on it goes on as in the text. A finger's touch brings up no keyboard
function tickEl(b, focusAt) {
  const line = () => tick.closest(".blk").querySelector(".txt");
  const tick = el("c-tick", { className: "tick", checked: Boolean(b.checked), label: "Done",
    onpointerdown: (e) => { if (e.pointerType !== "touch" && document.activeElement !== line()) tick.addEventListener("click", () => focusAt(b.id, "end"), { once: true }); },
    // (the box itself would take the cursor out of the text)
    onmousedown: (e) => e.preventDefault(),
    onkeydown: (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      focusAt(b.id, "end");
      line().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    },
    onchange: (e) => { b.checked = e.detail; send({ do: "set_prop", block: b.id, key: "checked", value: b.checked }); } });
  return tick;
}

// a block's text, its marked runs as elements (the mark's name a class)
const MARK_TAGS = { bold: "b", italic: "i", underline: "u", strike: "s", code: "code" };
function painted(b) {
  if (!b.spans) return [document.createTextNode(b.text ?? "")];
  return b.spans.map((sp) => {
    let node = sp.emoji ? el("span", {}, ...emojiEls(sp)) : document.createTextNode(sp.text);
    if (sp.page) node = linkEl(sp, node);
    for (const m of sp.marks) node = el(MARK_TAGS[m] ?? "span", {}, node);
    const tones = [sp.color && `t-${sp.color}`, sp.highlight && `bg-${sp.highlight}`].filter(Boolean).join(" ");
    if (tones) node = el("span", { className: tones }, node);
    return sp.link ? el("a", { dataset: { to: sp.link }, title: sp.link }, node) : node;
  });
}
// the lines that have or had marks on the screen
const styled = new WeakSet();
function paintText(text, b) {
  if (b.spans) { styled.add(text); text.replaceChildren(...painted(b)); } else text.textContent = b.text ?? "";
}
// the engine puts what is typed where it likes at the edge of a mark
function asPainted(text, b) {
  if (!b.spans && !text.querySelector("b, i, u, s, code, a, span")) return true;
  const has = text.cloneNode(true), want = el("div", {}, ...painted(b));
  has.normalize();
  return has.childNodes.length === want.childNodes.length && [...has.childNodes].every((n, i) => n.isEqualNode(want.childNodes[i]));
}

// The person's own emoji (shared/emoji): the text is the name, `:cat:`, and what is
// seen is the picture once it is there. Its address by the page's copy of it
const drawnEmoji = new Map();
function emojiEls({ text, emoji }) {
  // (two beside each other are one run; what an older app left of a name is words)
  return text.split(/(:[^:\s]+:)/).filter(Boolean).map((t) => {
    if (!/^:[^:\s]+:$/.test(t)) return document.createTextNode(t);
    const e = el("span", { className: "pemo", contentEditable: "false", role: "img", ariaLabel: t, title: t, dataset: { now: t, of: emoji } }, el("span", { text: t }));
    if (drawnEmoji.has(emoji)) drawEmoji(e, drawnEmoji.get(emoji)); else readEmoji(emoji);
    return e;
  });
}
function drawEmoji(e, src) {
  if (!src) return;
  e.classList.add("seen");
  e.style.backgroundImage = `url("${src}")`;
}
const readingEmoji = new Set();
async function readEmoji(file) {
  if (readingEmoji.has(file)) return;
  readingEmoji.add(file);
  try {
    // the person's own is here already; the page's copy, where it is another's or gone from the list
    const src = await picture(file.split("/").at(-1).replace(".png", "")).catch(() => null) // the page's is asked for next
      ?? await ask({ do: "file_show", name: file }).then((r) => `data:${r.mime};base64,${r.base64}`);
    drawnEmoji.set(file, src);
    for (const e of document.querySelectorAll(`.pemo[data-of="${CSS.escape(file)}"]`)) drawEmoji(e, src);
  } catch { /* the name is shown, and it is asked for again when the line is drawn next */ } finally { readingEmoji.delete(file); }
}

// Its text is the one the page has, so that every position counts the same; what
// is seen is what the page it leads to is called now (pages.css, .plink)
function linkEl(sp, words) {
  const now = `${sp.icon ? `${sp.icon} ` : ""}${(sp.gone ? sp.text : sp.title) || "Untitled"}`;
  const a = el("a", { className: `plink${sp.gone ? " gone" : ""}`, contentEditable: "false", role: "link", dataset: { now }, ariaLabel: now,
    title: sp.gone ? "This page is deleted" : "", onclick: (e) => {
      if (sp.gone) return;
      stepInto(sp.page, shown, e.currentTarget.closest("[data-id]")?.dataset.id);
    } }, el("span", {}, words));
  return a;
}

// where the selection is in a block's text, in UTF-16 units
function selection(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode) || !text.contains(sel.focusNode)) return null;
  const r = sel.getRangeAt(0);
  const upTo = (node, off) => { const x = document.createRange(); x.selectNodeContents(text); x.setEnd(node, off); return x.toString().length; };
  return { start: upTo(r.startContainer, r.startOffset), end: upTo(r.endContainer, r.endOffset) };
}

function select(t, where) {
  // beside a link to a page or an emoji, never in it: nothing can be typed there
  const beside = (x, left) => { const a = x.parentElement.closest(".plink, .pemo"); return a ? [a.parentNode, [...a.parentNode.childNodes].indexOf(a) + (left ? 1 : 0)] : [x, left]; };
  const find = (n) => { const w = document.createTreeWalker(t, NodeFilter.SHOW_TEXT); let left = n; for (let x = w.nextNode(); x; x = w.nextNode()) { if (left <= x.length) return beside(x, left); left -= x.length; } return [t, t.childNodes.length]; };
  const r = document.createRange();
  r.setStart(...find(where.start));
  r.setEnd(...find(where.end));
  const s = getSelection();
  s.removeAllRanges();
  s.addRange(r);
}

const MARK_KEYS = { b: "bold", i: "italic", u: "underline", e: "code" };
// what was turned on or off with nothing chosen, for what is typed at that place
let next = null;
// the colour given last
let lastTone = ["highlight", "yellow"];

function sendMark(b, start, end, key, to) {
  send({ do: "mark", block: b.id, start, end, key, on: Boolean(to), ...(typeof to === "string" && to ? { value: to } : {}) });
}
// `to`: true or a value, or nothing to take the mark away. Shown at once, then sent
function putMark(b, { start, end }, key, to) {
  const text = rowOf(b.id);
  if (!text || start === end) return;
  if (to && (key === "color" || key === "highlight")) lastTone = [key, to];
  b.spans = marked(runsOf(b), start, end, key, to);
  paintText(text, b);
  text.focus({ preventScroll: true });
  select(text, { start, end });
  sendMark(b, start, end, key, to);
}
function toggleMark(key, b, text) {
  const at = composing ? null : selection(text);
  if (!at) return;
  if (at.start !== at.end) { putMark(b, at, key, !carried(runsOf(b), at.start, at.end, key)); return; }
  const set = turned(runsOf(b), at.start, next?.block === b.id && next.at === at.start ? next.set : null, key);
  next = set && { block: b.id, at: at.start, set };
}

// what a line can become, for a menu; nothing for one that is not words
const becomes = (b) => (b.type === "cell" || CARDS.includes(b.type) || b.type === "page" ? [] : LINES.map((k) => ({ label: k.label, checked: k.type === b.type, onpick: () => become(b, k.type) })));
function become(b, type) {
  const row = rowOf(b.id), at = row?.contains(document.activeElement) && selection(row);
  b.type = type;
  send({ do: "set_type", block: b.id, type });
  redrawBlocks(view.mirror, b.id, at || "end");
}

// (its parts of the kit are not read before a page is drawn)
let shownBar = null;
const bar = {
  ready: () => (shownBar ??= import("./bar.js").then((m) => m.markBar(barOf))),
  link: () => bar.ready().then((b) => b.link(), fail),
  shut: () => shownBar?.then((b) => b.shut(), () => {}), // said when it was asked for
};
const barOf = {
  chosen() {
    const text = document.activeElement?.closest(".pages-screen .blocks .txt");
    const b = text && view && lines(view.mirror.blocks).find((x) => x.id === text.closest("[data-id]")?.dataset.id);
    const at = b && !composing && selection(text);
    return at && at.start !== at.end ? { b, ...at } : null;
  },
  put: (on, key, to) => putMark(on.b, on, key, to),
  kinds: becomes,
};

// Ctrl or Cmd with B, I, U, E (code), Shift+S or Shift+X (struck), K (a link), Shift+H (the last colour)
function markKey(e, b, text) {
  const k = e.key.toLowerCase();
  const key = !e.shiftKey ? MARK_KEYS[k] : k === "s" || k === "x" ? "strike" : null;
  if (key) toggleMark(key, b, text);
  else if (k === "k" && !e.shiftKey) bar.link();
  else if (k === "h" && e.shiftKey) {
    const at = selection(text), [which, tone] = lastTone;
    if (at) putMark(b, at, which, carried(runsOf(b), at.start, at.end, which) === tone ? "" : tone);
  } else return;
  e.preventDefault();
  e.stopPropagation();
}


// ---- lines inside lines (nest.js) ----

// the toggles shut on this device, by the ids of their lines
const SHUT = "pages-shut";
const shut = new Set((() => { try { return JSON.parse(localStorage.getItem(SHUT)) ?? []; } catch { return []; } })());
function foldEl(b, mirror) {
  const open = !shut.has(b.id);
  return el("span", { className: "fold" }, el("c-iconbutton", { icon: "down", size: "small", label: open ? "Close" : "Open", onclick: () => turnFold(b, mirror, open) }));
}
function turnFold(b, mirror, close) {
  if (close) shut.add(b.id); else shut.delete(b.id);
  // (one made in this window has its lasting name at the next read)
  const kept = [...shut].filter((id) => !id.startsWith("new-")).slice(-500);
  try { localStorage.setItem(SHUT, JSON.stringify(kept)); } catch { /* this run only */ }
  const row = document.querySelector(`.pages-screen .blocks [data-id="${CSS.escape(b.id)}"]`);
  const had = row?.querySelector(".fold")?.contains(document.activeElement);
  row?.querySelector(".fold")?.replaceWith(foldEl(b, mirror));
  nest(mirror);
  if (had) row.querySelector(".fold button").focus();
}
// how far in each line stands, and which are out of sight
function nest(mirror, body = document.querySelector(".pages-screen .blocks")) {
  const rows = body?.children ?? [], d = depths(mirror.blocks), gone = folded(mirror.blocks, shut, d);
  mirror.blocks.forEach((b, i) => {
    const row = rows[i];
    if (!row) return;
    for (const c of [...row.classList]) if (/^in\d$/.test(c)) row.classList.remove(c);
    if (d[i]) row.classList.add(`in${d[i]}`);
    row.classList.toggle("shut", b.type === "toggle" && shut.has(b.id));
    row.hidden = gone.has(i);
  });
}
// the next line in sight, up or down
function near(mirror, i, to) {
  const gone = folded(mirror.blocks, shut);
  for (i += to; gone.has(i); ) i += to;
  return i;
}
// a line, with what stands in it, one step in or out
function shift(b, mirror, by) {
  const to = shifted(mirror.blocks, mirror.blocks.indexOf(b), by);
  if (!to) return false;
  const at = caret(rowOf(b.id));
  for (const [i, depth] of to) setDepth(mirror.blocks[i], depth);
  // (what it went into may be shut)
  for (const t of over(mirror.blocks, mirror.blocks.indexOf(b))) shut.delete(t.id);
  redrawBlocks(mirror, b.id, at);
  return true;
}
// a line, with what stands inside it, to another place
function moveTo(b, mirror, gap, depth) {
  const m = placed(mirror.blocks, mirror.blocks.indexOf(b), gap, depth);
  if (!m) return false;
  const row = rowOf(b.id), at = row?.contains(document.activeElement) ? caret(row) : 0;
  step.cut();
  mirror.blocks.splice(0, mirror.blocks.length, ...m.list);
  m.depths.forEach((deep, k) => {
    const x = m.list[m.at + k];
    send({ do: "move_block", block: x.id, after: m.list[m.at + k - 1]?.id ?? null });
    setDepth(x, deep);
  });
  for (const t of over(mirror.blocks, m.at)) shut.delete(t.id);
  redrawBlocks(mirror, b.id, at);
  return true;
}
const moveBeside = (b, mirror, to) => { const g = beside(mirror.blocks, mirror.blocks.indexOf(b), to); return Boolean(g) && moveTo(b, mirror, g.gap, g.depth); };
// the lines of `b` and what stands inside it
const within = (b, mirror) => { const i = mirror.blocks.indexOf(b); return mirror.blocks.slice(i, behind(depths(mirror.blocks), i)); };
function copyLine(b, mirror) {
  const lines = within(b, mirror), fresh = lines.map(() => `new-${crypto.randomUUID()}`);
  shaped({ do: "copy_blocks", block: b.id, blocks: lines.map((x) => x.id), after: lines.at(-1).id, new: fresh }, () => ({ id: fresh[0] }));
}
function dropLine(b, mirror) {
  if (b.type === "page") { insets.delete(b.page); removeLine(b, mirror); return; }
  // (a page inside it goes to Deleted, by its own line)
  const lines = within(b, mirror).filter((x) => x.type !== "page"), i = mirror.blocks.indexOf(b);
  step.cut();
  for (const x of lines) { mirror.blocks.splice(mirror.blocks.indexOf(x), 1); send({ do: "delete_block", block: x.id }); }
  if (!mirror.blocks.length) addLine(mirror, 0);
  redrawBlocks(mirror, (mirror.blocks[i] ?? mirror.blocks.at(-1)).id, 0);
}
function lineItems(b, mirror) {
  const kinds = becomes(b), way = (to) => Boolean(beside(mirror.blocks, mirror.blocks.indexOf(b), to));
  return [
    ...(b.type === "page" ? [] : [{ label: "Duplicate", icon: "copy", hint: "Ctrl D", onpick: () => copyLine(b, mirror) }]),
    { label: "Move up", hint: "Ctrl Shift ↑", disabled: !way(-1), onpick: () => moveBeside(b, mirror, -1) },
    { label: "Move down", hint: "Ctrl Shift ↓", disabled: !way(1), onpick: () => moveBeside(b, mirror, 1) },
    { label: "Delete", icon: "trash", danger: true, onpick: () => dropLine(b, mirror) },
    ...(kinds.length ? ["-", { heading: "Turn into" }, ...kinds] : [])];
}
function setDepth(b, depth) {
  if ((b.depth ?? 0) === depth) return;
  b.depth = depth || undefined;
  send({ do: "set_prop", block: b.id, key: "depth", value: depth });
}

function plain(t) { return t.textContent.replace(/\u200b/g, ""); }

// `spans`: how it is marked now. The app marks what is new by what stands
// before it, as `typed` does; where that is not what is meant, it is told
function sendText(b, text, spans) {
  const was = b.text ?? "", runs = runsOf(b);
  send({ do: "set_text", block: b.id, text }, was, Boolean(b.spans));
  b.text = text;
  b.spans = spans;
  for (const { start, end, key, to } of toTell(runs, was, text, spans)) sendMark(b, start, end, key, to);
}

function onInput(b, text, mirror) {
  let value = plain(text);
  const was = b.text ?? "", runs = runsOf(b);
  const s = b.type === "text" && shortcuts ? shortcut(value) : null;
  if (s) {
    // as typed, first: one undo gives that back
    sendText(b, value, typed(runs, was, value).spans);
    step.cut();
    b.type = s.type;
    value = s.rest;
    send({ do: "set_type", block: b.id, type: s.type });
    sendText(b, value, typed(runsOf(b), b.text, value).spans);
    redrawBlocks(mirror, b.id, value.length);
    return;
  }
  const at = b.type === "code" ? null : asked(value, caret(text));
  // an engine may leave a line break behind in a line with nothing in it
  if (!value && text.firstChild) text.replaceChildren();
  const now = typed(runs, was, value, caret(text));
  let { spans } = now;
  if (next?.block === b.id && next.at === now.from && now.end > now.from) for (const [key, to] of Object.entries(next.set)) spans = marked(spans ?? [{ text: value, marks: [] }], now.from, now.end, key, to);
  // (a word an input method is still making keeps it: the word is typed anew with each key)
  if (!composing) next = null;
  sendText(b, value, spans);
  // Markdown's marks around words, closed by the letter just typed
  const made = b.type !== "code" && shortcuts && !composing && now.end === now.from + 1 && around(value, now.end);
  if (made) {
    // as typed, first: one undo gives that back
    step.cut();
    const { from, inner, key, to } = made, size = (value.length - made.end), lead = made.key === "link" ? 1 : (made.end - from - inner.length) / 2;
    const runs = runsOf(b), at = from + inner.length;
    const words = marked([...cut(runs, 0, from), ...cut(runs, from + lead, from + lead + inner.length), ...cut(runs, made.end, value.length)], from, at, key, to);
    value = value.slice(0, from) + inner + (size ? value.slice(-size) : "");
    sendText(b, value, words);
    paintText(text, b);
    select(text, { start: at, end: at });
    // what is typed on is as it was before them
    next = carried([{ marks: [], ...under(runsOf(b), at), text: "x" }], 0, 1, key) ? { block: b.id, at, set: { [key]: false } } : null;
    closeSlash();
    return;
  }
  if (/^h[123]$/.test(b.type)) drawContents(mirror);
  if (!composing && !asPainted(text, b)) { const at = selection(text); paintText(text, b); if (at) select(text, at); }
  const part = b.type === "code" ? null : commandAsked(value, caret(text));
  if (b.type !== "code" && b.type !== "cell" && !CARDS.includes(b.type) && value.startsWith("/") && (!part || part.to === value.length)) slash(text, b, mirror, value.slice(1));
  else if (at) offerPages(text, b, mirror, at, value.startsWith("[[", at.from) ? 2 : 1);
  // (a table's cell takes words, no lines, and what is no text becomes none)
  else if (part) offer(text, b, mirror, found(part.query).filter((k) => (b.type !== "cell" || inCell(k)) && (becomes(b).length || !["turn", "become"].includes(k.does))).map((k) => ({ ...k, part })), part.query);
  else if (b.type !== "code" && emojiAsked(value, caret(text))) offerEmoji(text, b, mirror, emojiAsked(value, caret(text)));
  else closeSlash();
}

// an emoji by its name, behind ":"; the list is read the first time
async function offerEmoji(text, b, mirror, { from, to, query }) {
  const [list, mine] = await Promise.all([emojiFor(query), ownFor(query)]);
  if (!text.isConnected || caret(text) !== to || b.text.slice(from, to).slice(1).replace(/[_-]/g, " ") !== query) return;
  offer(text, b, mirror, [...mine.map((own) => ({ own, label: own.name, hint: "", from, to })), ...list.map(([emoji, name]) => ({ emoji, label: `${emoji} ${name}`, hint: "", from, to }))].slice(0, 8));
}
function putEmoji(b, from, to, emoji) {
  used(emoji);
  putWords(b, from, to, emoji);
}
// one of the person's own: its name, with the page's copy of the picture
async function putOwn(b, from, to, { id }) {
  const page = view.mirror.id, runs = lines(view.mirror.blocks).flatMap((x) => x.spans ?? []);
  try {
    // this page has it already
    const has = runs.find((r) => r.emoji?.endsWith(`/${id}.png`) && /^:[^:\s]+:/.test(r.text));
    const { name, file } = has ? { name: has.text.split(":")[1], file: has.emoji } : await ask({ do: "emoji_use", page, id });
    if (view?.mirror.id !== page) return;
    const end = Math.min(to, (b.text ?? "").length);
    putWords(b, Math.min(from, end), end, `:${name}:`, file);
  } catch (e) { fail(e); }
}
// `emoji`: the words are the name of this picture
function putWords(b, from, to, words, emoji = "") {
  const text = rowOf(b.id), was = b.text ?? "", value = was.slice(0, from) + words + was.slice(to), at = from + words.length;
  // behind the word first, so that it looks as the word does, not as what is before it
  const both = was.slice(0, to) + words + was.slice(to), { spans } = typed(runsOf(b), was, both, to + words.length);
  step.cut();
  const all = typed(runsOf({ ...b, text: both, spans }), both, value, from).spans;
  sendText(b, value, emoji ? marked(all ?? runsOf({ text: value }), from, at, "emoji", emoji) : all);
  step.cut();
  if (!text) return;
  paintText(text, b);
  text.focus();
  select(text, { start: at, end: at });
}
function used(v) {
  recent = [v, ...recent.filter((x) => x !== v)];
  ask({ do: "prefs", icon: v }).catch(() => { /* only the order of the picker */ });
}

function caret(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode)) return text.textContent.length;
  const r = sel.getRangeAt(0).cloneRange();
  r.selectNodeContents(text);
  r.setEnd(sel.anchorNode, sel.anchorOffset);
  return r.toString().length;
}

let leaving = false;
function onKey(e, b, text, mirror, focusAt) {
  const i = mirror.blocks.indexOf(b);
  if ((e.ctrlKey || e.metaKey) && !e.altKey) {
    if (b.type === "cell") return;
    const to = e.shiftKey && { ArrowUp: -1, ArrowDown: 1 }[e.key];
    if (to) { e.preventDefault(); closeSlash(); moveBeside(b, mirror, to); }
    else if (!e.shiftKey && e.key.toLowerCase() === "d") { e.preventDefault(); if (!e.repeat) copyLine(b, mirror); }
    return;
  }
  if (menu && ["ArrowDown", "ArrowUp", "Enter", "Escape"].includes(e.key)) { menuKey(e); return; }
  if (b.type === "cell") { cellKey(e, b, text, mirror, focusAt); return; }
  // Tab goes a step in, with Shift out; after Escape it leaves the page, as elsewhere
  if (e.key === "Escape") leaving = true;
  else if (e.key !== "Shift" && e.key !== "Tab") leaving = false;
  if (e.key === "Tab" && !e.altKey && !leaving) { e.preventDefault(); closeSlash(); shift(b, mirror, e.shiftKey ? -1 : 1); return; }
  const card = CARDS.includes(b.type);
  const back = e.key === "Backspace" && caret(text) === 0 && !getSelection().toString();
  // under a card, Backspace at their start makes a line of the words
  if ((e.key === "Enter" && !e.shiftKey && !e.isComposing) || (back && card)) {
    e.preventDefault();
    const at = caret(text), d = depths(mirror.blocks), end = behind(d, i);
    // an empty line that is the last where it stands goes a step out
    if (!b.text && !card && b.type !== "code" && d[i] && end === i + 1 && (d[i + 1] ?? 0) < d[i]) { shift(b, mirror, -1); return; }
    // an empty list item or quote ends the list
    if (!b.text && !card && b.type !== "text" && b.type !== "code") {
      b.type = "text";
      send({ do: "set_type", block: b.id, type: "text" });
      redrawBlocks(mirror, b.id, 0);
      return;
    }
    const rest = (b.text ?? "").slice(at);
    const keep = (b.text ?? "").slice(0, at);
    // behind a toggle: inside it when it is open, else another below it
    const holds = b.type === "toggle" && (!shut.has(b.id) || (rest && end > i + 1));
    if (holds) shut.delete(b.id);
    const type = !holds && ["bullet", "number", "todo", "toggle"].includes(b.type) ? b.type : "text";
    const below = b.type === "toggle" && !holds && end > i + 1;
    const [left, right] = parted(b.spans, at);
    const nb = { id: `new-${crypto.randomUUID()}`, type, text: rest, spans: right };
    const deep = d[i] + (holds || (!below && end > i + 1) ? 1 : 0);
    b.spans = left;
    b.text = keep;
    mirror.blocks.splice(below ? end : i + 1, 0, nb);
    if (below) send({ do: "add_block", after: mirror.blocks[end - 1].id, new: nb.id, type });
    else send({ do: "split", block: b.id, at, new: nb.id, type });
    setDepth(nb, deep);
    redrawBlocks(mirror, nb.id, 0);
    // marks the window forgot as the person typed
    takeLater();
  } else if (back) {
    if (b.type !== "text") {
      e.preventDefault();
      b.type = "text";
      send({ do: "set_type", block: b.id, type: "text" });
      redrawBlocks(mirror, b.id, 0);
    } else if (shift(b, mirror, -1)) {
      e.preventDefault();
    } else if (i > 0 && !CARDS.includes(mirror.blocks[i - 1].type)) {
      e.preventDefault();
      for (const t of over(mirror.blocks, i - 1)) shut.delete(t.id);
      const prev = mirror.blocks[i - 1];
      const at = (prev.text ?? "").length;
      const runs = (x) => x.spans ?? [{ text: x.text ?? "", marks: [] }];
      if (prev.spans || b.spans) prev.spans = [...runs(prev), ...runs(b)];
      prev.text = (prev.text ?? "") + (b.text ?? "");
      mirror.blocks.splice(i, 1);
      send({ do: "merge", block: b.id, into: prev.id });
      redrawBlocks(mirror, prev.id, at);
      takeLater();
    } else if (i > 0 && !b.text) {
      // an empty line under a card goes; the cursor to the page's line, or on
      e.preventDefault();
      mirror.blocks.splice(i, 1);
      send({ do: "delete_block", block: b.id });
      const prev = mirror.blocks[i - 1];
      redrawBlocks(mirror, prev.type === "page" ? prev.id : mirror.blocks[i]?.id ?? null, 0);
    }
  } else if (e.key === "ArrowUp" && i > 0 && !text.previousSibling && caretOnFirstLine(text)) {
    e.preventDefault();
    focusAt(mirror.blocks[near(mirror, i, -1)].id, "end");
  } else if (e.key === "ArrowDown" && mirror.blocks[near(mirror, i, 1)] && caretOnLastLine(text)) {
    e.preventDefault();
    focusAt(mirror.blocks[near(mirror, i, 1)].id, 0);
  }
}

function cellKey(e, cell, text, mirror, focusAt) {
  const where = place(mirror.blocks, cell), chosen = selection(text);
  if (!where || e.isComposing || e.altKey) return;
  const none = !chosen || chosen.start === chosen.end;
  const to = cellStep(where.b.table, where.r, where.c, e.key, e.shiftKey, { first: none && caretOnFirstLine(text), last: none && caretOnLastLine(text),
    start: none && caret(text) === 0, end: none && caret(text) === text.textContent.length });
  if (!to) return;
  e.preventDefault();
  const i = mirror.blocks.indexOf(where.b);
  if (to === "row") shaped({ do: "add_row", block: where.b.id }, (t) => t.rows.at(-1).cells[0]);
  else if (to === "before") { if (i > 0) focusAt(mirror.blocks[near(mirror, i, -1)].id, "end"); else document.querySelector(".pages-screen .ptitle").focus(); } else if (to === "behind") {
    const next = mirror.blocks[near(mirror, i, 1)] ?? addLine(mirror, mirror.blocks.length);
    focusAt(next.id, 0);
  } else focusAt(to.id, e.key === "ArrowRight" || e.key === "ArrowDown" ? 0 : "end");
}
// cells from a spreadsheet: over a table's from this one on, or a table of
// their own, on this line when it is empty and else under it
function putCells(b, mirror, words) {
  const where = b.type === "cell" ? place(mirror.blocks, b) : null, { r, c } = where ?? { r: 0, c: 0 };
  if (tooMuch(words, r, c)) { fail("That is more than one table holds: 100 columns, 5000 cells"); return; }
  const last = (t) => t.rows[r + words.length - 1]?.cells[c + words.at(-1).length - 1];
  if (where) { shaped({ do: "fill", block: where.b.id, of: b.id, words }, last); return; }
  const on = b.type === "text" && !b.text ? b : addLine(mirror, mirror.blocks.indexOf(b) + 1);
  shaped({ do: "add_table", block: on.id, words }, last);
}
// an empty line at a place, drawn and sent
function addLine(mirror, i) {
  const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
  mirror.blocks.splice(i, 0, nb);
  send({ do: "add_block", after: mirror.blocks[i - 1]?.id ?? null, new: nb.id, type: "text" });
  redrawBlocks(mirror, null, 0);
  return nb;
}

const caretOnFirstLine = (t) => caret(t) <= (t.textContent.indexOf("\n") < 0 ? t.textContent.length : t.textContent.indexOf("\n"));
const caretOnLastLine = (t) => caret(t) > t.textContent.lastIndexOf("\n");

// the account's files, to choose one to embed
// a choice beside the line it is for
async function atLine(b, label, body) {
  const { popover } = await import("../../kit/popover.js");
  const row = document.querySelector(`.pages-screen .blocks [data-id="${CSS.escape(b.id)}"]`);
  return popover(row?.querySelector("button") ?? row, { label, body, className: "pages-pop" });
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
  draw();
  const p = await atLine(b, "Choose a file", el("div", { className: "dbform" }, find, list));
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
  const p = await atLine(b, "Choose a photo", grid);
}

const own = files({ ask, fail, el, icon, size, open: (b, page) => go("file", { name: b.name, page }),
  // for the page they were put into, also when the person is on another by now
  put: async (mirror, edits_) => {
    for (const e of edits_) edits.push(mirror.id, e, mirrors.get(mirror.id)?.drawn);
    await flush();
    if (here() === "pages" && shown === mirror.id) pages.changed(["pages"]);
  },
  remove: (b, mirror) => {
    mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
    send({ do: "delete_block", block: b.id });
    redrawBlocks(mirror, null, 0);
  } });
// files dropped on the window: the app has them, the page asks for them
window.addEventListener("commonty-drop", (e) => {
  if (e.detail === "dropped" && here() === "pages" && view?.title.isConnected) own.add(view.mirror, null, { do: "file_dropped" });
});

// "@" and what was typed behind it becomes a link, with the cursor behind that
async function linkTo(b, mirror, page, start, end) {
  const title = tree.find((n) => n.id === page)?.title.trim() ? tree.find((n) => n.id === page).title : "Untitled";
  send({ do: "link", block: b.id, start, end, page });
  await flush();
  await takeIn();
  if (shown === mirror.id) view?.focusAt(b.id, start + title.length + 1);
}

// ---- the slash menu ----

let menu = null;
let menuAt = 0;
let menuState = null;
function closeSlash() { menu?.remove(); menu = null; menuState = null; }
function slash(text, b, mirror, query) { offer(text, b, mirror, found(query), query); }
function offerPages(text, b, mirror, at, sign = 1) {
  offer(text, b, mirror, pagesFor(tree, at.query).map((n) => ({ link: n.id, label: `${n.icon ? `${n.icon} ` : ""}${n.title || "Untitled"}`, hint: "", from: at.from, to: at.from + at.query.length + sign })), at.query);
}
// `query`: what they were found by; another word begins at the first again
function offer(text, b, mirror, hits, query) {
  if (!hits.length) { closeSlash(); return; }
  menuAt = menuState && menuState.query === query ? Math.min(menuAt, hits.length - 1) : 0;
  menuState = { hits, b, mirror, query };
  menu?.remove();
  menu = el("div", { className: "slash", role: "listbox", ariaLabel: "Commands" },
    ...hits.flatMap((k, i) => [k.group && !query ? el("span", { className: "group", role: "presentation", text: k.group }) : null, el("button", { type: "button", role: "option", ariaSelected: String(i === menuAt),
      onmousedown: (e) => { e.preventDefault(); pick(k); } }, el("span", {}, k.own ? ownImage(k.own) : null, k.own ? " " : null, k.label),
      el("kbd", { text: k.keys ?? k.hint ?? "" }), k.icon ? icon(k.icon, 16) : k.sign ? el("i", { className: k.does === "tone" && k.tone ? `${k.key === "color" ? "t" : "bg"}-${k.tone}` : "", dataset: { sign: k.sign }, ariaHidden: "true" }) : null)]).filter(Boolean));
  text.closest(".blk").append(menu);
  // over the line where there is no room under it
  const r = menu.getBoundingClientRect(), line = text.closest(".blk").getBoundingClientRect(), high = visualViewport?.height ?? innerHeight;
  menu.classList.toggle("over", r.bottom > high && line.top - r.height > 0);
}
function menuKey(e) {
  e.preventDefault();
  const { hits } = menuState;
  if (e.key === "Escape") { closeSlash(); return; }
  if (e.key === "Enter") { pick(hits[menuAt]); return; }
  menuAt = (menuAt + (e.key === "ArrowDown" ? 1 : -1) + hits.length) % hits.length;
  const all = [...menu.querySelectorAll("button")];
  all.forEach((c, i) => { c.ariaSelected = String(i === menuAt); });
  // (its group's name with the first)
  if (menuAt) all[menuAt].scrollIntoView({ block: "nearest" }); else menu.scrollTop = 0;
}
// what is done with the line, or the page, once the command's own words are gone
const ACTS = {
  become: (b, mirror, k) => become(b, k.type),
  turn: (b, mirror) => offer(rowOf(b.id), b, mirror, TURNS.map((k) => ({ ...k, bare: true })), "turn"),
  colour: (b, mirror) => offer(rowOf(b.id), b, mirror, COLOURS.map((k) => ({ ...k, bare: true })), "colour"),
  // all its words, or those still to be typed
  tone(b, mirror, { key, tone }) {
    const text = rowOf(b.id), at = caret(text), end = (b.text ?? "").length;
    if (!end) { lastTone = tone ? [key, tone] : lastTone; next = { block: b.id, at: 0, set: { [key]: tone } }; return; }
    putMark(b, { start: 0, end }, key, tone);
    select(text, { start: at, end: at });
  },
  web(b) {
    const at = caret(rowOf(b.id));
    import("./bar.js").then((m) => m.askLink(rowOf(b.id), { done: (to) => {
      const words = to.replace(/^https?:\/\//, "").replace(/\/$/, ""), end = at + words.length;
      putWords(b, at, at, words);
      putMark(b, { start: at, end }, "link", to);
      select(rowOf(b.id), { start: end, end });
      next = { block: b.id, at: end, set: { link: "" } };
    } })).catch(fail);
  },
  copy: (b, mirror) => copyLine(b, mirror),
  up: (b, mirror) => moveBeside(b, mirror, -1),
  down: (b, mirror) => moveBeside(b, mirror, 1),
  delete: (b, mirror) => dropLine(b, mirror),
  comment: async () => { await commentsPanel(shown); document.querySelector(".cpanel .cnew textarea")?.focus(); },
  history: () => historyBar(shown),
  export: () => exportPopup(shown),
  address: () => copyAddress(shown),
};
function act(k, b, mirror) {
  if (!k.bare) putWords(b, k.part?.from ?? 0, k.part?.to ?? b.text.length, "");
  ACTS[k.does](b, mirror, k);
}
// a command within a line: what it writes goes where it was typed, what it
// makes goes below the line
function command({ part: { from, to }, ...k }, b, mirror) {
  // before the words of a line it is about that line
  if (!from && LINES.some((l) => l.type === k.type) && becomes(b).length) { putWords(b, from, to, ""); become(b, k.type); return; }
  if (k.writes) {
    putWords(b, from, to, k.writes());
    if (k.type === "emoji") askEmoji(b, from);
    if (k.type === "link") offerPages(rowOf(b.id), b, mirror, { from, query: "" });
    return;
  }
  putWords(b, from, to, "");
  const d = depths(mirror.blocks), i = mirror.blocks.indexOf(b), nb = addLine(mirror, behind(d, i));
  setDepth(nb, d[i]);
  redrawBlocks(mirror, nb.id, 0);
  menuState = { hits: [], b: nb, mirror };
  pick(k);
}
function askEmoji(b, at) {
  pickEmoji({ anchor: rowOf(b.id), used: () => recent, choose: (v) => putEmoji(b, at, at, v), own: (e) => putOwn(b, at, at, e) }).catch(fail);
}
function pick(k) {
  const { b, mirror } = menuState;
  closeSlash();
  menuAt = 0;
  if (k.link) { linkTo(b, mirror, k.link, k.from, k.to); return; }
  if (k.does) { act(k, b, mirror); return; }
  if (k.part) { command(k, b, mirror); return; }
  if (k.own) { putOwn(b, k.from, k.to, k.own); return; }
  if (k.emoji) { putEmoji(b, k.from, k.to, k.emoji); return; }
  if (k.type === "attach") {
    sendText(b, "");
    redrawBlocks(mirror, b.id, 0);
    own.add(mirror, b, { do: "file_add", only: k.only });
    return;
  }
  if (k.type === "page" || k.type === "database") { pageInside(b, mirror, k.type); return; }
  sendText(b, "");
  if (k.type === "table") {
    shaped({ do: "add_table", block: b.id, rows: 3, cols: 3 }, (t) => t.rows[0]?.cells[0]);
    return;
  }
  if (k.writes) {
    const words = k.writes();
    sendText(b, words);
    redrawBlocks(mirror, b.id, words.length);
    // (an "@" asks which page)
    if (k.type === "emoji") askEmoji(b, 0);
    if (k.type === "link") offerPages(rowOf(b.id), b, mirror, { from: 0, query: "" });
    return;
  }
  if (k.type === "divider" || k.type === "toc") {
    b.type = k.type;
    send({ do: "set_type", block: b.id, type: k.type });
    const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
    mirror.blocks.splice(mirror.blocks.indexOf(b) + 1, 0, nb);
    send({ do: "add_block", after: b.id, new: nb.id, type: "text" });
    redrawBlocks(mirror, nb.id, 0);
    return;
  }
  b.type = k.type;
  send({ do: "set_type", block: b.id, type: k.type });
  if (k.type === "callout") { b.icon = "💡"; send({ do: "set_prop", block: b.id, key: "icon", value: b.icon }); }
  if (k.type === "file") pickFile(b, mirror);
  if (k.type === "photo") pickPhoto(b, mirror);
  redrawBlocks(mirror, b.id, 0);
}

// ---- drawing ----

let drawBlocks = () => {};
function redrawBlocks(mirror, focus, at) { drawBlocks(mirror, focus, at); }

function pageView(page, data) {
  const mirror = { id: page, title: data.title ?? "", icon: data.icon, drawn: data.drawn, blocks: data.blocks.map((b) => ({ ...b })) };
  for (const id of mirrors.keys()) if (!edits.waits(id)) mirrors.delete(id);
  mirrors.set(page, mirror);
  insets.clear();
  if (own.of !== page) { own.of = page; own.forget(); }
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title",
    dataset: { placeholder: "Untitled" }, textContent: mirror.title,
    oninput: () => { const was = mirror.title; mirror.title = plain(title); send({ do: "set_title", page, title: mirror.title }, was);
      const n = tree.find((x) => x.id === page); if (n) { n.title = mirror.title; sideName(mirror.title); } },
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); body.querySelector(".txt")?.focus(); } } });
  const body = el("div", { className: "blocks", ariaLabel: "Page" });
  const grip = handle({ body, items: (i) => lineItems(mirror.blocks[i], mirror),
    drop: (i, gap) => moveTo(mirror.blocks[i], mirror, gap, depths(mirror.blocks)[gap] ?? 0) });
  const focusAt = (id, where) => {
    // (into a table from above: its first cell, from below its last line)
    const all = body.querySelectorAll(`[data-id="${CSS.escape(id)}"] .txt`);
    const t = typeof where === "object" ? rowOf(id) : where === "end" ? [...all].at(-1) : all[0];
    // one inside a toggle that is shut is shown first
    const i = mirror.blocks.findIndex((b) => b.id === id);
    if (i > 0 && body.children[i]?.hidden) for (const o of over(mirror.blocks, i)) if (shut.has(o.id)) turnFold(o, mirror, false);
    if (!t) { body.querySelector(`[data-id="${CSS.escape(id)}"] .pinside, [data-id="${CSS.escape(id)}"] .pititle`)?.focus(); return; }
    t.focus();
    if (where && typeof where === "object") { select(t, where); return; }
    const n = where === "end" ? t.textContent.length : Math.min(where, t.textContent.length);
    select(t, { start: n, end: n });
  };
  drawBlocks = (m, focus, at) => {
    // a field in a table that stands here goes along, with what is typed in it
    const field = document.activeElement?.closest(".pinset") ? document.activeElement : null;
    if (field) saveCell();
    body.replaceChildren(...m.blocks.map((b, i) => blockEl(b, m, i, focusAt)));
    if (field?.isConnected && !focus) field.focus();
    nest(m, body);
    if (focus) focusAt(focus, at);
    // (last: it goes by the line that has the cursor now)
    grip.drawn();
  };
  drawBlocks(mirror);
  body.addEventListener("paste", (e) => {
    const text = e.target.closest?.(".txt"), at = text && selection(text), to = pageIn(e.clipboardData?.getData("text/plain") ?? "");
    const into = at && lines(mirror.blocks).find((b) => b.id === text.closest("[data-id]")?.dataset.id);
    if (to && into && into.type !== "code" && tree.some((n) => n.id === to)) { e.preventDefault(); linkTo(into, mirror, to, at.start, at.end); return; }
    const cells = into && into.type !== "code" && sheet(e.clipboardData.getData("text/plain"), e.clipboardData.getData("text/html"), into.type === "cell");
    if (cells) { e.preventDefault(); putCells(into, mirror, cells); return; }
    const given = [...(e.clipboardData?.files ?? [])];
    if (!given.length || e.clipboardData.getData("text/plain")) return;
    e.preventDefault();
    own.paste(mirror, mirror.blocks.find((b) => b.id === e.target.closest?.("[data-id]")?.dataset.id), given);
  });
  own.look(page, body);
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
  const field = iconPicker(page, data.icon ?? "");
  view = { mirror, title, icon: field, focusAt };
  const from = el("div", { className: "pfrom" });
  linkedFrom(page, from);
  const fields = data.row ? rowFields(data.row) : null;
  view.fields = fields;
  return el("article", { className: "pbody" }, field, title, ...(fields ? [fields.box] : []), grip.holder, tail, from);
}

// what `open` says, for every drawing: the spaces it names
function hear(o) {
  // a shared space shows only its own pages; the person's own are not in it
  tree = currentSpace()?.id ? o.tree.filter((n) => n.section === currentSpace().id) : o.tree;
  problems = o.problems ?? [];
  deleted = o.deleted ?? {};
  if (o.said) fail(o.said);
  held = o.behind ?? null;
  drawHeld();
  shortcuts = o.prefs?.shortcuts !== false;
  recent = o.prefs?.icons ?? [];
  return o.spaces ?? [];
}

// whether these parameters are of a page, or of a search: not the list alone
function deeper(p) { return Boolean(p?.page || p?.query); }
// what a narrow window shows: the page, and not the list. One that stood beside
// the list in a wide window stays when the window gets narrow
let inPage = false;
const narrow = matchMedia("(max-width: 720px)");
narrow.addEventListener("change", () => {
  if (narrow.matches || here() !== "pages") return;
  inPage = true;
  document.querySelector(".pages-screen")?.classList.add("open");
});

export const pages = {
  frame: "app",
  service: "Pages",
  placeholder: "Search pages",
  // on a phone the list and a page are a screen each: the page when one is asked for
  sub: deeper,
  render(p) {
    bar.ready().catch(fail);
    inPage = deeper(p) || !narrow.matches;
    const wrap = el("div", { className: `pages-screen${inPage ? " open" : ""}` }, el("nav", { className: "side pages-side" }),
      el("div", { className: "pcol" }, heldLine(), el("div", { className: "pmain" }, el("div", { className: "empty", text: "Loading…" }))));
    view = redrawTable = null;
    composing = late = false;
    // the browser's own undo, from its menu: it knows nothing of what came in or was drawn since
    wrap.addEventListener("beforeinput", (e) => {
      if (!/^history(Undo|Redo)$/.test(e.inputType) || !onPage(e.target)) return;
      e.preventDefault();
      turnBack(e.inputType === "historyUndo" ? "undo" : "redo");
    });
    wrap.addEventListener("compositionstart", () => { composing = true; });
    // its last input event comes with it: after that
    wrap.addEventListener("compositionend", (e) => setTimeout(() => {
      composing = false;
      next = null;
      const text = e.target.closest?.(".blocks .txt"), b = text && view && lines(view.mirror.blocks).find((x) => x.id === text.closest("[data-id]")?.dataset.id);
      if (b && !asPainted(text, b)) { const at = selection(text); paintText(text, b); if (at) select(text, at); }
      if (late) takeIn();
    }));
    ask({ do: "open" }).then(async (o) => {
      // the person is on another page by now
      if (!wrap.isConnected) return;
      const inSpace = Boolean(currentSpace()?.id);
      drawn = p;
      const spaces = hear(o);
      if (p.query) {
        wrap.firstChild.replaceWith(sidebar(null, spaces));
        const r = await ask({ do: "search", query: p.query });
        // in a shared space, only that space's pages are found
        if (inSpace) r.hits = r.hits.filter((h) => h.section === currentSpace().id);
        wrap.querySelector(".pmain").replaceChildren(el("div", { className: "psearch" },
          el("h1", { text: `Pages matching "${p.query}"` }),
          ...(r.hits.length ? r.hits.map((h) => el("button", { type: "button", className: "phit", onclick: () => go("pages", { page: h.id }) },
            icon("file", 16), el("span", { className: "what" }, el("b", { text: h.title || "Untitled" }), el("span", { text: h.snippet }))))
            : [el("div", { className: "empty", text: "No page matches" })])));
        return;
      }
      const page = (inSpace ? tree.find((n) => n.id === p.page)?.id ?? null : p.page) ?? (inSpace ? null : o.last) ?? tree.find((n) => !n.parent)?.id ?? null;
      for (let n = tree.find((x) => x.id === page); n?.parent; n = tree.find((x) => x.id === n.parent)) open.add(n.parent);
      wrap.firstChild.replaceWith(sidebar(page, spaces));
      const main = wrap.querySelector(".pmain");
      if (!page) {
        wrap.classList.add("none");
        main.replaceChildren(inSpace
          ? el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: `No pages in ${currentSpace().title} yet` }), el("span", { text: "Pages in a shared space are not available yet." }))
          : held ? el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: "Your pages are still to be read from your boxes" }))
          : el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: "No pages yet" }),
            el("c-button", { label: "New page", onclick: () => newPage(null, "private") }),
            el("button", { type: "button", className: "plain-btn", onclick: (e) => importMenu(PRIVATE_SECTION, e.currentTarget) }, icon("upload", 14), "Import")));
        return;
      }
      shown = page;
      if (tree.find((n) => n.id === page)?.kind === "database") {
        main.replaceChildren(...[menuOf(page, spaces), pathOf(page), await databaseView(page, wrap)].filter(Boolean));
        const from = el("div", { className: "pfrom" });
        main.querySelector(".pbody").append(from);
        linkedFrom(page, from);
        if (p.focus) main.querySelector(".ptitle")?.focus();
        return;
      }
      await reads.next(async () => {
        let data, made, copy;
        do {
          if (!wrap.isConnected) return;
          made = edits.made();
          copy = edits.waits(page) && mirrors.get(page);
          data = copy || await readPage(page, mirrors.get(page)?.drawn);
        } while (edits.made() !== made); // something was still sent meanwhile: read with it
        if (!wrap.isConnected) return;
        main.replaceChildren(...[menuOf(page, spaces), pathOf(page), pageView(page, data)].filter(Boolean));
        if (data.more) takeLater();
        // the window's own copy, as its edits wait: read once they are taken
        if (copy) takeLater();
        if (p.focus) main.querySelector(".ptitle").focus();
        if (p.at) { view.focusAt(p.at.block, 0); document.getElementById("view").scrollTop = p.at.top; }
      });
    }).catch((e) => {
      wrap.querySelector(".pmain").replaceChildren(el("div", { className: "empty", text: "Pages could not be read" }));
      fail(e);
    });
    return wrap;
  },
  back() {
    if (past?.panel.isConnected) { past.shut(); return true; }
    if (stepBack()) return true;
    if (!inPage || !narrow.matches) return false;
    go("pages");
    return true;
  },
  leave() {
    closeSlash();
    bar.shut();
    saveCell();
    // on another screen too the person hears that something is not saved yet
    flush().then(() => { if (holds() && here() !== "pages") fail("Pages: something you typed is not saved yet, and is gone if you lock or close the app. Open Pages to see why."); });
  },
  // another device's changes came in: the list, and the open page in its place
  async changed(services) {
    if (!services.includes("pages")) return;
    const wrap = document.querySelector(".pages-screen");
    const o = await ask({ do: "open" }).catch(() => null);
    if (!o || !wrap?.isConnected) return;
    const spaces = hear(o);
    const on = view?.title.isConnected ? view.mirror.id : redrawTable ? shown : null;
    if (on && tree.some((n) => n.id === on)) {
      wrap.firstChild.replaceWith(sidebar(on, spaces));
      if (redrawTable) redrawTable(); else { takeIn(); for (const t of insets.values()) t.draw(); view?.fields?.draw(); }
    } else if (!on || !edits.waits(on)) go("pages", on ? {} : { ...drawn, focus: false });
  },
  // the header's search: the pages that hold the words
  onSearch(text) { go("pages", { query: text }); },
};

export const screens = { pages };
