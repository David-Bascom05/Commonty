// A KiCad board or footprint (.kicad_pcb, .kicad_mod) as a plan. Written from
// the format KiCad documents and from what it draws of files made for this;
// none of its code, and its look by its colours only.
"use strict";

import { flag, list, lists, num, points, sexp, word, xy } from "./sexp.js";
import { Plan, arc, at, box, circle, curve, dashed, extent, put, rounded, still, text, through, within } from "./plan.js";

const COPPER = ["#7fc87f", "#ce7d2c", "#4fcbcb", "#db628b", "#a7a5c6", "#28ccd9", "#e8b2a7"];
const COLOURS = { "F.Cu": "#c83434", "B.Cu": "#4d7fc4", "F.Mask": "#d864ff", "B.Mask": "#02ffee", "F.SilkS": "#f2eda1", "B.SilkS": "#e8b2a7", "F.Adhes": "#840084", "B.Adhes": "#000084", "F.Paste": "#b4a09a", "B.Paste": "#00c2c2", "Dwgs.User": "#c2c2c2", "Cmts.User": "#5994dc", "Eco1.User": "#b4dbd2", "Eco2.User": "#d8c852", "Edge.Cuts": "#d0d2cd", Margin: "#ff26e2", "F.CrtYd": "#ff26e2", "B.CrtYd": "#26e9ff", "F.Fab": "#afafaf", "B.Fab": "#585d84" };
const USER = ["#c2c2c2", "#5994dc", "#b4dbd2", "#d8c852"];
const LABELS = { "F.SilkS": "F.Silkscreen", "B.SilkS": "B.Silkscreen", "F.Adhes": "F.Adhesive", "B.Adhes": "B.Adhesive", "F.CrtYd": "F.Courtyard", "B.CrtYd": "B.Courtyard", "Dwgs.User": "User.Drawings", "Cmts.User": "User.Comments", "Eco1.User": "User.Eco1", "Eco2.User": "User.Eco2" };
const OLD = { "F.Silkscreen": "F.SilkS", "B.Silkscreen": "B.SilkS", "F.Adhesive": "F.Adhes", "B.Adhesive": "B.Adhes", "F.Courtyard": "F.CrtYd", "B.Courtyard": "B.CrtYd" };
export const GROUND = "#001023";
const GOLD = "#e3b72e", HOLE = "#c2c200", BARE = "#1ac4d2", VIA = "#ececec";
const VIAS = { blind: "#bb9726", buried: "#bb9726", micro: "#008484" };
const inner = (n) => Number(/^In(\d+)\.Cu$/.exec(n)?.[1] ?? 0);
function colourOf(n) {
  if (COLOURS[n]) return COLOURS[n];
  if (inner(n)) return COPPER[(inner(n) - 1) % COPPER.length];
  const user = /^User\.(\d+)$/.exec(n);
  return user ? USER[(user[1] - 1) % USER.length] : "#c2c2c2";
}
// from the far side to the near one
const BACK = ["B.Fab", "B.CrtYd", "B.Adhes", "B.Paste", "B.Mask", "B.SilkS", "B.Cu"], FRONT = ["F.Adhes", "F.Paste", "F.Mask", "F.Cu", "F.SilkS", "F.Fab", "F.CrtYd"];
const FACE = { "F.Mask": 0.4, "B.Mask": 0.4, "F.Paste": 0.9, "B.Paste": 0.9 };
const DASH = { dash: [11, 5], dot: [0.2, 5], dash_dot: [11, 5, 0.2, 5], dash_dot_dot: [11, 5, 0.2, 5, 0.2, 5] };

export function board(bytes) {
  const plan = new Plan(), nets = new Map(), about = { layers: [] };
  let known = [], copper = ["F.Cu", "B.Cu"], margin = 0, made = false, alone = null;

  // the layers in the order they are drawn, once it is known which there are
  function lay() {
    if (made) return;
    made = true;
    const names = known.map((l) => l.name);
    if (!names.length) names.push(...BACK, ...FRONT, "Edge.Cuts", "Dwgs.User", "Cmts.User");
    const ins = names.filter(inner).sort((a, b) => inner(b) - inner(a)), rest = names.filter((n) => !BACK.includes(n) && !FRONT.includes(n) && !inner(n) && n !== "Edge.Cuts").reverse();
    copper = ["F.Cu", ...[...ins].reverse(), "B.Cu"].filter((n) => names.includes(n));
    for (const n of [...BACK, ...ins, ...FRONT, ...rest, "Edge.Cuts"]) {
      if (!names.includes(n)) continue;
      const own = known.find((l) => l.name === n)?.own, look = { colour: colourOf(n), clear: FACE[n] ?? 1, label: own || LABELS[n] || n };
      if (n.endsWith(".Cu")) plan.layer(`${n} zones`, { ...look, of: [n], clear: 0.6, side: true });
      plan.layer(n, look);
      about.layers.push({ name: n, label: look.label, colour: look.colour });
      if (n === "B.Cu") plan.layer("words behind", { colour: "#ffffff", of: ["B.Cu"], least: 6, side: true, clear: 0.6 });
      if (n === "F.Cu") {
        plan.layer("pads", { colour: GOLD, of: copper, side: true });
        plan.layer("vias", { colour: VIA, of: copper, side: true });
        plan.layer("holes", { colour: GROUND, of: copper, side: true });
        // what a pad is called goes with the copper it is on; too small to read, it is left out
        plan.layer("words", { colour: "#ffffff", of: copper, least: 6, side: true, clear: 0.9 });
        plan.layer("words front", { colour: "#ffffff", of: ["F.Cu"], least: 6, side: true, clear: 0.9 });
      }
    }
    about.layers.reverse();
  }
  // the layers an item names: *.Cu, F&B.Cu and the like stand for several
  function on(names) {
    lay();
    const out = new Set();
    for (const given of names) {
      const n = OLD[given] ?? given;
      if (n.startsWith("*.")) for (const l of plan.layers) { if (!l.side && l.name.endsWith(n.slice(1))) out.add(l); } else if (n.startsWith("F&B.")) for (const s of ["F", "B"]) { const l = plan.byName.get(`${s}${n.slice(3)}`); if (l) out.add(l); } else {
        let l = plan.byName.get(n);
        if (!l && /^[\w.&* -]{1,40}$/.test(n) && !/^(pads|vias|holes|words|words front|words behind)$| zones$/.test(n) && about.layers.length < 200) { l = plan.layer(n, { colour: colourOf(n), label: LABELS[n] ?? n }); about.layers.unshift({ name: n, label: l.label, colour: l.colour }); }
        if (l) out.add(l);
      }
    }
    return [...out];
  }
  const layersOf = (item) => { const l = list(item, "layer") ?? list(item, "layers"); return l ? on(l.slice(1).filter((v) => typeof v === "string")) : []; };
  const strokeOf = (item) => { const s = list(item, "stroke"); return { width: Math.max(0, num(s ? list(s, "width") : list(item, "width"), 1, 0)), type: word(s && list(s, "type")) }; };
  const filled = (item) => { const f = list(item, "fill"); return f ? !["none", "no"].includes(word(f, 1, typeof f[1] === "string" ? f[1] : word(list(f, "type"), 1, "none"))) : false; };
  // points with arcs among them
  const outline = (item) => points(item).flatMap((p) => (p[0] === "arc" ? through(xy(list(p, "start")), xy(list(p, "mid")), xy(list(p, "end"))) : xy(p)));
  function drawn(layers, pts, item, t, whole) {
    const { width, type } = strokeOf(item), fill = whole && filled(item);
    const ring = whole ? [...pts, pts[0], pts[1]] : pts;
    for (const l of layers) {
      if (fill) l.area([pts], { t, edge: width });
      if (!fill || !width) for (const s of DASH[type] ? dashed(ring, DASH[type].map((d) => Math.max(0.01, d * (width || 0.1)))) : [ring]) l.line(s, width, { t });
    }
  }
  // arcs were once a centre, a start and an angle
  function arcOf(item) {
    const mid = list(item, "mid");
    if (mid) return through(xy(list(item, "start")), xy(mid), xy(list(item, "end")));
    const [cx, cy] = xy(list(item, "start")), [sx, sy] = xy(list(item, "end"));
    return arc(cx, cy, Math.hypot(sx - cx, sy - cy), Math.atan2(sy - cy, sx - cx), (num(list(item, "angle")) * Math.PI) / 180);
  }
  function shape(item, t, layers = layersOf(item)) {
    const kind = item[0].replace(/^(gr|fp)_/, "");
    if (kind === "line") drawn(layers, [...xy(list(item, "start")), ...xy(list(item, "end"))], item, t);
    else if (kind === "rect") { const [a, b] = xy(list(item, "start")), [c, d] = xy(list(item, "end")); drawn(layers, [a, b, c, b, c, d, a, d], item, t, true); } else if (kind === "circle") { const [x, y] = xy(list(item, "center")), [a, b] = xy(list(item, "end")); drawn(layers, circle(x, y, Math.hypot(a - x, b - y)), item, t, true); } else if (kind === "arc") drawn(layers, arcOf(item), item, t);
    else if (kind === "poly") { const p = outline(item); if (p.length > 3) drawn(layers, p, list(item, "fill") ? item : [...item, ["fill", "yes"]], t, true); } else if (kind === "curve") { const p = points(item).map((v) => xy(v)); if (p.length === 4) drawn(layers, curve(...p), item, t); } else return false;
    return true;
  }
  // `t` is where the item's own place is counted from; a text's turn is the page's
  function words(item, said, t, turn = 0) {
    const effects = list(item, "effects"), font = effects && list(effects, "font");
    if (!said || flag(item, "hide") || (effects && flag(effects, "hide"))) return;
    const place = list(item, "at"), [x, y] = put(t, ...(place ? xy(place) : xy(list(item, "start")))), size = font && list(font, "size"), high = num(size, 1, 1), wide = num(size, 2, high);
    let degrees = num(place, 3, num(list(item, "angle"), 1, 0));
    const how = list(effects ?? [], "justify") ?? [], flip = how.includes("mirror");
    let side = how.includes("left") ? "left" : how.includes("right") ? "right" : "center", v = how.includes("top") ? "top" : how.includes("bottom") ? "bottom" : "center";
    // a footprint's text is never upside down, unless it says so
    if (turn !== null) {
      const d = ((degrees % 360) + 360) % 360;
      if (d > 90 && d <= 270) { degrees = d - 180; side = { left: "right", right: "left", center: "center" }[side]; v = { top: "bottom", bottom: "top", center: "center" }[v]; }
    }
    const bold = font && flag(font, "bold"), width = num(font && list(font, "thickness"), 1, high * (bold ? 0.2 : 0.15));
    for (const l of layersOf(item)) text(l, said, { t: at(x, y, degrees, flip ? -1 : 1), size: [Math.abs(wide), Math.abs(high)], width: Math.min(width, high / 3), h: side, v, slant: font && flag(font, "italic") ? 0.125 : 0 });
  }
  const filledIn = (said, about_) => said.replace(/\$\{([^{}]{1,60})\}/g, (all, k) => about_[k.toUpperCase()] ?? about_[k] ?? all);

  function padShape(pad) {
    const kind = word(pad, 3), [w, h] = xy(list(pad, "size")).map(Math.abs), drill = list(pad, "drill"), off = drill && list(drill, "offset"), [ox, oy] = off ? xy(off) : [0, 0];
    const small = Math.min(w, h), moved = (r) => r.map((v, i) => v + (i % 2 ? oy : ox));
    let rings = [box(w, h)], edge = 0, own = [];
    if (kind === "circle") rings = [circle(0, 0, w / 2)];
    else if (kind === "oval") rings = [rounded(w, h, small / 2)];
    else if (kind === "roundrect") {
      const cut = num(list(pad, "chamfer_ratio"), 1, 0) * small, which = list(pad, "chamfer") ?? [];
      rings = [rounded(w, h, Math.min(0.5, Math.abs(num(list(pad, "roundrect_rratio"), 1, 0.25))) * small, cut, ["top_left", "top_right", "bottom_right", "bottom_left"].map((c) => cut > 0 && which.includes(c)))];
    } else if (kind === "trapezoid") {
      const d = list(pad, "rect_delta"), [dy, dx] = d ? xy(d).map((v) => v / 2) : [0, 0];
      rings = [[-w / 2 - dx, h / 2 + dy, -w / 2 + dx, -h / 2 - dy, w / 2 - dx, -h / 2 + dy, w / 2 + dx, h / 2 - dy]];
    } else if (kind === "custom") {
      const o = list(pad, "options");
      if (word(o && list(o, "anchor")) === "circle") rings = [circle(0, 0, small / 2)];
      own = (list(pad, "primitives") ?? []).slice(1).filter((p) => typeof p !== "string");
    }
    return { rings: rings.map(moved), edge, own, w, h, ox, oy };
  }
  function pad(item, fp) {
    const place = list(item, "at"), [x, y] = put(fp, ...xy(place)), degrees = num(place, 3, 0), t = at(x, y, degrees), kind = word(item, 2), said = word(item, 1);
    const { rings, own, w, h, ox, oy } = padShape(item), drill = list(item, "drill"), layers = layersOf(item);
    const through_ = kind === "thru_hole" || kind === "np_thru_hole", bare = kind === "np_thru_hole";
    const grow = num(list(item, "solder_mask_margin"), 1, margin);
    // a pad without copper about its hole is its hole
    let dw = 0, dh = 0;
    if (drill) { const oval = drill.includes("oval"); dw = Math.abs(num(drill, oval ? 2 : 1, 0)); dh = Math.abs(num(drill, oval ? 3 : 1, dw)); if (!oval) dh = dw; }
    const bald = bare && w <= dw + 1e-6 && h <= dh + 1e-6;
    const faces = layers.filter((l) => !l.name.endsWith(".Cu")), coppers = layers.filter((l) => l.name.endsWith(".Cu"));
    const to = through_ && !bald && coppers.length ? [plan.layer("pads"), ...faces] : [...(bald ? [] : coppers), ...faces];
    for (const l of to) {
      const mask = l.name.endsWith(".Mask") && grow > 0 ? grow * 2 : 0;
      l.area(rings, { t, edge: mask });
      for (const p of own) shape(p, t, [l]);
    }
    if (dw > 0) plan.layer("holes").area([rounded(dw, dh, Math.min(dw, dh) / 2)], { t, colour: bare ? BARE : HOLE });
    // its number, and its net under it, along its longer side
    const net = list(item, "net"), name = (net && (word(net, 2) || nets.get(word(net)) || (Number.isNaN(Number(word(net))) ? word(net) : ""))) || "";
    const short = name.split("/").pop(), rows = [said, short].filter(Boolean);
    if (rows.length && layers.length) {
      const tall = h > w * 1.3, [long, high] = tall ? [h, w] : [w, h], flat = ((((degrees + (tall ? 90 : 0)) % 180) + 180) % 180), upright = flat > 90 ? flat - 180 : flat;
      const [cx, cy] = put(t, ox, oy), each = high / (rows.length === 2 ? 3.4 : 1.7), front = layers.some((l) => l.name[0] === "F"), to = (!through_ && plan.byName.get(front ? "words front" : "words behind")) || plan.layer("words");
      rows.forEach((r, i) => {
        const size = Math.min(each, (long * 0.85) / extent(r, [1, 1])[0]);
        text(to, r, { t: within(at(cx, cy, upright), [1, 0, 0, 1, 0, rows.length === 2 ? (i ? 1 : -1) * high * 0.22 : 0]), size: [size, size], width: size * 0.12 });
      });
    }
    plan.end();
  }

  function footprint(item) {
    const place = list(item, "at"), degrees = num(place, 3, 0), t = place ? at(...xy(place), degrees) : still;
    const about_ = {};
    for (const p of lists(item, "property")) about_[word(p, 1).toUpperCase()] = word(p, 2);
    for (const p of lists(item, "fp_text")) if (["reference", "value"].includes(word(p, 1))) about_[word(p, 1).toUpperCase()] ??= word(p, 2);
    for (const k of Object.keys(about_)) about_[k] = filledIn(about_[k], { ...about_, [k]: "" });
    for (let i = 1; i < item.length; i++) {
      const p = item[i];
      if (typeof p === "string") continue;
      const loose = flag(p, "unlocked") ? null : 0;
      if (p[0] === "pad") pad(p, t);
      else if (p[0] === "property") { if (list(p, "at") && list(p, "layer")) words(p, filledIn(word(p, 2), about_), t, loose); } else if (p[0] === "fp_text") words(p, filledIn(word(p, 2), about_), t, loose);
      else if (p[0] === "fp_text_box") textBox(p, t, about_);
      else if (p[0] === "zone") zone(p);
      else if (p[0] === "dimension") dimension(p, t);
      else if (p[0] === "image") plan.left++;
      else if (/^fp_/.test(p[0]) && !shape(p, t)) plan.left++;
      plan.end();
    }
    return about_;
  }
  function textBox(item, t, about_ = {}) {
    const s = list(item, "start"), pts = s ? (() => { const [a, b] = xy(s), [c, d] = xy(list(item, "end")); return [a, b, c, b, c, d, a, d]; })() : outline(item);
    if (pts.length < 8) return;
    if (flag(item, "border")) drawn(layersOf(item), pts, item, t, true);
    const how = list(list(item, "effects") ?? [], "justify") ?? [], in_ = num(list(item, "margins"), 1, 0.5);
    const lx = Math.min(pts[0], pts[4]) + in_, rx = Math.max(pts[0], pts[4]) - in_, ty = Math.min(pts[1], pts[5]) + in_, by = Math.max(pts[1], pts[5]) - in_;
    words([...item, ["at", String(how.includes("left") ? lx : how.includes("right") ? rx : (lx + rx) / 2), String(how.includes("top") ? ty : how.includes("bottom") ? by : (ty + by) / 2), word(list(item, "angle"), 1, "0")]], filledIn(word(item, 1), about_), t, null);
  }
  function zone(item) {
    const fills = lists(item, "filled_polygon"), least = num(list(item, "min_thickness"), 1, 0.25), old = word(list(item, "filled_areas_thickness"), 1, "yes") !== "no" && !list(item, "uuid") && list(item, "tstamp");
    const own = layersOf(item);
    for (const f of fills) {
      const p = outline(f);
      const to = list(f, "layer") ? layersOf(f) : own;
      if (p.length > 5) for (const l of to) (plan.byName.get(`${l.name} zones`) ?? l).area([p], { edge: old ? least : 0 });
      plan.end();
    }
    const keep = Boolean(list(item, "keepout"));
    for (const p of lists(item, "polygon")) {
      const o = outline(p);
      if (o.length > 5) for (const l of own) { l.line([...o, o[0], o[1]], 0); if (keep || !fills.length) hatched(l, o); }
    }
    plan.end();
  }
  // short strokes inside an outline that has no copper in it
  function hatched(l, o) {
    for (let i = 0; i + 1 < o.length; i += 2) {
      const x = o[i], y = o[i + 1], dx = o[(i + 2) % o.length] - x, dy = o[(i + 3) % o.length] - y, far = Math.hypot(dx, dy), n = Math.min(2000, Math.floor(far / 0.5));
      for (let k = 1; k <= n; k++) { const a = (k * 0.5) / far; l.line([x + dx * a, y + dy * a, x + dx * a - (dy / far) * 0.3 + (dx / far) * 0.3, y + dy * a + (dx / far) * 0.3 + (dy / far) * 0.3], 0); }
    }
  }
  function via(item) {
    const [x, y] = xy(list(item, "at")), d = Math.abs(num(list(item, "size"), 1, 0.6)), hole = Math.abs(num(list(item, "drill"), 1, 0)), kind = ["blind", "buried", "micro"].find((k) => item[1] === k);
    plan.layer("vias").area([circle(x, y, d / 2)], { colour: VIAS[kind] });
    if (hole) plan.layer("holes").area([circle(x, y, Math.min(hole, d) / 2)], { colour: GOLD });
  }
  function dimension(item, t) {
    const layers = layersOf(item), said = list(item, "gr_text") ?? list(item, "fp_text");
    // since KiCad 6 by its rules, before that by its lines
    const old = item.filter((v) => typeof v !== "string" && /^(feature|crossbar|arrow)/.test(v[0]));
    if (old.length) { for (const o of old) { const p = outline(o); if (p.length > 3) for (const l of layers) l.line(p, num(list(item, "width"), 1, 0.15), { t }); } } else {
      const kind = word(list(item, "type"), 1, "aligned"), p = points(item).map((v) => xy(v)), style = list(item, "style") ?? [], width = num(list(style, "thickness"), 1, 0.1), tip = num(list(style, "arrow_length"), 1, 1.27);
      if (p.length < 2) { plan.left++; return; }
      const [[ax, ay], [bx, by]] = p, line = (...v) => { for (const l of layers) l.line(v, width, { t }); };
      const arrow = (x, y, dx, dy) => { const f = Math.hypot(dx, dy) || 1; for (const s of [-1, 1]) { const c = Math.cos(0.48), n = Math.sin(0.48) * s; line(x, y, x + ((dx * c - dy * n) / f) * tip, y + ((dx * n + dy * c) / f) * tip); } };
      if (kind === "aligned" || kind === "orthogonal") {
        const high = num(list(item, "height"), 1, 0), stand = num(list(item, "orientation"), 1, 0) === 1, gap = num(list(style, "extension_offset"), 1, 0.5), past = num(list(style, "extension_height"), 1, 0.58);
        const far = Math.hypot(bx - ax, by - ay) || 1, [nx, ny] = kind === "aligned" ? [-(by - ay) / far, (bx - ax) / far] : stand ? [1, 0] : [0, 1];
        const a = [ax + nx * high, ay + ny * high], b = kind === "aligned" ? [bx + nx * high, by + ny * high] : stand ? [a[0], by] : [bx, a[1]], s = Math.sign(high) || 1;
        for (const [[x, y], [u, v]] of [[[ax, ay], a], [[bx, by], b]]) { const ex = u - x, ey = v - y, g = Math.sign(ex * nx + ey * ny) || s; line(x + nx * gap * g, y + ny * gap * g, u + nx * past * g, v + ny * past * g); }
        line(...a, ...b); arrow(...a, b[0] - a[0], b[1] - a[1]); arrow(...b, a[0] - b[0], a[1] - b[1]);
      } else if (kind === "center") { line(2 * ax - bx, 2 * ay - by, bx, by); line(ax + (by - ay), ay - (bx - ax), ax - (by - ay), ay + (bx - ax)); } else { line(ax, ay, bx, by); arrow(...(kind === "radial" ? [bx, by, ax - bx, ay - by] : [ax, ay, bx - ax, by - ay])); }
    }
    if (said) words(said, word(said, 1), t, null);
  }

  const title = {};
  sexp(bytes, ["kicad_pcb", "footprint", "module"], (item) => {
    const kind = item[0];
    if (kind === "layers" && item.some((v) => Array.isArray(v))) {
      // (0 "F.Cu" signal "its own name")
      if (!made) known = item.slice(1).filter((v) => typeof v !== "string").map((v) => ({ name: OLD[word(v, 1)] ?? word(v, 1), own: word(v, 3) })).filter((l) => l.name).slice(0, 200);
    } else if (kind === "setup") margin = Math.max(0, num(list(item, "pad_to_mask_clearance"), 1, 0));
    else if (kind === "net") nets.set(word(item, 1), word(item, 2));
    else if (kind === "title_block") for (const v of item.slice(1)) { if (typeof v !== "string") title[v[0]] = word(v, 1); } else if (kind === "segment") for (const l of layersOf(item)) l.line([...xy(list(item, "start")), ...xy(list(item, "end"))], num(list(item, "width"), 1, 0.2));
    else if (kind === "arc") for (const l of layersOf(item)) l.line(arcOf(item), num(list(item, "width"), 1, 0.2));
    else if (kind === "via") { lay(); via(item); } else if (kind === "zone") zone(item);
    else if ((kind === "footprint" || kind === "module") && list(item, "layer")) { lay(); footprint(item); } else if (kind === "gr_text") words(item, filledIn(word(item, 1), title), still, null);
    else if (kind === "gr_text_box") textBox(item, still, title);
    else if (kind === "dimension") dimension(item, still);
    else if (kind === "target") { const [x, y] = xy(list(item, "at")), r = num(list(item, "size"), 1, 5) / 2, w = num(list(item, "width"), 1, 0.15); for (const l of layersOf(item)) { l.line([x - r, y, x + r, y], w); l.line([x, y - r, x, y + r], w); const c = circle(x, y, r / 2); l.line([...c, c[0], c[1]], w); } } else if (/^gr_/.test(kind)) { if (!shape(item, still)) plan.left++; } else if (["image", "table", "barcode"].includes(kind)) plan.left++;
    // a footprint alone in its file: its items are the file's
    else if (/^fp_|^pad$|^property$/.test(kind)) (alone ??= ["footprint", ""]).push(item);
    plan.end();
  });
  lay();
  if (alone) footprint(alone);
  const used = new Set(plan.layers.filter((l) => l.from.n).flatMap((l) => (l.side ? [] : l.of)));
  for (const l of plan.layers) if (l.from.n && / zones$/.test(l.name)) used.add(l.of[0]);
  if (plan.layer("pads").from.n || plan.layer("vias").from.n) for (const n of ["F.Cu", "B.Cu"]) used.add(n);
  about.layers = about.layers.filter((l) => used.has(l.name));
  // a board is as large as its outline, along the middle of its line
  const edge = plan.byName.get("Edge.Cuts"), cut = [Infinity, Infinity, -Infinity, -Infinity];
  for (let i = 0; edge && i < edge.from.n; i++) for (let k = 0; k < 4; k++) { const v = edge.box.a[i * 4 + k] + ((k < 2 ? 1 : -1) * edge.width.a[i]) / 2; cut[k] = k < 2 ? Math.min(cut[k], v) : Math.max(cut[k], v); }
  return { plan, layers: about.layers, ground: GROUND, cut: Number.isFinite(cut[0]) ? cut : null };
}
