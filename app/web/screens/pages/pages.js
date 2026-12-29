// Pages (docs/design/pages.md, Editor): the page tree as the left sidebar
// (Private, one section per space, Shared) and the page beside it:
// a title and a list of blocks, each one short run of text in an editable
// element of its own (shared/editor). The window holds a mirror of the open page; every edit
// is applied to it at once and sent to the app in one `pages` command per
// animation frame. Nothing here holds a key or a document: the app does
"use strict";

import { around, seen } from "./around.js";
import { carry } from "../../kit/carry.js";
import "../../kit/tree.js";
import { el, icon } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { ready as photosReady, screenUrl, tileUrl } from "../photos/photos.js";
import "../../shared/kit/tick.js";
import "../../shared/kit/tones.js";
import { invoke, go, here, fail, size, status, toast } from "../../app.js";
import * as device from "../../here.js";
import { currentSpace, spaceList } from "../../space.js";
import { hold, tell } from "../../leaving.js";
import { cell as cellOf } from "./cell.js";
import { onlyHere, sender, unsaved } from "./edits.js";
import { exportPage } from "./export.js";
import { filterBody, findable, given, inForce, many as manyOf, paintBody, sortBody, start as startOf } from "./filter.js";
import { ticked } from "./ticked.js";
import { columnId, fields } from "./fields.js";
import { stand } from "./stand.js";
import { base64, files, isOwn, ownName } from "./files.js";
import { addressIn, filling, goes, isStatus, isWriter, joined, kindOf, namesOf, numbered, stageOf, STAGES, stamped, toneOf, typed, writersIn } from "./grid.js";
import { dressed, mailIn, part, phoneIn, words as inWords } from "./numbers.js";
import { turned } from "./turned.js";
import { besideOf, heldOf, hidden, laid, NARROW, ordered, partsOf, placed, summed, sumsOf, WIDE, wideOf } from "./layout.js";
import { BY, canGroup, SCALES } from "./groups.js";
import { TONES } from "../../shared/kit/tones.js";
import { groupedBy, datesOf, views } from "./views.js";
import { atOf, isWhen, whenOf, whenSeen } from "./when.js";
import * as choices from "./options.js";
import { iconButton } from "../../shared/emoji/picker.js";
import { forget as forgetSigns, pictureOf, signs } from "./sign.js";
import { waiting } from "./waiting.js";
import { CARDS, editor, plain, repaint, selection } from "../../shared/editor/editor.js";
import { asked, goneWords, inside as beneath, lineIn, linkOf, pageIn, pagesFor } from "./links.js";
import { pageMenu } from "./menu.js";
import { pageTop } from "./look.js";
import { synced } from "./synced.js";
import { startBox, templateNote } from "./start.js";
import { blank } from "./offers.js";
import { counted, countSaid } from "./words.js";
import { crowd, named } from "./people.js";
import { alone, cardEdits, linkIn, siteOf } from "./preview.js";
import { address } from "../../shared/editor/marks.js";
import { shapeOf, showing, showsHere } from "./live.js";
import { showButton } from "../../shared/embed-frame.js";
import { picker } from "./move.js";
import { writers } from "./writers.js";
import { sideEdge } from "./edge.js";
import { outline } from "./outline.js";
import { clock, dayName } from "./history.js";
import { menus } from "../../shared/editor/menus.js";
import { moved, turns } from "../../shared/editor/take.js";
import { asDatabase, lines, sheet, tooMuch } from "../../shared/editor/table.js";
import { daysFor, say } from "../../shared/editor/dates.js";
import { boxed, boxes, depths, over } from "../../shared/editor/nest.js";
import { steps } from "../../shared/editor/undo.js";

// (a time in a table is on the day of the person's own clock)
const ask = (action) => invoke("pages", { action: action.do === "db_read" ? { ...action, ahead: -60 * new Date().getTimezoneOffset() } : action });
const openMenu = menus(fail);

// edits go one command per animation frame, for the page they were made on
let shown = null;
let framed = false, rests = 0;
// pages as the window has them, kept while the app has not got their edits
const mirrors = new Map();
// why this device can change no page now, and what of the window's is not saved
let held = null;
let standing = { waiting: 0, unwritten: false, why: "", aside: [] };
let holding = 0;
let drawn = {};
const edits = sender(async (command) => {
  const r = await ask(command);
  // (what it reminds of may be another now)
  dispatchEvent(new Event("commonty-dates"));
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
// what a lock took with it unsaved: said once Pages is open again, unless the person had agreed
let lost = false, agreed = false;
export const letGo = () => { agreed = true; };
window.addEventListener("commonty-locked", () => {
  edits.empty();
  lost = (edits.lost() || cells.open !== null || cells.under > 0 || cells.refused) && !agreed || lost;
  agreed = false; cells.open = null; cells.refused = false; mirrors.clear(); reads.forget(); people.forget(); who.forget(); toShare.forget(); forgetSigns();
  tree = []; stars = []; tops.clear(); openAs.clear(); problems = []; deleted = {}; drawn = {}; held = null; view = beside = redrawTable = null; parts = []; came.length = 0;
  for (const o of owns.values()) o.forget();
  owns.clear();
});

const step = steps();
// what a page's own parts send by
const sendOf = (page) => (edit, was, apart) => sendTo(page, { ...edit, step: step.of(page, edit, was) }, was, apart);
function sendTo(page, edit, was, apart) {
  edits.push(page, edit, mirrors.get(page)?.drawn, was, apart);
  // the other places these lines stand in, once the typing rests
  if (parts.some((v) => v.mirror.id === page && v.title.isConnected)) { clearTimeout(rests); rests = setTimeout(takeLater, 250); }
  if (framed) return;
  framed = true;
  requestAnimationFrame(() => { framed = false; flush(); });
}

function heldLine() {
  const text = unsaved(standing, held), alone = onlyHere(tree.find((n) => n.id === shown)?.here);
  const { aside } = standing;
  return el("div", { className: "pheld", role: "status", hidden: !text && !alone && !aside.length },
    ...(text ? [el("p", { text })] : []), ...(alone ? [el("p", { className: "phere", text: alone })] : []),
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

// the pages on the screen, the one looked at and a row's beside it: each with its
// mirror, title, icon field, editor, the tables in it, its files and what it sends by
let view = null;
let beside = null;
// the places in them where lines of a page stand once more (synced.js)
let parts = [];
const sheets = () => [view, beside, ...parts].filter((v) => v?.title.isConnected);
const onScreen = (mirror) => Boolean(mirror.v?.title.isConnected);
// the one the person is in
const inPart = () => parts.find((v) => v.title.isConnected && v.ed?.body === document.activeElement?.closest(".blocks"));
const active = () => inPart() ?? (beside?.panel.contains(document.activeElement) || !view?.title.isConnected ? [view, beside].filter((v) => v?.title.isConnected).at(-1) : view);
let redrawTable = null;
// a word an input method has not finished is never redrawn
let composing = false;
let late = false;

const reads = turns();
// `on`: the drawing the window still shows of it. Asked in turn (`reads`), and
// waited for however long it takes: one given up could still reach the app after
// a newer one, which would lose the drawing it gave. A lock ends the wait
const readPage = (page, on, at) => ask({ do: "read", page, window: true, part: ![view, beside].some((v) => v?.mirror.id === page) && parts.some((v) => v.mirror.id === page), on, at, keep: [...edits.pages(), ...sheets().map((v) => v.mirror.id)] });

function takeLater() {
  late = true;
  if (!composing) setTimeout(() => { if (late) takeIn(); }, 300);
}
const takeIn = () => reads.again(readNew);
async function readNew() {
  late = false;
  // (a page that stands in several places is read once)
  const had = new Set();
  for (const v of sheets()) if (!had.has(v.mirror.id)) { had.add(v.mirror.id); await readInto(v); }
}
async function readInto(v) {
  if (!v.title.isConnected) return;
  // what the person typed goes first
  if (composing || edits.waits(v.mirror.id)) { takeLater(); return; }
  const made = edits.made();
  const cursor = () => (sheets().find((x) => x.mirror.id === v.mirror.id && x.ed.body === document.activeElement?.closest(".blocks")) ?? v).ed.cursor(), at = cursor();
  const data = await readPage(v.mirror.id, v.mirror.drawn, at).catch(() => null);
  if (!data || !v.title.isConnected) return;
  if (composing || edits.made() !== made || JSON.stringify(cursor()) !== JSON.stringify(at)) { takeLater(); return; }
  drawTaken(v, data);
  if (v === view) talked(v);
  // more of it once the window has moved on from the older drawing
  if (data.more) takeLater();
}

// what was read of a page goes to every place its lines stand
function drawTaken(v, data) {
  const { id } = v.mirror, known = mirrors.get(id);
  if (known) known.drawn = data.drawn;
  for (const x of [v, ...sheets().filter((x) => x !== v && x.mirror.id === id)]) drawOne(x, data);
}
function drawOne(v, data) {
  const { mirror, title, icon: field, ed } = v;
  if (v.part) {
    data = v.takes(data);
    if (!data) return;
    mirror.drawn = data.drawn;
  } else {
    const now = data.title ?? "";
    if (now !== mirror.title) repaint(title, mirror.title, now, () => { title.textContent = now; });
    field.show(data.icon ?? "", data.own ? signOf.image(data) : null);
    Object.assign(mirror, { title: now, icon: data.icon, own: data.own, look: data.look, drawn: data.drawn });
    // locked by somebody: it is drawn to be read
    if (v.top.takes(data.look) && v === view) { go("pages", { page: mirror.id }); return; }
  }
  const shape = (b) => JSON.stringify([b.id, b.type, b.checked, b.name, b.namespace, b.photo, b.title, b.icon, b.own, b.tone, b.depth, b.column, b.colwidth, b.inline, b.kind, b.button, b.preview, b.shown, b.synced, b.width, b.align, b.caption, b.alt, b.language, b.type === "shown" && b.page, ["button", "preview"].includes(b.type) ? [b.text, b.spans?.[0]?.link] : CARDS.includes(b.type) && Boolean(b.text),
    b.table && [b.table.header, b.table.side, b.table.cols, b.table.rows.map((r) => [r.id, r.cells.map((c) => c.id)])]]);
  const words = (b) => JSON.stringify([b.text ?? "", b.spans?.map((x) => [x.text, [...x.marks].sort(), x.color, x.highlight, x.link, x.emoji, x.date, x.mention, x.page, x.line, x.title, x.icon, x.own, x.gone])]);
  const same = mirror.blocks.map(shape).join() === data.blocks.map(shape).join();
  // the block with the cursor, where it stands once the rest is redrawn
  const on = document.activeElement?.closest(".blocks") === ed.body ? document.activeElement.closest("[data-id]")?.dataset.id : null;
  const at = on && ed.rowOf(on) ? selection(ed.rowOf(on)) : null;
  const had = new Map(lines(mirror.blocks).map((b) => [b.id, b]));
  let place = null;
  mirror.blocks = data.blocks.map(function joined(nb) {
    if (nb.table) for (const r of nb.table.rows) r.cells = r.cells.map(joined);
    const b = nb.id && had.get(nb.id);
    if (!b) return { ...nb };
    const was = b.text ?? "", changed = words(b) !== words(nb), text = ed.rowOf(b.id);
    Object.assign(b, { spans: undefined, checked: undefined, table: undefined, icon: undefined, tone: undefined, depth: undefined, column: undefined, colwidth: undefined, inline: undefined, button: undefined, preview: undefined, shown: undefined, synced: undefined }, nb);
    if (same && changed && text) repaint(text, was, b.text ?? "", () => ed.paintText(text, b), data.at);
    if (b.id === on && at) place = data.at ?? moved(at, was, b.text ?? "");
    return b;
  });
  if (same) { ed.drawContents(mirror); return; }
  ed.closeMenu();
  ed.redraw(mirror, place && on, place);
  v.fill?.();
  const put = v.under && mirror.blocks.find((b) => b.name === v.under);
  if (!put) return;
  v.under = null;
  if (document.activeElement === document.body || ed.body.contains(document.activeElement)) ed.below(put);
}

// Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y: the last step this device made in the open
// page is taken back, or made again. The app does it, then the page is read
function turnBack(kind, v = active()) {
  // (not while another time of the page is looked at)
  if (!v?.title.isConnected || composing || pastShown()) return;
  v.ed.closeMenu();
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
    if (n) { n.title = v.mirror.title; if (v === view) sideName(v.mirror.title); }
    if (r.pages) await pages.changed(["pages"]);
    if (r.at) v.ed.focusAt(r.at.block, r.at);
    if (data.more) takeLater();
  }).catch(fail);
}
// An edit of a table's shape, which the app makes: then the page is read, and
// the cursor goes where `to` says
function shaped(v, edit, to) {
  v.ed.closeMenu();
  step.cut();
  for (const e of [edit].flat()) v.send(e);
  step.cut();
  reads.next(async () => {
    await flush();
    if (!v.title.isConnected || edits.waits(v.mirror.id)) return;
    const made = edits.made();
    const data = await readPage(v.mirror.id, v.mirror.drawn);
    if (!v.title.isConnected) return;
    if (composing || edits.made() !== made) { takeLater(); return; }
    drawTaken(v, data);
    const cell = to(v.mirror.blocks.find((b) => b.id === [edit].flat()[0].block)?.table ?? { rows: [], cols: [] }, v.mirror.blocks);
    if (cell?.id) v.ed.focusAt(cell.id, "end");
    if (data.more) takeLater();
  }).catch(fail);
}

// in the page, or with nothing chosen on it; a field of its own keeps its own undo
const onPage = (e) => !e || e === document.body || (e.closest(".pages-screen .pbody") && !e.matches("input:not([type=checkbox]), textarea"));
document.addEventListener("keydown", (e) => {
  if (!active() || !(e.ctrlKey || e.metaKey) || e.altKey || !onPage(document.activeElement)) return;
  const key = e.key.toLowerCase();
  if (key === "f" && !e.shiftKey && active()?.ed) { e.preventDefault(); import("./find.js").then((m) => m.find(active())).catch(fail); return; }
  const kind = key === "z" ? (e.shiftKey ? "redo" : "undo") : key === "y" && !e.shiftKey ? "redo" : null;
  if (!kind) return;
  e.preventDefault();
  turnBack(kind);
});

// ---- databases: the table view ----

const newId = () => crypto.randomUUID().replace(/-/g, "").slice(0, 12);
const dayOf = (c) => (c && c.date != null ? new Date(c.date).toISOString().slice(0, 10) : "");

// the names of those who made or changed the rows; `again` draws once more when they are known
function whoWrote(d, again) {
  const on = d.columns.filter(isWriter), all = Map.groupBy(on.flatMap((c) => d.rows.map((r) => r.cells[c.id])).filter((v) => v?.peer != null && !v.mine), (v) => v.page);
  writersIn(d, who.peer);
  if (all.size) Promise.all([...all].map(([page, l]) => who.load(page, { peers: l.map((v) => v.peer) }))).then((l) => { if (l.some(Boolean)) again(); });
  return d;
}

async function dbEdit(page, edits) {
  try { cameBack(await ask({ do: "db_edit", page, edits })); } catch (e) { fail(e); throw e; }
}
// a row put back whose values nothing knows any more
function cameBack({ lost = [] }) {
  if (lost.length) toast("The row is back without its values: an older version of the app deleted them");
}

// the cell with text that is not sent yet, and the saves under way. A field that is
// taken out of the page does not say in every engine what was typed: it is asked
const cells = { open: null, made: 0, under: 0, saved: null, refused: false };
const saveCell = () => cells.open?.();

// a select's value, in the colour of its place among the options
const tag = (col, v) => el("span", { className: `dbtag bg-${toneOf(col, v)}`, text: v });
// a column's options, those of a status by its groups
const inStages = (col) => (isStatus(col) ? STAGES.flatMap(([k]) => (col.options ?? []).filter((o) => stageOf(col, o) === k)) : col.options ?? []);
const plainTag = (text) => el("span", { className: "dbtag bg-grey", text });
const linkedTo = (state, col, v) => (v ?? []).map((id) => (state.options?.[col.id] ?? []).find((o) => o.id === id)).filter(Boolean).map((o) => o.name || "Untitled");
// what a column says of linked rows
const summedUp = (col, v) => {
  const one = (x) => (x == null ? "" : x.date != null ? dayOf(x) : typeof x === "number" ? x.toLocaleString(undefined, { maximumFractionDigits: 2 }) : String(x));
  return Array.isArray(v) ? v.map(one).join(", ") : one(v) + (["share", "full", "bare"].includes(col.fn) && v != null ? "%" : "");
};
// a cell as it is seen where it is not written in; null where it has nothing
function cellSeen(col, v, state) {
  if (v == null || v === "") return null;
  if (col.type === "select") return tag(col, v);
  if (kindOf(col) === "choices") return v.length ? el("span", { className: "dbtags" }, ...v.map((o) => tag(col, o))) : null;
  if (col.type === "relation") return linkedTo(state, col, v).join(", ") || null;
  if (col.type === "checkbox") return v ? `✓ ${col.name}` : null;
  if (kindOf(col) === "id") return numbered(col, v);
  if (dressed(col)) return inWords(col, v);
  if (v.moment != null) return `${dayName(v.moment / 1000)}, ${clock(v.moment / 1000)}`;
  if (isWhen(v)) return whenSeen(v);
  if (v.date != null) return new Date(v.date).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
  return namesOf(v).join(", ") || null;
}

// a button of a row: the cells it sets, and Undo
async function pressCell(page, col, row) {
  await saveCell();
  const d = joined(await ask({ do: "db_read", page, row: row.id, inside: true })), now = d.rows[0]?.cells;
  if (!now) return;
  const sets = (col.sets ?? []).filter((x) => d.columns.some((c) => c.id === x.prop && typed(c)));
  if (!sets.length) { toast(`${col.name} sets nothing yet: choose it with Change, on the column`); return; }
  const day = new Date(), today = { date: Date.UTC(day.getFullYear(), day.getMonth(), day.getDate()) };
  const to = (of) => sets.map((x) => ({ do: "set_cell", row: row.id, prop: x.prop, value: of(x) ?? null }));
  const drawn = () => { drawTables(page); beside?.fields?.draw(); view?.fields?.draw(); };
  await ask({ do: "db_edit", page, edits: to((x) => (x.value?.today ? today : x.value)) });
  drawn();
  toast(`${col.name}: done`, "", () => dbEdit(page, to((x) => now[x.prop])).then(drawn, () => null)); // `dbEdit` said why
}

// a select's new option
async function addOption(page, col, o) {
  const { id, ...def } = col, options = [...new Set([...(col.options ?? []), o])];
  await dbEdit(page, [{ do: "set_column", column: id, def: { ...def, options } }]);
  col.options = options;
}

// a cell whose value is picked from a list. `seen(value)`: what stands in it
function pickCell(col, row, seen, { items, many = false, chosen = (v) => v ?? (many ? [] : ""), take, onnew, none }) {
  const b = el("button", { type: "button", className: "dbpick", ariaLabel: col.name, ariaHasPopup: "dialog", dataset: { cell: `${row.id} ${col.id}` }, onclick: async () => { // a cell of a table, which the kit has not
    const { picker: list } = await import("../../kit/picker.js");
    list(b, { label: col.name, items: items(), value: chosen(row.cells[col.id]), many, onnew, none, onpick: take,
      // (the table may be drawn anew under the list)
      find: () => (b.isConnected ? b : document.querySelector(`[data-cell="${CSS.escape(`${row.id} ${col.id}`)}"]`)) });
  } });
  b.draw = (v) => b.replaceChildren(...seen(v));
  b.draw(row.cells[col.id]);
  return b;
}

function cellInput(page, col, row, state) {
  const cell = row.cells[col.id];
  // `put`: a saved value back into the field
  let put = () => {};
  const keep = cellOf(cell, (value) => (state.put ? state.put(value) : ask({ do: "db_edit", page, edits: [{ do: "set_cell", row: row.id, prop: col.id, value }] })),
    (value) => { row.cells[col.id] = value; put(value); }, fail);
  const save = (value, text) => {
    row.cells[col.id] = value;
    cells.made++;
    cells.under++;
    const kept = keep(value, text || `${col.name} emptied`).finally(() => { if (!--cells.under) cells.saved = null; });
    cells.saved = Promise.all([cells.saved, kept]);
    return kept;
  };
  // one of a later version is read, and never written
  if (col.unknown) return el("span", { className: "dbval" }, cellSeen(col, cell, state));
  const kind = kindOf(col);
  if (stamped(col)) return el("span", { className: "dbval" }, cellSeen(col, cell, state));
  if (kind === "files") return filesCell(page, col, row, save, (f) => { put = f; });
  if (kind === "people") {
    const known = () => people.now() ?? [];
    // (words an older version left stand for who is called so)
    const now = () => { const v = row.cells[col.id]; return Array.isArray(v) ? v : namesOf(v).flatMap((t) => t.split(/,\s*/)).map((t) => known().find((p) => p.name === t)).filter(Boolean).map((p) => ({ id: p.key, name: p.name })); };
    const b = pickCell(col, row, (v) => namesOf(v).map(plainTag), { many: true, chosen: () => now().map((p) => p.id), none: "Nobody is in an organisation or a family with you yet",
      items: () => people.load(spacesOf()).then((l) => l.map((p) => ({ value: p.key, label: p.name, icon: "person", hint: p.me ? "You" : "" }))),
      take: (id, on) => {
        const who = known().find((p) => p.key === id), v = [...now().filter((p) => p.id !== id), ...(on && who ? [{ id, name: who.name }] : [])];
        save(v, namesOf(v).join(", "));
        b.draw(v);
        b.dispatchEvent(new Event("change", { bubbles: true }));
      } });
    put = (v) => b.draw(v);
    return b;
  }
  if (kind === "id") return el("span", { className: "dbval", text: numbered(col, cell) });
  if (kind === "button") return el("c-button", { className: "dbdo", variant: "quiet", size: "small", label: col.name, disabled: Boolean(state.put), onclick: () => pressCell(page, col, row).catch(fail) });
  if (col.type === "rollup") return el("span", { className: "dbval", text: summedUp(col, cell) });
  if (col.type === "relation") {
    // the other database's rows, any number of them chosen
    const there = () => (row.cells[col.id] ?? []).map((id) => (state.options?.[col.id] ?? []).find((o) => o.id === id)).filter(Boolean);
    const openIt = (o) => openRow(col.target, { id: o.id, cells: { name: o.name } });
    const go = el("c-iconbutton", { icon: "full", size: "small", label: "Open linked row", onclick: () => {
      const l = there();
      if (l.length === 1) openIt(l[0]);
      else openMenu(go, l.map((o) => ({ label: o.name || "Untitled", icon: "page", onpick: () => openIt(o) })));
    } });
    const take = (id, on = true) => {
      const v = [...(row.cells[col.id] ?? []).filter((x) => x !== id), ...(on ? [id] : [])];
      // (where the other table shows it too)
      save(v, linkedTo(state, col, v).join(", ")).then(() => { if (col.back) drawTables(col.target); });
      show(v);
      b.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const b = pickCell(col, row, (v) => linkedTo(state, col, v).map(plainTag), { many: true, take,
      items: () => (state.options?.[col.id] ?? []).map((o) => ({ value: o.id, label: o.name || "Untitled" })),
      // a row the other table has not: made there, and linked
      onnew: async (text) => {
        const name = text.trim().slice(0, 200), id = newId();
        if (!name) return;
        try { await dbEdit(col.target, [{ do: "add_row", row: id }, { do: "set_cell", row: id, prop: "name", value: name }]); } catch { return; } // `dbEdit` said why
        ((state.options ??= {})[col.id] ??= []).push({ id, name });
        drawTables(col.target);
        take(id);
      } });
    const show = (v) => { b.draw(v); go.hidden = !there().length; };
    show(row.cells[col.id]);
    put = show;
    return el("span", { className: "dburl dblinks" }, b, go);
  }
  if (col.type === "formula") return el("span", { className: "dbval", text: cell == null ? "" : String(cell?.date != null ? dayOf(cell) : cell) });
  if (col.type === "checkbox") {
    const c = el("c-tick", { checked: Boolean(cell), label: col.name, onchange: () => save(c.checked, `${col.name} ${c.checked ? "on" : "off"}`) });
    put = (v) => { c.checked = Boolean(v); };
    return c;
  }
  if (kind === "select" || kind === "choices") {
    const many = kind === "choices";
    const change = {}; // the last of the list: no option of this name can be
    const take = (o, on = true) => {
      if (o === change) { columnsOf.options(() => (b.isConnected ? b : document.querySelector(`[data-cell="${CSS.escape(`${row.id} ${col.id}`)}"]`)), page, col, () => pages.changed(["pages"])); return; }
      const v = many ? [...(row.cells[col.id] ?? []).filter((x) => x !== o), ...(on ? [o] : [])] : o;
      save(v || null, many ? v.join(", ") : v);
      b.draw(v);
      b.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const b = pickCell(col, row, (v) => (v ? [v].flat().map((o) => tag(col, o)) : []), { many, take,
      items: () => [...(!many && row.cells[col.id] ? [{ value: "", label: "Nothing", icon: "x" }] : []), ...inStages(col).map((o) => ({ value: o, label: o, ...(isStatus(col) ? { group: STAGES.find(([k]) => k === stageOf(col, o))[1] } : {}), mark: () => el("span", { className: `dbdot bg-${toneOf(col, o)}` }) })), ...(col.options?.length ? [{ value: change, label: "Change the options", icon: "pen", group: " " }] : [])],
      onnew: async (text) => {
        const o = text.replace(/,/g, " ").trim().slice(0, 80).trim();
        if (!o) return;
        try { await addOption(page, col, o); } catch { return; } // `dbEdit` said why
        take(o);
      } });
    put = (v) => b.draw(v);
    return b;
  }
  const form = col.type === "number" ? "number" : col.type === "date" ? "date" : "text";
  let had, pause;
  const take = () => {
    if (cells.open === take) cells.open = null;
    const v = i.value;
    if (v === had) return true;
    had = v;
    return save(v === "" ? null : form === "number" ? Number(v) : form === "date" ? { date: Date.parse(`${v}T00:00:00Z`) } : v, v);
  };
  // (words over several lines where the view wraps the column)
  const wraps = form === "text" && !LINKED[kind] && state.wraps?.[col.id];
  const i = el(wraps ? "textarea" : "input", { ...(wraps ? { rows: 1 } : { type: form }), ariaLabel: col.name, onchange: take,
    // saved at a pause too, so that none waits for the person to leave it (half a date is none)
    oninput: () => { cells.open = take; if (wraps) { if (i.value.includes("\n")) i.value = i.value.replace(/\s*\n\s*/g, " "); tall(i); } bare(); clearTimeout(pause); if (form !== "date") pause = setTimeout(() => { if (cells.open === take && !i.validity.badInput) take(); }, 1000); } });
  // WebKit writes today into a date field that has none
  const bare = () => { i.classList.toggle("nodate", form === "date" && !i.value); if (to) to.hidden = !LINKED[kind].at(i.value); if (seen) seenAs(seen, col, i.value === "" ? null : Number(i.value)); };
  const l = LINKED[kind], to = l ? el("c-iconbutton", { icon: l.icon, size: "small", label: l.label, onclick: () => l.go(l.at(i.value)) }) : null;
  const seen = dressed(col) ? el("span", { className: "dbseen", ariaHidden: "true" }) : null;
  // (not over what has been typed since)
  put = (v) => { if (cells.open === take) { had = undefined; return; } when?.(v); i.value = form === "date" ? dayOf(v) : (v ?? ""); had = i.value; bare(); };
  // a day is typed; one with a time, an end or a reminder is words, and pressing them asks for all of it
  let when = null, days = null;
  if (form === "date") {
    const ask = (anchor) => import("../../shared/editor/askdate.js").then((m) => m.askDate(anchor, { now: atOf(row.cells[col.id]), until: row.cells[col.id]?.until, ends: true, done: (at, until) => {
      const v = whenOf(at, until);
      cells.open = null;
      save(v, v ? whenSeen(v) : "");
      put(v);
      days.dispatchEvent(new Event("change", { bubbles: true }));
    } })).catch(fail);
    const words = el("button", { type: "button", className: "dbpick", ariaLabel: col.name, ariaHasPopup: "dialog", onclick: () => ask(words) }); // a cell of a table, which the kit has not
    const more = el("c-iconbutton", { icon: "clock", size: "small", label: "Time, end and reminder", onclick: () => ask(more) });
    days = el("div", { className: "dburl dbwhen" });
    when = (v) => { words.textContent = v?.at ? whenSeen(v) : ""; days.replaceChildren(...(v?.at ? [words] : [i, more])); };
  }
  put(cell);
  if (days) return days;
  return to ? el("div", { className: "dburl" }, i, to) : seen ? el("div", { className: "dbnum" }, i, seen) : i;
}
// the columns of words that lead somewhere: what in them does, and where to
const LINKED = {
  url: { icon: "globe", label: "Open the address", at: addressIn, go: (url) => ask({ do: "open_link", url }).catch(fail) },
  email: { icon: "mail", label: "Write an email", at: mailIn, go: (to) => go("compose", { to }) },
  phone: { icon: "copy", label: "Copy the number", at: phoneIn, go: (n) => navigator.clipboard.writeText(n).then(() => toast("Number copied"), () => fail("Could not copy")) },
};
// a number as its column shows it, over the field while nobody is in it
function seenAs(at, col, n) {
  const p = part(col, n), text = inWords(col, n);
  at.replaceChildren(...(p === null ? [] : [el("i", { className: col.show === "ring" ? "dbring" : "dbpart", style: `--p:${p}%` })]), el("span", { text }));
}

// a field of several lines is as tall as its words
const tall = (i) => { i.style.height = "0"; i.style.height = `${i.scrollHeight}px`; };
// what is written in, in a table's cell: not the tick before a row
const FIELD = "input:not(.dbtick input), textarea, .dbpick", TYPED = "td :is(input:not(.dbtick input), textarea)";

// a cell of files: they are the table's own, as a page's are the page's
function filesCell(page, col, row, save, putBy) {
  const now = () => (Array.isArray(row.cells[col.id]) ? row.cells[col.id] : []);
  const keep = (v) => { save(v, namesOf(v).join(", ")); b.draw(v); b.dispatchEvent(new Event("change", { bubbles: true })); };
  const add = async () => {
    let r;
    try { r = await ask({ do: "file_add", page }); } catch (e) { fail(e); return; }
    if (r.files.length) keep([...now(), ...r.files.map((f) => ({ id: f.name, name: ownName(f.name) }))]);
    if (r.failed) fail(r.failed);
  };
  const b = el("button", { type: "button", className: "dbpick", ariaLabel: col.name, ariaHasPopup: "menu", dataset: { cell: `${row.id} ${col.id}` }, onclick: () => openMenu(b, [ // a cell of a table, which the kit has not
    ...now().map((f) => ({ label: `Open ${f.name}`, icon: "file", onpick: () => go("file", { name: f.id, page }) })), { label: "File from this device", icon: "upload", onpick: add },
    ...(now().length ? ["-", ...now().map((f) => ({ label: `Take out ${f.name}`, icon: "x", onpick: () => keep(now().filter((x) => x.id !== f.id)) }))] : [])], { label: col.name }) });
  b.draw = (v) => b.replaceChildren(...namesOf(v).map(plainTag));
  b.draw(row.cells[col.id]);
  putBy((v) => b.draw(v));
  return b;
}

// ---- a table's views: its tabs ----

const FORMS = [["table", "Table"], ["board", "Board"], ["list", "List"], ["gallery", "Gallery"], ["calendar", "Calendar"], ["timeline", "Timeline"]];
const nameOf = (v) => v.name || FORMS.find(([k]) => k === v.type)?.[1] || "Table";
// the column a form stands on, and one made for a table that has none
const NEEDS = {
  // (one by another column needs none)
  board: ["select", () => ({ name: "Status", type: "select", options: ["To do", "Doing", "Done"], groups: { Doing: "doing", Done: "done" } })],
  calendar: ["date", () => ({ name: "Date", type: "date" })],
  timeline: ["date", () => ({ name: "Date", type: "date" })],
};
const lacks = (form, columns, v = {}) => Boolean(NEEDS[form]) && !columns.some((c) => c.type === NEEDS[form][0] || (form === "board" && c.id === v.group && canGroup(c)));
const needed = (form, columns) => (lacks(form, columns) ? [{ do: "add_column", column: columnId(), def: NEEDS[form][1]() }] : []);
// how a view is drawn: one of a later version, or without the column it stands on, as a table
const formOf = (v, columns) => (FORMS.some(([k]) => k === v.type) && !lacks(v.type, columns, v) ? v.type : "table");

// the tab a table was last looked at in, on this device
const LOOKED = "pages-views";
const looked = new Map((() => { try { return JSON.parse(localStorage.getItem(LOOKED)) ?? []; } catch { return []; } })());
const lookedAt = (page) => looked.get(page) ?? null;
function lookAt(page, view) {
  looked.delete(page);
  looked.set(page, view);
  try { localStorage.setItem(LOOKED, JSON.stringify([...looked].slice(-300))); } catch { /* this run only */ }
}

function viewTabs({ page, state, keep, draw }) {
  const box = el("div", { className: "dbmodes", role: "group", ariaLabel: "Views" });
  const go = (id) => { state.view = id; state.made = []; state.look(id); draw(); };
  const made = async (edits, id) => { try { await dbEdit(page, edits); } catch { return; } go(id); }; // `dbEdit` said why
  const last = () => Math.max(0, ...state.views.map((v) => v.at ?? 0)) + 1;
  const add = (type) => { const view = newId(); made([...needed(type, state.columns), { do: "set_view", view, set: { type, at: last() } }], view); };
  const rename = async (v, tab) => {
    const { popover } = await import("../../kit/popover.js");
    const name = el("c-field", { label: "Name", value: nameOf(v), maxlength: 80 });
    const p = popover(tab, { label: "Rename", className: "pages-pop", body: el("form", { onsubmit: (e) => { e.preventDefault(); p.close(); keep({ name: name.value.trim() || null }, v.id); } }, name, el("c-button", { label: "Save", size: "tiny", type: "submit" })) });
    name.focus();
  };
  // to another place: every view gets the one it has now
  const move = (i, to) => {
    const l = [...state.views];
    l.splice(to, 0, ...l.splice(i, 1));
    dbEdit(page, l.map((v, at) => ({ do: "set_view", view: v.id, set: { at } }))).then(draw, () => null); // `dbEdit` said why
  };
  const drop = (v) => {
    dbEdit(page, [{ do: "set_view", view: v.id, set: { gone: true } }]).then(() => {
      go(state.views.find((x) => x.id !== v.id).id);
      toast(`${nameOf(v)} is deleted`, "", () => made([{ do: "set_view", view: v.id, set: { gone: null } }], v.id));
    }, () => null); // `dbEdit` said why
  };
  const shownColumns = async (v, tab) => {
    const { picker: list } = await import("../../kit/picker.js"), all = ordered(state.columns, v).filter((c) => c.id !== "name");
    list(tab, { label: "Columns shown", many: true, value: all.filter((c) => !hidden(c, v)).map((c) => c.id), items: all.map((c) => ({ value: c.id, label: c.name })), none: "No column besides the name",
      find: () => box.querySelector("[aria-pressed=true]"), onpick: (id, on) => keep({ [`hide/${id}`]: on ? null : true }, v.id) });
  };
  const items = (v, i, tab) => {
    const { id, ...rest } = v;
    return [
      { label: "Rename", icon: "pen", onpick: () => rename(v, tab) },
      { label: "Layout", icon: "sliders", onpick: () => layout(v, tab) },
      { label: "Columns shown", icon: "all", onpick: () => shownColumns(v, tab) },
      { label: "Group", icon: "list", onpick: () => grouping(v, tab) },
      { label: "Row colours", icon: "tone", onpick: () => colours(v, tab) },
      { label: "Duplicate", icon: "copy", onpick: () => { const view = newId(); made([{ do: "set_view", view, set: { ...known(rest), ...partsOf(rest), name: `${nameOf(v)} 2`, at: last() } }], view); } },
      ...(i > 0 ? [{ label: "Move left", onpick: () => move(i, i - 1) }] : []), ...(i < state.views.length - 1 ? [{ label: "Move right", onpick: () => move(i, i + 1) }] : []),
      ...(state.views.length > 1 ? [{ label: "Delete", icon: "trash", danger: true, onpick: () => drop(v) }] : []),
      "-", { heading: "Shown as" }, ...FORMS.map(([type, label]) => ({ label, checked: v.type === type, onpick: () => made([...needed(type, state.columns), { do: "set_view", view: v.id, set: { type } }], v.id) }))];
  };
  const again = () => box.querySelector("[aria-pressed=true]") ?? box;
  // one of a few, for a part of the view; `null` for what it is without one
  const oneOf = (v, label, part, now, list) => openMenu(again(), list.map(([value, name]) => ({ label: name, checked: value === now, onpick: () => keep({ [part]: value }, v.id) })), { label });
  // what this kind of view shows, and where
  const layout = (v, tab) => {
    const form = formOf(v, state.columns), dates = state.columns.filter((c) => c.type === "date"), at = dates.length ? datesOf({ columns: state.columns }, { ...v, type: form }) : null, files = state.columns.filter((c) => kindOf(c) === "files");
    const cards = form === "board" || form === "gallery", timed = form === "calendar" || form === "timeline";
    const card = v.card ?? "none", size = v.size ?? "medium", opens = v.open ?? "side";
    openMenu(tab, [
      ...(timed ? [{ label: "By the date", hint: at.from.name, onpick: () => oneOf(v, "By the date", "date", at.from.id, dates.map((c) => [c.id, c.name])) },
        { label: "Until the date", hint: at.until?.name ?? "One day", onpick: () => oneOf(v, "Until the date", "until", at.until?.id ?? "none", [["none", "One day"], ...dates.filter((c) => c !== at.from).map((c) => [c.id, c.name])]) }] : []),
      ...(form === "calendar" ? [{ label: "Shows a week", checked: v.span === "week", onpick: () => keep({ span: v.span === "week" ? null : "week" }, v.id) },
        { label: "Weeks begin on Sunday", checked: v.week === 0, onpick: () => keep({ week: v.week === 0 ? null : 0 }, v.id) }] : []),
      ...(form === "timeline" ? [{ label: "Scale", hint: SCALES.find(([k]) => k === (v.scale ?? "month"))?.[1], onpick: () => oneOf(v, "Scale", "scale", v.scale ?? "month", SCALES.map(([k, l]) => [k, l])) },
        { label: "Names beside the bars", checked: v.beside === true, onpick: () => keep({ beside: v.beside ? null : true }, v.id) }] : []),
      ...(cards ? [{ label: "Picture on the cards", onpick: () => oneOf(v, "Picture on the cards", "card", card, [["none", "None"], ["cover", "The page's cover"], ...files.map((c) => [c.id, c.name])]) },
        { label: "Size of the cards", onpick: () => oneOf(v, "Size of the cards", "size", size, [["small", "Small"], ["medium", "Medium"], ["large", "Large"]]) }] : []),
      { label: "Rows open", hint: opens === "full" ? "As a page" : "Beside", onpick: () => oneOf(v, "Rows open", "open", opens, [["side", "Beside the table"], ["full", "As a page"]]) }], { label: "Layout" });
  };
  const grouping = (v, tab) => {
    const form = formOf(v, state.columns), can = state.columns.filter(canGroup), on = can.find((c) => c.id === v.group) ?? (form === "board" ? can.find((c) => c.id === state.group) ?? can.find((c) => c.type === "select") : null);
    if (form === "calendar") { toast("A calendar has days instead of groups"); return; }
    // (what was chosen for the groups of another column is not for these)
    const pick = (c) => keep({ group: c, lanes: null, shut: null }, v.id);
    openMenu(tab, [{ heading: "Grouped by" }, ...(form === "board" ? [] : [{ label: "Nothing", checked: !on, onpick: () => pick(null) }]), ...can.map((c) => ({ label: c.name, checked: c === on, onpick: () => pick(c.id) })),
      ...(on ? ["-", ...(on.type === "date" ? [{ label: "Dates by", hint: BY.find(([k]) => k === (v.by ?? "month"))?.[1], onpick: () => oneOf(v, "Dates by", "by", v.by ?? "month", BY) }] : []),
        // (an order or a hidden group is of the one way only)
        ...(isStatus(on) ? [{ label: "To do, in progress, complete", checked: v.by === "stage", onpick: () => keep({ by: v.by === "stage" ? null : "stage", lanes: null, shut: null }, v.id) }] : []),
        { label: "Hide empty groups", checked: v.noempty === true, onpick: () => keep({ noempty: v.noempty ? null : true }, v.id) }] : [])], { label: "Group" });
  };
  const colours = async (v, tab) => {
    const { popover } = await import("../../kit/popover.js"), paint = structuredClone(v.paint ?? []);
    let t;
    popover(tab, { label: "Row colours", className: "pages-pop", find: again, body: paintBody(paint, { el, columns: () => state.columns, options: () => state.options, tones: TONES.map(([k, name]) => [k, name]), done: () => {
      clearTimeout(t);
      t = setTimeout(() => { const now = inForce(paint, state.columns); keep({ paint: now.length ? now : null }, v.id); }, 300);
    } }) });
  };
  // the open one in sight, where they are wider than the window
  const seen = () => {
    const tab = box.querySelector("[aria-pressed=true]")?.getBoundingClientRect(), b = box.getBoundingClientRect();
    if (tab?.width && tab.right > b.right - 8) box.scrollLeft += tab.right - b.right + 48;
    else if (tab?.width && tab.left < b.left) box.scrollLeft += tab.left - b.left - 8;
  };
  watchSizes(seen).observe(box);
  return () => { requestAnimationFrame(seen); return box.replaceChildren(...state.views.map((v, i) => {
    const on = v.id === state.view, tab = el("button", { type: "button", className: "plain-btn", ariaPressed: String(on), ...(on ? { ariaHasPopup: "menu", title: "Change this view" } : {}), // a tab, which the kit has not
      onclick: () => (on ? openMenu(tab, items(v, i, tab), { label: nameOf(v) }) : go(v.id)) }, nameOf(v), on ? icon("down", 12) : null);
    tab.dataset.tab = String(i);
    carry(tab, { over: (x, y) => { const t = document.elementFromPoint(x, y)?.closest("[data-tab]"); return t && t !== tab && t.parentElement === box ? t : null; }, drop: (t) => move(i, Number(t.dataset.tab)) });
    return tab;
  }), el("c-iconbutton", { icon: "plus", size: "small", label: "Add a view", popup: "menu", onclick: (e) => openMenu(e.currentTarget, FORMS.map(([type, label]) => ({ label, onpick: () => add(type) })), { label: "Add a view" }) })) ?? box; };
}
// the parts a copy has: what is not known here belongs to the one it stands in
const KNOWN = ["type", "sort", "filter", "group", "date", "by", "lanes", "shut", "noempty", "paint", "open", "span", "week", "scale", "until", "beside", "card", "size", "freeze"];
const known = (view) => Object.fromEntries(KNOWN.filter((k) => view[k] !== undefined).map((k) => [k, view[k]]));

// the table of a page that is one, with its bar. `inside`: it stands in another
// page, which stays the one looked at, and shows its first rows
const INSIDE_MOST = 100;
// `at`: the tab it is looked at in, and where that is kept. `month`: the one a calendar opens at
function databaseBox(page, inside = false, at = { view: lookedAt(page), keep: (view) => lookAt(page, view) }, month = undefined) {
  // made: rows made since what is shown was last chosen: they stay in sight
  const state = { find: "", filters: [], made: [], columns: [], laid: [], views: [], view: at.view, look: at.keep, mode: "table", ...(month ? { day: `${month}-01` } : {}) };
  const holder = el("div", { className: "dbwrap" });
  const area = el("div");
  const read = async () => {
    await cells.saved;
    return whoWrote(joined(await ask({ do: "db_read", page, inside, view: state.view, find: state.find, also: state.made })), () => drawTables(page));
  };
  // every redraw comes through here. A cell someone is in stays as it is (WebKit
  // drops what is typed in a field that is replaced, without a word): drawn once it is left
  let owed = false, reading = false;
  const inCell = () => area.contains(document.activeElement) && document.activeElement.matches(TYPED);
  // the button the person is on is made again too, and stays theirs
  const keepFocus = (f) => {
    const all = () => [...area.querySelectorAll("button")], i = all().indexOf(document.activeElement);
    f();
    if (i >= 0) all()[i]?.focus({ preventScroll: true });
  };
  const draw = async () => {
    owed = true;
    if (reading) return;
    reading = true;
    try {
      while (owed && !inCell() && holder.isConnected) {
        owed = false;
        const made = cells.made, d = await read();
        // read before something was saved: once more
        if (inCell() || made !== cells.made) owed = true; else keepFocus(() => show(d));
      }
    } catch (e) { fail(e); } finally { reading = false; }
  };
  const send = async (all) => { for (let i = 0; i < all.length; i += AT_ONCE) await dbEdit(page, all.slice(i, i + AT_ONCE)); };
  // the cells as they stand: a key goes from one to the next
  const fields = () => [...area.querySelectorAll(".dbtable tbody tr")].map((tr) => [...tr.children].slice(0, state.laid.length).map((td) => td.querySelector(FIELD)));
  const placeOf = (x) => { const all = fields(); for (const [r, row] of all.entries()) { const c = row.indexOf(x); if (c >= 0) return { all, r, c }; } return null; };
  area.addEventListener("keydown", (e) => {
    const x = e.target;
    if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || e.isComposing || !x.matches(`${TYPED}, td .dbpick`)) return;
    // (Enter opens the list of a cell that has one, and a date's arrows change the date)
    if ((e.key === "Enter" && x.matches(".dbpick")) || (e.key.startsWith("Arrow") && x.type === "date")) return;
    // (in several lines the arrows go through them first)
    if (x.type === "textarea" && ((e.key === "ArrowUp" && x.selectionStart > 0) || (e.key === "ArrowDown" && x.selectionEnd < x.value.length))) return;
    const at = placeOf(x), text = ["text", "textarea"].includes(x.type), held = x.type === "number";
    if (!at) return;
    const cursor = held ? {} : text ? { start: x.selectionStart === 0 && x.selectionEnd === 0, end: x.selectionStart === x.value.length } : { start: true, end: true };
    // over what cannot be written in
    let to = goes(e.key, at.r, at.c, at.all.length, state.laid.length, cursor);
    while (to && !at.all[to[0]][to[1]]) to = goes(e.key, ...to, at.all.length, state.laid.length, { start: true, end: true });
    if (to) {
      e.preventDefault();
      const next = at.all[to[0]][to[1]];
      next.focus();
      if (["text", "number", "textarea"].includes(next.type)) next.select();
    } else if (held && ["ArrowUp", "ArrowDown"].includes(e.key)) e.preventDefault(); // no arrow changes a number
    else if (e.key === "Enter" && at.r === at.all.length - 1 && at.c === 0 && x.value && !state.find && !(state.more > 0)) { e.preventDefault(); saveCell(); x.blur(); addRow(); } else if (e.key === "Enter" && x.type === "textarea") e.preventDefault();
  });
  // cells copied from a spreadsheet, from this one on
  area.addEventListener("paste", async (e) => {
    const x = e.target, at = x.matches?.(TYPED) && placeOf(x);
    const words = at && sheet(e.clipboardData.getData("text/plain"), e.clipboardData.getData("text/html"), true);
    if (!words) return;
    e.preventDefault();
    if (tooMuch(words)) { fail("That is too much for one table"); return; }
    x.blur();
    const { edits, back, made, left } = filling({ rows: state.rows, columns: state.laid, options: state.options }, at.r, at.c, words, newId);
    try { await cells.saved; await send(edits); } catch { draw(); return; } // `dbEdit` said why
    state.made.push(...made);
    await draw();
    fields()[at.r]?.[at.c]?.focus();
    toast(left ? `Pasted, but ${left} ${left === 1 ? "cell does" : "cells do"} not fit its column` : "Pasted", "", () => send(back).then(() => {
      // (the cursor is in a cell still, and what is there is not what was typed)
      if (area.contains(document.activeElement)) document.activeElement.blur();
      draw();
    }, () => null)); // `dbEdit` said why
  });
  area.addEventListener("focusout", () => { saveCell(); if (owed) setTimeout(draw); });
  // what is worked out follows what is typed
  area.addEventListener("change", () => {
    if (area.querySelector(".dbval")) setTimeout(draw);
    if (beside?.of === page) setTimeout(() => { beside?.fields?.draw(); takeIn(); });
  });
  // a new row, with the cursor in its name
  const addRow = async (more = [], form = firstForm(page)) => {
    const has = [...given(state.filters, state.columns), ...(Array.isArray(more) ? more : [])];
    if (state.mode !== "table") {
      // one in a calendar is on the day that was gone to
      const day = state.mode === "calendar" && !has.some((x) => x.prop === state.dateCol) ? [{ prop: state.dateCol, value: { date: Date.parse(state.day) } }] : [];
      await newRow(page, draw, [...has, ...day], form);
      return;
    }
    const row = newId();
    try { await dbEdit(page, [{ do: "add_row", row, form }, ...has.map((x) => ({ do: "set_cell", row, ...x }))]); } catch { return; } // `dbEdit` said why
    state.made.push(row);
    await draw();
    area.querySelector(`tr[data-row="${row}"] .dbname :is(input, textarea)`)?.focus();
  };
  // (a table has its own, under its last row)
  const top = el("button", { type: "button", className: "plain-btn", onclick: () => addRow() }, icon("plus", 14), "New row");
  const formsAt = el("c-iconbutton", { className: "dbforms", icon: "down", size: "small", label: "Templates", onclick: () => formMenu(formsAt, page, (f) => addRow([], f), draw) });
  // what the view on the screen is now, kept in the table's document
  const now = () => state.views.find((v) => v.id === state.view);
  const keep = async (set, view = state.view) => {
    try { await dbEdit(page, [{ do: "set_view", view, set }]); } catch { return; } // `dbEdit` said why
    draw();
  };
  // the handle of a row: drawn, it takes it to another place; pressed, what can be done with it
  const gripOf = (r, i, rows, sorted) => {
    const place = async (after) => { try { await dbEdit(page, [{ do: "move_row", row: r.id, after }]); } catch { return; } draw(); }; // `dbEdit` said why
    const no = () => toast("These rows are sorted. Take the sort away to move them");
    const b = el("c-iconbutton", { icon: "grip", size: "small", className: "dbgrip", label: `Row ${r.cells.name || "Untitled"}`, popup: "menu", onclick: () => openMenu(b, [
      { label: "Open", icon: "full", onpick: () => openRow(page, r) },
      { label: "Tick", icon: "ok", checked: b.closest("tr").classList.contains("ticked"), onpick: () => rowsOn.press(r.id) },
      { label: "Change a column", icon: "pen", onpick: () => rowsOn.columns(() => area.querySelector(`tr[data-row="${CSS.escape(r.id)}"] .dbgrip`) ?? area, [r]) },
      { label: "Duplicate", icon: "copy", onpick: () => rowsOn.copy([r]) },
      { label: "Copy link", icon: "clip", onpick: () => rowPage(page, r).then(copyAddress, fail) },
      ...(!sorted && i > 0 ? [{ label: "Move up", onpick: () => place(rows[i - 2]?.id ?? null) }] : []), ...(!sorted && i < rows.length - 1 ? [{ label: "Move down", onpick: () => place(rows[i + 1].id) }] : []),
      { label: "Delete", icon: "trash", danger: true, onpick: () => dropRow(page, r, draw) }], { label: r.cells.name || "Untitled" }) });
    // onto a row: before it from below, behind it from above
    carry(b, { over: (x, y) => { const tr = document.elementFromPoint(x, y)?.closest("tr[data-row]"); return tr && area.contains(tr) && tr.dataset.row !== r.id ? tr : null; }, drop: (tr) => {
      if (sorted) { no(); return; }
      const to = rows.findIndex((x) => x.id === tr.dataset.row);
      place(to > i ? rows[to].id : rows[to - 1]?.id ?? null);
    } });
    return b;
  };
  // how wide a column is: its edge is drawn, or it is chosen
  const cellsOf = (id) => { const i = state.laid.findIndex((c) => c.id === id); return [...area.querySelectorAll(".dbtable tr")].map((tr) => tr.children[i]).filter(Boolean); };
  const widen = (id, w) => {
    area.querySelector(".dbtable").classList.add("fit");
    for (const x of cellsOf(id)) { x.classList.add("sized"); x.style.setProperty("--w", `${w}px`); }
  };
  const edgeOf = (c) => {
    const h = el("span", { className: "dbedge", ariaHidden: "true", ondblclick: () => keep({ [`wide/${c.id}`]: null }) });
    h.addEventListener("pointerdown", (d) => {
      if (d.button || d.pointerType === "touch") return;
      d.preventDefault();
      const was = h.closest("th").getBoundingClientRect().width;
      let w = null;
      const move = (m) => { if (w === null && Math.abs(m.clientX - d.clientX) < 3) return; w = Math.round(Math.min(WIDE, Math.max(NARROW, was + m.clientX - d.clientX))); widen(c.id, w); };
      const end = () => { for (const [type, f] of all) document.removeEventListener(type, f, true); h.classList.remove("on"); };
      const all = [["pointermove", move], ["pointerup", () => { end(); if (w !== null) keep({ [`wide/${c.id}`]: w }); }], ["pointercancel", () => { end(); draw(); }],
        ["keydown", (k) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); end(); draw(); } }], ["selectstart", (s) => s.preventDefault()]];
      h.classList.add("on");
      for (const [type, f] of all) document.addEventListener(type, f, true);
    });
    return h;
  };
  const place = (id, to) => { const order = placed(state.columns, now(), id, to); if (order) keep({ order }); };
  const sums = (anchor, c) => openMenu(anchor(), [...sumsOf(c).map(([how, label]) => ({ label, checked: now().sum?.[c.id] === how, onpick: () => keep({ [`sum/${c.id}`]: how }) })),
    ...(now().sum?.[c.id] ? ["-", { label: "Nothing", onpick: () => keep({ [`sum/${c.id}`]: null }) }] : [])], { label: `Under ${c.name}` });
  // a new column beside another one, in this view
  const insert = (anchor, c, right) => columnsOf.add(anchor, page, state.columns, (id) => keep({ order: besideOf(state.columns, now(), id, c.id, right) }));
  // a column again with what is in it, in every row there is, shown or not
  const copyColumn = async (c) => {
    const { id: _, ...def } = c, id = columnId();
    try {
      await saveCell();
      const { rows } = joined(await ask({ do: "db_read", page, inside: true }));
      const has = typed(c);
      await send([{ do: "add_column", column: id, def: { ...def, name: `${c.name} (copy)`.slice(0, 80) } }, ...(has ? rows.filter((r) => r.cells[c.id] != null).map((r) => ({ do: "set_cell", row: r.id, prop: id, value: r.cells[c.id] })) : []),
        { do: "set_view", view: state.view, set: { order: besideOf(state.columns, now(), id, c.id) } }]);
    } catch { draw(); return; } // `dbEdit` said why
    draw();
    toast(`${c.name} is copied`, "", () => send([{ do: "remove_column", column: id }]).then(draw, () => null)); // `dbEdit` said why
  };
  // what can be done with a column in this view alone
  const inView = (anchor, c) => {
    const i = state.laid.findIndex((x) => x.id === c.id), wide = () => Math.round(cellsOf(c.id)[0].getBoundingClientRect().width), by = (n) => keep({ [`wide/${c.id}`]: Math.min(WIDE, Math.max(NARROW, wide() + n)) });
    return [
      { label: "Count or sum", onpick: () => sums(anchor, c) },
      ...(["number", "date", "checkbox"].includes(c.type) || stamped(c) || LINKED[kindOf(c)] ? [] : [{ label: "Wrap text", checked: now().wrap?.[c.id] === true, onpick: () => keep({ [`wrap/${c.id}`]: now().wrap?.[c.id] ? null : true }) }]),
      ...(i > 0 ? [{ label: "Freeze up to here", checked: now().freeze === c.id, onpick: () => keep({ freeze: now().freeze === c.id ? null : c.id }) }] : []),
      { label: "Width", onpick: () => openMenu(anchor(), [{ label: "Wider", onpick: () => by(60) }, { label: "Narrower", onpick: () => by(-60) }, ...(wideOf(now(), c.id) ? [{ label: "Usual width", onpick: () => keep({ [`wide/${c.id}`]: null }) }] : [])], { label: `Width of ${c.name}` }) },
      ...(i > 0 ? [{ label: "New column left", onpick: () => insert(anchor, c, false) }] : []), { label: "New column right", onpick: () => insert(anchor, c, true) },
      ...(i > 0 && !c.unknown ? [{ label: "Duplicate", onpick: () => copyColumn(c) }] : []),
      ...(i > 1 ? [{ label: "Move left", onpick: () => place(c.id, state.laid[i - 1].id) }] : []), ...(i > 0 && i < state.laid.length - 1 ? [{ label: "Move right", onpick: () => place(c.id, state.laid[i + 1].id) }] : []),
      ...(i > 0 ? [{ label: "Hide in this view", onpick: async () => { await keep({ [`hide/${c.id}`]: true }); toast(`${c.name} is hidden in this view`, "", () => keep({ [`hide/${c.id}`]: null })); } }] : [])];
  };
  // a heading is drawn onto another one, and stands there
  const headOf = (b, c) => {
    if (c.id !== "name") carry(b, { over: (x, y) => { const th = document.elementFromPoint(x, y)?.closest("th[data-column]"); return th && area.contains(th) && !["", "name", c.id].includes(th.dataset.column) ? th : null; }, drop: (th) => place(c.id, th.dataset.column) });
    return b;
  };
  // under the last row: what each column comes to, where the view says so
  const footOf = (v, rows) => {
    const all = state.laid.map((c) => [c, v.sum?.[c.id] ? summed(v.sum[c.id], c, rows) : null]);
    if (!all.some(([, x]) => x)) return null;
    return el("tfoot", {}, el("tr", {}, ...all.map(([c, x]) => el("td", sizeOf(v, c), x ? el("button", { type: "button", className: "dbsum", ariaHasPopup: "menu", dataset: { sum: c.id }, onclick: () => sums(() => area.querySelector(`[data-sum="${CSS.escape(c.id)}"]`) ?? area, c) }, // the foot of a table, which the kit has not
      el("span", { text: x.label }), el("b", { text: x.value === null ? "–" : typeof x.value === "number" ? (x.own && c.format ? inWords(c, x.value) : `${x.value.toLocaleString()}${x.percent ? "%" : ""}`) : cellSeen(c, x.value, state) })) : null)), el("td", {})));
  };
  const sizeOf = (v, c) => { const w = wideOf(v, c.id), wrap = v.wrap?.[c.id] === true; return { className: `${w ? "sized" : ""}${wrap ? " wraps" : ""}`.trim(), ...(w ? { style: `--w:${w}px` } : {}) }; };
  // what only a table that stands on the screen knows: how tall its words are, and where
  // the columns that stay in sight stand
  const settle = () => {
    const all = [...area.querySelectorAll("td.wraps textarea")], v = now();
    for (const i of all) i.style.height = "0";
    const heights = all.map((i) => i.scrollHeight);
    all.forEach((i, n) => { i.style.height = `${heights[n]}px`; });
    for (const t of area.querySelectorAll(".dbtable")) {
      const wides = [...t.tHead.rows[0].cells].map((c) => c.offsetWidth), n = v.freeze && matchMedia("(min-width: 721px)").matches ? heldOf(state.laid, v, wides, t.parentElement.clientWidth) : 1;
      for (const tr of t.rows) {
        let left = wides[0];
        for (let i = 1; i < state.laid.length; i++) {
          tr.cells[i].classList.toggle("held", i < n);
          if (i < n) { tr.cells[i].style.setProperty("--left", `${left}px`); left += wides[i]; }
        }
      }
    }
  };
  const sizes = watchSizes(settle);
  const tabs = viewTabs({ page, state, keep, draw });
  const rowsOn = ticked({ el, page, state, send, ask, redraw: draw, menu: openMenu, popover: (...a) => import("../../kit/popover.js").then((m) => m.popover(...a)), cellInput: (c, r, s) => cellInput(page, c, r, s), saveCell, toast, fail, area: () => area,
    gone: (rows) => { if (rows.some((r) => beside?.row === r.id)) shutBeside(false); } });
  // Escape unticks them, unless it closes something first
  holder.addEventListener("keydown", (e) => { if (e.key === "Escape" && !e.defaultPrevented && rowsOn.on()) { e.preventDefault(); rowsOn.clear(); } });
  const show = (d) => {
    state.views = d.views;
    viewsNow(page, d.views);
    state.view = d.view;
    const v = now();
    state.mode = formOf(v, d.columns);
    state.group = d.group;
    state.dateCol = v.date;
    // (not under the hands of who is choosing them)
    const said = JSON.stringify([v.id, v.filter ?? []]);
    if (said !== state.said && !panel?.el.isConnected) { state.said = said; state.filters.splice(0, state.filters.length, ...structuredClone(v.filter ?? [])); }
    openAs.set(page, v.open);
    top.hidden = state.mode === "table" && !state.find;
    state.options = d.options ?? {};
    state.columns = d.columns;
    forms.set(page, d.forms ?? []);
    const cols = state.laid = d.laid = laid(d.columns, v);
    const on = manyOf(inForce(state.filters, d.columns)), by = (v.sort ?? []).filter((x) => d.columns.some((c) => c.id === x.prop)).length;
    order.label = by ? `Sort: ${by}` : "Sort";
    order.classList.toggle("on", by > 0);
    filter.label = on ? `Filter: ${on}` : "Filter";
    filter.classList.toggle("on", on > 0);
    state.rows = d.rows;
    state.wraps = v.wrap;
    rowsOn.keep();
    rowOrder.set(page, d.rows);
    const more = state.more = inside && state.mode === "table" ? d.rows.length - INSIDE_MOST : 0;
    if (more > 0) d.rows = d.rows.slice(0, INSIDE_MOST);
    const sort = v.sort?.[0], sorted = (c) => { const x = v.sort?.find((y) => y.prop === c.id); return x ? (x.descending ? "down" : "up") : null; };
    const heads = (id) => area.querySelector(`th[data-column="${CSS.escape(id)}"] :is(.dbsort, .plain-btn)`) ?? area;
    const headRow = () => el("tr", {}, ...cols.map((c) => el("th", { scope: "col", dataset: { column: c.id }, ...sizeOf(v, c) },
      c.id === "name" ? rowsOn.all() : null,
      el("div", { className: "dbhead" }, headOf(el("button", { type: "button", className: "dbsort", ariaHasPopup: "menu", title: c.about ?? "",
        onclick: () => columnsOf.change(() => heads(c.id), page, c, d.columns, { sorted: sorted(c), done: draw, filter: () => filterOn(c), more: state.mode === "table" ? inView(() => heads(c.id), c) : [], sort: (way) => keep({ sort: way ? [{ prop: c.id, descending: way === "down" }] : null }) }) },
      c.name, sorted(c) ? el("span", { className: "arrow", text: sorted(c) === "down" ? "↓" : "↑", ariaHidden: "true" }) : null), c), edgeOf(c)))),
    el("th", { dataset: { column: "" } }, el("button", { type: "button", className: "plain-btn", ariaHasPopup: "menu", onclick: () => columnsOf.add(() => heads(""), page, d.columns, draw) }, icon("plus", 14), "Column")));
    const rowOf = (r, i) => el("tr", { className: formsOf.tone(d, v, r).trim(), dataset: { row: r.id } }, ...cols.map((c) => el("td", sizeOf(v, c), c.id === "name" ? rowsOn.boxOf(r) : null, c.id !== "name" ? cellInput(page, c, r, state) : el("div", { className: "dbname" }, gripOf(r, i, d.rows, Boolean(sort)), cellInput(page, c, r, state),
      el("c-iconbutton", { className: "dbopen", icon: "full", size: "small", label: `Open ${r.cells.name || "Untitled"}`, onclick: () => openRow(page, r) })))),
      el("td", {}, el("button", { type: "button", className: "dbx", ariaLabel: "Delete row", onclick: () => dropRow(page, r, draw) }, icon("trash", 14))));
    const at = { page, d, v, state, keep, redraw: draw };
    // the table of some of the rows, with their heads and what they come to
    const tableOf = (rows) => el("div", { className: "dbscroll" }, el("table", { className: `dbtable${cols.some((c) => wideOf(v, c.id)) ? " fit" : ""}` }, el("thead", {}, headRow()), el("tbody", {}, ...rows.map((r) => rowOf(r, d.rows.indexOf(r)))), footOf(v, rows.length < d.rows.length ? rows : state.rows)));
    const inGroups = state.mode === "table" && formsOf.grouped(at, (rows, has) => el("div", {}, rows.length ? tableOf(rows) : null, state.find ? null : el("c-button", { className: "dbnext", variant: "quiet", size: "small", icon: "plus", label: "New row", onclick: () => addRow(has) })));
    const board = inGroups || formsOf.draw(at);
    tabs();
    // the next row, where it will stand; the templates are beside it, or beside the bar's button
    const next = state.mode === "table" && !inGroups && !state.find && !(more > 0);
    if (!next) top.after(formsAt);
    area.replaceChildren(
      board ?? tableOf(d.rows),
      ...(next ? [el("c-button", { className: "dbnext", variant: "quiet", size: "small", icon: "plus", label: "New row", onclick: () => addRow() }), formsAt] : []),
      ...(d.rows.length || (state.mode === "table" && !state.find && !on) ? [] : [el("div", { className: "empty", text: state.find || on ? "No row matches" : "No rows yet" })]),
      ...(more > 0 ? [el("c-button", { variant: "quiet", size: "small", label: `${more} more`, onclick: () => stepInto(page, hasTable(beside, page) ? beside.mirror.id : shown) })] : []),
      ...(d.deleted ? [el("button", { type: "button", className: "plain-btn", onclick: (e) => deletedInTable(page, draw, e.currentTarget) }, icon("trash", 14), "Deleted")] : []));
    rowsOn.say();
    sizes.disconnect();
    for (const t of area.querySelectorAll(".dbtable")) sizes.observe(t.parentElement);
    settle();
  };
  // another choice of rows, shown once the typing pauses
  const chosen = () => { state.made = []; clearTimeout(state.t); state.t = setTimeout(draw, 200); };
  // (one without its value yet holds nothing back, and waits here)
  const filtered = () => {
    clearTimeout(state.f);
    // (as they are now: another view may be on the screen by then)
    const view = state.view, filter = structuredClone(inForce(state.filters, state.columns));
    state.made = [];
    state.said = JSON.stringify([view, filter]);
    state.f = setTimeout(() => keep({ filter: filter.length ? filter : null }, view), 300);
  };
  let panel = null;
  const filters = async () => {
    const { popover } = await import("../../kit/popover.js");
    const p = panel = popover(filter, { label: "Filter", className: "pages-pop", body: filterBody(state.filters, { el, columns: () => findable(state.columns), options: () => state.options, done: filtered }) });
    [...(p?.el.querySelectorAll("c-field input") ?? [])].at(-1)?.focus(); // (closed by a second press: none)
  };
  const filter = el("c-button", { className: "dbfilterbtn", variant: "quiet", size: "small", icon: "filter", label: "Filter", onclick: filters });
  // one more, on this column
  const filterOn = (c) => { state.filters.push(startOf(c)); filters(); };
  const order = el("c-button", { className: "dbfilterbtn dbsortbtn", variant: "quiet", size: "small", icon: "swap", label: "Sort", onclick: async () => {
    const { popover } = await import("../../kit/popover.js"), view = state.view, sorts = structuredClone(now().sort ?? []);
    let t;
    popover(order, { label: "Sort", className: "pages-pop", body: sortBody(sorts, { el, columns: () => state.columns, done: () => { clearTimeout(t); t = setTimeout(() => keep({ sort: sorts.length ? structuredClone(sorts) : null }, view), 200); } }) });
  } });
  // the bar is not drawn again: the search field keeps the focus while it finds
  holder.append(
    el("div", { className: "dbbar" }, tabs(),
      el("input", { type: "search", className: "dbfind", placeholder: "Search rows", ariaLabel: "Search rows",
        oninput: (e) => { state.find = e.target.value; chosen(); } }),
      filter,
      order,
      top, formsAt,
      rowsOn.bar),
    area);
  return { holder, draw, first: async () => { const d = await read(); show(d); return d; }, view: () => state.view, look: (view) => { state.view = view; state.made = []; draw(); } };
}

async function dropRow(page, r, redraw) {
  try { await dbEdit(page, [{ do: "delete_row", row: r.id }]); } catch { return; } // `dbEdit` said why
  if (beside?.row === r.id) shutBeside(false);
  redraw();
  toast(`${r.cells.name || "Untitled"} is in Deleted`, "", () => dbEdit(page, [{ do: "put_back_row", row: r.id }]).then(redraw, () => null)); // `dbEdit` said why
}

// `month`: the one a calendar opens at, 2027-01; none: this one
async function databaseView(page, wrap, month) {
  const { holder, draw, first } = databaseBox(page, false, undefined, month);
  const d = await first();
  // the person may be on another page by now
  if (wrap.isConnected) redrawTable = () => { if (holder.isConnected) draw(); };
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title", dataset: { placeholder: "Untitled" }, textContent: d.title,
    oninput: () => { sendOf(page)({ do: "set_title", page, title: plain(title) }); const n = tree.find((x) => x.id === page); if (n) { n.title = plain(title); sideName(n.title); } },
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); holder.querySelector(".dbname :is(input, textarea)")?.focus(); } } });
  if (d.look?.lock) return readEl(page, d);
  const field = iconPicker(page, d, sendOf(page));
  return topOn(page, d, { field, table: true }).dress(el("article", { className: "pbody" }, field, title, holder));
}

// a row is a page: its fields stand under its title, and below them what is written
// in it. It opens beside its table where there is room for both; one in a table of
// the page that stands beside is stepped into
async function rowPage(page, r) {
  await saveCell();
  const { id } = await ask({ do: "open_row", page, row: r.id });
  if (!tree.some((n) => n.id === id)) hear(await asOpen());
  return id;
}
async function openRow(page, r) {
  try {
    const id = await rowPage(page, r);
    if (openAs.get(page) === "full") stepInto(id, shown, null, !r.cells.name);
    else if (hasTable(beside, page)) stepInto(id, beside.mirror.id, null, !r.cells.name);
    else if (!roomy.matches) stepInto(id, shown, null, !r.cells.name);
    else await openBeside(id, page, r);
  } catch (e) { fail(e); }
}
// ---- templates for the rows of a table ----
const forms = new Map(); // of each table on the screen
const firstForm = (page) => forms.get(page)?.find((f) => f.first)?.id;
async function openForm(id) {
  hear(await asOpen());
  go("pages", { page: id });
}
const formNote = (db) => el("p", { className: "pformnote" }, "A template for new rows in ",
  el("button", { type: "button", className: "plain-btn", text: tree.find((n) => n.id === db)?.title || "Untitled", onclick: () => go("pages", { page: db }) }));
// `add(form)`: a row of it; `redraw`: the table
function formMenu(anchor, page, add, redraw) {
  const all = forms.get(page) ?? [], named = (f) => f.title || "Untitled";
  const did = (a) => ask(a).then(redraw, fail);
  const change = (f) => openMenu(anchor, [
    { label: "Change it", icon: "pen", onpick: () => openForm(f.id).catch(fail) },
    { label: f.first ? "Not for every new row" : "Use for every new row", icon: "check", onpick: () => did({ do: "form_set", page: f.id, first: !f.first }) },
    { label: "Delete", icon: "trash", danger: true, onpick: () => did({ do: "delete_page", page: f.id }) },
  ], { label: named(f) });
  openMenu(anchor, [
    ...(firstForm(page) ? [{ label: "Empty row", icon: "plus", onpick: () => add(null) }] : []),
    ...all.map((f) => ({ label: named(f), icon: "page", hint: f.first ? "every new row" : undefined, onpick: () => add(f.id) })),
    { label: "New template", icon: "plus", onpick: () => ask({ do: "form_add", page }).then((r) => openForm(r.id)).catch(fail) },
    ...(all.length ? [{ label: "Change templates", icon: "pen", onpick: () => setTimeout(() => (all.length === 1 ? change(all[0]) : openMenu(anchor, all.map((f) => ({ label: named(f), icon: "page", onpick: () => setTimeout(() => change(f)) }))))) }] : []),
  ], { label: "Templates" });
}
// how each table's view on the screen says its rows open
const openAs = new Map();
// and the rows it shows, in their order: from one that stands beside to the next
const rowOrder = new Map();
const nextRow = (by) => { const all = rowOrder.get(beside?.of) ?? [], i = all.findIndex((r) => r.id === beside?.row); return i < 0 ? null : all[i + by] ?? null; };
const toNext = (by) => { const r = nextRow(by); if (r) openRow(beside.of, r); };
const roomy = matchMedia("(min-width: 1001px)");
async function openBeside(id, of, r) {
  const wrap = document.querySelector(".pages-screen"), from = document.activeElement;
  past?.shut();
  document.querySelector(".cpanel")?.remove();
  if (beside?.mirror.id === id && beside.title.isConnected) { beside.title.focus(); return; }
  await reads.next(async () => {
    const got = await readWhole(id, () => wrap.isConnected);
    if (!got) return;
    if (beside) shutBeside(false);
    let body = pageView(id, got.data, true);
    if (got.data.look?.lock) body = await readEl(id, got.data);
    beside.panel = el("aside", { className: "pbeside", ariaLabel: r.cells.name || "Untitled", onkeydown: (e) => {
      if (e.key === "Escape" && !e.defaultPrevented && !document.querySelector(".c-layer, .c-popup")) { e.preventDefault(); shutBeside(); }
      const by = (e.ctrlKey || e.metaKey) && e.shiftKey ? { j: 1, k: -1 }[e.key.toLowerCase()] : 0;
      if (by) { e.preventDefault(); toNext(by); }
    } },
    el("div", { className: "pbhead" },
      el("c-iconbutton", { icon: "x", size: "small", label: "Close", onclick: () => shutBeside() }),
      el("c-iconbutton", { icon: "full", size: "small", label: "Open as full page", onclick: () => stepInto(id, shown) }),
      ...(rowOrder.get(of)?.length > 1 ? [el("c-iconbutton", { icon: "up", size: "small", label: "Previous row", onclick: () => toNext(-1) }), el("c-iconbutton", { icon: "down", size: "small", label: "Next row", onclick: () => toNext(1) })] : []),
      menuOf(id, [], true)), tops.get(id).cover, body);
    Object.assign(beside, { of, row: r.id, from });
    wrap.append(beside.panel);
    if (got.data.more || got.copy) takeLater();
    if (r.cells.name) beside.panel.querySelector(".pbhead c-iconbutton").focus(); else beside.title.focus();
  });
}
function shutBeside(cursor = true) {
  const v = beside;
  if (!v) return;
  v.ed.closeMenu();
  v.ed.shutBar();
  saveCell();
  v.panel?.remove();
  beside = null;
  // what was typed there stands in the table too
  flush().then(() => drawTables(v.of));
  // (a press on a button does not give it the focus everywhere)
  if (cursor) (document.querySelector(`.pages-screen tr[data-row="${CSS.escape(v.row)}"] .dbopen button`) ?? v.from)?.focus({ preventScroll: true });
}
// whether the page on a side of the screen has the table in it
const hasTable = (v, db) => Boolean(v) && [...v.insets.values()].some((x) => x.db === db);
// the table `db`, wherever it stands on the screen
function drawTables(db) {
  if (shown === db) redrawTable?.();
  for (const v of sheets()) for (const x of v.insets.values()) if (x.db === db) x.draw();
}
// its fields; `draw` reads them again, not under someone's hands
function rowFields({ db, id, form }) {
  const box = el("div", { className: "prow", role: "group", ariaLabel: "Fields" });
  let owed = false;
  // (what is filled in on a template is the template's)
  const put = (c) => (form ? (value) => ask({ do: "form_set", page: form, prop: c.id, value }) : undefined);
  const busy = () => box.contains(document.activeElement) && document.activeElement.matches("input, select");
  const draw = async () => {
    owed = true;
    await cells.saved;
    const made = cells.made, d = whoWrote(joined(await ask({ do: "db_read", page: db, ...(form ? { form } : { row: id }), inside: true })), () => draw().catch(fail));
    if (!d.rows.length) return;
    // what is worked out follows all the same
    if (busy()) {
      for (const c of d.columns.filter((x) => x.type === "formula" || x.type === "rollup" || stamped(x))) box.querySelector(`[data-column="${CSS.escape(c.id)}"] .dbval`)?.replaceWith(cellInput(db, c, d.rows[0], { put: put(c) }));
      return;
    }
    if (made !== cells.made) { setTimeout(draw); return; }
    owed = false;
    box.replaceChildren(...d.columns.filter((c) => c.id !== "name").map((c) => el("label", { className: "rowfield", dataset: { column: c.id } }, el("span", { text: c.name }), cellInput(db, c, d.rows[0], { options: d.options, put: put(c) }))),
      el("button", { type: "button", className: "plain-btn", onclick: (e) => { const b = e.currentTarget; columnsOf.add(() => b, db, d.columns, draw); } }, icon("plus", 14), "Column"));
  };
  box.addEventListener("focusout", () => { saveCell(); if (owed) setTimeout(() => draw().catch(fail)); });
  // (one that is worked out follows what is typed)
  box.addEventListener("change", () => setTimeout(async () => { await draw().catch(fail); drawTables(db); }));
  draw().catch(fail);
  return { box, draw: () => draw().catch(fail) };
}

// the list: one line a row, its Name and its other cells beside it
// a new row where no table has its name to type in: it is opened to be named. `cells`: what it has from the start
async function newRow(page, redraw, cells, form = firstForm(page)) {
  const row = newId();
  try { await dbEdit(page, [{ do: "add_row", row, form }, ...cells.map((x) => ({ do: "set_cell", row, ...x }))]); } catch { return; } // `dbEdit` said why
  await redraw();
  openRow(page, { id: row, cells: {} });
}

const formsOf = views({ edit: dbEdit, openRow: (page, r) => openRow(page, r), newRow, menu: openMenu, seen: cellSeen, tag, src: (page, file) => ownOf(page).src(file), drop: dropRow });

// a column becomes one of another kind, in every row there is
async function turnColumn(page, col, start, label, done) {
  const send = async (all) => { for (let i = 0; i < all.length; i += AT_ONCE) await dbEdit(page, all.slice(i, i + AT_ONCE)); };
  let t;
  try {
    await saveCell();
    t = turned(col, start, joined(await ask({ do: "db_read", page, inside: true })).rows);
  } catch (e) { fail(e); return; }
  try { await send(t.edits); } catch { done(); return; } // `dbEdit` said why
  done();
  toast(`${col.name} is now ${label}${t.left ? `. ${t.left === 1 ? "1 cell" : `${t.left} cells`} did not fit and ${t.left === 1 ? "is" : "are"} empty` : ""}`, "", () => send(t.back).then(done, () => null)); // `dbEdit` said why
}
// an option of a column with another name or place, or gone, in every row and view there is
async function changeOption(page, col, how, ...a) {
  const send = async (all) => { for (let i = 0; i < all.length; i += AT_ONCE) await dbEdit(page, all.slice(i, i + AT_ONCE)); };
  let e;
  try {
    await saveCell();
    const d = joined(await ask({ do: "db_read", page, inside: true }));
    e = how === "renamed" ? choices.renamed(col, d.rows, d.views, ...a) : how === "removed" ? choices.removed(col, d.rows, ...a) : choices.placed(col, ...a);
  } catch (err) { fail(err); return false; }
  try { await send(e.edits); } catch { return true; } // `dbEdit` said why
  if (how === "removed") toast(`"${a[0]}" is deleted from ${col.name}`, "", () => send(e.back).then(() => pages.changed(["pages"]), () => null)); // `dbEdit` said why
  return true;
}
// the tables a table can link to: those that stand where it does, for whoever has the one has them
const rootOf = (n) => { let x = n; for (let up; x?.parent && (up = tree.find((p) => p.id === x.parent));) x = up; return x; };
function linkable(page) {
  const at = tree.find((n) => n.id === page), root = rootOf(at);
  return tree.filter((n) => n.kind === "database" && (!at || (n.section === at.section && (at.section !== "shared" || rootOf(n) === root))));
}
const columnsOf = fields({ choice: changeOption, valueField: (page, c, value, put) => cellInput(page, c, { id: "all", cells: { [c.id]: value } }, { put: async (v) => { put(v); } }), ask, fail, el, menu: openMenu, edit: dbEdit, toast, turn: turnColumn, tables: linkable,
  popover: (...a) => import("../../kit/popover.js").then((m) => m.popover(...a)), picker: () => import("../../kit/picker.js").then((m) => m.picker) });

const PRIVATE_SECTION = "private";
const SECTIONS = [["private", "Private"], ["space", null], ["shared", "Shared"]];

let tree = [];
// what the app could not take from another device's objects, said under the tree
let problems = [];
// how many deleted pages each section has
let deleted = {};
// the person's favourites, in their order
let stars = [];
let shortcuts = true;
// the icons chosen last on this device
let recent = [];
let open = new Set();

function childrenOf(parent, section) {
  return tree.filter((n) => !n.row && !n.form && (n.parent ?? null) === parent && (parent !== null || n.section === section));
}

// the order of a section's pages on this device: as they stand, or the last changed first
const ORDER = "pages-order", ORDERS = [["", "As they stand"], ["changed", "Last changed"], ["name", "Name"]];
const orders = (() => { try { return JSON.parse(localStorage.getItem(ORDER)) ?? {}; } catch { return {}; } })();
const timed = () => Object.values(orders).includes("changed");
// the pages as the app has them, with when each was changed where a list goes by that
const asOpen = () => ask({ do: "open", ...(timed() ? { times: true } : {}) });
const inOrder = (list, section) => {
  if (orders[section] === "changed") return list.toSorted((a, b) => (b.at ?? 0) - (a.at ?? 0));
  return orders[section] === "name" ? list.toSorted((a, b) => (a.title || "Untitled").localeCompare(b.title || "Untitled", undefined, { numeric: true, sensitivity: "base" })) : list;
};
async function orderBy(section, how) {
  if (how) orders[section] = how; else delete orders[section];
  try { localStorage.setItem(ORDER, JSON.stringify(orders)); } catch { /* this run only */ }
  if (how === "changed") tree = tree.map(((at) => (n) => ({ ...n, at: at.get(n.id) }))(new Map((await asOpen()).tree.map((n) => [n.id, n.at]))));
}

const STARS = "stars";
const starred = () => stars.map((id) => tree.find((n) => n.id === id)).filter(Boolean);

const VIEW_ICONS = { list: "list", gallery: "photos", calendar: "clock", timeline: "clock" };
// each table's views under it in the list: { its id: its views }, asked for when it is
// opened there and as the table last had them
const under = new Map();
const viewRows = (page) => under.get(page).map((v) => ({ name: nameOf(v), path: `${page}/${v.id}`, icon: VIEW_ICONS[v.type] ?? "all", fixed: true, of: page, view: v.id }));
const kidsOf = (n) => [...(under.has(n.id) ? viewRows(n.id) : []), ...inOrder(childrenOf(n.id, n.section), n.section).map(entry)];
const entry = (n) => ({ name: n.title || "Untitled", path: n.id, mark: markOf(n), icon: n.kind === "database" ? "all" : "file", fixed: n.section === "shared" || Boolean(n.reads),
  ...(n.kind === "database" ? { dir: true } : {}), ...(n.kind !== "database" || under.has(n.id) ? { kids: kidsOf(n) } : {}) });
// (the list asks for every entry that is open, a plain page too)
const viewsUnder = async (page) => { if (tree.find((n) => n.id === page)?.kind === "database") under.set(page, (await ask({ do: "db_read", page, inside: true })).views); return kidsOf(tree.find((n) => n.id === page)); };
function viewsNow(page, views) {
  const n = under.has(page) && tree.find((x) => x.id === page);
  if (!n) return;
  const was = JSON.stringify(viewRows(page));
  under.set(page, views);
  if (JSON.stringify(viewRows(page)) !== was) inSide(page, { kids: kidsOf(n) });
}

// a section's pages, each with those inside it
function sideTree(section, title, page) {
  const first = section === STARS;
  return el("c-tree", { label: title, items: (first ? starred() : inOrder(childrenOf(null, section), section)).map(entry), open, current: page, drag: ".pghead:not([data-section=last]), .ptrash", // (Recent is no place to put a page)
    load: viewsUnder,
    pick: (e) => { if (e.view) lookAt(e.of, e.view); go("pages", { page: e.of ?? e.path }); },
    acts: (e) => (e.view ? null : [el("button", { type: "button", className: "ptadd ptmore", ariaLabel: `Menu of ${e.name}`, ariaHasPopup: "menu", onclick: (x) => moving.menuFor(e.path, { at: x.currentTarget.closest(".leaf") }) }, icon("more", 14)),
      tree.find((n) => n.id === e.path)?.reads ? null : el("button", { type: "button", className: "ptadd", ariaLabel: `Add a page inside ${e.name}`, onclick: () => newPage(e.path, tree.find((n) => n.id === e.path).section) }, icon("plus", 14))].filter(Boolean)),
    move: (id, path, head) => {
      const into = path?.split("/")[0]; // (let go on a view: into its table)
      if (head.classList.contains("ptrash")) deletePage(id);
      else if (head.dataset.section === STARS || (first && into && isStar(id))) star(id, true, into);
      else if (into) movePage(id, into, page);
      else if (head.dataset.section === section) movePage(id, null, page);
    } });
}

// the open page's row, as its name or icon is changed
const inSide = (page, now) => { for (const t of document.querySelectorAll(".pages-side c-tree")) t.change(page, now); };

// inside another page, or to the top of its section
// lines into another page, with their way back
async function linesTo(mirror, lines, to) {
  const page = mirror.id, i = mirror.blocks.indexOf(lines[0]), next = mirror.blocks[i + lines.length] ?? mirror.blocks[i - 1];
  await flush();
  const r = await ask({ do: "move_lines", page, to, blocks: lines.map((x) => x.id) });
  await pages.changed(["pages"]);
  if (next && onScreen(mirror)) mirror.v.ed.focusAt(next.id, 0);
  const back = async () => {
    try { await flush(); await ask({ do: "move_lines", page: to, to: page, blocks: r.made, ...r.was }); await pages.changed(["pages"]); } catch (e) { fail(e); }
  };
  toast(`Moved to ${tree.find((n) => n.id === to)?.title || "Untitled"}`, "", [["Undo", back], ["Open", () => stepInto(to, page)]]);
}
// a line becomes a page in its place: called what it says, with the lines that stood inside
// it, and the ones under it up to the next title where it is a title itself
async function toPage(b, mirror) {
  const at = mirror.blocks.indexOf(b), size = { h1: 1, h2: 2, h3: 3 }, deep = b.depth ?? 0;
  let end = at + mirror.v.ed.whole(b, mirror).length;
  const kin = (x) => (x.depth ?? 0) >= deep && !(size[x.type] <= size[b.type] && (x.depth ?? 0) === deep) && mirror.v.ed.columnOf(x, mirror) === mirror.v.ed.columnOf(b, mirror);
  if (size[b.type]) while (end < mirror.blocks.length && kin(mirror.blocks[end])) end += 1;
  // (the empty line a page ends with stays)
  if (end === mirror.blocks.length && end > at + 1 && mirror.blocks[end - 1].type === "text" && !mirror.blocks[end - 1].text) end -= 1;
  const inside = mirror.blocks.slice(at + 1, end), title = (b.text ?? "").trim(), column = mirror.v.ed.columnOf(b, mirror);
  try {
    const { id } = await ask({ do: "add_page", parent: mirror.id, section: tree.find((n) => n.id === mirror.id)?.section, kind: "page" });
    const line = `page:${id}`;
    if (title) sendTo(id, { do: "set_title", page: id, title }, "");
    mirror.v.send({ do: "move_block", block: line, after: b.id });
    if (deep) mirror.v.send({ do: "set_prop", block: line, key: "depth", value: deep });
    if (column) mirror.v.send({ do: "set_prop", block: line, key: "column", value: column });
    await flush();
    if (inside.length) await ask({ do: "move_lines", page: mirror.id, to: id, blocks: inside.map((x) => x.id) });
    // (last: until all of it stands in the page, the line is there)
    mirror.v.send({ do: "delete_block", block: b.id });
    await flush();
    await pages.changed(["pages"]);
    if (onScreen(mirror)) await takeIn();
    toast(`${title || "Untitled"} is a page now`, "", [["Open", () => stepInto(id, mirror.id)]]);
  } catch (e) { fail(e); }
}
// a line, with what goes along, to the end of another page
async function moveOut(b, mirror) {
  const v = mirror.v, lines = v.ed.whole(b, mirror), page = mirror.id;
  const p = await atLine(b, mirror, "Move to", await picker(tree, page, { icon: (n) => pageIcon(n), lines: lines.filter((x) => x.page).map((x) => x.page), pick: async (to) => {
    p.close();
    try { await linesTo(mirror, lines, to); } catch (e) { fail(e); }
  } }));
}
// a template's lines at the cursor's: ready-made, or copied from a page
async function template(b, mirror) {
  const { READY } = await import("./templates.js");
  const p = await atLine(b, mirror, "Template", await picker(tree, mirror.id, { label: "Template or page to copy", icon: (n) => pageIcon(n), lines: [], first: READY.map((r) => ({ ...r, to: r })), pick: async (to) => {
    p.close();
    try {
      await flush();
      const r = await ask({ do: "put_template", page: mirror.id, after: b.id, ...(to.lines ? { lines: to.lines() } : { from: to }) });
      await takeIn();
      if (onScreen(mirror)) mirror.v.ed.focusAt(r.made[0], "end");
      toast(to.lines ? `${to.name} is in the page` : `Copied from ${tree.find((n) => n.id === to)?.title || "Untitled"}`, "", () => turnBack("undo"));
    } catch (e) { fail(e); }
  } }));
}
async function movePage(id, parent, page) {
  const at = document.querySelector(".pages-screen");
  try {
    await ask({ do: "move_page", page: id, parent: parent ?? undefined });
    if (parent) open.add(parent);
    // gone elsewhere before the answer: they stay there
    if (at?.isConnected) go("pages", { page });
    else if (here() === "pages") await pages.changed(["pages"]);
  } catch (err) { fail(err); }
}
async function choosePlace(page, space, row = null) {
  const { popover } = await import("../../kit/popover.js"), at = row ?? document.querySelector(".pages-screen .pmenu-open");
  const p = popover(at, { label: "Move to", align: row ? "start" : "end", className: "pages-pop", body: await picker(tree, page, { top: `Top of ${space ?? "Private"}`,
    icon: (n) => pageIcon(n), pick: (to) => { p.close(); movePage(page, to, row ? shown : page); } }) });
  if (!row) at.addEventListener("pointerdown", () => p?.close(), { once: true }); // the menu opens in its place
}

async function newPage(parent, section) {
  try {
    const r = await ask({ do: "add_page", parent, section });
    open.add(parent);
    go("pages", { page: r.id, focus: true });
  } catch (e) { fail(e); }
}

// the page list, where it was scrolled to and with the open page in sight
let listTop = 0;
function putList(wrap, nav) {
  wrap.firstChild.replaceWith(nav);
  if (narrow.matches) return;
  nav.scrollTop = listTop;
  nav.querySelector(".leaf.on")?.scrollIntoView({ block: "nearest" });
  nav.addEventListener("scroll", () => { listTop = nav.scrollTop; });
}
// the sections folded on this device; "Recent" is until it is opened once
const FOLDED = "pages-sections", LAST = "last";
const folded = new Set((() => { try { return JSON.parse(localStorage.getItem(FOLDED)) ?? [LAST]; } catch { return [LAST]; } })());
const foldedOf = (key) => folded.has(key);
function foldSection(key) {
  if (!folded.delete(key)) folded.add(key);
  try { localStorage.setItem(FOLDED, JSON.stringify([...folded])); } catch { /* this run only */ }
}
function sidebar(page, spaces) {
  const nav = el("nav", { className: "side pages-side", ariaLabel: "Pages" });
  const draw = () => {
    const parts = [];
    // a section's name, which folds it; what is folded stays so on this device
    const head = (key, name, tail, ...inside) => {
      const off = foldedOf(key);
      return el("div", { className: "pgroup" }, el("div", { className: "pghead", dataset: { section: key } },
        el("button", { type: "button", className: "pgname", ariaExpanded: String(!off), onclick: () => { foldSection(key); draw(); } }, el("span", { text: name }), icon("down", 12)), tail ?? null), ...(off ? [] : inside));
    };
    // in a shared space the sidebar holds that space's pages alone, never the person's own
    const here = currentSpace();
    const inSpace = Boolean(here?.id);
    const last = seen.list().filter((id) => id !== page).map((id) => tree.find((n) => n.id === id)).filter((n) => n && (!inSpace || n.section === here.id)).slice(0, 6);
    if (last.length) parts.push(head(LAST, "Recent", null, el("div", { className: "pglast" }, ...last.map((n) => el("button", { type: "button", className: "plain-btn", onclick: () => go("pages", { page: n.id }) }, pageIcon(n), el("span", { text: n.title || "Untitled" }))))));
    if (starred().length) parts.push(head(STARS, "Favourites", null, sideTree(STARS, "Favourites", page)));
    for (const [key, name] of inSpace ? [["space", null]] : SECTIONS) {
      const groups = key === "space" ? (inSpace ? [[here.id, here.title]] : spaces.map((s) => [s.id, s.title])) : [[key, name]];
      for (const [section, title] of groups) {
        const top = childrenOf(null, section);
        if (key === "shared" && !top.length) continue;
        const reads = key === "shared" || top.some((n) => n.reads && n.section !== PRIVATE_SECTION);
        parts.push(head(section, title,
            el("span", { className: "pgacts" }, top.length < 2 && !orders[section] ? null : el("button", { type: "button", className: "ptadd ptorder", ariaLabel: `Order of ${title}`, ariaHasPopup: "menu", title: "Order", // small and quiet, as the plus beside it
              onclick: (e) => openMenu(e.currentTarget, ORDERS.map(([how, name]) => ({ label: name, checked: (orders[section] ?? "") === how, onpick: () => orderBy(section, how).then(draw).catch(fail) })), { label: `Order of ${title}` }) }, icon("sort", 14)),
              reads ? null :
              el("button", { type: "button", className: "ptadd", ariaLabel: `New page in ${title}`, title: "New page",
                onclick: () => newPage(null, section) }, icon("plus", 14))),
          top.length ? sideTree(section, title, page) : el("span", { className: "none", text: held && section === PRIVATE_SECTION ? "Not read yet" : "No pages yet" }),
          // (there from the first page on: a page is also drawn onto it)
          deleted[section] || (top.length && !reads) ? el("button", { type: "button", className: "plain-btn ptrash", onclick: (e) => deletedPages(e.currentTarget, inSpace ? [[here.id, here.title]] : [[PRIVATE_SECTION, "Private"], ...spaces.map((s) => [s.id, s.title]), ["shared", "Shared"]], section) }, icon("trash", 14), "Deleted") : null));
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
  const table = tree.find((n) => n.id === page)?.kind === "database";
  const under = (id) => tree.filter((n) => n.parent === id).reduce((n, k) => n + 1 + under(k.id), 0);
  exportPage(page, { ask, ready: flush, fail, toast, inside: table ? 0 : under(page), table,
    pictureOf: async (file) => (sheets().find((v) => v.mirror.id === page) ?? sheets()[0])?.ed.pictureOf(file),
    async namesOf(devices) {
      await who.load(page, { devices });
      return Object.fromEntries(devices.map((d) => [d, who.device(d)?.name]).filter(([, name]) => name));
    },
    async sourceOf(p) {
      if (p.photo) { await photosReady(); return screenUrl(p.photo); }
      if (p.small) return pictureOf(ask, p.file);
      const r = await ask({ do: "file_show", name: p.file });
      return `data:${r.mime};base64,${r.base64}`;
    } });
}

// a page new ones are made of, or no longer
async function ownTemplate(page, on) {
  try { await flush(); await ask({ do: "own_form", page, on }); } catch (e) { fail(e); return; }
  hear(await asOpen());
  // (drawn anew: it says over its lines what it is)
  go("pages", { page });
  if (on) toast("Every empty page offers it now");
}
// an empty page becomes a copy of a template
async function startWith(page, form) {
  try { await flush(); await ask({ do: "from_form", page, form }); hear(await asOpen()); go("pages", { page }); } catch (e) { fail(e); }
}
async function madeOf(form) {
  const n = tree.find((x) => x.id === form);
  try {
    const { id } = await ask({ do: "add_page", parent: n.parent ?? undefined, section: n.section });
    await ask({ do: "from_form", page: id, form });
    go("pages", { page: id, focus: true });
  } catch (e) { fail(e); }
}
async function copyPage(page) {
  try { go("pages", { page: (await ask({ do: "duplicate", page })).id }); } catch (e) { fail(e); }
}

// the top of each page on the screen (look.js), for its menu
const tops = new Map();
// `field`: its icon's; `v`: its view, for one with lines
function topOn(page, data, { field = null, v = null, table = false, fixed = false, aside = false } = {}) {
  const send = sendOf(page), own = v?.own ?? ownOf(page);
  const top = pageTop({ look: data.look, send, table, fixed, src: own.src, fail,
    popover: (...a) => import("../../kit/popover.js").then((m) => m.popover(...a)),
    upload: async () => { const r = await ask({ do: "file_add", page }); if (r.failed) fail(r.failed); return r.files[0]?.name; },
    photos: (pick) => photoGrid((id) => pick(ask({ do: "take_own", page, photo: id }).then((r) => r.name))),
    icon: field && ((e) => { field.pick(e); }),
    comment: v && !aside ? () => commentsPanel().catch(fail) : null,
    locked: () => flush().then(() => { if (shown === page) go("pages", { page }); }) });
  tops.set(page, top);
  return top;
}

// the page's icon, kept with the page
function iconPicker(page, now, send) {
  // the page and its rows as they are from here on
  const set = (v, own) => {
    for (const x of [tree.find((n) => n.id === page), mirrors.get(page)]) if (x) Object.assign(x, { icon: v, own });
    inSide(page, { mark: markOf({ icon: v, own }) });
  };
  const at = () => tree.find((n) => n.id === page) ?? mirrors.get(page) ?? now;
  const field = iconButton({ current: now.icon ?? "", sign: now.own ? signOf.image(now) : null, own: async (e) => {
    try {
      const own = (await ask({ do: "emoji_use", page, id: e.id })).file, icon = at().icon ?? "";
      send({ do: "set_icon", own });
      set(icon, own);
      field.show(icon, signOf.image({ icon, own }));
    } catch (x) { fail(x); }
  }, used: () => [...new Set([...recent, ...tree.map((n) => n.icon).filter(Boolean)])], choose: (v) => {
    if (v) used(v);
    send({ do: "set_icon", icon: v });
    set(v, null);
    tops.get(page)?.draw();
  } });
  // one put there from outside the picker
  field.pick = (v) => { field.show(v); send({ do: "set_icon", icon: v }); set(v, null); };
  return field;
}

// the page's past, in a bar beside it: { panel, shut, past } while it is open
let past = null;
async function historyBar(page) {
  shutBeside(false);
  await flush();
  const live = document.querySelector(".pages-screen .pmain .pbody");
  if (shown !== page || !live) return;
  if (past?.panel.isConnected) { past.shut(); return; }
  document.querySelector(".cpanel")?.remove();
  const { history } = await import("./past.js");
  past = history(page, { ask, fail, live, who, draw: (lines) => pastEl(page, lines), gone: () => { past = null; }, copied: () => toast("Copied"),
    table: tree.find((n) => n.id === page)?.kind === "database",
    put: (words, undo) => { go("pages", { page }); toast(words, "", undo ? () => undo().then(() => go("pages", { page }), fail) : () => turnBack("undo")); } });
  document.querySelector(".pages-screen").append(past.panel);
}
const pastShown = () => Boolean(past?.panel.isConnected && past.past());
// The page with the lines of another time, drawn as the page is: only read, and
// copied from. `lines`: [{ b, how }]
async function pastEl(page, lines, now = false) {
  const tables = await Promise.all(lines.map(({ b }) => ((b.inline || b.type === "shown") && tree.some((n) => n.id === b.page && n.kind === "database") ? pastTable(b).catch(() => null) : null))); // its line stands there
  const of = (gone) => ({ id: page, v: view, blocks: lines.filter((x) => (x.how === "gone") === gone).map((x) => (x.b.inline ? { ...x.b, inline: false } : x.b.type === "shown" ? { ...x.b, type: "text" } : x.b)) });
  const kept = of(false), gone = of(true), at = { true: 0, false: 0 };
  const rows = lines.map(({ b, how }, n) => {
    const on = how === "gone" ? gone : kept, i = at[how === "gone"]++, row = tables[n] ?? view.ed.line(on.blocks[i], on, i);
    if (how) { row.classList.add(`h${how}`); row.prepend(el("span", { className: "hsaid", text: `${{ new: "New", changed: "Changed", gone: "Taken out" }[how]}: ` })); }
    return row;
  });
  const deep = depths(lines.map((x) => x.b));
  const box = boxes(lines.map((x) => x.b));
  rows.forEach((r, i) => { if (deep[i]) r.classList.add(`in${deep[i]}`); boxed(r, lines[i].b, box.get(i)); });
  const n = tree.find((x) => x.id === page);
  const body = el("div", { className: "blocks", ariaLabel: now ? "The page" : "The page then" }, ...view.ed.aside(lines.map((x) => x.b), rows));
  for (const x of [body, ...body.querySelectorAll("*")]) {
    delete x.dataset.id;
    if (x.isContentEditable || x.contentEditable === "plaintext-only") { x.contentEditable = "false"; x.role = null; x.dataset.placeholder = ""; }
    if (/^(BUTTON|INPUT|SELECT|C-.*)$/.test(x.tagName)) x.inert = true;
  }
  // nothing in it is pressed; words can be chosen, films and sounds played
  for (const type of ["click", "pointerdown", "mousedown", "keydown", "input", "beforeinput", "change", "paste", "drop"]) {
    body.addEventListener(type, (e) => { if (!e.target.closest(now ? "video, audio, a.plink" : "video, audio")) { e.stopPropagation(); if (type === "click") e.preventDefault(); } }, true);
  }
  // (in its own size, so that the title stays where it is)
  return el("article", { className: "pbody pthen" }, signOnly(n), el("h1", { className: "ptitle", text: n?.title || "Untitled" }), body);
}

// a page's icon, only to be seen
function signOnly(n) {
  const head = iconButton({ current: n?.icon ?? "", sign: n?.own ? signOf.image(n) : null, used: () => [], choose: () => null });
  head.inert = true;
  if (!n?.icon && !n?.own) head.classList.add("pthenbare");
  return head;
}

// a page the person may read and not change, or one that is locked
async function readEl(page, data) {
  if (tree.find((n) => n.id === page)?.kind === "database") {
    const b = await pastTable({ page });
    b.querySelector(".pititle").remove();
    data ??= await ask({ do: "db_read", page });
    return topOn(page, data, { table: true, fixed: true }).dress(el("article", { className: "pbody pthen" }, signOnly(tree.find((n) => n.id === page)), el("h1", { className: "ptitle", text: tree.find((n) => n.id === page)?.title || "Untitled" }), b));
  }
  return topOn(page, data, { fixed: true }).dress(await pastEl(page, data.blocks.map((b) => ({ b, how: "" })), true));
}

// a table that stands in such a page, with the rows it has today: they are what
// Restore leaves there. What is in its cells is words, to be read and copied
async function pastTable(b) {
  const { holder, first } = databaseBox(b.page, true), d = await first();
  holder.querySelector(".dbbar").remove();
  for (const x of holder.querySelectorAll(".dburl c-iconbutton, .dbedge, .dbtick, .dbforms")) x.remove();
  for (const x of holder.querySelectorAll("td .dbnum")) { const s = x.querySelector(".dbseen"); s.className = "dbval dbseen"; s.ariaHidden = null; x.replaceWith(s); }
  // (it has no field of its own before it is on the screen)
  for (const x of holder.querySelectorAll("td c-tick")) x.replaceWith(el("span", { className: "dbval", text: x.checked ? "✓" : "" }));
  for (const x of holder.querySelectorAll("td .dbdo")) x.replaceWith(el("span", { className: "dbval", text: x.label }));
  for (const x of holder.querySelectorAll("td .dbpick")) x.replaceWith(el("span", { className: "dbval" }, ...x.childNodes));
  for (const x of holder.querySelectorAll("td :is(input, textarea)")) {
    const text = x.type === "date" && x.value ? new Date(`${x.value}T00:00`).toLocaleDateString() : x.value;
    x.replaceWith(el("span", { className: "dbval", text }));
  }
  return el("div", { className: "blk pinset" }, el("div", { className: "pititle", text: d.title || "Untitled" }), holder);
}

// the page's comments (comments.js), in a panel beside it: `block`, for one line; `at`, for
// words of it
let talk = null;
const talks = () => (talk ??= import("./comments.js").then((m) => m.comments({ ask, fail, flush, who, able, used: () => recent })));
// the people who can open a page: only they can be named in its comments
const able = async (page) => {
  const r = await ask({ do: "people", page });
  return r.space ? (await invoke("org", { action: { do: "read", id: r.space } })).people.map((p) => ({ key: p.key, name: p.username, me: p.me })) : r.people;
};
async function commentsPanel(block = null, at = null) {
  past?.shut();
  shutBeside(false);
  const c = await talks();
  if (view?.title.isConnected) await c.panel(view, block, null, at);
}
const talked = (v) => talks().then((c) => { v.marked = () => c.mark(v); return c.read(v); }).catch(fail);

const copyAddress = (page, line = null) => navigator.clipboard.writeText(linkOf(page, line)).then(() => toast("Link copied"), () => fail("Could not copy"));

// Who has the page, and asking others in. The first time it goes among the shared ones, and
// is read anew there
async function sharePage(page, at) {
  const node = tree.find((n) => n.id === page), space = spaceList().find((s) => s.id === node.section)?.title;
  try {
    await flush();
    const [{ popover }, { sharePanel }] = await Promise.all([import("../../kit/popover.js"), import("./share.js")]);
    const has = space ? { space, people: [], manage: false } : await ask({ do: "people", page });
    const top = has.manage ? topOf(page) : page, over = tree.find((n) => n.id === top);
    // what stands inside a page that is shared goes with it
    if (over.id !== page && over.section === "shared") { sharePage(top, at); return; }
    pshare = popover(at, { label: `Share ${over.title || "Untitled"}`, align: "end", keep: has.manage, className: "pages-pop", find: () => document.querySelector(".pages-screen .psharebtn"),
      body: sharePanel(page, has, { ask, fail, known: () => people.load(spacesOf()), needsPin: () => Boolean(status?.needsPin),
        copy: () => copyAddress(page), later: toShare, done: (now, words) => sharedNow(page, now, words) }) });
  } catch (e) { fail(e); }
}
let pshare = null;
// somebody has the page now, or no more
function sharedNow(page, now, words) {
  toast(words);
  const moved = (tree.find((n) => n.id === page)?.section === PRIVATE_SECTION) === now.people.length > 1;
  if (!moved) return;
  pshare?.close();
  if (here() === "pages") go("pages", { page: shown, focus: false });
}
const toShare = waiting({ ask, done: sharedNow, fail: (e, who) => fail(`The page is not shared with ${who}: ${e?.message ?? e}`) });
const topOf = (page) => { let n = tree.find((x) => x.id === page); while (n?.parent) n = tree.find((x) => x.id === n.parent); return n?.id ?? page; };

// what can be done with a page, and who has it
// (one beside a table opens as a full page for what stands beside a page itself)
function menuOf(page, spaces, aside = false) {
  const wrap = menuItems(page, spaces, aside), node = tree.find((n) => n.id === page);
  if (!aside && node && !node.row) wrap.prepend(starOf(page));
  if (!aside && node && !node.reads && tops.get(page)?.locked()) wrap.prepend(el("button", { type: "button", className: "pshare-open plocked", title: "Unlock the page", onclick: () => tops.get(page).unlock() }, icon("lock", 14), "Locked"));
  if (!aside && node && !node.row) wrap.prepend(el("button", { type: "button", className: "pshare-open psharebtn", ariaHasPopup: "dialog", onclick: (e) => sharePage(page, e.currentTarget) }, "Share"));
  return wrap;
}
// a favourite of the person's own, in the list above everything
const isStar = (page) => stars.includes(page);
async function star(page, on, before) {
  try { ({ stars } = await ask({ do: "star", page, on, before })); await pages.changed(["pages"]); } catch (e) { fail(e); }
}
function starOf(page) {
  const b = el("button", { type: "button", className: "pshare-open pstar", onclick: async () => { await star(page, !isStar(page)); say(); } }, icon("star", 18));
  const say = () => { b.ariaPressed = String(isStar(page)); b.title = b.ariaLabel = isStar(page) ? "Remove from Favourites" : "Add to Favourites"; };
  b.say = say;
  say();
  return b;
}
function menuItems(page, spaces, aside) {
  const node = tree.find((n) => n.id === page);
  const space = spaces.find((s) => s.id === node?.section)?.title;
  const words = node?.kind !== "database";
  const at = () => sheets().find((v) => v.mirror.id === page);
  if (node?.reads) return pageMenu([
    { note: space ? `Shared with ${space}, only to read` : `Shared by ${node.by}, only to read`, icon: "team" }, "-",
    { label: "Copy link", icon: "clip", run: () => copyAddress(page) },
    { label: "Export", icon: "file", run: () => exportPopup(page) }]);
  const locked = tops.get(page)?.locked(), writes = words && !locked;
  return pageMenu([
    ...(tops.get(page)?.menu() ?? []),
    !aside && { note: space ? `Shared with ${space}` : node?.by ? `Shared by ${node.by}` : node?.with ? `Shared with ${node.with} ${node.with === 1 ? "person" : "people"}` : "Private", icon: space || node?.section === "shared" ? "team" : "lock" }, !aside && "-",
    writes && { label: "Undo", icon: "undo", run: () => turnBack("undo", at()) },
    writes && { label: "Redo", icon: "redo", run: () => turnBack("redo", at()) },
    writes && !aside && { label: "Comments", icon: "comment", run: () => commentsPanel().catch(fail) },
    !locked && !aside && { label: "History", icon: "clock", run: () => historyBar(page) },
    !node?.row && { label: "Duplicate", icon: "copy", run: () => copyPage(page) },
    writes && !aside && !node?.row && !node?.form && { label: node?.template ? "No longer a template" : "Use as a template", icon: "file", run: () => ownTemplate(page, !node?.template) },
    node && !node.row && node.section !== "shared" && { label: "Move to", icon: "folder", run: () => choosePlace(page, space).catch(fail) },
    { label: "Copy link", icon: "clip", run: () => copyAddress(page) },
    { label: "Export", icon: "file", run: () => exportPopup(page) },
    // its files, and those of the pages inside it: the words are here anyway
    node?.section === PRIVATE_SECTION && (() => { const { onpick, ...now } = device.item([{ app: "pages", id: page, title: node.title || "Untitled" }]); return { ...now, run: onpick }; }),
    !aside && node?.section === PRIVATE_SECTION && { label: "Import", icon: "upload", run: () => importMenu(PRIVATE_SECTION, document.querySelector(".pmenu-open")) },
    "-",
    { label: "Delete", icon: "trash", danger: true, run: () => deletePage(page) },
    { icon: "clock", note: (say) => { ask({ do: "edited", page }).then(async (e) => {
      if (!e) return;
      const on = () => `Last edited by ${e.mine || who.peer(page, e.peer)?.me ? "you" : who.peer(page, e.peer)?.name ?? "someone else"}: ${dayName(e.at)}, ${clock(e.at)}`;
      say(on());
      if (!e.mine && await who.load(page, { peers: [e.peer] })) say(on());
    }).catch(() => { /* the line stays empty: the menu is for what can be done */ }); return ""; } },
    words && { icon: "text", note: () => { const v = at(); return v ? countSaid(counted([...v.ed.body.querySelectorAll(".txt")].map((t) => t.textContent).join("\n"))) : ""; } }]);
}

// a page and what is under it: no question, for it can be put back
async function deletePage(page) {
  const n = tree.find((x) => x.id === page), on = page === shown || beneath(tree, page).some((x) => x.id === shown);
  try { await flush(); await ask({ do: "delete_page", page }); } catch (e) { fail(e); return; }
  if (beside?.mirror.id === page) { shutBeside(); inDeleted(n?.title, page); return; }
  go("pages", { page: (on ? n?.parent : shown) ?? undefined });
  inDeleted(n?.title, page);
}
const inDeleted = (title, page) => toast(`${title || "Untitled"} is in Deleted`, "", async () => {
  try { cameBack(await ask({ do: "put_back", page })); if (tree.find((n) => n.id === page)?.row) await pages.changed(["pages"]); else go("pages", { page }); } catch (e) { fail(e); }
});

// what was deleted, each with its way back, beside the button for it: { icon, title, more, back }
async function goneList(at, title, list) {
  const [{ popover }] = await Promise.all([import("../../kit/popover.js"), import("../../kit/search.js")]);
  // from two on they are looked for: by a word of their name, and where they were
  const wheres = [...new Set(list.map((g) => g.where).filter(Boolean))];
  let where = wheres.includes(title.where) ? title.where : "";
  const find = list.length > 1 ? el("c-search", { label: "Search what is deleted", size: "small", autofocus: true, oninput: () => sift() }) : null;
  const pick = wheres.length > 1 ? el("c-select", { bare: true, size: "small", label: "Where it was", value: where, options: [{ value: "", label: "Everywhere" }, ...wheres.map((w) => ({ value: w, label: w }))], onchange: (e) => { where = e.detail; sift(); } }) : null;
  const none = el("span", { className: "empty", text: "Nothing is deleted", hidden: list.length > 0 });
  const rows = list.map((g) => el("div", { className: "pgonerow" }, g.icon,
    el("span", { className: "what" }, el("b", { text: g.title || "Untitled" }), g.more ? el("span", { text: g.more }) : null),
    el("button", { type: "button", className: "c-btn quiet", text: "Put back", ariaLabel: `Put back ${g.title || "Untitled"}`, onclick: async (e) => {
      const b = e.currentTarget;
      b.disabled = true;
      try { await g.back(); } catch (err) { b.disabled = false; fail(err); return; }
      p.close();
    } })));
  const sift = () => {
    const words = (find?.value ?? "").trim().toLowerCase().split(/\s+/).filter(Boolean);
    let seen = 0;
    for (const [i, g] of list.entries()) {
      const name = (g.title || "Untitled").toLowerCase(), on = (!where || g.where === where) && words.every((w) => name.includes(w));
      rows[i].hidden = !on;
      seen += on;
    }
    none.hidden = seen > 0;
    none.textContent = words.length ? "Nothing deleted matches" : "Nothing is deleted";
  };
  const p = popover(at, { label: title.name ?? title, className: "pages-pop", body: el("div", { className: "pgone" }, find || pick ? el("div", { className: "pgonefind" }, find, pick) : null, none, ...rows) });
  sift();
}
// of every section there, those of the one it was asked in first
async function deletedPages(at, sections, section) {
  try {
    const all = (await Promise.all(sections.map(async ([id, name]) => (await ask({ do: "deleted", section: id })).pages.map((g) => ({ ...g, where: name }))))).flat();
    await goneList(at, { name: "Deleted pages", where: sections.find(([id]) => id === section)?.[1] }, all.sort((a, b) => b.at - a.at).map((g) => ({ title: g.title, where: g.where,
      icon: pageIcon(g),
      more: [new Date(g.at * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" }), g.inside ? `${g.inside} page${g.inside === 1 ? "" : "s"} inside` : ""].filter(Boolean).join(" · "),
      back: async () => { cameBack(await ask({ do: "put_back", page: g.id })); go("pages", { page: g.id }); } })));
  } catch (e) { fail(e); }
}
async function deletedInTable(page, redraw, at) {
  try {
    const d = await ask({ do: "db_deleted", page });
    const back = (edit) => async () => { cameBack(await ask({ do: "db_edit", page, edits: [edit] })); redraw(); };
    await goneList(at, "Deleted in this table", [
      ...d.columns.map((c) => ({ title: c.name, more: "Column", icon: icon("all", 16), back: back({ do: "put_back_column", column: c.id }) })),
      ...d.rows.map((r) => ({ title: r.name, more: "Row", icon: icon("file", 16), back: back({ do: "put_back_row", row: r.id }) }))]);
  } catch (e) { fail(e); }
}

const USED = "pages.used";
function usedLast() { try { const l = JSON.parse(localStorage.getItem(USED)); return Array.isArray(l) ? l.filter((x) => typeof x === "string") : []; } catch { return []; } }

// Markdown, web pages and tables, a folder of them or an Evernote export made into new pages
function importMenu(section, anchor) {
  const pick = el("input", { type: "file", accept: ".md,.markdown,.txt,.html,.htm,.csv,text/markdown,text/plain,text/html,text/csv", multiple: true, hidden: true, ariaLabel: "Files",
    onchange: async () => {
      const list = [...pick.files];
      pick.value = "";
      if (!list.length) return;
      try {
        await flush();
        const { bringFiles } = await import("./import.js"), { first, said } = await bringFiles(list, section, { ask, base64 });
        if (first) go("pages", { page: first });
        if (said) fail(said);
      } catch (e) { fail(e); }
    } });
  // a folder of pages, pictures and tables (Obsidian, Logseq, an unzipped Notion export)
  const folder = el("input", { type: "file", hidden: true, webkitdirectory: true, ariaLabel: "Folder of pages",
    onchange: async () => {
      const list = [...folder.files];
      if (!list.length) return;
      try { await flush(); await (await import("./import.js")).bringFolder(list, section, { ask, base64, fail, open: (page) => go("pages", { page }) }); } catch (e) { fail(e); }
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
    { label: "Files", hint: "Markdown, HTML, CSV", icon: "file", onpick: () => pick.click() },
    { label: "Folder", hint: "Obsidian, Logseq, Notion", icon: "folder", onpick: () => folder.click() },
    { label: "Evernote export", hint: ".enex", icon: "file", onpick: () => enex.click() }], { label: "Import", align: "end" });
}

// ---- the page's blocks ----

const signOf = signs((a) => ask(a)), pageIcon = signOf.sign;
// in the sidebar's tree
const markOf = (n) => (n.own ? () => signOf.image(n) : n.icon);

// ---- pages inside a page ----

// where the person came from, each with the place it is left at
const came = [], ahead = [];
function stepInto(page, from, block, focus = false, line = null) {
  came.push({ page: from, block, top: document.getElementById("view").scrollTop });
  if (came.length > 50) came.shift();
  ahead.length = 0;
  go("pages", { page, focus, line });
}
// one line of the page brought into sight and marked for a moment; what hides it is opened
function showLine(root, id, mirror = null) {
  const at = mirror?.blocks.findIndex((b) => b.id === id) ?? -1, hid = at < 0 ? [] : over(mirror.blocks, at).filter((t) => shut.has(t.id));
  if (hid.length) { for (const t of hid) shut.delete(t.id); mirror.v.ed.redraw(mirror); }
  const row = root.querySelector(`[data-id="${CSS.escape(id)}"]`);
  if (!row) { toast("The line this link leads to was deleted"); return; }
  row.scrollIntoView({ block: "center" });
  row.classList.add("led");
  setTimeout(() => row.classList.remove("led"), 2500);
}
function stepBack() {
  let to = came.pop();
  while (to && !tree.some((n) => n.id === to.page)) to = came.pop();
  if (!to) return false;
  if (shown) ahead.push({ page: shown, from: to });
  go("pages", { page: to.page, at: to });
  return true;
}
// the way that was gone back, once more
function stepOn() {
  const to = ahead.pop();
  if (!to || !tree.some((n) => n.id === to.page)) return;
  came.push(to.from);
  go("pages", { page: to.page });
}
const moving = around({
  active: () => here() === "pages" && Boolean(document.querySelector(".pages-screen")), tree: () => tree.filter((n) => !currentSpace()?.id || n.section === currentSpace().id), page: () => shown, sign: (n) => pageIcon(n), ask, fail, menu: openMenu,
  go: (page) => { if (page === shown) return; if (shown) stepInto(page, shown); else go("pages", { page }); },
  back: stepBack, on: stepOn, copy: copyAddress, duplicate: copyPage, starred: (page) => isStar(page), star: (page, on) => star(page, on), remove: deletePage,
  add: () => { const n = tree.find((x) => x.id === shown); return newPage(null, n && n.section !== "shared" ? n.section : PRIVATE_SECTION); },
  place: (page, row) => choosePlace(page, spaceList().find((s) => s.id === tree.find((n) => n.id === page)?.section)?.title, row).catch(fail),
  rename(page, title) {
    const n = tree.find((x) => x.id === page), v = sheets().find((x) => x.mirror.id === page);
    sendOf(page)({ do: "set_title", page, title }, n?.title ?? "");
    if (n) n.title = title;
    if (v) { v.mirror.title = title; v.title.textContent = title; }
    inSide(page, { name: title || "Untitled" });
  },
});
window.addEventListener("keydown", (e) => { if (e.altKey && e.key === "ArrowLeft" && here() === "pages" && stepBack()) e.preventDefault(); });

// "/page" and "/database": made first, so that a refusal leaves the line as it
// was. A page is stepped into, and a database asked for on a page of its own;
// any other stands where it was asked for
async function pageInside(b, mirror, kind, form = "table") {
  let id;
  try { id = (await ask({ do: "add_page", parent: mirror.id, section: tree.find((n) => n.id === mirror.id)?.section, kind })).id; } catch (e) { fail(e); return; }
  if (!onScreen(mirror)) return;
  const at = mirror.blocks.indexOf(b), next = mirror.blocks[at + 1];
  mirror.v.send({ do: "move_block", block: `page:${id}`, after: b.id });
  if (b.depth) mirror.v.send({ do: "set_prop", block: `page:${id}`, key: "depth", value: b.depth });
  if (mirror.v.ed.columnOf(b, mirror)) mirror.v.send({ do: "set_prop", block: `page:${id}`, key: "column", value: mirror.v.ed.columnOf(b, mirror) });
  // the line the command was typed in goes on under it when there is none
  if (next) mirror.v.send({ do: "delete_block", block: b.id });
  else { mirror.v.ed.sendText(b, ""); mirror.v.send({ do: "set_type", block: b.id, type: "text" }); mirror.v.send({ do: "move_block", block: b.id, after: `page:${id}` }); }
  const own = form === "page";
  if (kind === "database") {
    if (own) form = "table"; else mirror.v.send({ do: "set_prop", block: `page:${id}`, key: "inline", value: true });
    // three rows to write in at once: a board's in its first lane, and none where a row without a date is not seen
    const col = needed(form, []), rows = NEEDS[form]?.[0] === "date" ? [] : [newId(), newId(), newId()];
    await dbEdit(id, [...col, ...(form === "table" ? [] : [{ do: "set_view", view: "first", set: { type: form } }]),
      ...rows.flatMap((row) => [{ do: "add_row", row }, ...(form === "board" ? [{ do: "set_cell", row, prop: col[0].column, value: col[0].def.options[0] }] : [])])]).catch(() => null); // `dbEdit` said why, the table is there
  }
  await flush();
  open.add(mirror.id);
  if (kind === "database" && !own) {
    await pages.changed(["pages"]);
    await takeIn();
    if (onScreen(mirror)) mirror.v.ed.focusAt(`page:${id}`, 0);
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
  if (!whole || !onScreen(mirror) || !mirror.blocks.some((x) => x.id === b.id)) {
    if (id) await ask({ do: "delete_page", page: id }).catch(fail);
    return;
  }
  mirror.v.send({ do: "move_block", block: `page:${id}`, after: b.id });
  if (b.depth) mirror.v.send({ do: "set_prop", block: `page:${id}`, key: "depth", value: b.depth });
  if (mirror.v.ed.columnOf(b, mirror)) mirror.v.send({ do: "set_prop", block: `page:${id}`, key: "column", value: mirror.v.ed.columnOf(b, mirror) });
  mirror.v.send({ do: "set_prop", block: `page:${id}`, key: "inline", value: true });
  // a step of its own: undone, the table is back and the database stays
  step.cut();
  mirror.v.send({ do: "delete_block", block: b.id });
  step.cut();
  await flush();
  open.add(mirror.id);
  await pages.changed(["pages"]);
  await takeIn();
  if (onScreen(mirror)) mirror.v.ed.focusAt(`page:${id}`, 0);
}

// the page goes to Deleted, with its way back there
async function removeLine(b, mirror) {
  const gone = goneWords(tree, b.page, b.title);
  mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
  mirror.v.send({ do: "delete_block", block: b.id });
  mirror.v.ed.redraw(mirror, null, 0);
  await flush();
  toast(gone, "", async () => {
    try { await ask({ do: "put_back", page: b.page }); } catch (e) { fail(e); return; }
    if (here() === "pages") { pages.changed(["pages"]); if (onScreen(mirror)) takeIn(); }
  });
  if (here() === "pages" && onScreen(mirror)) pages.changed(["pages"]);
}

// the pages that link to this one
// the open page's name in the sidebar (a row's page is not in it)
const sideName = (title) => inSide(shown, { name: title || "Untitled" });
async function linkedFrom(page, into) {
  const r = await ask({ do: "links_to", page }).catch(() => null); // the page is whole without it
  if (!r?.pages.length || !into.isConnected && shown !== page) return;
  into.replaceChildren(el("h2", { text: "Linked from" }), ...r.pages.map((n) => el("button", { type: "button", className: "phit", onclick: () => stepInto(n.id, page) }, // the whole row opens it
    pageIcon(n), el("span", { className: "what" }, el("b", { text: n.title || "Untitled" }), el("span", { text: n.text })))));
}

// the pages this one is in, the outermost first
function pathOf(page, whole = false) {
  const up = [];
  for (let n = tree.find((x) => x.id === page); n?.parent; ) { n = tree.find((x) => x.id === n.parent); if (n) up.unshift(n); }
  // (`whole`: as a line of the page, with the page itself at its end)
  const self = whole && tree.find((x) => x.id === page);
  return up.length || self ? el("nav", { className: "ppath", ariaLabel: "This page is in" }, ...up.flatMap((n) => [n.own ? signOf.image(n) : "",
    el("c-button", { variant: "quiet", icon: n.icon || n.own ? "" : n.kind === "database" ? "all" : "file", label: `${signOf.word(n)}${n.title || "Untitled"}`, title: n.title || "Untitled", onclick: () => go("pages", { page: n.id }) }), el("i", { text: "/", ariaHidden: "true" })]), self ? el("span", { ariaCurrent: "page", text: `${signOf.word(self)}${self.title || "Untitled"}` }) : "") : null;
}

// ---- a table that stands in a page (its line has `inline`) ----

// each is made once, and goes along when the lines are drawn again
function insetEl(b, mirror) {
  // one shown from another page is that line's, and has its own tab
  const { insets } = mirror.v, other = b.type === "shown", key = other ? b.id : b.page;
  const nameOfIt = (x) => (other ? tree.find((n) => n.id === x.page)?.title ?? "" : x.title);
  const had = insets.get(key);
  if (had) { had.says(b, mirror); return had.row; }
  let now = b, on = mirror;
  const box = other ? databaseBox(b.page, true, { view: b.shown || null, keep: (view) => { now.shown = view; sendTo(on.id, { do: "set_prop", block: now.id, key: "shown", value: view }); } }) : databaseBox(b.page, true), { holder, draw, first } = box;
  const go = (to) => { const next = on.blocks[mirror.v.ed.near(on, on.blocks.indexOf(now), to)]; if (next) mirror.v.ed.focusAt(next.id, to < 0 ? "end" : 0); };
  const title = el("div", { className: "pititle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "The table's title", dataset: { placeholder: "Untitled" }, textContent: nameOfIt(b),
    oninput: () => {
      const was = now.title, to = plain(title);
      now.title = to;
      const n = tree.find((x) => x.id === now.page);
      if (n) n.title = to;
      inSide(now.page, { name: to || "Untitled" });
      sendTo(now.page, { do: "set_title", page: now.page, title: to }, was);
    },
    onkeydown: (e) => {
      const to = { ArrowUp: -1, ArrowDown: 1 }[e.key];
      if (to) { e.preventDefault(); go(to); }
      if (e.key === "Enter") { e.preventDefault(); holder.querySelector("td input")?.focus(); }
    } });
  const more = el("c-iconbutton", { icon: "more", size: "small", label: "Table", popup: "menu", onclick: () => openMenu(more, [
    { label: "Open as a page", icon: "full", onpick: () => stepInto(now.page, on.id, now.id) },
    ...(other ? [{ label: "Show as a link", icon: "link", onpick: async () => { insets.delete(key); on.v.send({ do: "set_prop", block: now.id, key: "shown", value: null }); await flush(); await takeIn(); } },
      { label: "Take out of this page", icon: "x", onpick: () => { insets.delete(key); on.v.ed.takeOut(now, on); } }]
      : [{ label: "Show as a line", icon: "minus", onpick: () => { insets.delete(key); setInline(now, on, false); } },
        { label: "Delete", icon: "trash", danger: true, onpick: () => { insets.delete(key); removeLine(now, on); } }])]) });
  const row = el("div", { className: "blk pinset", dataset: { id: b.id } }, el("div", { className: "pihead" }, title, more), holder);
  const ready = first().catch(fail);
  insets.set(key, { row, draw, ready, db: b.page, says: (x, m) => {
    now = x; on = m; row.className = "blk pinset"; row.dataset.id = x.id;
    if (plain(title) !== nameOfIt(x)) title.textContent = nameOfIt(x);
    if (other && x.shown && x.shown !== box.view()) box.look(x.shown);
  } });
  return row;
}
function setInline(b, mirror, on) {
  b.inline = on;
  mirror.v.send({ do: "set_prop", block: b.id, key: "inline", value: on });
  mirror.v.ed.redraw(mirror, b.id, 0);
}

// the account's files, to choose one to embed
// a choice beside the line it is for
async function atLine(b, mirror, label, body, more = {}) {
  const { popover } = await import("../../kit/popover.js");
  // (the line drawn anew is found again)
  const find = () => { const row = mirror.v.ed.body.querySelector(`[data-id="${CSS.escape(b.id)}"]`); return row?.querySelector("button") ?? row; };
  return popover(find(), { label, body, find, className: "pages-pop", ...more });
}
async function pickFile(b, mirror) {
  let things;
  try { things = await invoke("list_things"); } catch (e) { fail(e); return; }
  const find = el("input", { type: "search", ariaLabel: "Search files", placeholder: "Search files", autofocus: true });
  const list = el("div", { className: "fpick" });
  const draw = () => {
    const q = find.value.trim().toLowerCase();
    const hits = things.filter((t) => t.name.toLowerCase().includes(q)).slice(0, 100);
    list.replaceChildren(...(hits.length ? hits.map((t) => el("button", { type: "button", className: "fcard", onclick: async () => {
      const first = !b.name, copy = await ownCopy(mirror, { file: t.name });
      if (copy === null) return;
      b.name = copy?.name ?? t.name;
      b.namespace = t.namespace ?? null;
      mirror.v.send({ do: "set_prop", block: b.id, key: "name", value: b.name });
      mirror.v.send({ do: "set_prop", block: b.id, key: "namespace", value: b.namespace });
      p.close();
      mirror.v.ed.redraw(mirror, null, 0);
      if (first) mirror.v.ed.below(b);
    } }, icon("file", 16), el("span", { className: "fname", text: t.name, title: t.name }))) : [el("div", { className: "empty", text: "No file matches" })]));
  };
  find.oninput = draw;
  draw();
  const p = await atLine(b, mirror, "Choose a file", el("div", { className: "dbform" }, find, list));
}

// other people who see the page reach no Photos or Files of this person: the page gets a
// copy of its own. null: it could not (said); undefined: nobody else sees the page
async function ownCopy(mirror, of) {
  if ((tree.find((n) => n.id === mirror.id)?.section ?? PRIVATE_SECTION) === PRIVATE_SECTION) return undefined;
  try { return await ask({ do: "take_own", page: mirror.id, ...of }); } catch (e) { fail(e); return null; }
}

// the person's photos, newest first, to choose one to embed
async function photoGrid(pick) {
  let open;
  try { await photosReady(); open = await invoke("photos", { action: { do: "open", view: "timeline", dpr: devicePixelRatio } }); } catch (e) { fail(e); return null; }
  const entries = (open.first?.entries ?? []).filter((e) => e.id).slice(0, 120);
  return el("div", { className: "ppick" }, ...(entries.length ? entries.map((e) => el("button", { type: "button", className: "ppicktile", ariaLabel: "Use this photo", onclick: () => pick(e.id) }, el("img", { src: tileUrl(e.id), alt: "", loading: "lazy" })))
    : [el("div", { className: "empty", text: "No photos yet" })]));
}
async function pickPhoto(b, mirror) {
  const grid = await photoGrid(async (id) => {
    const first = !b.photo, copy = await ownCopy(mirror, { photo: id });
    if (copy === null) return;
    b.photo = id;
    b.name = copy?.name ?? null;
    mirror.v.send({ do: "set_prop", block: b.id, key: "photo", value: id });
    mirror.v.send({ do: "set_prop", block: b.id, key: "name", value: b.name });
    p.close();
    mirror.v.ed.redraw(mirror, null, 0);
    if (first) mirror.v.ed.below(b);
  });
  if (!grid) return;
  const p = await atLine(b, mirror, "Choose a photo", grid);
}

// a page's own files as they are shown, kept while the page is on the screen
const owns = new Map();
function ownOf(page) {
  const on = sheets().map((v) => v.mirror.id);
  for (const [p, o] of owns) if (p !== page && !on.includes(p)) { o.forget(); owns.delete(p); }
  if (!owns.has(page)) {
    owns.set(page, files({ ask, fail, el, icon, size, open: (b, of) => go("file", { name: b.name, page: of }),
      // for the page they were put into, also when the person is on another by now
      put: async (mirror, edits_) => {
        for (const e of edits_) edits.push(mirror.id, e, mirrors.get(mirror.id)?.drawn);
        await flush();
        if (here() === "pages" && sheets().some((v) => v.mirror.id === mirror.id)) pages.changed(["pages"]);
      },
      remove: (b, mirror) => mirror.v.ed.takeOut(b, mirror) }));
  }
  return owns.get(page);
}
// files dropped on the window: the app has them, the page asks for them
window.addEventListener("commonty-drop", (e) => {
  if (e.detail === "dropped" && here() === "pages" && active()) active().own.add(active().mirror, null, { do: "file_dropped" });
});

// "@" and what was typed behind it becomes a link, with the cursor behind that
async function linkTo(b, mirror, page, start, end, line = null) {
  const title = tree.find((n) => n.id === page)?.title.trim() ? tree.find((n) => n.id === page).title : "Untitled";
  mirror.v.send({ do: "link", block: b.id, start, end, page, ...(line ? { line } : {}) });
  await flush();
  await takeIn();
  if (onScreen(mirror)) mirror.v.ed.focusAt(b.id, start + title.length + 1);
}

// a page of that name inside this one, made for a link to it
async function madePage(k, b, mirror) {
  const { id } = await ask({ do: "add_page", parent: mirror.id, section: tree.find((n) => n.id === mirror.id)?.section });
  await ask({ do: "edit", page: id, edits: [{ do: "set_title", page: id, title: k.make }] });
  await pages.changed(["pages"]);
  if (onScreen(mirror)) await linkTo(b, mirror, id, k.from, k.to);
}
// "@today", or "@remind": the day and when to be told of it are asked for
function dayPut(k, b, v) {
  if (k.day) { v.ed.putLink(b, k.from, k.to, k.label, k.day, "date"); return; }
  import("../../shared/editor/askdate.js").then((m) => m.askDate(v.ed.rowOf(b.id), { done: (to) => v.ed.putLink(b, k.from, k.to, say(to), to, "date") })).catch(fail);
}

// ---- a web link as a card (preview.js) ----

// the site is asked now, because the person said so; the card stands where the link did
async function showPreview(b, mirror, url) {
  const said = el("div", { className: "pwait", role: "status", text: `Reading ${siteOf(url)}…` });
  mirror.v.ed.body.querySelector(`[data-id="${CSS.escape(b.id)}"]`)?.after(said);
  let r;
  try { r = await ask({ do: "web_preview", page: mirror.id, url }); } catch (e) { fail(e); return; } finally { said.remove(); }
  const l = mirrors.get(mirror.id)?.blocks.find((x) => x.id === b.id) ?? b;
  // (the line went on meanwhile: the card stands under it)
  await mirror.v.own.keep(mirror, cardEdits(l, url, r, { own: alone(l) && (linkIn(l) ?? url) === url, column: mirror.v.ed.columnOf(l, mirror) }));
}
async function askPreview(b, mirror) {
  const url = linkIn(b);
  if (url) { showPreview(b, mirror, url); return; }
  const { askLink } = await import("../../shared/editor/bar.js");
  askLink(mirror.v.ed.rowOf(b.id), { label: "Show preview", done: (to) => to && showPreview(b, mirror, to) });
}
// a picture by its address: fetched once, now, and the page's own from here on
async function webPicture(b, mirror, url) {
  const said = el("div", { className: "pwait", role: "status", text: `Getting the picture from ${siteOf(url)}…` });
  mirror.v.ed.rowOf(b.id)?.closest(".blk")?.after(said);
  try { await mirror.v.own.add(mirror, mirrors.get(mirror.id)?.blocks.find((x) => x.id === b.id) ?? b, { do: "web_picture", url }); } finally { said.remove(); }
}
async function askWebPicture(b, mirror) {
  const { askLink } = await import("../../shared/editor/bar.js");
  askLink(mirror.v.ed.rowOf(b.id), { label: "Add the picture", done: (to) => to && webPicture(b, mirror, to) });
}
const isPicture = (url) => /\.(jpe?g|png)$/i.test(new URL(url).pathname);
// a web address pasted into an empty line is a link, and the line asks what else it could
// be. Nobody is asked for anything until one is picked
function addressAlone(e, into, at, mirror) {
  const words = e.clipboardData.getData("text/plain").trim(), v = mirror.v;
  if (!into || into.type !== "text" || into.text || at.start !== 0 || at.end !== 0 || !/^https?:\/\/\S+$/i.test(words) || address(words) !== words) return false;
  v.ed.putLink(into, 0, 0, words, words);
  const line = () => mirror.blocks.find((b) => b.id === into.id && linkIn(b) === words);
  openMenu(v.ed.rowOf(into.id), [{ heading: "Show it as" },
    { label: "Link", icon: "link", onpick: () => {} },
    ...(isPicture(words) ? [{ label: "Picture", icon: "photos", onpick: () => { const b = line(); if (b) webPicture(b, mirror, words).catch(fail); } }] : []),
    { label: "Card with a preview", icon: "globe", onpick: () => { const b = line(); if (b) showPreview(b, mirror, words); } },
    ...(showing(words) ? [{ label: "Embed", icon: "full", onpick: () => { const b = line(); if (b) askLive(b, mirror).catch(fail); } }] : [])], { label: "The pasted address" });
  return true;
}
// "/embed": the line becomes the link's card. Nobody is asked for anything yet
async function askLive(b, mirror) {
  const { askLink } = await import("../../shared/editor/bar.js");
  const put = (url) => mirror.v.own.keep(mirror, cardEdits(b, url, { title: url.replace(/^https?:\/\//i, "").replace(/\/$/, ""), about: "" }, { column: mirror.v.ed.columnOf(b, mirror) })).catch(fail);
  if (linkIn(b)) { put(linkIn(b)); return; }
  askLink(mirror.v.ed.rowOf(b.id), { label: "Embed", done: (to) => to && put(to) });
}
// the website in the card's place, from the person's press until they leave the page or
// put it away. It goes along when the lines are drawn again, as a table does; with
// another address in the line it is a card again
function liveCard(b, mirror, frame, to) {
  const { insets } = mirror.v, key = `live ${b.id}`, url = b.spans[0].link, had = insets.get(key);
  if (had && had.url === url) { had.says(b, mirror); return had.row; }
  insets.delete(key);
  if (!frame) return null;
  let now = b, on = mirror;
  const away = () => { insets.delete(key); on.v.ed.redraw(on); };
  // (its address was good once: where the line was moved the frame begins anew, with nothing)
  let begun = false;
  frame.addEventListener("load", () => { if (begun) away(); begun = true; });
  const row = el("div", { className: "blk pweb live", dataset: { id: b.id } },
    el("div", { className: "pwhead" }, el("span", { className: "pwsite", text: siteOf(url), title: siteOf(url) }),
      el("c-button", { variant: "quiet", size: "small", icon: "globe", label: "Open in the browser", onclick: () => ask({ do: "open_link", url }).catch(fail) }),
      el("c-iconbutton", { icon: "minus", size: "small", label: "Show as a card", onclick: away }),
      el("c-iconbutton", { icon: "x", size: "small", label: "Remove", onclick: () => { insets.delete(key); on.v.ed.takeOut(now, on); } })),
    el("div", { className: "pwlive", dataset: { shape: shapeOf(to) } }, frame),
    el("span", { className: "pwabout", text: "Nothing to see? Some websites can only be opened in the browser." }));
  insets.set(key, { row, url, draw() {}, says: (x, m) => { now = x; on = m; row.dataset.id = x.id; } });
  return row;
}
function previewCard(b, mirror, beside) {
  const url = b.spans[0].link, open = () => ask({ do: "open_link", url }).catch(fail), to = showing(url);
  const live = liveCard(b, mirror);
  if (live) return live;
  const row = el("div", { className: "blk pweb", dataset: { id: b.id }, onkeydown: beside },
    el("button", { type: "button", className: "pwcard", title: url, onclick: open }, // the whole card opens it
      el("span", { className: "pwsays" }, el("b", { text: b.text }), b.preview ? el("span", { className: "pwabout", text: b.preview }) : null, el("span", { className: "pwsite", text: siteOf(url) }))),
    !showsHere() ? el("c-button", { className: "pwshow", variant: "quiet", size: "small", icon: "globe", label: "Open in the browser", onclick: open })
    : to ? showButton({ url: to, title: `${b.text} (${siteOf(url)})`, ask: (url) => ask({ do: "live", url }).then((r) => r.src), fail,
        put: (frame) => { liveCard(mirror.blocks.find((x) => x.id === b.id) ?? b, mirror, frame, to); mirror.v.ed.redraw(mirror); },
        className: "pwshow", variant: "quiet", size: "small", label: "Show here" }) : null,
    el("c-iconbutton", { className: "dbx", icon: "x", size: "small", label: "Remove", onclick: () => mirror.v.ed.takeOut(b, mirror) }));
  if (isOwn(b.name)) mirror.v.own.src(b.name).then((src) => { if (src) row.firstChild.append(el("img", { alt: "", decoding: "async", src })); });
  return row;
}

// ---- buttons (button.js) ----

// what it says and adds, asked; a line is one once that is set
async function setButton(b, mirror) {
  const { askButton } = await import("./button.js");
  await askButton({ at: (label, body, onclose) => atLine(b, mirror, label, body, { keep: true, onclose }), text: b.text, ...(b.type === "button" ? { button: b.button } : {}), open: (url) => ask({ do: "open_link", url }).catch(fail), fail, done({ text, button }) {
    const l = mirror.blocks.find((x) => x.id === b.id);
    if (!l) return;
    const was = l.text ?? "";
    if (text !== was) mirror.v.send({ do: "set_text", block: l.id, text }, was);
    mirror.v.send({ do: "set_prop", block: l.id, key: "button", value: button });
    Object.assign(l, { type: "button", text, button, spans: undefined });
    if (!onScreen(mirror)) return;
    mirror.v.ed.redraw(mirror, null, 0);
    mirror.v.ed.body.querySelector(`[data-id="${CSS.escape(l.id)}"] .press button`)?.focus();
  } });
}
// a press: its lines right under it, the cursor in the first
async function press(b, mirror) {
  const { adds } = await import("../../shared/editor/adds.js"), lines_ = adds(b.button ?? "");
  if (!lines_.length) { setButton(b, mirror); return; }
  await linesUnder(b, lines_, mirror, 0);
}
// lines under one of the page, or in its place when it is empty
async function linesUnder(b, all, mirror, at = -1, own = false) {
  await flush();
  const put = (what) => ask({ do: "put_template", page: mirror.id, after: b.id, ...what });
  // (copied in another section, only the words come along)
  const r = await (own ? put({ kept: true }).catch(() => put({ lines: all })) : put({ lines: all }));
  await takeIn();
  if (onScreen(mirror)) mirror.v.ed.focusAt(r.made.at(at), "end");
}

// ---- people (people.js) ----

const who = writers((a) => ask(a));
const people = crowd((id) => invoke("org", { action: { do: "read", id } }));
// the organisations and families the person is in
const spacesOf = () => spaceList().map((s) => s.id).filter(Boolean);

// ---- drawing ----

const SHUT = "pages-shut";
// the toggles shut on this device
const shut = new Set((() => { try { return JSON.parse(localStorage.getItem(SHUT)) ?? []; } catch { return []; } })());

// Its text is the one the page has, so that every position counts the same; what
// is seen is what the page it leads to is called now (editor.css, .plink)
function linkEl(sp, words, v) {
  const now = `${sp.icon ? `${sp.icon} ` : ""}${(sp.gone ? sp.text : sp.title) || "Untitled"}`;
  const a = el("a", { className: `plink${sp.gone ? " gone" : ""}`, contentEditable: "false", role: "link", dataset: { now }, ariaLabel: now,
    title: sp.gone ? "This page is deleted" : sp.line ? "To one line of this page" : "", onclick: (e) => {
      if (sp.gone) return;
      if (sp.line && sp.page === v.mirror.id) { showLine(v.ed.body, sp.line, v.mirror); return; }
      stepInto(sp.page, v.mirror.id, e.currentTarget.closest("[data-id]")?.dataset.id, false, sp.line);
    } }, el("span", {}, words));
  // (nothing may stand in it but its text: the picture is behind it)
  if (sp.own && !sp.gone) pictureOf(ask, sp.own).then((src) => {
    a.dataset.now = sp.title || "Untitled";
    a.style.backgroundImage = `url(${src})`;
    a.classList.add("signed");
  }, () => { /* the icon is seen */ });
  return a;
}
function used(v) {
  recent = [v, ...recent.filter((x) => x !== v)];
  ask({ do: "prefs", icon: v }).catch(() => { /* only the order of the picker */ });
}

// a picture's width, side and words (stand.js)
function standPicture(row, b, mirror) {
  const keep = (to, edge = 0) => {
    const l = mirror.blocks.find((x) => x.id === b.id);
    if (!l) return;
    for (const [key, value] of Object.entries(to)) { mirror.v.send({ do: "set_prop", block: l.id, key, value }); if (value === null) delete l[key]; else l[key] = value; }
    if (!onScreen(mirror)) return;
    mirror.v.ed.redraw(mirror, null, 0);
    // (the keys go on at the edge they were on)
    if (edge) mirror.v.ed.body.querySelector(`[data-id="${CSS.escape(l.id)}"] .pedge.${edge < 0 ? "left" : "right"}`)?.focus();
  };
  const words = async () => {
    const under = el("c-field", { label: "Caption", value: b.caption ?? "", maxlength: 1000 }), alt = el("c-field", { label: "Description, read out to who does not see it", value: b.alt ?? "", maxlength: 1000 });
    // (what was written is kept as it closes, by whatever closes it)
    const p = await atLine(b, mirror, "Caption", el("form", { className: "pbuttonform", onsubmit: (e) => { e.preventDefault(); p.close(); } }, under, alt, el("div", { className: "go" }, el("c-button", { label: "Save", type: "submit" }))), { keep: true, onclose: () => {
      const to = Object.fromEntries([["caption", under.value.trim() || null], ["alt", alt.value.trim() || null]].filter(([k, v]) => v !== (b[k] ?? null)));
      if (Object.keys(to).length) keep(to);
    } });
  };
  return stand(row, b, { el, icon, menu: openMenu, keep, ask: () => words().catch(fail) });
}

// a file, a photo, a page or a table that stands in this one
function rowEl(b, mirror, index) {
  if (b.type === "photo") {
    // the picture is made once the photos' address is known (a page's code never assigns `.src`)
    const holder = el("span", { className: "pphotoslot" });
    const src = async () => { if (isOwn(b.name)) return pictureOf(ask, b.name); await photosReady(); return screenUrl(b.photo); };
    if (b.photo) src().then((src) => { holder.replaceChildren(el("img", { className: "pphoto", alt: b.alt ?? "", decoding: "async", loading: "lazy", src })); })
      .catch(() => { holder.replaceChildren(el("span", { className: "empty", text: "This photo is not available" })); });
    const row = el("div", { className: `blk photocard${b.photo ? " seen" : ""}`, dataset: { id: b.id } },
      b.photo ? holder : el("span", { className: "empty", text: "No photo chosen" }),
      el("button", { type: "button", className: "plain-btn fsave", onclick: () => pickPhoto(b, mirror) }, b.photo ? "Change" : "Choose photo"),
      el("button", { type: "button", className: "dbx", ariaLabel: "Remove", onclick: () => mirror.v.ed.takeOut(b, mirror) }, icon("x", 12)));
    return b.photo ? standPicture(row, b, mirror) : row;
  }
  if (b.type === "synced") return syncs.row(b, mirror);
  if (b.type === "file" && isOwn(b.name)) { const row = mirror.v.own.card(b, mirror); return row.classList.contains("pic") ? standPicture(row, b, mirror) : row; }
  if (b.type === "file") {
    return el("div", { className: "blk filecard", dataset: { id: b.id } },
      el("button", { type: "button", className: "fcard", disabled: !b.name, onclick: () => go("file", { name: b.name, namespace: b.namespace ?? null }) },
        icon("file", 18), el("span", { className: "fname", text: b.name ? b.name.slice(b.name.lastIndexOf("/") + 1) : "No file chosen", title: b.name ?? "" })),
      el("button", { type: "button", className: "plain-btn", onclick: () => pickFile(b, mirror) }, b.name ? "Change" : "Choose file"),
      el("button", { type: "button", className: "dbx", ariaLabel: "Remove", onclick: () => mirror.v.ed.takeOut(b, mirror) }, icon("x", 12)));
  }
  if (b.type === "button" || b.type === "preview") {
    const beside = (e) => {
      const to = e.target.closest(".press, .pwcard") && { ArrowUp: -1, ArrowDown: 1 }[e.key];
      if (!to) return;
      e.preventDefault();
      const next = mirror.blocks[mirror.v.ed.near(mirror, index, to)];
      if (next) mirror.v.ed.focusAt(next.id, to < 0 ? "end" : 0);
    };
    if (b.type === "preview") return previewCard(b, mirror, beside);
    return el("div", { className: "blk pbutton", dataset: { id: b.id }, onkeydown: beside },
      el("c-button", { className: "press", label: b.text || "Untitled", variant: "secondary", size: "tiny", onclick: () => press(b, mirror).catch(fail) }),
      el("c-iconbutton", { icon: "pen", size: "small", label: "Change the button", onclick: () => setButton(b, mirror) }),
      el("c-iconbutton", { className: "dbx", icon: "x", size: "small", label: "Remove", onclick: () => mirror.v.ed.takeOut(b, mirror) }));
  }
  if ((b.type === "page" && b.inline) || (b.type === "shown" && tree.some((n) => n.id === b.page))) return insetEl(b, mirror);
  if (b.type === "shown") return el("div", { className: "blk pline", dataset: { id: b.id } }, el("span", { className: "empty", text: "This table is in Deleted" }), el("c-iconbutton", { className: "dbx", size: "small", icon: "x", label: "Remove", onclick: () => mirror.v.ed.takeOut(b, mirror) }));
  if (b.type === "page") {
    return el("div", { className: "blk pline", dataset: { id: b.id } },
      el("button", { type: "button", className: "pinside", onclick: () => stepInto(b.page, mirror.id, b.id), onkeydown: (e) => { // the whole line opens it
        const to = { ArrowUp: -1, ArrowDown: 1 }[e.key];
        if (to) { e.preventDefault(); const next = mirror.blocks[mirror.v.ed.near(mirror, index, to)]; if (next) mirror.v.ed.focusAt(next.id, to < 0 ? "end" : 0); }
        // a key held down from the line below stops here
        if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); if (!e.repeat) removeLine(b, mirror); }
      } }, pageIcon(b, 18), el("span", { text: b.title || "Untitled" })),
      b.kind === "database" ? el("c-iconbutton", { icon: "down", size: "small", label: "Show the table here", onclick: () => setInline(b, mirror, true) }) : null,
      el("c-iconbutton", { className: "dbx", size: "small", icon: "x", label: `Delete ${b.title || "Untitled"}`, onclick: () => removeLine(b, mirror) }));
  }
  return null;
}

// lines that stand in several places (synced.js)
const syncs = synced({
  sendOf, hostOf: (v) => hostOf(v, true), toast, fail, menu: (...a) => openMenu(...a),
  titleOf: (page) => tree.find((n) => n.id === page)?.title || "Untitled",
  open: (page) => go("pages", { page }),
  add: (v) => { parts = [...parts.filter((x) => x.title.isConnected), v]; },
  // the page's lines as the window has them, or read; what was typed here goes first
  first: async (page) => {
    await flush();
    let data = null;
    await new Promise((done, no) => { reads.next(async () => {
      const on = sheets().find((v) => !v.part && v.mirror.id === page)?.mirror;
      data = on ? { title: on.title, blocks: on.blocks, drawn: on.drawn } : await ask({ do: "read", page, window: true, part: true, on: mirrors.get(page)?.drawn, keep: [...edits.pages(), ...sheets().map((v) => v.mirror.id), page] });
      if (!on) mirrors.set(page, { id: page, part: true, drawn: data.drawn, blocks: data.blocks });
    }).then(done, no); }).catch(() => { data = null; });
    return data;
  },
  unsync: async (page, block) => {
    try {
      step.cut();
      await flush();
      await ask({ do: "unsync", page, block });
      for (const v of sheets()) for (const [k, x] of v.insets) if (x.part) v.insets.delete(k);
      await takeIn();
    } catch (e) { fail(e); }
  },
});

// what Pages gives the editor (shared/editor): the lines of its own, and where things go
const hostOf = (v, aside) => ({
  label: "Page", columns: true, synced: !v.part, does: true, languages: true, path: (mirror) => pathOf(mirror.id, true), leaves: aside, send: v.send, shaped: (edit, to) => shaped(v, edit, to), cut: step.cut, fail, used, shut, row: rowEl, link: (sp, words) => linkEl(sp, words, v), later: takeLater,
  open: (url) => ask({ do: "open_link", url }).catch(fail),
  shortcuts: () => shortcuts,
  recent: () => recent,
  // the commands of "/", the one used last first: this device's own, only their names
  used: usedLast,
  uses(label) { try { localStorage.setItem(USED, JSON.stringify([label, ...usedLast().filter((l) => l !== label)].slice(0, 8))); } catch { /* not kept */ } },
  // (a line made in this window has its lasting name at the next read)
  folded(now) {
    const kept = [...now].filter((id) => !id.startsWith("new-")).slice(-500);
    try { localStorage.setItem(SHUT, JSON.stringify(kept)); } catch { /* this run only */ }
  },
  pick(k, b, mirror) {
    if (k.type === "page" || k.type === "database") { pageInside(b, mirror, k.type, k.form); return true; }
    if (k.type === "synced") { syncs.start(b, mirror); return true; }
    if (k.type === "button") { v.ed.sendText(b, ""); v.ed.redraw(mirror, b.id, 0); setButton(b, mirror); return true; }
    if (k.type !== "attach") return false;
    v.ed.sendText(b, "");
    v.ed.redraw(mirror, b.id, 0);
    v.own.add(mirror, b, { do: "file_add", only: k.only });
    return true;
  },
  picked(k, b, mirror) { if (k.type === "file") pickFile(b, mirror); else if (k.type === "photo") pickPhoto(b, mirror); },
  drop(b, mirror) {
    v.insets.delete(b.id);
    if (b.type !== "page") return false;
    v.insets.delete(b.page);
    removeLine(b, mirror);
    return true;
  },
  drawn: () => { v.marked?.(); v.own.drawn(); },
  // "@" or "[[" and a page's name
  offers(text, at, of) {
    const q = asked(text, at);
    if (!q) { v.asks = null; return q; }
    // (a command asked for one of the two: only those)
    if (of) v.asks = { of, from: q.from };
    const only = v.asks?.from === q.from ? v.asks.of : null;
    const sign = text.slice(q.from, q.from + 1), who = sign === "@" && only !== "pages" ? people.now() : [];
    // (the menu again once they are read)
    if (!who && spacesOf().length) people.load(spacesOf()).then((l) => { if (l.length) v.ed.ask(); });
    const them = named(who ?? [], q.query, only === "people" ? 50 : 5).map((p, i) => ({ person: p.key, group: i ? null : "People", icon: "person", label: `@${p.name}`, hint: p.me ? "You" : "", from: q.from, to: at }));
    const days = sign === "@" && !only ? daysFor(q.query).map((d, i) => ({ group: i ? null : "Dates", icon: "clock", hosts: true, day: d.value, label: d.label, hint: d.hint, from: q.from, to: at })) : [];
    const words = q.query.trim();
    const make = only !== "people" && words && !days.length ? [{ group: "New", icon: "plus", hosts: true, make: words, label: `New page "${words}"`, hint: "inside this one", from: q.from, to: at }] : [];
    const hits = only === "people" ? them : [...days, ...them, ...pagesFor(tree, q.query).map((n, i) => ({ group: i || !them.length ? null : "Pages", link: n.id, label: `${signOf.word(n)}${n.title || "Untitled"}`, mark: n.own && (() => signOf.image(n)), hint: "", from: q.from, to: at }))];
    // (nothing is called so: the words may go on, and a command stand in them)
    if (hits.length || sign === "[") hits.push(...make);
    return hits.length ? { query: q.query, hits } : null;
  },
  choose: (k, b, mirror) => { v.asks = null; if (k.make) { madePage(k, b, mirror).catch(fail); return; } if (k.day !== undefined) { dayPut(k, b, v); return; } return k.person ? v.ed.putLink(b, k.from, k.to, k.label, k.person, "mention") : linkTo(b, mirror, k.link, k.from, k.to); },
  async useOwn(id, mirror) {
    // this page has it already
    const has = lines(mirror.blocks).flatMap((x) => x.spans ?? []).find((r) => r.emoji?.endsWith(`/${id}.png`) && /^:[^:\s]+:/.test(r.text));
    return has ? { name: has.text.split(":")[1], file: has.emoji } : ask({ do: "emoji_use", page: mirror.id, id });
  },
  picture: (file) => pictureOf(ask, file),
  become: becomeDatabase,
  // a picture on the whole window; Space, Esc or a press puts it away
  look(b, row) {
    const src = row?.querySelector(".fshow img, .pphoto")?.src;
    if (!src) return false;
    const back = document.activeElement, d = el("dialog", { className: "plook", ariaLabel: b.alt || b.name || "Picture", onclick: () => d.close(), onclose: () => { d.remove(); back?.focus(); },
      onkeydown: (e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); d.close(); } } }, el("img", { src, alt: b.alt ?? "" }));
    document.body.append(d);
    d.showModal();
    return true;
  },
  count: (text) => countSaid(counted(text)),
  // lines dropped on a page's line go into that page
  takes: (on, list) => on.type === "page" && !on.inline && tree.find((n) => n.id === on.page)?.kind !== "database" && !list.includes(on),
  into: (list, on, mirror) => linesTo(mirror, list.flatMap((b) => mirror.v.ed.whole(b, mirror)), on.page).catch(fail),
  named: (q) => pagesFor(tree, q, 6).map((n) => ({ id: n.id, title: n.title || "Untitled", mark: () => pageIcon(n) })),
  linked: (on, page, mirror) => linkTo(on.b, mirror, page, on.start, on.end),
  previews: (b) => !CARDS.includes(b.type) && linkIn(b),
  acts: {
    // (a page beside a table is commented on once it is open as a page)
    ...(aside ? {} : { comment: (b, _, at) => commentsPanel(b.text?.trim() || b.type !== "text" ? b.id : null, at).catch(fail) }),
    moveout: moveOut,
    topage: toPage,
    synced: (b, mirror) => syncs.around(b, mirror),
    // "@" as if typed, and only people behind it
    // (the spaces may be read only after the page)
    get person() { return spacesOf().length ? (b) => { v.asks = { of: "people", from: v.ed.putHere(b, "@") }; v.ed.ask(); } : undefined; },
    template: (b, mirror) => template(b, mirror).catch(fail),
    preview: (b, mirror) => askPreview(b, mirror).catch(fail),
    webpicture: (b, mirror) => askWebPicture(b, mirror).catch(fail),
    live: (b, mirror) => askLive(b, mirror).catch(fail),
    show: (b, mirror) => showTable(b, mirror).catch(fail),
    history: () => historyBar(v.mirror.id),
    export: () => exportPopup(v.mirror.id),
    address: () => copyAddress(v.mirror.id),
    lineaddress: (b, mirror) => (b.type === "page" ? copyAddress(b.page) : flush().then(() => ask({ do: "line_name", page: mirror.id, block: b.id })).then((r) => copyAddress(mirror.id, r.line)).catch(fail)),
  },
  // a page's link, or files
  pasted(e, into, at, mirror) {
    if (addressAlone(e, into, at, mirror)) return true;
    const to = pageIn(e.clipboardData?.getData("text/plain") ?? "");
    if (to && into && into.type !== "code" && tree.some((n) => n.id === to)) { linkTo(into, mirror, to, at.start, at.end, lineIn(e.clipboardData.getData("text/plain"))); return true; }
    if (syncs.paste(e.clipboardData?.getData("text/plain") ?? "", into, mirror)) return true;
    const given = [...(e.clipboardData?.files ?? [])];
    if (!given.length || e.clipboardData.getData("text/plain")) return false;
    v.own.paste(mirror, mirror.blocks.find((b) => b.id === e.target.closest?.("[data-id]")?.dataset.id), given);
    return true;
  },
  lines: (b, all, mirror, own) => { if (own || all.length) linesUnder(b, all, mirror, -1, own).catch(fail); },
  above: () => v.title.focus(),
  // (a field in a table that stands here)
  keep() {
    const part = v.part ? null : inPart(), at = part?.ed.cursor();
    if (at) return { get isConnected() { return part.title.isConnected; }, focus: () => part.ed.focusAt(at.block, at) };
    const field = document.activeElement?.closest(".pinset") ? document.activeElement : null;
    if (field) saveCell();
    return field;
  },
});

// a table that is somewhere else already, shown in this page too: its rows are the same
async function showTable(b, mirror) {
  const { picker: list } = await import("../../kit/picker.js"), row = mirror.v.ed.body.querySelector(`[data-id="${CSS.escape(b.id)}"]`);
  list(row, { label: "Show an existing table", items: tree.filter((n) => n.kind === "database").map((n) => ({ value: n.id, label: n.title || "Untitled", icon: "all" })), none: "There is no table yet", onpick: async (db) => {
    const own = b.type === "text" && !b.text?.trim(), block = own ? b.id : `new-${crypto.randomUUID()}`, column = mirror.v.ed.columnOf(b, mirror), all = [];
    const add = (id, after) => {
      all.push({ do: "add_block", after, new: id, type: "text" });
      if (b.depth) all.push({ do: "set_prop", block: id, key: "depth", value: b.depth });
      if (column) all.push({ do: "set_prop", block: id, key: "column", value: column });
    };
    if (!own) add(block, b.id);
    all.push({ do: "link", block, start: 0, end: 0, page: db }, { do: "set_prop", block, key: "shown", value: lookedAt(db) ?? "" });
    // a line to go on at
    if (mirror.blocks.at(-1).id === b.id) add(`new-${crypto.randomUUID()}`, block);
    await mirror.v.own.keep(mirror, all);
    await takeIn();
    // the whole of it in sight, once its rows are there
    const had = [...mirror.v.insets.values()].findLast((x) => x.db === db);
    await had?.ready;
    if (had?.row.isConnected) had.row.scrollIntoView({ block: "nearest" });
  } });
}

// a page, read for drawing: `copy` says that it is the window's own, as its edits wait
async function readWhole(page, still) {
  let data, made, copy;
  do {
    if (!still()) return null;
    made = edits.made();
    copy = edits.waits(page) && !mirrors.get(page)?.part && mirrors.get(page);
    data = copy || await readPage(page, mirrors.get(page)?.drawn);
  } while (edits.made() !== made); // something was still sent meanwhile: read with it
  return still() ? { data, copy } : null;
}
// (`aside`: beside the page looked at)
function pageView(page, data, aside = false) {
  const mirror = { id: page, title: data.title ?? "", icon: data.icon, own: data.own, look: data.look, drawn: data.drawn, blocks: data.blocks.map((b) => ({ ...b })) };
  const others = sheets().map((v) => v.mirror.id);
  for (const id of mirrors.keys()) if (!edits.waits(id) && !others.includes(id)) mirrors.delete(id);
  mirrors.set(page, mirror);
  const send = sendOf(page), v = { mirror, send, insets: new Map(), own: ownOf(page) };
  mirror.v = v;
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title",
    dataset: { placeholder: "Untitled" }, textContent: mirror.title,
    oninput: () => { const was = mirror.title; mirror.title = plain(title); send({ do: "set_title", page, title: mirror.title }, was);
      const n = tree.find((x) => x.id === page); if (n) { n.title = mirror.title; if (page === shown) sideName(mirror.title); }
      if (v.of) { clearTimeout(v.t); v.t = setTimeout(() => flush().then(() => drawTables(v.of)), 400); } },
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); body.querySelector(".txt")?.focus(); } } });
  const field = iconPicker(page, data, send);
  Object.assign(v, { title, icon: field });
  const ed = v.ed = editor(hostOf(v, aside)), { body } = ed;
  ed.redraw(mirror);
  v.own.look(page, body);
  if (aside) beside = v; else { view = v; talked(v); }
  const from = el("div", { className: "pfrom" });
  linkedFrom(page, from);
  const fields = data.row ? rowFields(data.row) : data.form ? rowFields({ db: data.form.db, form: page }) : null;
  v.fields = fields;
  const node = tree.find((n) => n.id === page), start = data.form || node?.row ? null : startBox({ mirror, tree, sign: (n) => signOf.word(n), use: (form) => startWith(page, form) });
  // (gone with the first word, or the first line that is more than one)
  if (start) { const look = new MutationObserver(() => { if (!blank(mirror, tree)) { start.remove(); look.disconnect(); } }); look.observe(ed.holder, { childList: true, characterData: true, subtree: true }); }
  v.top = topOn(page, data, { field, v, aside });
  return v.top.dress(el("article", { className: "pbody" }, field, title, ...(data.form ? [formNote(data.form.db)] : []), ...(node?.template ? [templateNote(() => madeOf(page))] : []), ...(fields ? [fields.box] : []), ed.holder, ...(start ? [start] : []), ed.tail, from));
}

const topped = async (page, body) => { const b = await body; return [tops.get(page).cover, b]; };

// what `open` says, for every drawing: the spaces it names
function hear(o) {
  // a shared space shows only its own pages; the person's own are not in it
  tree = currentSpace()?.id ? o.tree.filter((n) => n.section === currentSpace().id) : o.tree;
  problems = o.problems ?? [];
  deleted = o.deleted ?? {};
  stars = o.stars ?? [];
  document.querySelector(".pages-screen .pstar")?.say();
  if (o.said) fail(o.said);
  held = o.behind ?? null;
  drawHeld();
  shortcuts = o.prefs?.shortcuts !== false;
  recent = o.prefs?.icons ?? [];
  // a family's or organisation's pages are among its files: every space the person has those in
  const named = spaceList().filter((s) => s.id && s.sections.includes("files")).map((s) => ({ id: s.id, title: s.title }));
  return [...named, ...(o.spaces ?? []).filter((s) => !named.some((x) => x.id === s.id))];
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
  settings: "pagesSettings",
  frame: "app",
  service: "Pages",
  placeholder: "Search pages",
  // on a phone the list and a page are a screen each: the page when one is asked for
  sub: deeper,
  render(p) {
    // from now on: what comes in while this one is read must not bring back the one before
    drawn = p;
    inPage = deeper(p) || !narrow.matches;
    const wrap = el("div", { className: `pages-screen editor${inPage ? " open" : ""}${moving.wide() ? " wide" : ""}` }, el("nav", { className: "side pages-side" }),
      el("div", { className: "pcol" }, heldLine(), el("c-iconbutton", { className: "pside-open", icon: "menu", size: "small", label: "Show the list of pages (Ctrl+\\)", onclick: () => moving.side(false) }), el("div", { className: "pmain" }, el("div", { className: "empty", text: "Loading…" }))));
    wrap.firstChild.after(sideEdge(wrap));
    view = beside = redrawTable = null; parts = [];
    composing = late = false;
    // the browser's own undo, from its menu: it knows nothing of what came in or was drawn since
    wrap.addEventListener("beforeinput", (e) => {
      if (!/^history(Undo|Redo)$/.test(e.inputType) || !onPage(e.target)) return;
      e.preventDefault();
      turnBack(e.inputType === "historyUndo" ? "undo" : "redo");
    });
    // the empty space under a page, all of it: a line to write on
    wrap.addEventListener("click", (e) => {
      const v = e.target.closest(".pbeside") ? beside : view, end = v?.ed.tail.getBoundingClientRect();
      if (end?.height && e.clientY > end.bottom && e.target.matches(".pcol, .pmain, .pbody, .pbeside") && getSelection().isCollapsed) v.ed.atEnd();
    });
    // a right click on a page in the list
    wrap.addEventListener("contextmenu", (e) => {
      const row = e.target.closest(".pages-side .leaf");
      if (!row) return;
      e.preventDefault();
      moving.menuFor(row.dataset.path, e.button === 2 ? { at: { x: e.clientX, y: e.clientY } } : {});
    });
    // drawn beside the lines: those it goes over are chosen
    wrap.addEventListener("pointerdown", (e) => {
      if (e.target.matches(".pcol, .pmain, .pbody, .pbeside, .plines, .tail")) (e.target.closest(".pbeside") ? beside : view)?.ed.sweep(e);
    });
    wrap.addEventListener("compositionstart", () => { composing = true; });
    // its last input event comes with it: after that
    wrap.addEventListener("compositionend", () => setTimeout(() => {
      composing = false;
      if (late) takeIn();
    }));
    asOpen().then(async (o) => {
      // the person is on another page by now
      if (!wrap.isConnected) return;
      const inSpace = Boolean(currentSpace()?.id);
      const spaces = hear(o);
      if (lost) { lost = false; fail("The last words you typed may not have been saved before Commonty locked. Look at the page you were on."); }
      if (p.query) {
        putList(wrap, sidebar(null, spaces));
        const { searched } = await import("./searched.js");
        if (wrap.isConnected) await searched(wrap.querySelector(".pmain"), p.query, { ask, open: (page) => go("pages", { page }), only: inSpace ? currentSpace().id : null });
        return;
      }
      const page = (inSpace ? tree.find((n) => n.id === p.page)?.id ?? null : p.page) ?? (inSpace ? null : o.last) ?? tree.find((n) => !n.parent)?.id ?? null;
      for (let n = tree.find((x) => x.id === page); n?.parent; n = tree.find((x) => x.id === n.parent)) if (tree.find((x) => x.id === n.parent)?.kind !== "database") open.add(n.parent); // (a row does not stand in the list)
      putList(wrap, sidebar(page, spaces));
      const main = wrap.querySelector(".pmain");
      if (!page) {
        wrap.classList.add("none");
        main.replaceChildren(inSpace
          ? el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: `No pages in ${currentSpace().title} yet` }),
            el("c-button", { label: "New page", onclick: () => newPage(null, currentSpace().id) }))
          : held ? el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: "Your pages are still to be read from your boxes" }))
          : el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: "No pages yet" }),
            el("c-button", { label: "New page", onclick: () => newPage(null, "private") }),
            el("button", { type: "button", className: "plain-btn", onclick: (e) => importMenu(PRIVATE_SECTION, e.currentTarget) }, icon("upload", 14), "Import")));
        return;
      }
      shown = page;
      drawHeld();
      seen.add(page);
      const only = tree.find((n) => n.id === page)?.reads;
      if (only && tree.find((n) => n.id === page).kind === "database") {
        main.replaceChildren(...[menuOf(page, spaces), pathOf(page), ...(await topped(page, readEl(page)))].filter(Boolean));
        return;
      }
      if (tree.find((n) => n.id === page)?.kind === "database") {
        main.replaceChildren(...[menuOf(page, spaces), pathOf(page), ...(await topped(page, databaseView(page, wrap, p.month)))].filter(Boolean));
        const from = el("div", { className: "pfrom" });
        main.querySelector(".pbody").append(from);
        linkedFrom(page, from);
        if (p.focus) main.querySelector(".ptitle")?.focus();
        if (p.row) openRow(page, { id: p.row, cells: {} });
        return;
      }
      await reads.next(async () => {
        const got = await readWhole(page, () => wrap.isConnected);
        if (!got) return;
        const { data, copy } = got;
        const whole = pageView(page, data), fixed = only || data.look?.lock, body = fixed ? await readEl(page, data) : whole;
        main.replaceChildren(...[menuOf(page, spaces), pathOf(page),
          outline(fixed ? { mirror: { blocks: data.blocks }, ed: { body, rowOf: (id) => body.querySelector(`[data-id="${CSS.escape(id)}"]`), focusAt() {} } } : view), tops.get(page).cover, body].filter(Boolean));
        if (p.line) showLine(body, p.line, fixed ? null : view.mirror);
        if (fixed) return;
        // from a notification: the thread it is about
        if (p.comment) { const v = view; talks().then((c) => c.panel(v, null, p.comment)).catch(fail); }
        if (data.more) takeLater();
        // the window's own copy, as its edits wait: read once they are taken
        if (copy) takeLater();
        if (p.focus) main.querySelector(".ptitle").focus();
        if (p.at) { view.ed.focusAt(p.at.block, 0); if (p.at.top !== undefined) document.getElementById("view").scrollTop = p.at.top; }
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
    for (const v of [view, beside]) { v?.ed.closeMenu(); v?.ed.shutBar(); }
    saveCell();
    // Pages left, the way back in it ends: opened again, Back leads to the
    // list, not to a page of last time
    queueMicrotask(() => { if (here() !== "pages") came.length = 0; });
    // on another screen too the person hears that something is not saved yet
    flush().then(() => { if (holds() && here() !== "pages") fail("Pages: something you typed is not saved yet, and is gone if you lock or close the app. Open Pages to see why."); });
  },
  // another device's changes came in: the list, and the open page in its place
  async changed(services) {
    if (!services.includes("pages")) return;
    const wrap = document.querySelector(".pages-screen");
    const o = await asOpen().catch(() => null);
    if (!o || !wrap?.isConnected) return;
    const spaces = hear(o);
    const on = view?.title.isConnected ? view.mirror.id : redrawTable ? shown : null;
    if (on && tree.some((n) => n.id === on)) {
      putList(wrap, sidebar(on, spaces));
      redrawTable?.();
      if (beside && !tree.some((n) => n.id === beside.mirror.id)) shutBeside(false);
      takeIn();
      for (const v of sheets()) { for (const x of v.insets.values()) x.draw(); v.fields?.draw(); }
    } else if (!on || !edits.waits(on)) go("pages", on ? {} : { ...drawn, focus: false });
  },
  // the header's search: the pages that hold the words
  onSearch(text) { go("pages", { query: text }); },
};

export const screens = { pages };
