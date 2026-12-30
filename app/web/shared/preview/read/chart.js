// The charts of an Excel file (ECMA-376, DrawingML): where each lies over its
// sheet, what it draws and from which cells. What Excel last drew is in the file
// too, and stands in where a cell can't be found. Nothing here draws (plot.js).
"use strict";

import { Bad } from "./bytes.js";
import { hex, lit, named, on, skipped, words } from "./office.js";
import { EMPTY, NUMBER, STALE, WRONG } from "./sheet.js";
import { Tags } from "./xml.js";

const MOST_CHARTS = 200, MOST_SERIES = 255, MOST_POINTS = 20_000; // of a sheet; of a chart
const MOST_PARTS = 400_000, DEEPEST = 100;
const EMU = 9525; // of the file's lengths to a px
const KINDS = { barChart: "bar", bar3DChart: "bar", lineChart: "line", line3DChart: "line", areaChart: "area", area3DChart: "area", pieChart: "pie", pie3DChart: "pie", doughnutChart: "ring", scatterChart: "dots" };
const OTHERS = ["radarChart", "ofPieChart", "bubbleChart", "stockChart", "surfaceChart", "surface3DChart"];
const AXES = ["catAx", "valAx", "dateAx", "serAx"];
// a theme's colours by name, as office.js counts them
const THEME = { lt1: 0, bg1: 0, dk1: 1, tx1: 1, lt2: 2, bg2: 2, dk2: 3, tx2: 3, accent1: 4, accent2: 5, accent3: 6, accent4: 7, accent5: 8, accent6: 9, hlink: 10, folHlink: 11 };
const NAMES = [...Object.keys(KINDS), ...OTHERS, ...AXES, "chart", "plotArea", "title", "autoTitleDeleted", "legend", "legendPos", "legendEntry", "tx", "rich", "p", "t", "strRef", "numRef", "multiLvlStrRef", "strCache", "numCache", "multiLvlStrCache", "strLit", "numLit", "lvl", "f", "pt", "v", "ptCount", "formatCode",
  "ser", "idx", "order", "cat", "val", "xVal", "yVal", "spPr", "ln", "solidFill", "gradFill", "gs", "noFill", "srgbClr", "schemeClr", "sysClr", "lumMod", "lumOff", "tint", "shade", "dPt", "marker", "symbol", "smooth", "dLbls", "showVal", "showPercent", "showCatName", "showSerName", "delete",
  "barDir", "grouping", "overlap", "gapWidth", "varyColors", "firstSliceAng", "holeSize", "scatterStyle", "axId", "axPos", "crosses", "scaling", "min", "max", "majorUnit", "logBase", "orientation", "majorGridlines", "numFmt", "plotVisOnly", "dispBlanksAs", "extLst", "Fallback"];

// A file's parts as a tree, only those named; what is around others and not named is passed through
function tree(b, names) {
  const t = new Tags(b, names), root = { n: "", kids: [], val: null }, open = [root];
  let parts = 0;
  while (t.next()) {
    if (t.close) { if (t.name && open.length > 1) open.pop(); continue; }
    if (!t.name) continue;
    if (t.name === "extLst" || t.name === "Fallback") { skipped(t); continue; }
    if (++parts > MOST_PARTS || open.length > DEEPEST) throw new Bad("This file is damaged.");
    const one = { n: t.name, kids: [], val: t.text("val") ?? t.text("lastClr"), idx: t.num("idx"), code: t.text("formatCode"), linked: t.attr("sourceLinked") >= 0 && on(t, "sourceLinked"), id: t.text("id"), hidden: t.attr("hidden") >= 0 && on(t, "hidden"), about: t.text("descr") || t.text("title"), cx: t.num("cx") || t.num("x"), cy: t.num("cy") || t.num("y"), text: "" };
    if (!t.empty && WORDS.has(t.name)) one.text = words(t);
    open.at(-1).kids.push(one);
    if (!t.empty) open.push(one);
  }
  return root;
}
const WORDS = new Set(["v", "f", "t", "formatCode", "col", "colOff", "row", "rowOff"]);
const kid = (x, ...path) => path.reduce((o, n) => o?.kids.find((k) => k.n === n), x);
const kids = (x, n) => x?.kids.filter((k) => k.n === n) ?? [];
const yes = (x) => Boolean(x) && !["0", "false"].includes(x.val);
const number = (x) => { const n = x?.val === null || x?.val === undefined ? NaN : Number(x.val); return Number.isFinite(n) ? n : null; };

// a colour as a fill says it: none is null, one that is not said undefined
function filled(x, colours) {
  if (!x) return undefined;
  if (kid(x, "noFill")) return null;
  const at = kid(x, "solidFill") ?? kid(x, "gradFill", "gs"), c = at?.kids.find((k) => ["srgbClr", "schemeClr", "sysClr"].includes(k.n));
  let is = c && (c.n === "schemeClr" ? colours[THEME[c.val]] : hex(c.val));
  if (!is) return undefined;
  for (const k of c.kids) {
    const by = Number(k.val) / 100_000;
    if (!(by >= 0 && by <= 10)) continue;
    if (k.n === "lumMod" || k.n === "shade") is = lit(is, (l) => l * by); else if (k.n === "lumOff") is = lit(is, (l) => l + by); else if (k.n === "tint") is = lit(is, (l) => 1 - (1 - l) * by);
  }
  return is;
}
const said = (x) => kids(kid(x, "rich"), "p").map((p) => kids(p, "t").map((t) => t.text).join("")).join(" ").slice(0, 500);

// cells a chart takes something from, and what was last there
function from(x) {
  if (!x) return null;
  const of = ["numRef", "strRef", "multiLvlStrRef"].map((n) => kid(x, n)).find(Boolean), at = of ? of.kids.find((k) => k.n.endsWith("Cache")) : kid(x, "numLit") ?? kid(x, "strLit"), list = kid(at, "lvl") ?? at;
  const last = [], points = kids(list, "pt"), numbers = at?.n === "numCache" || at?.n === "numLit";
  for (const p of points) if (p.idx >= 0 && p.idx < MOST_POINTS) { const v = kid(p, "v")?.text ?? ""; last[p.idx] = numbers && v.trim() !== "" && Number.isFinite(Number(v)) ? Number(v) : v; }
  const n = number(kid(at, "ptCount"));
  if (n > last.length && n <= MOST_POINTS) last.length = n;
  return { ref: kid(of, "f")?.text.trim() ?? null, last, code: kid(at, "formatCode")?.text || null };
}

function axis(x, colours) {
  const scale = kid(x, "scaling"), num = kid(x, "numFmt"), pos = kid(x, "axPos")?.val;
  return { pos, hidden: yes(kid(x, "delete")), value: x.n === "valAx", far: kid(x, "crosses")?.val === "max", back: kid(scale, "orientation")?.val === "maxMin", min: number(kid(scale, "min")), max: number(kid(scale, "max")), log: number(kid(scale, "logBase")) > 1,
    step: number(kid(x, "majorUnit")), lines: Boolean(kid(x, "majorGridlines")), code: num && !num.linked && num.code !== "General" ? num.code : null, linked: !num || num.linked, title: kid(x, "title") ? said(kid(x, "title", "tx")) || "Axis Title" : "", line: filled(kid(x, "spPr", "ln"), colours) };
}

/// A chart's file as plain data; null where it is of a kind that isn't drawn
export function chart(b, colours) {
  const root = tree(b, NAMES), at = root.kids.find((k) => k.n === "chart"), plot = kid(at, "plotArea");
  if (!plot || plot.kids.some((k) => OTHERS.includes(k.n))) return null;
  const axes = new Map(plot.kids.filter((k) => AXES.includes(k.n)).map((x) => [kid(x, "axId")?.val, axis(x, colours)])), groups = [];
  let many = 0;
  for (const g of plot.kids.filter((k) => KINDS[k.n])) {
    const kind = KINDS[g.n], own = kids(g, "axId").map((a) => axes.get(a.val)).filter(Boolean), round = kind === "pie" || kind === "ring";
    const labels = (x) => { const d = kid(x, "dLbls"); return d && !yes(kid(d, "delete")) ? { value: yes(kid(d, "showVal")), share: yes(kid(d, "showPercent")), name: yes(kid(d, "showCatName")), series: yes(kid(d, "showSerName")), code: kid(d, "numFmt") && !kid(d, "numFmt").linked ? kid(d, "numFmt").code : null } : undefined; };
    const series = kids(g, "ser").sort((x, y) => (number(kid(x, "order")) ?? 0) - (number(kid(y, "order")) ?? 0)).map((s) => {
      if (++many > MOST_SERIES) throw new Bad("This file is damaged.");
      const i = number(kid(s, "idx")) ?? many - 1, tx = kid(s, "tx"), stroke = kid(s, "spPr", "ln"), usual = accent(i, colours), mark = kid(s, "marker", "symbol")?.val;
      const fill = kind === "line" || kind === "dots" ? filled(stroke, colours) : filled(kid(s, "spPr"), colours);
      return { i, name: from(tx) ?? null, plain: kid(tx, "v")?.text ?? null, cats: from(kid(s, "cat") ?? kid(s, "xVal")), vals: from(kid(s, "val") ?? kid(s, "yVal")),
        colour: fill === undefined ? usual : fill, dot: filled(kid(s, "marker", "spPr"), colours) ?? (fill || usual), usual, marks: mark ? mark !== "none" : undefined, smooth: kid(s, "smooth") ? yes(kid(s, "smooth")) : false, labels: labels(s) ?? labels(g),
        points: kids(s, "dPt").map((p) => [number(kid(p, "idx")), filled(kid(p, "spPr"), colours)]).filter(([n, c]) => n !== null && c !== undefined).slice(0, MOST_POINTS) };
    });
    const vary = round ? !kid(g, "varyColors") || yes(kid(g, "varyColors")) : yes(kid(g, "varyColors")) && series.length === 1 && kind === "bar", stack = kid(g, "grouping")?.val;
    groups.push({ kind, series, vary, lying: kid(g, "barDir")?.val === "bar", stack: stack === "stacked" ? "sum" : stack === "percentStacked" ? "share" : "", gap: Math.min(500, Math.max(0, number(kid(g, "gapWidth")) ?? 150)), overlap: Math.min(100, Math.max(-100, number(kid(g, "overlap")) ?? 0)),
      marks: kind === "dots" || yes(kid(g, "marker")), turn: number(kid(g, "firstSliceAng")) ?? 0, hole: Math.min(90, Math.max(10, number(kid(g, "holeSize")) ?? 50)), bare: kind === "dots" && kid(g, "scatterStyle")?.val === "marker",
      x: own.find((a) => !a.value) ?? (kind === "dots" ? own.find((a) => a.pos === "b" || a.pos === "t") : null) ?? null, y: own.findLast((a) => a.value && (kind !== "dots" || a.pos === "l" || a.pos === "r")) ?? null });
  }
  if (!groups.length) return null;
  const title = kid(at, "title"), legend = kid(at, "legend"), one = groups.length === 1 && groups[0].series.length === 1;
  return { groups, title: title ? said(kid(title, "tx")) || (from(kid(title, "tx")) ?? (one ? "name" : "Chart Title")) : one && !yes(kid(at, "autoTitleDeleted")) ? "name" : "", // (Excel names a chart of one series by it)
    legend: legend ? kid(legend, "legendPos")?.val ?? "r" : "", unlisted: kids(legend, "legendEntry").filter((e) => yes(kid(e, "delete"))).map((e) => number(kid(e, "idx"))),
    visible: !kid(at, "plotVisOnly") || yes(kid(at, "plotVisOnly")), blanks: kid(at, "dispBlanksAs")?.val ?? "gap", ground: filled(root.kids.find((k) => k.n === "spPr"), colours), edge: filled(kid(root.kids.find((k) => k.n === "spPr"), "ln"), colours) };
}
// the colour of the series numbered `i`: the theme's six, then the same ones darker, then lighter
export function accent(i, colours) {
  const c = colours[4 + (i % 6)], turn = Math.floor(i / 6) % 3;
  return turn === 0 ? c : lit(c, (l) => (turn === 1 ? l * 0.6 : l * 0.8 + 0.2));
}

const PLACES = ["twoCellAnchor", "oneCellAnchor", "absoluteAnchor", "from", "to", "col", "colOff", "row", "rowOff", "ext", "pos", "graphicFrame", "chart", "pic", "sp", "cxnSp", "relIds", "cNvPr", "extLst", "Fallback"];
/// What floats over a sheet: its charts, each with its place, and in words what isn't shown
export async function floating(zip, name, colours) {
  const charts = [], left = new Set();
  if (!name || !zip.has(name)) return { charts, left };
  const names = await named(zip, name), all = tree(await zip.read(name), PLACES);
  const cell = (x) => { const n = ["col", "colOff", "row", "rowOff"].map((k) => Number(kid(x, k)?.text)); return n.every(Number.isFinite) && n[0] >= 0 && n[2] >= 0 ? [n[0], Math.max(0, n[1] / EMU), n[2], Math.max(0, n[3] / EMU)] : null; };
  for (const x of all.kids) {
    if (!["twoCellAnchor", "oneCellAnchor", "absoluteAnchor"].includes(x.n)) { if (x.n === "graphicFrame") left.add("charts"); continue; }
    const over = (n) => x.kids.filter((k) => k.n === n);
    if (over("pic").length) left.add("pictures");
    if (["sp", "cxnSp"].some((n) => over(n).length) || x.kids.some((k) => kid(k, "relIds"))) left.add("shapes");
    const own = kids(x, "graphicFrame");
    for (const f of own) {
      const about = kid(f, "cNvPr"), id = kid(f, "chart")?.id;
      if (id === undefined || about?.hidden) continue;
      const file = names.get(id ?? ""), size = kid(x, "ext"), corner = kid(x, "pos"), start = cell(kid(x, "from")) ?? (corner ? [0, corner.cx / EMU || 0, 0, corner.cy / EMU || 0] : null), end = cell(kid(x, "to")), wide = size && [size.cx / EMU, size.cy / EMU];
      let is = null;
      // one that can't be read is named, and the cells are shown all the same
      if (start && (end || wide) && own.length === 1 && file?.type === "chart" && zip.has(file.name) && charts.length < MOST_CHARTS) try { is = chart(await zip.read(file.name), colours); } catch (e) { if (!(e instanceof Bad)) throw e; }
      if (is) charts.push({ id, is, hues: Array.from({ length: 18 }, (_, i) => accent(i, colours)), from: start, to: end, size: wide, about: (about?.about ?? "").slice(0, 500) }); else left.add("charts");
    }
  }
  return { charts, left };
}

// "Sheet1!$A$1:$B$9", or several in brackets, as areas: [sheet, top, left, bottom, right]. Null for what is no such thing
export function areas(ref) {
  const out = [], PART = /^(?:'((?:[^']|'')+)'|([^'!,()[\]:]+))!\$?([A-Z]{1,3})?\$?(\d{1,7})?(?::(?=[$A-Z\d])\$?([A-Z]{1,3})?\$?(\d{1,7})?)?/;
  let s = (ref ?? "").replace(/^\((.*)\)$/, "$1");
  if (s.length > 8192) return null;
  const col = (l) => [...l].reduce((n, c) => n * 26 + c.charCodeAt(0) - 64, 0) - 1;
  while (s) {
    const m = PART.exec(s);
    if (!m || !(m[3] || m[4])) return null;
    const [, q, plain, c, r, c2 = c, r2 = r] = m;
    if (!c !== !c2 || !r !== !r2 || (s.slice(m[0].length) && s[m[0].length] !== ",")) return null;
    const a = [r ? Number(r) - 1 : 0, c ? col(c) : 0, r2 ? Number(r2) - 1 : 1_048_575, c2 ? col(c2) : 16_383];
    if (a[2] < a[0] || a[3] < a[1] || a[0] < 0) return null;
    out.push([q ? q.replaceAll("''", "'") : plain, ...a]);
    s = s.slice(m[0].length + 1);
  }
  return out.length ? out : null;
}
export const sheetsOf = (one) => new Set([one.is.title?.ref, ...one.is.groups.flatMap((g) => g.series.flatMap((s) => [s.name?.ref, s.cats?.ref, s.vals?.ref]))].filter(Boolean).flatMap((r) => areas(r)?.map((a) => a[0]) ?? []));

/// A chart with what is in its cells now. `of(sheet)`: { grid, rows, code(style) }, or null for none that can be read
export function now(one, of) {
  const { is } = one;
  let points = 0;
  // the cells of `ref` one after the other: { v, text, code }; those not seen are left out as Excel does
  const cells = (from) => {
    if (!from) return null;
    const all = from.ref && areas(from.ref), out = [];
    if (!all || all.some(([s]) => !of(s))) return from.last.length || !all ? Array.from(from.last, (v) => ({ v: v ?? null, text: null, code: from.code })) : [];
    for (const [s, t, l, b, r] of all) {
      const { grid, code } = of(s), [rows, columns] = grid.last;
      // (where a name of a row has several cells, the one next to the numbers counts)
      const deep = from.names && b > t && r > l, end = Math.min(b, Math.max(rows, b - t < 1000 ? b : 0)), wide = Math.min(r, Math.max(columns, r - l < 1000 ? r : 0));
      for (let y = t; y <= end; y++) {
        if (is.visible && grid.height(y) === 0) continue;
        for (let x = deep ? wide : l; x <= wide; x++) {
          if (is.visible && grid.width(x) === 0) continue;
          if (++points > MOST_POINTS * 5 || out.length >= MOST_POINTS) return out;
          const c = grid.said_at(y, x);
          out.push({ v: c.kind === NUMBER ? c.value : c.kind === EMPTY || c.kind === WRONG || c.kind === STALE ? null : c.text, text: c.text, code: code(c.style) ?? null });
        }
      }
    }
    return out;
  };
  const text = (from) => cells(from)?.map((c) => c.text ?? String(c.v ?? "")).filter(Boolean).join(" ") ?? "";
  const groups = is.groups.map((g) => ({ ...g, series: g.series.map((s) => {
    const vals = cells(s.vals) ?? [], cats = cells(s.cats && { ...s.cats, names: true });
    return { i: s.i, colour: s.colour, dot: s.dot, usual: s.usual, marks: s.marks, smooth: s.smooth, labels: s.labels, points: s.points, name: (s.name && text(s.name)) || s.plain || `Series ${s.i + 1}`,
      vals: vals.map((c) => (typeof c.v === "number" ? c.v : c.v === null || c.v === "" ? null : 0)), code: vals.find((c) => c.code)?.code ?? s.vals?.code ?? null,
      cats: cats && cats.map((c) => c.text ?? c.v ?? ""), at: cats && cats.every((c) => typeof c.v === "number" || c.v === null) ? cats.map((c) => c.v) : null, catCode: s.cats?.code ?? null };
  }) }));
  const { title } = is;
  return { ...is, groups, hues: one.hues, title: title === "name" ? groups[0].series[0].name : typeof title === "string" ? title : text(title) };
}
