// OpenDocument spreadsheets: each cell as its program last showed it, in the
// words the file has for it.
"use strict";

import { Bad, Budget } from "./bytes.js";
import { general } from "./format.js";
import { DAMAGED, address, skipped, words } from "./office.js";
import { Styles, readable, unpacked } from "./odf.js";
import { EMPTY, Grid, MOST_CELLS, MOST_COLUMNS, MOST_ROWS, NUMBER, OWN, YES } from "./sheet.js";
import { Tags } from "./xml.js";

const MOST_SHEETS = 2000;
const NAMES = ["table", "table-column", "table-row", "table-cell", "covered-table-cell", "p", "s", "tab", "line-break", "a", "annotation", "frame", "image", "object", "shapes", "conditional-format", "custom-shape", "line", "rect", "ellipse", "note", "tracked-changes"];
const KIND = { float: NUMBER, percentage: NUMBER, currency: NUMBER, date: NUMBER, time: NUMBER, boolean: YES };
const times = (t, key, most) => Math.max(1, Math.min(most, Math.floor(t.num(key)) || 1));

// The words of the cell whose tag comes next from `at` on
function said(t, at) {
  t.at = at;
  t.next();
  const type = t.text("value-type"), value = t.num("value"), other = t.text("date-value") ?? t.text("time-value") ?? t.text("string-value") ?? t.text("boolean-value");
  let out = "", lines = 0;
  if (!t.empty) {
    for (let deep = 1; deep > 0 && t.next() && out.length < 40_000;) {
      const { name, close, empty } = t;
      if (name === "table-cell" || name === "covered-table-cell") { if (close) deep--; continue; }
      if (!close && !empty && (name === "annotation" || name === "frame" || name === "table")) { skipped(t); if (lines) out += words(t); continue; }
      if (name === "p" && !close) { if (lines++) out += "\n"; if (empty) continue; }
      else if (name === "p") continue;
      if (!close && name === "s") out += " ".repeat(times(t, "c", 1000)); else if (!close && name === "tab") out += "\t"; else if (!close && name === "line-break") out += "\n";
      if (lines) out += words(t);
    }
  }
  if (lines) return { text: out };
  return type && Number.isFinite(value) ? { text: general(value) } : { text: other ?? "" };
}

async function sheet(book, { at, name }) {
  const { b, styles, looks, places, views, budget } = book, t = new Tags(b, NAMES), left = new Set(), reads = new Tags(b, NAMES);
  const look = (n) => {
    const key = n ?? "";
    if (places.has(key)) return places.get(key);
    const { colour, bold, italic, under, struck, size, ground, across, down, wrap, ...o } = styles.of("table-cell", key), l = {};
    Object.assign(l, colour && colour !== "#000000" && { colour }, bold && { bold }, italic && { italic }, under && { under }, struck && { struck }, size && Math.abs(size - 11) > 0.2 && { size: Math.min(100, size) }, ground && { ground }, across && { across: across === "justify" ? "left" : across }, down && { down }, wrap && { wrap });
    for (const k of ["left", "right", "top", "bottom"]) if (o[`b-${k}`]) l[k] = o[`b-${k}`];
    if (o.left > 0) l.indent = Math.min(30, Math.round(o.left / 9));
    l.seen = Boolean(l.ground || l.left || l.right || l.top || l.bottom);
    places.set(key, looks.push(l) - 1);
    return looks.length - 1;
  };
  const g = new Grid({ budget, wide: 85, high: 17, looks, text: (kind, value) => said(reads, value) });
  t.at = at;
  t.next();
  const defaults = [];
  let r = 0, c = 0, columns = 0, before = 0;
  for (;;) {
    before = t.at;
    if (!t.next()) throw new Bad(DAMAGED);
    if (t.close) { if (t.name === "table") break; continue; }
    if (t.name === "table") { left.add("tables in cells"); skipped(t); } else if (t.name === "table-column") {
      const n = times(t, "number-columns-repeated", MOST_COLUMNS), gone = /collapse|filter/.test(t.text("visibility") ?? ""), wide = styles.of("table-column", t.text("style-name")).wide, own = t.text("default-cell-style-name");
      if (g.widths.length < MOST_COLUMNS) g.widths.push([columns, columns + n - 1, gone ? 0 : Math.max(0, Math.round(wide ?? g.wide))]);
      if (own && defaults.length < MOST_COLUMNS) defaults.push([columns, columns + n - 1, own]);
      columns += n;
    } else if (t.name === "table-row") {
      const n = times(t, "number-rows-repeated", MOST_ROWS), gone = /collapse|filter/.test(t.text("visibility") ?? ""), high = styles.of("table-row", t.text("style-name")).high, whole = t.text("default-cell-style-name");
      if (r >= MOST_ROWS) break;
      g.heights.push([r, r + n - 1, gone ? 0 : Math.max(0, Math.round(high ?? g.high))]);
      if (g.heights.length > MOST_ROWS) throw new Bad(DAMAGED);
      const cells = [];
      c = 0;
      if (!t.empty) {
        for (;;) {
          before = t.at;
          if (!t.next()) throw new Bad(DAMAGED);
          if (t.close) { if (t.name === "table-row") break; continue; }
          if (t.name !== "table-cell" && t.name !== "covered-table-cell") continue;
          const covered = t.name === "covered-table-cell", k = times(t, "number-columns-repeated", MOST_COLUMNS), type = t.text("value-type"), own = t.text("style-name") ?? whole ?? defaults.find(([a, z]) => c >= a && c <= z)?.[2];
          const over = [times(t, "number-rows-spanned", MOST_ROWS), times(t, "number-columns-spanned", MOST_COLUMNS)];
          let holds = Boolean(type);
          if (!covered && (over[0] > 1 || over[1] > 1)) g.merge(r, c, r + over[0] - 1, c + over[1] - 1);
          if (!t.empty) {
            for (;;) {
              if (!t.next()) throw new Bad(DAMAGED);
              if (t.close) { if (t.name === "table-cell" || t.name === "covered-table-cell") break; continue; }
              if (t.name === "table-cell" || t.name === "table-row") throw new Bad(DAMAGED);
              if (t.name === "annotation") { left.add("comments"); skipped(t); }
              else if (t.name === "frame") left.add("pictures and charts"); else if (["custom-shape", "line", "rect", "ellipse"].includes(t.name)) left.add("shapes");
              else if (t.name === "table") { left.add("tables in cells"); skipped(t); }
              else if (t.name === "p" && !t.empty) holds = true;
              else if (t.name === "a" && g.links.size < 100_000) { const to = address(t.text("href")); if (to && !g.links.has(r * MOST_COLUMNS + c)) g.links.set(r * MOST_COLUMNS + c, to); }
            }
          }
          if (c < MOST_COLUMNS && (holds || looks[look(own)].seen)) cells.push([c, Math.min(MOST_COLUMNS, c + k), holds && !covered ? KIND[type] ?? OWN : EMPTY, before, look(own)]);
          c += k;
        }
      }
      // a row like the ones after it: to the end of the sheet, where it says so and is empty
      const same = cells.some((e) => e[2] !== EMPTY) || n < 1000 ? n : cells.length ? 1 : 0;
      for (let i = 0; cells.length && i < same && r + i < MOST_ROWS; i++) {
        g.row(r + i);
        for (const [from, to, kind, value, style] of cells) for (let x = from; x < to && !(kind === EMPTY && to - from > 1000); x++) g.cell(x, kind, value, style);
      }
      r += n;
    } else if (t.name === "frame") left.add("pictures and charts"); else if (["custom-shape", "line", "rect", "ellipse"].includes(t.name)) left.add("shapes");
    else if (t.name === "conditional-format") left.add("colours that depend on values");
  }
  const view = views.get(name);
  if (view) { g.frozen = view.frozen; g.lines = view.lines; }
  return { grid: g, ...g.done(), left: [...left] };
}

// how each sheet was looked at last: what of it stands still
async function viewed(zip) {
  const out = new Map();
  let active = null;
  if (!zip.has("settings.xml")) return { views: out, active };
  const t = new Tags(await zip.read("settings.xml"), ["config-item", "config-item-map-entry", "config-item-map-named"]);
  let inside = false, now = null, grid = true;
  const items = {};
  while (t.next()) {
    if (t.close) {
      if (t.name === "config-item-map-named") inside = false;
      else if (t.name === "config-item-map-entry" && now) { const still = (a) => (items[`${a}SplitMode`] === "2" ? Math.max(0, Math.min(1000, Math.floor(Number(items[`${a}SplitPosition`])) || 0)) : 0); if (out.size < MOST_SHEETS) out.set(now, { frozen: [still("Vertical"), still("Horizontal")], lines: items.ShowGrid !== "false" }); now = null; }
      continue;
    }
    if (t.name === "config-item-map-named") inside = t.text("name") === "Tables";
    else if (t.name === "config-item-map-entry" && inside) { now = t.text("name"); for (const k of Object.keys(items)) delete items[k]; } else if (t.name === "config-item" && !t.empty) {
      const key = t.text("name") ?? "";
      if (now) { if (/^(Horizontal|Vertical)Split(Mode|Position)$|^ShowGrid$/.test(key)) items[key] = words(t).trim(); } else if (key === "ActiveTable") active = words(t); else if (key === "ShowGrid") grid = words(t).trim() !== "false";
    }
  }
  if (!grid) for (const v of out.values()) v.lines = false;
  return { views: out, active };
}

/// The sheets there are, each read when it is first looked at (as xlsx.js)
export async function ods(b_) {
  const zip = unpacked(b_);
  await readable(zip);
  const b = await zip.read("content.xml"), styles = new Styles(), sheets = [], left = [];
  if (zip.has("styles.xml")) styles.read(await zip.read("styles.xml"));
  styles.read(b);
  const t = new Tags(b, ["table", "spreadsheet"]);
  let hidden = 0, inside = false;
  for (;;) {
    const at = t.at;
    if (!t.next()) break;
    if (t.name === "spreadsheet") { inside = !t.close; continue; }
    if (!inside || t.close || t.name !== "table") continue;
    if (sheets.length >= MOST_SHEETS) throw new Bad("This spreadsheet has more sheets than can be shown here.");
    if (styles.of("table", t.text("style-name")).shown === false) hidden++; else if (!t.empty) sheets.push({ at, name: t.text("name") ?? "" });
    // to its end, past tables in it
    for (let deep = t.empty ? 0 : 1; deep > 0;) { if (!t.next()) throw new Bad(DAMAGED); if (t.name === "table") { if (t.close) deep--; else if (!t.empty) deep++; } }
  }
  if (!sheets.length) throw new Bad("This spreadsheet has no sheet that can be shown.");
  if (hidden) left.push(hidden === 1 ? "a hidden sheet" : `${hidden} hidden sheets`);
  if ([...zip.files.keys()].some((n) => n.startsWith("basic/") && !n.endsWith("/"))) left.push("macros");
  const { views, active } = await viewed(zip), looks = [{}];
  const book = { b, styles, looks, places: new Map(), views, budget: new Budget(MOST_CELLS, "This spreadsheet has more cells than can be shown here.") };
  return { names: sheets.map((s) => s.name.slice(0, 100)), first: Math.max(0, sheets.findIndex((s) => s.name === active)), left, looks, sheet: (i) => sheet(book, sheets[i]) };
}
