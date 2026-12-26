// A KiCad schematic or symbol library (.kicad_sch, .kicad_sym) as a plan, by
// the format KiCad documents and what it draws of files made for this.
"use strict";

import { flag, list, lists, num, points, sexp, word, xy } from "./sexp.js";
import { Plan, at, circle, curve, dashed, extent, put, still, text, through, within } from "./plan.js";

export const GROUND = "#f5f4ef";
const RED = "#840000", FILL = "#ffffc2", NUMBER = "#a90000", NAME = "#006464", WIRE = "#009600", BUS = "#000084", NOTE = "#0000c2", LOCAL = "#0f0f0f", HIER = "#725600", GONE = "#dc090d", OTHER = "#840084";
const THIN = 0.1524;
const DASH = { dash: [11, 5], dot: [0.2, 5], dash_dot: [11, 5, 0.2, 5], dash_dot_dot: [11, 5, 0.2, 5, 0.2, 5] };
const PAPER = { A5: [210, 148], A4: [297.0022, 210.0072], A3: [420, 297], A2: [594, 420], A1: [841, 594], A0: [1189, 841], A: [279.4, 215.9], B: [431.8, 279.4], C: [558.8, 431.8], D: [863.6, 558.8], E: [1117.6, 863.6], USLetter: [279.4, 215.9], USLegal: [355.6, 215.9], USLedger: [431.8, 279.4] };
const flip = [1, 0, 0, -1, 0, 0]; // a symbol's own y goes up

function colourIn(item) {
  const c = item && list(item, "color");
  if (!c) return null;
  const [r, g, b, a] = [1, 2, 3, 4].map((i) => num(c, i, 0));
  return a > 0 ? `rgba(${[r, g, b].map((v) => Math.max(0, Math.min(255, Math.round(v)))).join()},${Math.min(1, a)})` : null;
}
const strokeOf = (item) => { const s = list(item, "stroke"), w = num(s && list(s, "width"), 1, 0); return { width: w > 0 ? w : THIN, none: w < 0, type: word(s && list(s, "type")), colour: s && colourIn(s) }; };
function fontOf(item) {
  const e = list(item, "effects"), f = e && list(e, "font"), size = f && list(f, "size"), high = Math.abs(num(size, 1, 1.27)), wide = Math.abs(num(size, 2, high)), how = (e && list(e, "justify")) ?? [];
  return { size: [wide, high], width: Math.min(high / 3, num(f && list(f, "thickness"), 1, 0) || (f && flag(f, "bold") ? high / 5 : Math.min(THIN, high / 5))), slant: f && flag(f, "italic") ? 0.125 : 0, colour: f && colourIn(f),
    h: how.includes("left") ? "left" : how.includes("right") ? "right" : "center", v: how.includes("top") ? "top" : how.includes("bottom") ? "bottom" : "center", hidden: flag(item, "hide") || Boolean(e && flag(e, "hide")) };
}

// what draws on a plan's layers, for a sheet and for a library alike
function pens(plan) {
  const back = plan.layer("fills"), lines = plan.layer("lines", { colour: RED }), front = plan.layer("words", { colour: LOCAL });
  function drawn(pts, item, t, { whole = false, colour = RED } = {}) {
    const s = strokeOf(item), f = list(item, "fill"), kind = word(f && list(f, "type"), 1, "none"), own = f && colourIn(f), ink = s.colour ?? colour;
    const under = kind === "background" ? FILL : kind === "outline" ? ink : ["color", "hatch", "reverse_hatch", "cross_hatch"].includes(kind) || (own && kind === "none" && whole) ? own : null;
    if (under && pts.length > 5) (kind === "outline" ? lines : back).area([pts], { t, colour: under });
    if (s.none) return;
    const ring = whole ? [...pts, pts[0], pts[1]] : pts;
    for (const p of DASH[s.type] ? dashed(ring, DASH[s.type].map((d) => d * s.width)) : [ring]) lines.line(p, s.width, { t, colour: ink });
  }
  // false: nothing there is a way to draw
  function shape(item, t, colour) {
    const kind = item[0];
    if (kind === "rectangle") { const [a, b] = xy(list(item, "start")), [c, d] = xy(list(item, "end")); drawn([a, b, c, b, c, d, a, d], item, t, { whole: true, colour }); } else if (kind === "circle") drawn(circle(...xy(list(item, "center")), Math.abs(num(list(item, "radius")))), item, t, { whole: true, colour });
    else if (kind === "arc") {
      const mid = list(item, "mid"), s = xy(list(item, "start")), e = xy(list(item, "end"));
      if (mid) drawn(through(s, xy(mid), e), item, t, { colour }); else { const r = list(item, "radius"), c = xy(list(r, "at")), m = [s[0] + e[0] - 2 * c[0], s[1] + e[1] - 2 * c[1]], l = Math.hypot(...m) || 1, k = num(list(r, "length")); drawn(through(s, [c[0] + (m[0] / l) * k, c[1] + (m[1] / l) * k], e), item, t, { colour }); }
    } else if (kind === "polyline") { const p = points(item).flatMap((v) => xy(v)), n = p.length, whole = n > 7 && p[0] === p[n - 2] && p[1] === p[n - 1]; if (n > 3) drawn(whole ? p.slice(0, -2) : p, item, t, { whole, colour }); } else if (kind === "bezier") { const p = points(item).map((v) => xy(v)); if (p.length === 4) drawn(curve(...p), item, t, { colour }); } else return false;
    return true;
  }
  // a text turned with what holds it, but never upside down
  function set(layer, said, t, f, colour) {
    let [a, b, c, d, x, y] = t, { h, v } = f;
    const flipped = a * d - b * c < 0;
    if (flipped) { a = -a; b = -b; h = { left: "right", right: "left", center: "center" }[h]; }
    // read from the left, or from below
    if (a < -0.7 || b > 0.7) { a = -a; b = -b; c = -c; d = -d; h = { left: "right", right: "left", center: "center" }[h]; v = { top: "bottom", bottom: "top", center: "center" }[v]; }
    text(layer, said, { t: [a, b, c, d, x, y], ...f, h, v, colour: f.colour ?? colour });
  }
  function pin(item, t, about) {
    if (flag(item, "hide")) return;
    const style = word(item, 2), place = list(item, "at"), long = num(list(item, "length"), 1, 0), turned = within(t, at(...xy(place), -num(place, 3, 0))), name = list(item, "name"), number = list(item, "number");
    // along the pin x goes to the symbol, from where a wire takes hold
    const line = (pts) => lines.line(pts, THIN, { t: turned }), dot = 0.635;
    const inverted = style === "inverted" || style === "inverted_clock";
    line([0, 0, long - (inverted ? dot * 2 : 0), 0]);
    if (inverted) { const c = circle(long - dot, 0, dot); line([...c, c[0], c[1]]); }
    if (/clock/.test(style)) line([long, dot, long + dot * 2, 0, long, -dot]);
    if (style === "input_low" || style === "clock_low" || style === "edge_clock_high") line([long - dot * 2, 0, long - dot * 2, dot * 2, long, 0]);
    if (style === "output_low") line([long - dot * 2, 0, long, dot * 2]);
    if (style === "non_logic") { line([long - dot, -dot, long + dot, dot]); line([long - dot, dot, long + dot, -dot]); }
    const said = word(name, 1), said2 = word(number, 1), inside = about.offset;
    const [sx, sy] = put(turned, long / 2, 0), [ix, iy] = put(turned, long + inside, 0), stands = Math.abs(turned[0]) < 0.5, way = at(0, 0, stands ? 90 : 0);
    const to = stands ? -turned[1] : turned[0]; // to the right, or up
    if (said && said !== "~" && about.names) {
      const f = name ? fontOf(name) : fontOf([]);
      if (inside > 0) text(front, said, { t: [...way.slice(0, 4), ix, iy], ...f, h: to > 0 ? "left" : "right", v: "center", colour: f.colour ?? NAME });
      else text(front, said, { t: within([...way.slice(0, 4), sx, sy], [1, 0, 0, 1, 0, -0.254]), ...f, h: "center", v: "bottom", colour: f.colour ?? NAME });
    }
    if (said2 && about.numbers) { const f = number ? fontOf(number) : fontOf([]), under = inside <= 0 && said && said !== "~" && about.names; text(front, said2, { t: within([...way.slice(0, 4), sx, sy], [1, 0, 0, 1, 0, under ? 0.254 : -0.254]), ...f, h: "center", v: under ? "top" : "bottom", colour: f.colour ?? NUMBER }); }
  }
  // the drawing of a library's symbol: one of its units, in one of its bodies
  function symbol(lib, t, unit, body) {
    const names = list(lib, "pin_names"), about = { offset: Math.max(0, num(names && list(names, "offset"), 1, 0.508)), names: !(names && flag(names, "hide")), numbers: !flag(list(lib, "pin_numbers") ?? ["", ""], "hide") };
    const parts = lists(lib, "symbol").filter((p) => { const m = /_(\d+)_(\d+)$/.exec(word(p, 1)); return !m || ((+m[1] === 0 || +m[1] === unit) && (+m[2] === 0 || +m[2] === body)); });
    for (const part of [lib, ...parts]) for (let i = 1; i < part.length; i++) {
      const p = part[i];
      if (typeof p === "string") continue;
      if (p[0] === "pin") pin(p, t, about);
      else if (p[0] === "text") { const place = list(p, "at"), f = fontOf(p); if (!f.hidden) set(front, word(p, 1), within(t, within(at(...xy(place), -num(place, 3, 0) / (Math.abs(num(place, 3, 0)) > 360 ? 10 : 1)), flip)), f, RED); } else if (!["symbol", "property"].includes(p[0])) shape(p, t);
    }
  }
  return { back, lines, front, drawn, shape, set, symbol };
}
const unitsOf = (lib) => Math.max(1, ...lists(lib, "symbol").map((p) => Number(/_(\d+)_\d+$/.exec(word(p, 1))?.[1] ?? 0)));
const letters = (n) => { let s = ""; for (; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s; return s; };
// a property's text, with the names in it that are the symbol's own filled in
const filledIn = (said, about) => said.replace(/\$\{([^{}]{1,60})\}/g, (all, k) => about[k.toUpperCase()] ?? all);

export function schematic(bytes) {
  const plan = new Plan(), pen = pens(plan), libs = new Map(), sheets = [], about = {}, dots = [];
  const wires = plan.layer("wires", { colour: WIRE });
  let paper = PAPER.A4, size = "A4", placed = 0;
  const strokes = (item, width, colour) => { const s = strokeOf(item), p = points(item).flatMap((v) => xy(v)), w = num(list(item, "stroke") && list(list(item, "stroke"), "width"), 1, 0) > 0 ? s.width : width; if (p.length > 3) for (const d of DASH[s.type] ? dashed(p, DASH[s.type].map((v) => v * w)) : [p]) wires.line(d, w, { colour: s.colour ?? colour }); };

  function label(item) {
    const kind = item[0], place = list(item, "at"), [x, y] = xy(place), turn = ((num(place, 3, 0) % 360) + 360) % 360, f = fontOf(item), s = f.size[1], said = word(item, 1), shape = word(list(item, "shape"), 1, "input"), t = at(x, y, turn);
    if (kind === "label") { pen.set(pen.front, said, within(t, [1, 0, 0, 1, 0, turn > 90 && turn <= 270 ? 0.177 * s : -0.177 * s]), { ...f, h: "left", v: turn > 90 && turn <= 270 ? "top" : "bottom" }, LOCAL); return; }
    const mine = kind === "global_label" ? RED : HIER, ring = (p) => pen.lines.line([...p, p[0], p[1]], THIN, { t, colour: f.colour ?? mine });
    if (kind === "hierarchical_label") { flagOf(shape, s / 2, ring); pen.set(pen.front, said, within(t, [1, 0, 0, 1, 1.1 * s, 0]), { ...f, h: "left", v: "center" }, mine); return; }
    const both = shape === "bidirectional" || shape === "tri_state", from = both || shape === "input", to = both || shape === "output", h = 1.0003 * s, tip = 0.875 * s, a = from ? tip : 0, b = a + extent(said, f.size)[0] + 1.05 * s;
    ring([0, from ? 0 : -h, ...(from ? [a, -h] : []), b, -h, ...(to ? [b + tip, 0] : []), b, h, a, h]);
    pen.set(pen.front, said, within(t, [1, 0, 0, 1, (from ? 0.99 : 0.24) * s, turn === 0 || turn === 180 ? 0.07 * s : turn === 90 ? 0.07 * s : -0.07 * s]), { ...f, h: "left", v: "center" }, mine);
  }
  // the little flag at a sheet's pin or a label to another sheet
  function flagOf(shape, d, ring) {
    if (shape === "input") ring([0, 0, d, d, 2 * d, d, 2 * d, -d, d, -d]);
    else if (shape === "output") ring([2 * d, 0, d, -d, 0, -d, 0, d, d, d]);
    else if (shape === "passive") ring([0, -d, 2 * d, -d, 2 * d, d, 0, d]);
    else ring([0, 0, d, -d, 2 * d, 0, d, d]);
  }
  function fields(item, m, facts) {
    for (const p of lists(item, "property")) {
      const f = fontOf(p), place = list(p, "at"), key = word(p, 1);
      let said = filledIn(word(p, 2), facts);
      if (f.hidden || !said || said === "~" || !place) continue;
      if (key === "Reference") said += facts.letter ?? "";
      if (flag(p, "show_name")) said = `${key}: ${said}`;
      const [px, py] = xy(place);
      // it stands where the file says; how it lies goes with the symbol
      pen.set(pen.front, said, [...within(m, at(0, 0, num(place, 3, 0))).slice(0, 4), px, py], f, ["Reference", "Value"].includes(key) ? NAME : OTHER);
    }
  }
  function component(item) {
    const lib = libs.get(word(list(item, "lib_name"), 1)) ?? libs.get(word(list(item, "lib_id"), 1)), place = list(item, "at"), [x, y] = xy(place), unit = num(list(item, "unit"), 1, 1), body = num(list(item, "body_style") ?? list(item, "convert"), 1, 1), mirror = word(list(item, "mirror"), 1);
    const turn = at(0, 0, num(place, 3, 0)), m = mirror === "x" ? within([1, 0, 0, -1, 0, 0], turn) : mirror === "y" ? within([-1, 0, 0, 1, 0, 0], turn) : turn;
    placed++;
    const facts = {};
    for (const p of lists(item, "property")) facts[word(p, 1).toUpperCase()] = word(p, 2);
    if (lib) { if (unitsOf(lib) > 1) facts.letter = letters(unit); pen.symbol(lib, within([m[0], m[1], m[2], m[3], x, y], flip), unit, body); } else plan.left++;
    fields(item, m, facts);
    if (flag(item, "dnp") && lib) { const b = boxOf(lib, unit, body, [m[0], m[1], m[2], m[3], x, y]); if (b) for (const p of [[b[0], b[1], b[2], b[3]], [b[0], b[3], b[2], b[1]]]) pen.lines.line(p, 0.35, { colour: GONE }); }
  }
  function boxOf(lib, unit, body, t) {
    const p = new Plan(plan);
    pens(p).symbol(lib, within(t, flip), unit, body);
    return Number.isFinite(p.box[0]) ? p.box : null;
  }
  function sheet(item) {
    const [x, y] = xy(list(item, "at")), [w, h] = xy(list(item, "size")), facts = {}, s = strokeOf(item), fill = list(item, "fill"), own = fill && colourIn(fill), pts = [x, y, x + w, y, x + w, y + h, x, y + h];
    if (own) pen.back.area([pts], { colour: own });
    pen.lines.line([...pts, x, y], s.width, { colour: s.colour ?? RED });
    for (const p of lists(item, "property")) {
      const key = word(p, 1), f = fontOf(p), place = list(p, "at"), said = word(p, 2);
      facts[/file/i.test(key) ? "file" : /name/i.test(key) ? "name" : key] = said;
      if (!f.hidden && said && place) pen.set(pen.front, /file/i.test(key) ? `File: ${said}` : said, at(...xy(place), num(place, 3, 0)), f, /file/i.test(key) ? HIER : NAME);
    }
    for (const p of lists(item, "pin")) {
      const place = list(p, "at"), f = fontOf(p), k = f.size[1], turn = ((num(place, 3, 0) % 360) + 360) % 360, t = at(...xy(place), turn + 180);
      flagOf(word(p, 2), k / 2, (r) => pen.lines.line([...r, r[0], r[1]], THIN, { t, colour: NAME }));
      pen.set(pen.front, word(p, 1), within(t, [1, 0, 0, 1, 1.15 * k, 0]), { ...f, h: "left", v: "center" }, NAME);
    }
    if (facts.file && sheets.length < 2000) sheets.push({ name: facts.name || facts.file, file: facts.file, box: [x, y, x + w, y + h] });
  }
  function textBox(item) {
    const place = list(item, "at"), [x, y] = xy(place), z = list(item, "size"), [w, h] = z ? xy(z) : [0, 0], f = fontOf(item), m = num(list(item, "margins"), 1, f.size[1] * 0.75);
    if (z) pen.drawn([x, y, x + w, y, x + w, y + h, x, y + h], item, still, { whole: true, colour: NOTE });
    const turn = num(place, 3, 0), across = turn % 180 !== 0, px = f.h === "left" ? x + m : f.h === "right" ? x + w - m : x + w / 2, py = f.v === "top" ? y + m : f.v === "bottom" ? y + h - m : y + h / 2;
    pen.set(pen.front, wrapped(word(item, 1), across ? h - 2 * m : w - 2 * m, f.size), at(across && f.h !== "center" ? x + m : px, across && f.h !== "center" ? y + h - m : py, turn), f, NOTE);
  }
  function page() {
    const [w, h] = paper, edge = plan.layer("page", { colour: RED }), line = (...p) => edge.line(p, THIN), say = (t, x, y, k = 1.5, more = {}) => text(edge, t, { t: at(x, y), size: [k, k], width: THIN, h: "left", v: "center", ...more });
    if (w < 60 || h < 60) return;
    line(10, 10, w - 10, 10, w - 10, h - 10, 10, h - 10, 10, 10);
    line(12, 12, w - 12, 12, w - 12, h - 12, 12, h - 12, 12, 12);
    for (let i = 0; 10 + i * 50 < w - 10 && i < 50; i++) { const x = 10 + i * 50, m = Math.min(x + 25, w); if (i) { line(x, 10, x, 12); line(x, h - 12, x, h - 10); } if (m < w - 10) for (const y of [11, h - 11]) say(String(i + 1), m, y, 1.3, { h: "center" }); }
    for (let i = 0; 10 + i * 50 < h - 10 && i < 50; i++) { const y = 10 + i * 50; if (i) { line(10, y, 12, y); line(w - 12, y, w - 10, y); } if (y + 25 < h - 10) for (const x of [11, w - 11]) say(letters(i + 1), x, y + 25, 1.3, { h: "center" }); }
    const r = w - 12, b = h - 12, l = r - 108, bold = { width: 0.3 };
    if (r - 108 < 12) return;
    line(l, b - 32, r, b - 32); line(l, b - 32, l, b);
    for (const y of [16.5, 10.5, 6.5, 3.5]) line(l, b - y, r, b - y);
    line(l + 20, b - 6.5, l + 20, b - 3.5); line(r - 24, b - 6.5, r - 24, b);
    say(`Size: ${size}`, l + 1, b - 5); say(`Date: ${about.date ?? ""}`, l + 23, b - 5); say(`Rev: ${about.rev ?? ""}`, r - 22, b - 5, 1.5, bold);
    say(`Title: ${about.title ?? ""}`, l + 1, b - 8.5, 2, { ...bold, slant: 0.125 });
    if (about.company) say(about.company, l + 1, b - 18, 1.5, bold);
    [1, 2, 3, 4].forEach((n) => { if (about[`comment${n}`]) say(about[`comment${n}`], l + 1, b - 18 - 3 * n); });
    plan.end();
  }

  sexp(bytes, ["kicad_sch"], (item) => {
    const kind = item[0];
    if (kind === "paper") { size = word(item, 1); paper = size === "User" ? [num(item, 2), num(item, 3)] : PAPER[size] ?? PAPER.A4; if (item.includes("portrait")) paper = [paper[1], paper[0]]; } else if (kind === "title_block") for (const v of item.slice(1)) { if (typeof v !== "string") about[v[0] === "comment" ? `comment${word(v, 1)}` : v[0]] = word(v, v[0] === "comment" ? 2 : 1); } else if (kind === "lib_symbols") for (const s of lists(item, "symbol")) libs.set(word(s, 1), s);
    else if (kind === "symbol") component(item);
    else if (kind === "wire") strokes(item, THIN, WIRE);
    else if (kind === "bus") strokes(item, 0.3048, BUS);
    else if (kind === "bus_entry") { const [x, y] = xy(list(item, "at")), [w, h] = xy(list(item, "size")); wires.line([x, y, x + w, y + h], THIN); } else if (kind === "junction") dots.push(item);
    else if (kind === "no_connect") { const [x, y] = xy(list(item, "at")), d = 0.6096; wires.line([x - d, y - d, x + d, y + d], THIN, { colour: BUS }); wires.line([x + d, y - d, x - d, y + d], THIN, { colour: BUS }); } else if (["label", "global_label", "hierarchical_label"].includes(kind)) label(item);
    else if (kind === "netclass_flag" || kind === "directive_label") { const place = list(item, "at"), t = at(...xy(place), num(place, 3, 0)), k = num(list(item, "length"), 1, 2.54); pen.lines.line([0, 0, 0, -k + 0.5], THIN, { t, colour: LOCAL }); const c = circle(0, -k, 0.5); pen.lines.line([...c, c[0], c[1]], THIN, { t, colour: LOCAL }); fields(item, still, {}); } else if (kind === "text") { const f = fontOf(item), place = list(item, "at"); if (!f.hidden) pen.set(pen.front, word(item, 1), at(...xy(place), num(place, 3, 0)), f, NOTE); } else if (kind === "text_box") textBox(item);
    else if (kind === "sheet") sheet(item);
    else if (kind === "rule_area") { for (const p of item.slice(1)) if (typeof p !== "string") pen.shape(p, still, GONE); } else if (["image", "table"].includes(kind)) plan.left++;
    else pen.shape(item, still, NOTE);
    plan.end();
  });
  const over = plan.layer("dots", { colour: WIRE });
  for (const item of dots) { const d = num(list(item, "diameter"), 1, 0) || 0.9144; over.area([circle(...xy(list(item, "at")), d / 2)], { colour: colourIn(item) }); plan.end(); }
  page();
  return { plan, sheets, ground: GROUND, page: paper, count: placed };
}
// a text in lines no wider than its box
function wrapped(said, wide, size) {
  if (!(wide > 0) || said.length > 20_000) return said;
  return said.split("\n").flatMap((line) => {
    const out = [];
    let now = "";
    for (const w of line.split(" ")) { const next = now ? `${now} ${w}` : w; if (now && extent(next, size)[0] > wide) { out.push(now); now = w; } else now = next; }
    return [...out, now];
  }).join("\n");
}

// A library: every symbol in a place of its own, by name. `also` are the names
// in the other of two libraries, so that both lay theirs out alike
export function namesIn(bytes) { const out = []; sexp(bytes, ["kicad_symbol_lib"], (item) => { if (item[0] === "symbol") out.push(word(item, 1)); }); return out; }
export function symbols(bytes, also = []) {
  const plan = new Plan(), libs = new Map();
  sexp(bytes, ["kicad_symbol_lib"], (item) => { if (item[0] === "symbol") libs.set(word(item, 1), item); });
  const pen = pens(plan), order = [...new Set([...libs.keys(), ...also])].sort((a, b) => a.localeCompare(b, "en", { numeric: true })), across = Math.ceil(Math.sqrt(order.length * 1.4)), found = [];
  // one is drawn from another: what it adds, over what it is made of
  const whole = (item, deep = 0) => { const from = word(list(item, "extends"), 1), base = from && deep < 8 ? libs.get(from) : null; return base ? [...whole(base, deep + 1).filter((v) => typeof v === "string" || v[0] !== "property"), ...lists(item, "property")] : item; };
  const cells = order.map((name) => {
    const item = libs.get(name);
    if (!item) return null;
    const lib = whole(item), units = Math.min(64, unitsOf(lib)), parts = [];
    for (let u = 1; u <= units; u++) { const p = new Plan(plan); pens(p).symbol(lib, flip, u, 1); parts.push(Number.isFinite(p.box[0]) ? p.box : [-2, -2, 2, 2]); }
    return { name, lib, parts, w: parts.reduce((n, b) => n + b[2] - b[0] + 5, 0), h: Math.max(...parts.map((b) => b[3] - b[1])) + 10 };
  });
  let y = 0;
  for (let row = 0; row * across < order.length; row++) {
    const here = cells.slice(row * across, (row + 1) * across), high = Math.max(14, ...here.map((c) => c?.h ?? 0));
    let x = 0;
    here.forEach((c, i) => {
      const name = order[row * across + i], wide = Math.max(12, c?.w ?? 0, extent(name, [1.27, 1.27])[0] + 4);
      if (c) {
        let left = x + (wide - c.w) / 2 + 2.5;
        c.parts.forEach((b, u) => { pen.symbol(c.lib, within(at(left - b[0], y + 6 + (high - 10 - (b[3] - b[1])) / 2 - b[1]), flip), u + 1, 1); left += b[2] - b[0] + 5; });
        text(pen.front, name, { t: at(x + wide / 2, y + 2.5), size: [1.27, 1.27], width: THIN, colour: NAME });
        plan.end();
        found.push({ name, box: [x, y, x + wide, y + high] });
      }
      x += wide + 4;
    });
    y += high + 4;
  }
  return { plan, found, ground: GROUND, count: libs.size };
}
