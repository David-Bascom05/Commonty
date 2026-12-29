// Excel's files (ECMA-376, SpreadsheetML): sheets, their cells as Excel last
// worked them out, and how they look. No formula is worked out, no macro run.
"use strict";

import { Bad, Budget, Grow } from "./bytes.js";
import { floating } from "./chart.js";
import { built, format, general } from "./format.js";
import { DAMAGED, address, hex, named, ofType, on, opened, skipped, theme, tinted, words } from "./office.js";
import { EMPTY, Grid, MOST_CELLS, MOST_COLUMNS, NUMBER, OWN, SAID, STALE, TEXT, WRONG, YES } from "./sheet.js";
import { Tags } from "./xml.js";

const MOST_SHEETS = 2000, MOST_STYLES = 100_000, MOST_NOTES = 10_000, MOST_LETTERS = 4_000_000; // notes of a sheet, and letters in them
const TOO_MANY = "This spreadsheet has more cells than can be shown here.";
const FIRST64 = "000000 ffffff ff0000 00ff00 0000ff ffff00 ff00ff 00ffff".split(" ");
const INDEXED = [...FIRST64, ...FIRST64, ..."800000 008000 000080 808000 800080 008080 c0c0c0 808080 9999ff 993366 ffffcc ccffff 660066 ff8080 0066cc ccccff 000080 ff00ff ffff00 00ffff 800080 800000 008080 0000ff 00ccff ccffff ccffcc ffff99 99ccff ff99cc cc99ff ffcc99 3366ff 33cccc 99cc00 ffcc00 ff9900 ff6600 666699 969696 003366 339966 003300 333300 993300 993366 333399 333333".split(" ")].map((c) => `#${c}`);

// "BC12": its column and row from 0
function place(t) {
  const a = t.attr("r");
  if (a < 0) return null;
  const { b, keys } = t;
  let i = keys[a + 2], c = 0, r = 0;
  for (; i < keys[a + 3] && b[i] >= 65 && b[i] <= 90; i++) c = c * 26 + b[i] - 64;
  for (; i < keys[a + 3] && b[i] >= 48 && b[i] <= 57; i++) r = r * 10 + b[i] - 48;
  if (i !== keys[a + 3] || !c || !r || c > MOST_COLUMNS || r > 1_048_576) throw new Bad(DAMAGED);
  return [r - 1, c - 1];
}
function range(s) {
  const at = (p) => { const m = /^\$?([A-Z]{1,3})\$?(\d{1,7})$/.exec(p ?? ""); return m ? [Number(m[2]) - 1, [...m[1]].reduce((n, l) => n * 26 + l.charCodeAt(0) - 64, 0) - 1] : null; };
  const [a, b] = (s ?? "").split(":"), from = at(a), to = b === undefined ? from : at(b);
  return from && to ? [...from, ...to] : null;
}

// What a cell looks like, by its style's number
async function styles(zip, file, colours, date, from1904) {
  const plain = { format: "General", write: format("General") };
  if (!file || !zip.has(file)) return [plain];
  const t = new Tags(await zip.read(file), ["numFmt", "font", "fonts", "fill", "fills", "border", "borders", "cellXfs", "xf", "alignment", "b", "i", "u", "strike", "color", "sz", "name", "vertAlign", "fgColor", "bgColor", "patternFill", "gradientFill", "stop", "left", "right", "top", "bottom", "indexedColors", "rgbColor", "dxfs"]);
  const codes = new Map(), fonts = [], fills = [], borders = [], out = [], own = [], later = [];
  const colour = () => { const rgb = t.text("rgb"), th = t.num("theme"), n = t.num("indexed"), by = t.num("tint") || 0; return rgb !== null ? hex(rgb) && [hex(rgb), by] : th >= 0 ? [colours[th], by] : n >= 0 ? [n, by] : null; };
  // the palette may come after what uses it
  const known = (c) => { if (!c) return undefined; const at = typeof c[0] === "number" ? own[c[0]] ?? INDEXED[c[0]] : c[0]; return at ? tinted(at, c[1]) : undefined; };
  let inside = "", font = null, fill = null, border = null, side = "", xf = null;
  while (t.next()) {
    if (t.close) { if (["fonts", "fills", "borders", "cellXfs", "dxfs"].includes(t.name)) inside = ""; else if (["left", "right", "top", "bottom"].includes(t.name)) side = ""; continue; }
    if (["fonts", "fills", "borders", "cellXfs", "dxfs"].includes(t.name)) { if (t.name === "dxfs") skipped(t); else inside = t.name; continue; }
    if (fonts.length + fills.length + borders.length + out.length + codes.size > MOST_STYLES) throw new Bad(DAMAGED);
    if (t.name === "numFmt") codes.set(t.num("numFmtId"), t.text("formatCode") ?? "General");
    else if (t.name === "rgbColor") own.push(hex(t.text("rgb")));
    else if (inside === "fonts") {
      if (t.name === "font") fonts.push(font = {});
      else if (!font) continue;
      else if (t.name === "b") font.bold = on(t); else if (t.name === "i") font.italic = on(t); else if (t.name === "strike") font.struck = on(t);
      else if (t.name === "u") font.under = on(t); else if (t.name === "sz") font.size = t.num("val"); else if (t.name === "color") font.colour = colour();
    } else if (inside === "fills") {
      if (t.name === "fill") fills.push(fill = {});
      else if (t.name === "patternFill") fill.how = t.text("patternType"); else if (t.name === "gradientFill") fill.how = "gradient";
      else if (t.name === "fgColor") fill.on = colour(); else if (t.name === "bgColor") fill.under = colour();
      else if (t.name === "stop") fill.stop = true;
      else if (t.name === "color" && fill.stop) fill.on ??= colour();
    } else if (inside === "borders") {
      if (t.name === "border") borders.push(border = {});
      else if (["left", "right", "top", "bottom"].includes(t.name)) { const how = t.text("style"); if (border && how && how !== "none") border[t.name] = [how, null]; side = t.empty ? "" : t.name; }
      else if (t.name === "color" && side && border?.[side]) border[side][1] = colour();
    } else if (inside === "cellXfs") {
      if (t.name === "xf") { out.push(xf = { f: t.num("fontId"), l: t.num("fillId"), e: t.num("borderId"), n: t.num("numFmtId") || 0 }); later.push(xf); }
      else if (t.name === "alignment" && xf) { xf.across = t.text("horizontal"); xf.down = t.text("vertical"); xf.wrap = t.attr("wrapText") >= 0 && on(t, "wrapText"); xf.indent = Math.min(30, t.num("indent") || 0); }
    }
  }
  const ACROSS = { left: "left", right: "right", center: "center", centerContinuous: "over", justify: "left", distributed: "center", fill: "left" }, DOWN = { top: "top", center: "center", justify: "top", distributed: "center" };
  const STROKE = { hair: [1, "dotted"], dotted: [1, "dotted"], dashed: [1, "dashed"], dashDot: [1, "dashed"], dashDotDot: [1, "dashed"], medium: [2, "solid"], mediumDashed: [2, "dashed"], mediumDashDot: [2, "dashed"], mediumDashDotDot: [2, "dashed"], slantDashDot: [2, "dashed"], thick: [3, "solid"], double: [3, "double"] };
  const made = new Map();
  const looks = later.map(({ f, l, e, n, across, down, wrap, indent }) => {
    const font = fonts[f] ?? {}, fill = fills[l] ?? {}, code = codes.get(n) ?? built(n, date), look = {};
    for (const k of ["bold", "italic", "struck", "under"]) if (font[k]) look[k] = true;
    if (font.size > 0 && font.size !== 11) look.size = Math.min(409, font.size);
    const ink = known(font.colour);
    if (ink && ink !== "#000000") look.colour = ink;
    const ground = !fill.how || fill.how === "none" ? undefined : fill.how === "solid" || fill.how === "gradient" ? known(fill.on) ?? (fill.how === "solid" ? "#000000" : undefined) : known(fill.under) ?? "#ffffff";
    if (ground) look.ground = ground;
    if (ACROSS[across]) look.across = ACROSS[across];
    if (DOWN[down]) look.down = DOWN[down];
    if (wrap || across === "justify") look.wrap = true;
    if (indent) look.indent = indent;
    for (const k of ["left", "right", "top", "bottom"]) { const b = borders[e]?.[k]; if (b) look[k] = [...(STROKE[b[0]] ?? [1, "solid"]), known(b[1]) ?? "#000000"]; }
    look.seen = Boolean(look.ground || look.left || look.right || look.top || look.bottom);
    if (!made.has(code)) made.set(code, code === null ? null : format(code, from1904));
    look.write = made.get(code);
    look.code = code;
    return look;
  });
  // the file's own formats, for a style made later
  return Object.assign(looks.length ? looks : [plain], { codes });
}

// Texts used by many cells, each once: kept as the file has them, read when shown
class Texts {
  constructor(b) {
    this.b = b;
    this.at = new Grow(Uint32Array, MOST_CELLS, TOO_MANY);
    if (!b) return;
    const t = (this.t = new Tags(b, ["si", "t", "rPh", "r"]));
    while (t.next()) if (t.name === "si" && !t.close) this.at.push(t.empty ? 0 : t.at);
  }
  get(i) {
    if (!(i >= 0 && i < this.at.n)) return "";
    return this.at.a[i] ? textOf(this.t, this.at.a[i], "si") : "";
  }
}
// all <t> from `at` to the end of the tag `end`, but how it is read aloud
function textOf(t, at, end) {
  t.at = at;
  let out = "";
  while (t.next()) {
    if (t.close) { if (t.name === end) break; continue; }
    if (t.name === "rPh") skipped(t); else if (t.name === "t" && !t.empty) out += words(t);
    if (out.length > 40_000) break;
  }
  return plain(out);
}
// as Excel writes what XML can't hold
function plain(s) { return s.replace(/_x([0-9A-F]{4})_/g, (_, h) => { const c = parseInt(h, 16); return c === 13 ? "" : c < 32 && c !== 9 && c !== 10 ? "" : String.fromCharCode(c); }); }

const PX = (chars) => Math.max(0, Math.min(2000, Math.trunc((256 * chars + Math.trunc(128 / 7)) / 256 * 7)));

async function sheet(book, { file }) {
  const { zip, texts, looks, budget } = book, b = await zip.read(file), names = await named(zip, file), left = new Set();
  const own = new Tags(b, ["is", "t", "rPh", "r"]);
  const said = (kind, value, style) => {
    const look = looks[style] ?? looks[0];
    if (kind === NUMBER) { const s = look.write ? look.write(value) : null; return s ?? { text: general(value), general: true, unknown: true }; }
    if (kind === YES) return { text: value ? "TRUE" : "FALSE" };
    if (kind === STALE) return { text: "?" };
    let text = kind === TEXT ? texts.get(value) : kind === SAID || (kind === WRONG && value >= 0) ? g.said[value] : value < 0 ? word(b, -value) : textOf(own, value, "is");
    if (kind === WRONG) return { text };
    if (look.format !== undefined || !look.write) return { text };
    const s = look.write(text);
    if (s) text = s.text;
    return { text, colour: s?.colour };
  };
  const g = new Grid({ budget, wide: 64, high: 20, looks, text: said });
  let charts = [];
  const t = new Tags(b, ["row", "c", "v", "is", "f", "sheetData", "col", "mergeCell", "pane", "sheetView", "sheetFormatPr", "drawing", "legacyDrawing", "conditionalFormatting", "hyperlink", "sparklineGroup", "oleObject", "control", "tablePart", "picture", "autoFilter", "customSheetViews"]);
  let r = -1, c = -1, had = false, needs = 0;
  // A row that says no height is as high as its words, as Excel makes it when it opens the file
  const widths = [], wide = (i) => widths[i] ??= g.widths.findLast(([from, to]) => i >= from && i <= to)?.[2] ?? g.wide;
  const lines = (kind, value, style, look) => {
    const { text } = said(kind, value, style), room = Math.max(7, wide(c) - 6) / (6.3 * ((look.size ?? 11) / 11));
    return Math.min(400, text.split("\n").reduce((n, l) => n + Math.max(1, Math.ceil(l.length / room)), 0));
  };
  const higher = () => { if (needs > g.high && g.high) g.heights.push([r, r, Math.min(546, Math.ceil(needs))]); needs = 0; };
  while (t.next()) {
    // (what floats over the cells has rows of its own, after them)
    if (had && (t.name === "row" || t.name === "c")) continue;
    if (t.close) { if (t.name === "sheetData") { higher(); had = true; } continue; }
    switch (t.name) {
      case "row": {
        const n = t.num("r");
        higher();
        r = n >= 1 ? n - 1 : r + 1;
        c = -1;
        if (!Number.isInteger(r)) throw new Bad(DAMAGED);
        g.row(r);
        const ht = t.num("ht");
        needs = ht >= 0 ? NaN : 0;
        if (t.attr("hidden") >= 0 && on(t, "hidden")) g.heights.push([r, r, 0]); else if (ht >= 0) g.heights.push([r, r, Math.min(600, Math.round((ht * 4) / 3))]);
        break;
      }
      case "c": {
        const at = place(t);
        if (r < 0 || (at && at[0] !== r)) throw new Bad(DAMAGED);
        c = at ? at[1] : c + 1;
        const style = t.num("s") || 0, a = t.attr("t"), type = a < 0 ? "n" : t.text("t");
        let kind = EMPTY, value = 0, sum = false, found = false;
        if (!t.empty) {
          while (t.next() && !(t.close && t.name === "c")) {
            if (t.close) continue;
            if (t.name === "c" || t.name === "row") throw new Bad(DAMAGED);
            if (t.name === "f") sum = true; else if (t.name === "v") found = true;
            if (t.name === "is" && !t.empty) { kind = OWN; value = t.at; skipped(t); } else if (t.name === "v" && !t.empty) {
              const from = t.at, raw = words(t);
              if (raw === "") continue;
              if (type === "s") { kind = TEXT; value = Number(raw); }
              else if (type === "str" || type === "inlineStr") { kind = OWN; value = -from; }
              else if (type === "e") { kind = WRONG; value = -from; }
              else if (type === "b") { kind = YES; value = raw.trim() === "1" || raw.trim() === "true" ? 1 : 0; }
              else if (type === "d") { const ms = Date.parse(/[zZ]|[+-]\d\d:\d\d$/.test(raw) || !raw.includes("T") ? raw : `${raw}Z`); if (Number.isFinite(ms)) { kind = NUMBER; value = ms / 86_400_000 + (book.from1904 ? 24_107 : 25_569); } else { kind = OWN; value = -from; } }
              else { value = Number(raw); if (!Number.isFinite(value)) throw new Bad(DAMAGED); kind = NUMBER; }
            }
          }
        }
        if (sum && !found) left.add("formulas saved without their result");
        if (kind === NUMBER && looks[style] && !looks[style].write) left.add("some number formats");
        g.cell(c, kind, value, looks[style] ? style : 0);
        const look = looks[style];
        if (needs >= 0 && (look?.size > 11 || (kind !== EMPTY && look?.wrap))) needs = Math.max(needs, (look.size ?? 11) * 1.72 * (look.wrap && (kind === TEXT || kind === OWN) ? lines(kind, value, style, look) : 1));
        break;
      }
      case "col": {
        const from = t.num("min") - 1, to = t.num("max") - 1, w = t.num("width");
        if (from >= 0 && to >= from && g.widths.length < MOST_COLUMNS) g.widths.push([from, to, t.attr("hidden") >= 0 && on(t, "hidden") ? 0 : w >= 0 ? PX(w) : g.wide]);
        break;
      }
      case "sheetFormatPr": {
        const w = t.num("defaultColWidth"), base = t.num("baseColWidth"), h = t.num("defaultRowHeight");
        if (w >= 0) g.wide = PX(w); else if (base > 0) g.wide = Math.ceil((base * 7 + 5) / 8) * 8;
        if (h > 0) g.high = Math.min(600, Math.round((h * 4) / 3));
        if (t.attr("zeroHeight") >= 0 && on(t, "zeroHeight")) g.high = 0;
        break;
      }
      case "sheetView": if (t.attr("showGridLines") >= 0) g.lines = on(t, "showGridLines"); break;
      case "customSheetViews": skipped(t); break; // views of its own someone made have theirs
      case "autoFilter": { const one = filterOf(b, t); if (one) g.filters.push(one); break; }
      case "pane": if (/^frozen/.test(t.text("state") ?? "")) g.frozen = [t.num("ySplit") || 0, t.num("xSplit") || 0].map((n) => Math.min(1000, Math.max(0, Math.floor(n)))); break;
      case "mergeCell": { const m = range(t.text("ref")); if (m) g.merge(...m); break; }
      case "hyperlink": { const m = range(t.text("ref")), to = address(names.get(t.text("id") ?? "")?.address); if (m && to && g.links.size < 100_000) g.links.set(m[0] * MOST_COLUMNS + m[1], to); break; }
      case "conditionalFormatting": left.add("colours that depend on values"); break;
      case "sparklineGroup": left.add("small charts in cells"); break;
      case "oleObject": case "control": left.add("embedded objects"); break;
      case "picture": left.add("a background picture"); break;
      case "drawing": {
        const over = await floating(zip, names.get(t.text("id") ?? "")?.name, book.colours);
        for (const what of over.left) left.add(what);
        ({ charts } = over);
        for (const { from, to, size } of charts) g.reach = [Math.max(g.reach[0], to ? to[2] : from[2] + Math.ceil(size[1] / g.high)), Math.max(g.reach[1], to ? to[0] : from[0] + Math.ceil(size[0] / g.wide))];
        break;
      }
      default:
    }
  }
  for (const n of names.values()) if (n.type === "table" && n.name && zip.has(n.name)) { const own = await zip.read(n.name), x = new Tags(own, ["autoFilter"]); while (x.next()) if (!x.close) { const one = filterOf(own, x); if (one) g.filters.push(one); break; } }
  const notes = await noted(zip, names, book.people, left);
  // (one may stand past all that is filled)
  for (const [r, c] of notes) g.reach = [Math.max(g.reach[0], r), Math.max(g.reach[1], c)];
  return { grid: g, notes, ...g.done(), left: [...left], charts, from1904: book.from1904 };
}
// The notes on cells, [row, column, words, whether it is a conversation]: those
// have who said what, and stand in the notes too, for an Excel that knows none
async function noted(zip, names, people, left) {
  const all = new Map(), files = [...names.values()].filter((n) => /^(comments|threadedComment)$/.test(n.type)).sort((a, b) => a.type.localeCompare(b.type)), who = new Map();
  let letters = 0;
  const add = (m, text, talk) => {
    const key = m[0] * MOST_COLUMNS + m[1], had = all.get(key), one = had && had[3] === talk ? `${had[2]}\n${text}` : text;
    letters += text.length;
    if ((!had && all.size >= MOST_NOTES) || letters > MOST_LETTERS) left.add("some notes"); else all.set(key, [m[0], m[1], one, talk]);
  };
  for (const { type, name } of files) {
    if (!name || !zip.has(name)) { left.add("comments"); continue; }
    const talk = type === "threadedComment";
    if (talk && !who.size && people && zip.has(people)) { const p = new Tags(await zip.read(people), ["person"]); while (p.next()) if (!p.close && p.name) who.set(p.text("id"), (p.text("displayName") ?? "").slice(0, 200)); }
    const t = new Tags(await zip.read(name), talk ? ["threadedComment", "text"] : ["comment", "t", "rPh"]);
    let at = null, text = "", by = "";
    const ends = () => { if (at && text.trim()) add(at, (by ? `${by}: ` : "") + plain(text).replaceAll("\r\n", "\n").trim(), talk); at = null; };
    while (t.next()) {
      if (t.name === "comment" || t.name === "threadedComment") { ends(); if (!t.close && !t.empty) { at = range(t.text("ref")); text = ""; by = talk ? who.get(t.text("personId")) ?? "" : ""; } } else if (t.name === "rPh" && !t.close) skipped(t); else if (t.name && !t.close && !t.empty) text += words(t);
    }
  }
  return [...all.values()].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
}
// the words of a value, from its place in the file
function word(b, at) { const t = new Tags(b, []); t.at = at; return words(t); }

// What is filtered: its area, and of each column that is, what is wanted of it (filter.js). `at`: an autoFilter just met
function filterOf(b, at) {
  const area = range(at.text("ref")), columns = new Map();
  if (!area) return null;
  if (!at.empty) {
    const t = new Tags(b, ["autoFilter", "filterColumn", "filters", "filter", "dateGroupItem", "customFilters", "top10", "dynamicFilter", "colorFilter", "iconFilter"]);
    t.at = at.at;
    let c = -1;
    while (t.next() && !(t.close && t.name === "autoFilter")) {
      if (t.close) continue;
      if (t.name === "filterColumn") c = area[1] + t.num("colId");
      else if (t.name === "filters") columns.set(c, { texts: new Set(), blank: t.attr("blank") >= 0 && on(t, "blank"), days: [] });
      else if (t.name === "filter") columns.get(c)?.texts?.add((t.text("val") ?? "").trim().toLowerCase());
      else if (t.name === "dateGroupItem") columns.get(c)?.days?.push(["year", "month", "day", "hour", "minute", "second"].map((k) => t.num(k)));
      else if (t.name) columns.set(c, {}); // of a kind not known here
    }
  }
  return { area, columns };
}

/// `date`: how this region writes a short date. Answers the sheets there are,
/// each read when it is first looked at
export async function xlsx(b, date) {
  const zip = opened(b), main = ofType(await named(zip, ""), "officeDocument") ?? "xl/workbook.xml";
  if (!zip.has(main)) throw new Bad("This file is not a spreadsheet.");
  const names = await named(zip, main), t = new Tags(await zip.read(main), ["sheet", "workbookPr", "workbookView"]), sheets = [];
  let from1904 = false, first = 0, hidden = 0;
  while (t.next()) {
    if (t.close) continue;
    if (t.name === "workbookPr") from1904 = t.attr("date1904") >= 0 && on(t, "date1904");
    else if (t.name === "workbookView") first = t.num("activeTab") || 0;
    else if (t.name === "sheet") {
      if (sheets.length >= MOST_SHEETS) throw new Bad("This spreadsheet has more sheets than can be shown here.");
      const to = names.get(t.text("id") ?? ""), state = t.text("state");
      sheets.push({ name: (t.text("name") ?? "").slice(0, 100), file: to?.type === "worksheet" ? to.name : null, hidden: state === "hidden" || state === "veryHidden", chart: to?.type === "chartsheet" });
    }
  }
  const left = [], active = sheets[first], seen = sheets.filter((s) => s.file && !s.hidden && zip.has(s.file));
  hidden = sheets.filter((s) => s.hidden).length;
  if (!seen.length) throw new Bad("This spreadsheet has no sheet that can be shown.");
  if (hidden) left.push(hidden === 1 ? "a hidden sheet" : `${hidden} hidden sheets`);
  if (sheets.some((s) => s.chart && !s.hidden)) left.push("sheets that are charts");
  if (ofType(names, "vbaProject")) left.push("macros");
  const shared = ofType(names, "sharedStrings"), budget = new Budget(MOST_CELLS, TOO_MANY);
  const colours = await theme(zip, ofType(names, "theme"));
  const book = { zip, budget, from1904, people: ofType(names, "person"), colours, texts: new Texts(shared && zip.has(shared) ? await zip.read(shared) : null), looks: await styles(zip, ofType(names, "styles"), colours, date, from1904) };
  return { names: seen.map((s) => s.name), first: Math.max(0, seen.indexOf(active)), left, looks: book.looks, sheet: (i) => sheet(book, seen[i]),
    // one of any name, hidden ones too: a chart may take its numbers from it
    aside: async (name) => { const s = sheets.find((x) => x.name === name && x.file && zip.has(x.file)); return s ? sheet(book, s) : null; },
    // a style made since: like another, but for what is said (core/sheets, Look)
    style: (n, like, { format: id, code: own, ...more }) => {
      const l = book.looks[n] = { ...(book.looks[like] ?? book.looks[0]) };
      if (id !== undefined) { const code = own ?? book.looks.codes?.get(id) ?? built(id, date); l.format = undefined; l.code = code; l.write = code === null ? null : format(code, from1904); }
      for (const k of ["bold", "italic", "under", "colour", "ground", "across", "size", "left", "right", "top", "bottom"]) if (k in more) { if (more[k]) l[k] = more[k]; else delete l[k]; }
      if ("across" in more) delete l.indent;
      l.seen = Boolean(l.ground || l.left || l.right || l.top || l.bottom);
    } };
}
