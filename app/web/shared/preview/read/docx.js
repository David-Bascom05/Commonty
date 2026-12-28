// Word's files (ECMA-376, WordprocessingML) as pages of blocks (paper.js). Its
// pages end where the document says so, or where Word ended them when it last
// saved it. No macro is run, nothing linked from outside is read.
"use strict";

import { Bad } from "./bytes.js";
import { DAMAGED, WITHIN, address, hex, named, ofType, on, opened, skipped, words } from "./office.js";
import { DEEPEST, Flow, Paper, counted, joined, lettering, sign, signs } from "./paper.js";
import { Tags } from "./xml.js";

const NAMES = ["p", "r", "t", "pPr", "rPr", "tbl", "tr", "tc", "tblPr", "trPr", "tcPr", "tblGrid", "gridCol", "tab", "br", "cr", "sym", "noBreakHyphen", "softHyphen", "hyperlink", "fldSimple", "fldChar", "instrText", "bookmarkStart",
  "drawing", "pict", "object", "AlternateContent", "Choice", "Fallback", "sdt", "sdtContent", "smartTag", "customXml", "ins", "moveTo", "del", "moveFrom", "lastRenderedPageBreak", "footnoteReference", "endnoteReference", "footnoteRef", "endnoteRef", "commentReference",
  "sectPr", "oMath", "oMathPara", "altChunk", "pStyle", "rStyle", "tblStyle", "numPr", "ilvl", "numId", "jc", "ind", "spacing", "contextualSpacing", "shd", "pBdr", "top", "bottom", "left", "right", "start", "end", "insideH", "insideV", "pageBreakBefore", "bidi", "outlineLvl", "tabs",
  "b", "i", "u", "strike", "dstrike", "color", "highlight", "sz", "vertAlign", "caps", "smallCaps", "vanish", "rFonts", "tblBorders", "tcBorders", "tblLook", "tblInd", "tblHeader", "trHeight", "gridBefore", "gridSpan", "vMerge", "vAlign", "bidiVisual",
  "blip", "srcRect", "extent", "ext", "docPr", "align", "positionH", "chart", "relIds", "txbxContent", "wsp", "pic", "imagedata", "shape", "rect", "group", "pgSz", "pgMar", "headerReference", "footerReference", "titlePg", "type", "body", "document", "ptab", "dirty",
  "style", "styles", "docDefaults", "rPrDefault", "pPrDefault", "basedOn", "name", "tblStylePr", "num", "abstractNum", "abstractNumId", "lvl", "lvlOverride", "startOverride", "numFmt", "lvlText", "lvlRestart", "isLgl", "numStyleLink", "styleLink", "suff", "footnote", "endnote", "hdr", "ftr", "evenAndOddHeaders", "tblCellMar"];
const px = (twips) => (Number.isFinite(twips) ? Math.max(-3000, Math.min(3000, Math.round(twips / 1.5) / 10)) : undefined);
const MARKS = { yellow: "#ffff00", green: "#00ff00", cyan: "#00ffff", magenta: "#ff00ff", blue: "#0000ff", red: "#ff0000", darkBlue: "#000080", darkCyan: "#008080", darkGreen: "#008000", darkMagenta: "#800080", darkRed: "#800000", darkYellow: "#808000", darkGray: "#808080", lightGray: "#c0c0c0", black: "#000000", white: "#ffffff" };
const EMU = 9525;

// what is directly in the tag just read: `f(name)` answers true where it went past the end of it
function kids(t, f) {
  if (t.empty) return;
  // (each file has a reader of its own, which ends with the first thing that is wrong)
  t.deep = (t.deep ?? 0) + 1;
  if (t.deep > 250) throw new Bad("This document is nested too deeply to be shown here.");
  for (;;) {
    if (!t.next()) throw new Bad(DAMAGED);
    if (t.close) { t.deep--; return; }
    if (!f(t.name)) skipped(t);
  }
}
const val = (t) => t.text("val");
const has = (...lists) => Object.assign({}, ...lists);

function edges(t, o, to) {
  kids(t, (n) => {
    const side = { start: "left", end: "right" }[n] ?? n;
    if (!["left", "right", "top", "bottom", "insideH", "insideV"].includes(side)) return false;
    const how = val(t), wide = Math.max(1, Math.min(6, Math.round((t.num("sz") || 4) / 6)));
    o[to(side)] = !how || how === "nil" || how === "none" ? null : [how === "double" ? Math.max(3, wide) : wide, how === "double" ? "double" : /dot/i.test(how) && !/dash/i.test(how) ? "dotted" : /dash/i.test(how) ? "dashed" : "solid", hex(t.text("color")) ?? "#000000"];
    return false;
  });
}
const shade = (t) => { const fill = hex(t.text("fill")), how = val(t); return how === "solid" ? hex(t.text("color")) ?? "#000000" : fill; };

class Word {
  constructor(paper) { Object.assign(this, { paper, styles: new Map(), base: { p: {}, r: {} }, nums: new Map(), abstracts: new Map(), counts: new Map(), made: new Map(), fonts: {}, notes: { foot: new Map(), end: new Map() }, ends: [], noted: 0, usual: null }); }

  letters(t) {
    const o = {};
    kids(t, (n) => {
      switch (n) {
        case "rStyle": o.style = val(t); break;
        case "b": o.bold = on(t); break;
        case "i": o.italic = on(t); break;
        case "u": o.under = val(t) !== null && val(t) !== "none"; break;
        case "strike": case "dstrike": o.struck = on(t); break;
        case "color": o.colour = val(t) === "auto" ? null : hex(val(t)); break;
        case "highlight": o.mark = MARKS[val(t)] ?? null; break;
        case "shd": o.mark ??= shade(t); break;
        case "sz": { const s = t.num("val") / 2; if (s > 0) o.size = Math.min(400, s); break; }
        case "vertAlign": o.place = { superscript: "super", subscript: "sub" }[val(t)] ?? null; break;
        case "caps": o.caps = on(t); break;
        case "smallCaps": o.small = on(t); break;
        case "vanish": o.hidden = on(t); break;
        case "rFonts": { const th = t.text("asciiTheme"), f = (th && this.fonts[/^major/.test(th) ? "major" : "minor"]) ?? t.text("ascii") ?? t.text("hAnsi"); if (f) o.font = f; break; }
        default:
      }
      return false;
    });
    return o;
  }

  paragraph(t) {
    const o = {};
    kids(t, (n) => {
      switch (n) {
        case "pStyle": o.style = val(t); break;
        case "rPr": o.letters = this.letters(t); return true;
        case "numPr": kids(t, (k) => { if (k === "ilvl") o.level = t.num("val"); else if (k === "numId") o.list = val(t); return false; }); return true;
        case "jc": o.across = { center: "center", right: "right", end: "right", both: "justify", distribute: "justify" }[val(t)] ?? "left"; break;
        case "ind": {
          const l = t.num("left"), s = t.num("start"), r = t.num("right"), e = t.num("end"), h = t.num("hanging"), f = t.num("firstLine");
          if (l === l || s === s) o.left = px(l === l ? l : s);
          if (r === r || e === e) o.right = px(r === r ? r : e);
          if (h > 0) o.first = -px(h); else if (h === 0 || f === f) o.first = px(f || 0);
          break;
        }
        case "spacing": {
          const a = t.num("before"), b = t.num("after"), line = t.num("line"), rule = t.text("lineRule");
          if (a >= 0) o.above = px(a);
          if (b >= 0) o.below = px(b);
          if (t.attr("beforeAutospacing") >= 0 && on(t, "beforeAutospacing")) o.above = 18;
          if (t.attr("afterAutospacing") >= 0 && on(t, "afterAutospacing")) o.below = 18;
          if (line > 0) { o.line = rule === "exact" || rule === "atLeast" ? undefined : Math.min(6, line / 240); o.least = rule === "exact" || rule === "atLeast" ? px(line) : undefined; }
          break;
        }
        case "contextualSpacing": o.close = on(t); break;
        case "shd": o.ground = shade(t); break;
        case "pBdr": edges(t, o, (s) => `b-${s}`); return true;
        case "pageBreakBefore": o.page = on(t); break;
        case "bidi": o.rtl = on(t); break;
        case "outlineLvl": o.outline = t.num("val"); break;
        case "tabs": { const all = []; kids(t, (k) => { if (k === "tab" && val(t) !== "clear" && all.length < 60) all.push([val(t), t.text("leader")]); return false; }); o.stops = all; return true; }
        case "sectPr": o.section = this.section(t); return true;
        default:
      }
      return false;
    });
    return o;
  }

  section(t) {
    const o = { heads: {}, feet: {} };
    kids(t, (n) => {
      if (n === "pgSz") { o.wide = px(t.num("w")); o.high = px(t.num("h")); } else if (n === "pgMar") o.margins = ["top", "right", "bottom", "left"].map((k) => Math.max(0, Math.min(400, px(Math.abs(t.num(k))) ?? 96)));
      else if (n === "headerReference") o.heads[t.text("type") ?? "default"] = t.text("id"); else if (n === "footerReference") o.feet[t.text("type") ?? "default"] = t.text("id");
      else if (n === "titlePg") o.first = on(t);
      return false;
    });
    return o;
  }

  cellLook(t, o) {
    kids(t, (n) => {
      if (n === "shd") o.ground = shade(t); else if (n === "vAlign") o.down = { center: "center", bottom: "end" }[val(t)];
      else if (n === "gridSpan") o.columns = Math.max(1, Math.min(1000, t.num("val") || 1)); else if (n === "vMerge") o.goes = val(t) === "restart" ? "begins" : "on";
      else if (n === "tcBorders") { edges(t, o, (s) => `b-${s}`); return true; }
      return false;
    });
    return o;
  }
  tableLook(t) {
    const o = {};
    kids(t, (n) => {
      if (n === "tblStyle") o.style = val(t); else if (n === "jc") o.across = { center: "center", right: "right", end: "right" }[val(t)]; else if (n === "tblInd") o.left = px(t.num("w"));
      else if (n === "shd") o.ground = shade(t); else if (n === "tblBorders") { edges(t, o, (s) => `b-${s}`); return true; } else if (n === "tblLook") {
        const bits = parseInt(val(t) ?? "", 16), at = (key, bit, not) => { const said = t.text(key), v = said !== null ? said === "1" || said === "true" : Boolean(bits & bit); return not ? !v : v; };
        o.look = { firstRow: at("firstRow", 0x20), lastRow: at("lastRow", 0x40), firstCol: at("firstColumn", 0x80), lastCol: at("lastColumn", 0x100), rows: at("noHBand", 0x200, true), columns: at("noVBand", 0x400, true) };
      }
      return false;
    });
    return o;
  }

  readStyles(b) {
    const t = new Tags(b, NAMES);
    while (t.next()) {
      if (t.close) continue;
      if (t.name === "docDefaults") {
        kids(t, (n) => { if (n !== "rPrDefault" && n !== "pPrDefault") return false; kids(t, (k) => { if (k === "rPr") { this.base.r = this.letters(t); return true; } if (k === "pPr") { this.base.p = this.paragraph(t); return true; } return false; }); return true; });
      } else if (t.name === "style") {
        const id = t.text("styleId") ?? "", s = { type: t.text("type"), p: {}, r: {}, t: {}, c: {}, when: {} };
        if (t.attr("default") >= 0 && on(t, "default") && s.type === "paragraph") this.usual = id;
        if (this.styles.size > 50_000) throw new Bad(DAMAGED);
        this.styles.set(id, s);
        kids(t, (n) => {
          if (n === "name") s.name = val(t); else if (n === "basedOn") s.after = val(t);
          else if (n === "pPr") { s.p = this.paragraph(t); return true; } else if (n === "rPr") { s.r = this.letters(t); return true; } else if (n === "tblPr") { s.t = this.tableLook(t); return true; } else if (n === "tcPr") { this.cellLook(t, s.c); return true; } else if (n === "tblStylePr") {
            const w = s.when[t.text("type") ?? ""] = { p: {}, r: {}, c: {} };
            kids(t, (k) => { if (k === "pPr") { w.p = this.paragraph(t); return true; } if (k === "rPr") { w.r = this.letters(t); return true; } if (k === "tcPr") { this.cellLook(t, w.c); return true; } return false; });
            return true;
          }
          return false;
        });
      }
    }
  }
  // a style with all those it is based on
  style(id) {
    const had = this.made.get(id);
    if (had) return had;
    const line = [];
    for (let s = this.styles.get(id), n = 0; s && n < 32; s = s.after ? this.styles.get(s.after) : null, n++) line.push(s);
    line.reverse();
    const out = { p: has(...line.map((s) => s.p)), r: has(...line.map((s) => s.r)), t: has(...line.map((s) => s.t)), c: has(...line.map((s) => s.c)), when: {}, name: line[line.length - 1]?.name ?? "" };
    for (const s of line) for (const [k, w] of Object.entries(s.when)) { const had_ = out.when[k] ?? { p: {}, r: {}, c: {} }; out.when[k] = { p: has(had_.p, w.p), r: has(had_.r, w.r), c: has(had_.c, w.c) }; }
    this.made.set(id, out);
    return out;
  }

  readLists(b) {
    const t = new Tags(b, NAMES);
    const level = (to) => {
      const l = { start: 1, how: "decimal", text: "", p: {}, r: {} };
      to[Math.max(0, Math.min(8, t.num("ilvl") || 0))] = l;
      kids(t, (n) => {
        if (n === "start") l.start = t.num("val") || 0; else if (n === "numFmt") l.how = val(t) ?? "decimal"; else if (n === "lvlText") l.text = val(t) ?? ""; else if (n === "pStyle") l.style = val(t); else if (n === "isLgl") l.plain = on(t); else if (n === "lvlRestart") l.again = t.num("val");
        else if (n === "pPr") { l.p = this.paragraph(t); return true; } else if (n === "rPr") { l.r = this.letters(t); return true; }
        return false;
      });
    };
    while (t.next()) {
      if (t.close) continue;
      if (this.abstracts.size + this.nums.size > 50_000) throw new Bad(DAMAGED);
      if (t.name === "abstractNum") {
        const a = { levels: [] };
        this.abstracts.set(t.text("abstractNumId") ?? "", a);
        kids(t, (n) => { if (n === "lvl") { level(a.levels); return true; } if (n === "numStyleLink") a.as = val(t); return false; });
      } else if (t.name === "num") {
        const o = { of: null, own: [], starts: [] };
        this.nums.set(t.text("numId") ?? "", o);
        kids(t, (n) => {
          if (n === "abstractNumId") o.of = val(t);
          else if (n === "lvlOverride") { const at = Math.max(0, Math.min(8, t.num("ilvl") || 0)); kids(t, (k) => { if (k === "startOverride") o.starts[at] = t.num("val") || 0; else if (k === "lvl") { level(o.own); return true; } return false; }); return true; }
          return false;
        });
      }
    }
  }
  listOf(id) {
    const n = this.nums.get(id);
    if (!n) return null;
    let of = n.of, a = this.abstracts.get(of);
    if (a?.as && !a.levels.length) { const to = this.nums.get(this.style(a.as).p.list ?? ""); if (to) { of = to.of; a = this.abstracts.get(of); } }
    return a ? { n, of, level: (l) => n.own[l] ?? a.levels[l] } : null;
  }
  // the sign or number before a paragraph of a list, counted on
  mark(id, l) {
    const list = this.listOf(id), at = list?.level(l);
    if (!at) return null;
    const c = this.counts.get(list.of) ?? { now: [], begun: new Set() };
    this.counts.set(list.of, c);
    const first = list.n.starts[l] !== undefined && !c.begun.has(`${id} ${l}`);
    c.begun.add(`${id} ${l}`);
    c.now[l] = first ? list.n.starts[l] : c.now[l] === undefined ? at.start : c.now[l] + 1;
    for (let k = l + 1; k < 9; k++) if (list.level(k)?.again !== 0) c.now[k] = undefined;
    let text = "";
    if (at.how === "bullet") text = signs(at.r.font, at.text).map((s) => s ?? "•").join("");
    else if (at.how !== "none" || at.text) {
      let known = true;
      text = at.text.replace(/%([1-9])/g, (_, d) => { const k = d - 1, of = list.level(k), s = counted(c.now[k] ?? of?.start ?? 1, at.plain && k !== l ? "decimal" : of?.how ?? "decimal"); if (s === null) known = false; return s ?? ""; });
      if (!known) { this.paper.left.add("some list numbers"); text = ""; }
    }
    return { text: text.slice(0, 200), at };
  }

  // letters as they are shown: only what differs from plain ones
  look(...of) {
    const o = has(...of), l = {};
    for (const k of ["bold", "italic", "under", "struck", "caps", "small"]) if (o[k]) l[k] = true;
    if (o.colour && o.colour !== "#000000") l.colour = o.colour;
    if (o.mark) l.mark = o.mark;
    l.size = o.size ?? 10;
    if (o.place) l.place = o.place;
    const face = lettering(o.font ?? "Times New Roman");
    if (face) l.face = face;
    return this.paper.look(l);
  }

  // what a file of the package holds: blocks of the text itself, or of a part of it with names of its own
  part(b, names, end) {
    const t = new Tags(b, NAMES), flow = new Flow(this.paper);
    while (t.next()) if (!t.close && t.name === end) { this.blocks(t, { flow, names, fields: [], deep: 1, cell: null }); break; }
    return flow.blocks;
  }

  blocks(t, at) {
    if (at.deep > DEEPEST) throw new Bad("This document is nested too deeply to be shown here.");
    kids(t, (n) => this.block(t, n, at));
  }
  block(t, n, at) {
    switch (n) {
      case "p": this.words(t, at); return true;
      case "tbl": this.table(t, at); return true;
      case "sdt": kids(t, (k) => { if (k !== "sdtContent") return false; this.blocks(t, at); return true; }); return true;
      case "customXml": case "ins": case "moveTo": case "smartTag": this.blocks(t, at); return true;
      case "AlternateContent": this.either(t, () => this.blocks(t, at)); return true;
      case "del": case "moveFrom": this.paper.left.add("text deleted in tracked changes"); return false;
      case "altChunk": this.paper.left.add("documents put into this one"); return false;
      case "bookmarkStart": if (t.text("name")) (at.names_ ??= []).push(t.text("name").slice(0, 200)); return false;
      case "sectPr": if (at.flow.main) { this.paper.sections.push(this.section(t)); return true; } return false;
      default: return false;
    }
  }
  // two ways to say one thing: the first we can read, never both
  either(t, f) { let done = false; kids(t, (n) => { if (done || (n !== "Choice" && n !== "Fallback")) return false; done = true; f(); return true; }); }

  words(t, at) {
    const { paper } = this, { flow } = at;
    let own = {}, runs = [], block = null, base = null, inside = null;
    const names = at.names_ ?? [];
    at.names_ = undefined;
    const begin = () => {
      const id = own.style ?? this.usual, s = id === null || id === undefined ? { p: {}, r: {}, name: "" } : this.style(id);
      let list = own.list ?? s.p.list, level = own.level ?? s.p.level;
      if (list && level === undefined) { const all = this.listOf(list); level = 0; for (let l = 0; l < 9; l++) if (all?.level(l)?.style === id) level = l; }
      const mark = list && list !== "0" ? this.mark(list, Math.max(0, Math.min(8, level ?? 0))) : null;
      // the list's own place, but where the paragraph's style, which has the list too, says another
      const p = has(this.base.p, at.cell?.p, ...(own.list === undefined ? [mark?.at.p, s.p] : [s.p, mark?.at.p]), own);
      base = [this.base.r, at.cell?.r, s.r];
      const title = /^heading ([1-6])$/i.exec(s.name), deep = title ? Number(title[1]) : /^title$/i.test(s.name) ? 1 : p.outline >= 0 && p.outline < 6 ? p.outline + 1 : 0;
      block = { is: "p", kind: id ?? "" };
      for (const k of ["across", "left", "right", "first", "above", "below", "line", "least", "ground", "rtl", "close", "b-left", "b-right", "b-top", "b-bottom"]) if (p[k]) block[k] = p[k];
      if (deep) block.level = deep;
      const stops = (p.stops ?? []).map(([k]) => k), leads = (p.stops ?? []).some(([k, l]) => (k === "right" || k === "end") && l && l !== "none");
      if (stops.some((k) => k === "right" || k === "end")) block.stops = stops.includes("center") ? "three" : leads ? "dots" : "two";
      block.size = paper.looks[this.look(...base, own.letters)].size;
      if (mark?.text) block.mark = { text: mark.text, look: this.look(...base, own.letters, { ...mark.at.r, font: (mark.at.how !== "bullet" && mark.at.r.font) || has(...base, own.letters).font, under: false }) };
      if (names.length) block.names = names;
      if (p.page && flow.main && !flow.fresh) flow.turn(true);
    };
    const start = () => { if (!block) begin(); };
    const flush = (last) => {
      start();
      // what is left after a page's end, with nothing in it, is no line of its own
      if (last && block.on && !runs.length) return;
      flow.add({ ...block, runs });
      runs = [];
    };
    const put = (run) => { start(); paper.things.take(); if (inside) run.to = inside; if (run.text === undefined || run.text.trim() || run.note) flow.seen(); runs.push(run); };
    const turn = (hard) => {
      if (!flow.main) { if (!hard && flow.begun) flow.turn(false); else if (!hard) flow.first = true; return; }
      if (!hard && flow.fresh) { flow.turn(false); return; }
      if (runs.length || (hard && !block?.on)) flush(false);
      flow.turn(hard);
      const { mark, names: _, above, "b-top": __, ...more } = block ?? {};
      void mark; void _; void above; void __;
      if (block) block = { ...more, first: 0, on: true };
    };
    const hiding = () => at.fields.some((f) => f.of || f.hide);

    const field = (f) => {
      const [, what, more] = /^\s*(\w+)\s*([\s\S]*)$/.exec(f.text) ?? [];
      f.of = false;
      if (/^hyperlink$/i.test(what ?? "")) {
        const local = /\\l\s+"([^"]*)"/.exec(more), out = /^"([^"]*)"/.exec(more), to = address(out?.[1]);
        f.to = to ? { address: to } : local ? { name: local[1] } : null;
      } else if (/^(page|numpages)$/i.test(what ?? "")) { f.hide = true; f.said = what.toLowerCase(); }
    };
    const run = () => {
      let r = {}, look = null, font = null;
      const l = () => (look ??= this.look(...base, r.style ? this.style(r.style).r : null, r));
      const said = (s) => {
        if (!s || r.hidden || hiding()) return;
        start();
        font = has(...base, r.style ? this.style(r.style).r : null, r).font;
        const all = signs(font, s);
        if (all.includes(null)) paper.left.add("some signs");
        const text = paper.text(all.map((c) => c ?? "").join("")), last = runs[runs.length - 1], to = inside ?? at.fields.findLast((f) => f.to)?.to ?? null;
        if (last && last.text !== undefined && last.look === l() && (last.to ?? null) === to && !last.note) { last.text += text; if (text.trim()) flow.seen(); return; }
        put({ text, look: l(), ...(to ? { to } : {}) });
      };
      kids(t, (n) => {
        switch (n) {
          case "rPr": r = this.letters(t); start(); if (r.style || r.hidden === undefined) { const h = has(...base, r.style ? this.style(r.style).r : null, r).hidden; if (h) r.hidden = true; } return true;
          case "t": { if (t.empty) return true; const keep = t.text("space") === "preserve", s = words(t); said(keep ? s : s.trim()); return false; }
          case "tab": case "ptab": if (!hiding()) { start(); put({ tab: true }); } return false;
          case "br": { const how = t.text("type"); if (hiding()) return false; if (how === "page") turn(true); else { start(); put({ br: true }); } return false; }
          case "cr": start(); put({ br: true }); return false;
          case "noBreakHyphen": said("\u2011"); return false;
          case "softHyphen": said("\u00ad"); return false;
          case "sym": { const s = sign(t.text("font"), parseInt(t.text("char") ?? "", 16) || 0); if (s) { start(); put({ text: paper.text(s), look: l() }); } else paper.left.add("some signs"); return false; }
          case "lastRenderedPageBreak": turn(false); return false;
          case "instrText": { const f = at.fields[at.fields.length - 1]; if (f?.of && !t.empty && f.text.length < 5000) f.text += words(t); return false; }
          case "fldChar": {
            const how = t.text("fldCharType");
            if (how === "begin") { if (at.fields.length > 50) throw new Bad(DAMAGED); at.fields.push({ of: true, text: "", to: null }); } else if (how === "separate") { const f = at.fields[at.fields.length - 1]; if (f) { field(f); if (f.said && !at.fields.some((g) => g !== f && (g.of || g.hide))) { start(); put({ field: f.said, look: l() }); } } } else if (how === "end") { const f = at.fields.pop(); if (f?.of) { field(f); if (f.said && !hiding()) { start(); put({ field: f.said, look: l() }); } } }
            return false;
          }
          case "footnoteReference": case "endnoteReference": {
            const end = n[0] === "e", note = this.notes[end ? "end" : "foot"].get(t.text("id") ?? "");
            if (!note || this.noting) return false; // a note has no notes
            const no = ++this.noted;
            start();
            put({ text: String(no), note: no, look: this.look(...base, r, { place: "super" }) });
            const page = paper.pages[paper.pages.length - 1], one = { no, blocks: [] };
            this.noting = true;
            one.blocks = note();
            this.noting = false;
            if (end || !page) this.ends.push(one); else page.notes.push(one);
            return false;
          }
          case "commentReference": paper.left.add("comments"); return false;
          case "drawing": case "pict": start(); this.drawn(t, n, at, put); return true;
          case "object": paper.left.add("embedded objects"); return false;
          case "AlternateContent": this.either(t, () => kids(t, (k) => { if (k !== "drawing" && k !== "pict") return false; start(); this.drawn(t, k, at, put); return true; })); return true;
          default: return false;
        }
      });
    };
    const all = (n) => {
      switch (n) {
        case "pPr": own = this.paragraph(t); return true;
        case "r": start(); run(); return true;
        case "hyperlink": {
          const had = inside, id = t.text("id"), to = address(id === null ? null : at.names.get(id)?.address), name = t.text("anchor");
          inside = to ? { address: to } : name ? { name: name.slice(0, 200) } : inside;
          kids(t, all);
          inside = had;
          return true;
        }
        case "fldSimple": { const f = { of: false, text: t.text("instr") ?? "", to: null }; field(f); start(); if (f.said) put({ field: f.said, look: this.look(...base) }); at.fields.push(f); kids(t, all); at.fields.pop(); return true; }
        case "sdt": kids(t, (k) => { if (k !== "sdtContent") return false; kids(t, all); return true; }); return true;
        case "ins": case "moveTo": case "smartTag": case "customXml": kids(t, all); return true;
        case "del": case "moveFrom": paper.left.add("text deleted in tracked changes"); return false;
        case "bookmarkStart": { const name = t.text("name"); if (name && names.length < 100) { names.push(name.slice(0, 200)); if (block) block.names = names; } return false; }
        case "oMath": case "oMathPara": paper.left.add("formulas"); start(); put({ text: "[formula]", look: this.look(...base, { italic: true }) }); return false;
        case "AlternateContent": this.either(t, () => kids(t, all)); return true;
        default: return false;
      }
    };
    kids(t, all);
    flush(true);
    if (own.section && flow.main) {
      paper.sections.push(own.section);
      // the next part says itself whether it begins on a page of its own
      if (this.kinds[paper.sections.length] !== "continuous") flow.turn(true); else flow.page.section = paper.sections.length;
    }
  }

  // a picture, or words in a box, wherever in a drawing they are
  drawn(t, end, at, put) {
    const { paper } = this;
    if (t.empty) return;
    let size = [], alt = "", across = "", place = false, pic = null, found = 0, shapes = 0;
    const give = () => { if (!pic) return; const n = paper.picture(pic.name); if (n !== null && pic.size[0] > 0 && pic.size[1] > 0) put({ picture: n, wide: Math.min(3000, pic.size[0]), high: Math.min(3000, pic.size[1]), ...(pic.cut ? { cut: pic.cut } : {}), ...(alt ? { alt } : {}), ...(across ? { across } : {}) }); pic = null; };
    for (let deep = 1; deep > 0;) {
      if (!t.next()) throw new Bad(DAMAGED);
      if (t.close) { deep--; if (t.name === "pic" || t.name === "shape" || t.name === "rect") give(); if (t.name === "positionH") place = false; continue; }
      const { empty } = t;
      switch (t.name) {
        case "extent": size = [t.num("cx") / EMU, t.num("cy") / EMU]; break;
        case "docPr": alt = (t.text("descr") ?? "").slice(0, 500); break;
        case "positionH": place = true; break;
        case "align": if (place && !empty) { const how = words(t).trim(); across = { center: "center", right: "right", outside: "right" }[how] ?? ""; } break;
        case "blip": { found++; const to = at.names.get(t.text(WITHIN) ?? ""); if (t.text(WITHIN) === null && t.text("link") !== null) paper.left.add("pictures kept elsewhere"); else pic = { name: to?.name, size }; break; }
        case "srcRect": { const cut = ["l", "t", "r", "b"].map((k) => Math.max(0, Math.min(0.99, (t.num(k) || 0) / 100_000))); if (pic && cut.some(Boolean) && cut[0] + cut[2] < 1 && cut[1] + cut[3] < 1) pic.cut = cut; break; }
        case "ext": { const w = t.num("cx") / EMU, h = t.num("cy") / EMU; if (pic && found > 1 && w > 0 && h > 0) pic.size = [w, h]; break; }
        case "shape": case "rect": { const s = t.text("style") ?? "", of = (k) => { const m = new RegExp(`(?:^|;)\\s*${k}:\\s*([\\d.]+)(pt|in|px|cm|mm)?`).exec(s); return m ? Number(m[1]) * ({ pt: 4 / 3, in: 96, cm: 37.8, mm: 3.78 }[m[2]] ?? 1) : 0; }; size = [of("width"), of("height")]; shapes++; break; }
        case "imagedata": found++; pic = { name: at.names.get(t.text("id") ?? "")?.name, size }; break;
        case "wsp": shapes++; break;
        case "chart": found++; paper.left.add("charts"); break;
        case "relIds": found++; paper.left.add("diagrams"); break;
        case "txbxContent": {
          found++;
          const flow = new Flow(paper);
          this.blocks(t, { flow, names: at.names, fields: [], deep: at.deep + 1, cell: null });
          put({ box: flow.blocks, wide: size[0] > 0 ? Math.min(3000, size[0]) : undefined });
          continue; // its end is past
        }
        default:
      }
      if (!empty) deep++; else if (t.name === "pic") give();
    }
    give();
    if (shapes > 0 && !found) paper.left.add("drawn shapes");
  }

  table(t, at) {
    const { paper } = this, { flow } = at;
    let own = {}, widths = [], rows = [];
    const all = [];
    const read = () => {
      if (all.length > 100_000) throw new Bad(DAMAGED);
      const row = { cells: [], head: false, high: 0, breaks: 0, split: false };
      let c = 0;
      const each = (n) => {
        if (n === "trPr") { kids(t, (k) => { if (k === "tblHeader") row.head = on(t); else if (k === "trHeight") row.high = Math.max(0, px(t.num("val")) ?? 0); else if (k === "gridBefore") c = Math.max(0, Math.min(1000, t.num("val") || 0)); else if (k === "del") row.gone = true; return false; }); return true; }
        if (n === "sdt") { kids(t, (k) => { if (k !== "sdtContent") return false; kids(t, each); return true; }); return true; }
        if (n === "customXml") { kids(t, each); return true; }
        if (n !== "tc") return false;
        paper.things.take();
        const cell = { from: c, columns: 1 };
        row.cells.push(cell);
        // how it looks is known when the whole table is: its words are read then, from here
        cell.at = t.at;
        if (t.empty) return true;
        kids(t, (k) => { if (k === "tcPr") { this.cellLook(t, cell); return true; } return false; });
        c += cell.columns;
        return true;
      };
      kids(t, each);
      if (row.gone) { paper.left.add("text deleted in tracked changes"); return; }
      all.push(row);
    };
    const inner = (n) => {
      if (n === "tblPr") { own = this.tableLook(t); return true; }
      if (n === "tblGrid") { kids(t, (k) => { if (k === "gridCol" && widths.length < 1000) widths.push(Math.max(0, px(t.num("w")) ?? 0)); return false; }); return true; }
      if (n === "tr") { if (t.empty) return true; read(); return true; }
      if (n === "sdt") { kids(t, (k) => { if (k !== "sdtContent") return false; kids(t, inner); return true; }); return true; }
      if (n === "customXml" || n === "ins") { kids(t, inner); return true; }
      return false;
    };
    kids(t, inner);
    const past = t.at, style = own.style ? this.style(own.style) : { t: {}, c: {}, p: {}, r: {}, when: {} }, look = has(style.t, own), { firstRow, lastRow, firstCol, lastCol, rows: bandRows, columns: bandColumns } = own.look ?? {};
    const columns = Math.max(widths.length, ...all.map((r) => r.cells.reduce((n, c) => Math.max(n, c.from + c.columns), 0)), 0);
    const close = () => {
      if (!rows.length) return;
      flow.add({ is: "table", widths, columns, ...(look.across ? { across: look.across } : {}), ...(look.left ? { left: look.left } : {}), rows: joined(rows) });
      flow.seen();
      rows = [];
    };
    all.forEach((row, r) => {
      const inBand = r - (firstRow ? 1 : 0);
      for (const cell of row.cells) {
        const last = cell.from + cell.columns >= columns, first = cell.from === 0, k = cell.from - (firstCol ? 1 : 0);
        const when = ["wholeTable", bandColumns && k >= 0 && (k % 2 ? "band2Vert" : "band1Vert"), bandRows && inBand >= 0 && (inBand % 2 ? "band2Horz" : "band1Horz"), firstCol && first && "firstCol", lastCol && last && "lastCol", firstRow && r === 0 && "firstRow", lastRow && r === all.length - 1 && "lastRow"].filter((w) => w && style.when[w]).map((w) => [w, style.when[w]]);
        const c = has(style.c, ...when.map(([, w]) => w.c), cell), out = { from: cell.from, columns: cell.columns, down: cell.goes === "on" };
        const ground = c.ground ?? look.ground;
        if (ground) out.ground = ground;
        if (c.down) out.stands = c.down;
        // a line of the cell's own, of the rows or columns it is one of, else the table's: round it or between
        const edge = (side, outer, between) => {
          for (const s of [cell, ...when.map(([, w]) => w.c).reverse(), style.c]) { if (s[`b-${side}`] !== undefined) return s[`b-${side}`]; if (!outer && s !== cell && s[`b-${between}`] !== undefined) return s[`b-${between}`]; }
          return look[`b-${outer ? side : between}`];
        };
        for (const [side, outer, between] of [["left", first, "insideV"], ["right", last, "insideV"], ["top", r === 0, "insideH"], ["bottom", r === all.length - 1, "insideH"]]) { const e = edge(side, outer, between); if (e) out[`b-${side}`] = e; }
        const inside = new Flow(paper);
        t.at = cell.at;
        t.empty = false;
        this.blocks(t, { flow: inside, names: at.names, fields: [], deep: at.deep + 1, cell: { p: has(style.p, ...when.map(([, w]) => w.p)), r: has(style.r, ...when.map(([, w]) => w.r)) } });
        if (inside.first) row.split = true;
        row.breaks = Math.max(row.breaks, inside.breaks);
        out.blocks = inside.blocks;
        cell.out = out;
      }
      if (row.split) { if (flow.main && (rows.length || !flow.fresh)) { close(); flow.turn(false); } else if (!flow.main) { if (flow.begun || rows.length) flow.turn(false); else flow.first = true; } }
      rows.push({ cells: row.cells.map((c) => c.out), ...(row.head ? { head: true } : {}), ...(row.high ? { high: row.high } : {}) });
      flow.seen();
      if (flow.main) flow.page.more = (flow.page.more ?? 0) + row.breaks; else flow.breaks += row.breaks;
    });
    close();
    t.at = past;
    t.empty = false;
  }
}

async function fonts(zip, name) {
  const out = {};
  if (!name || !zip.has(name)) return out;
  const t = new Tags(await zip.read(name), ["majorFont", "minorFont", "latin"]);
  let now = "";
  while (t.next()) { if (t.close) continue; if (t.name === "latin") { if (now) out[now] ??= t.text("typeface") || undefined; } else if (t.name) now = t.name.slice(0, 5); }
  return out;
}

// how each part of the document begins, as it says itself only at its end
function kindsOf(b) {
  const t = new Tags(b, ["sectPr", "type"]), out = [];
  let inside = false;
  while (t.next()) {
    if (t.name === "sectPr") { inside = !t.close && !t.empty; if (!t.close) out.push("nextPage"); } else if (inside && t.name === "type" && !t.close) out[out.length - 1] = t.text("val") ?? "nextPage";
  }
  return out;
}

export async function docx(b) {
  const zip = opened(b), main = ofType(await named(zip, ""), "officeDocument") ?? "word/document.xml";
  if (!zip.has(main)) throw new Bad("This file is not a Word document.");
  const names = await named(zip, main), paper = new Paper(zip), w = new Word(paper), of = (type) => { const n = ofType(names, type); return n && zip.has(n) ? n : null; };
  w.fonts = await fonts(zip, of("theme"));
  if (of("styles")) w.readStyles(await zip.read(of("styles")));
  if (of("numbering")) w.readLists(await zip.read(of("numbering")));
  for (const [kind, type, tag] of [["foot", "footnotes", "footnote"], ["end", "endnotes", "endnote"]]) {
    if (!of(type)) continue;
    const file = await zip.read(of(type)), own = await named(zip, of(type)), t = new Tags(file, NAMES);
    for (;;) {
      if (!t.next()) break;
      if (t.close || t.name !== tag) continue;
      const id = t.text("id") ?? "", from = t.at, type_ = t.text("type");
      if (t.empty || (type_ && type_ !== "normal")) continue;
      w.notes[kind].set(id, () => { const r = new Tags(file, NAMES), flow = new Flow(paper); r.at = from; w.blocks(r, { flow, names: own, fields: [], deep: 1, cell: null }); return flow.blocks; });
      skipped(t);
    }
  }
  let evenOdd = false;
  if (of("settings")) { const t = new Tags(await zip.read(of("settings")), ["evenAndOddHeaders"]); while (t.next()) if (t.name && !t.close) evenOdd = on(t); }
  const text = await zip.read(main), t = new Tags(text, NAMES), flow = new Flow(paper, true);
  w.kinds = kindsOf(text);
  let found = false;
  while (t.next()) if (!t.close && t.name === "body") { found = true; w.blocks(t, { flow, names, fields: [], deep: 1, cell: null }); break; }
  if (!found) throw new Bad(DAMAGED);
  paper.pages[paper.pages.length - 1].notes.push(...w.ends);
  if (ofType(names, "vbaProject")) paper.left.add("macros");

  // what stands at the head and foot of each page, as its part of the document says or the one before
  const parts = new Map(), part = async (id, tag) => {
    const name = id && names.get(id)?.name;
    if (!name || !zip.has(name)) return null;
    if (!parts.has(name)) parts.set(name, w.part(await zip.read(name), await named(zip, name), tag));
    return parts.get(name);
  };
  let before = { heads: {}, feet: {} };
  for (const s of paper.sections) {
    for (const [k, tag] of [["heads", "hdr"], ["feet", "ftr"]]) { s[k] = has(before[k], s[k]); s[`${k}_`] = {}; for (const [kind, id] of Object.entries(s[k])) s[`${k}_`][kind] = await part(id, tag); }
    before = s;
  }
  let was = -1;
  const lastSection = Math.max(0, paper.sections.length - 1);
  for (const p of paper.pages) {
    const n = Math.min(p.section, lastSection), s = paper.sections[n];
    if (s) {
      const kind = s.first && n !== was ? "first" : evenOdd && p.no % 2 === 0 ? "even" : "default";
      if (s.heads_[kind]) p.head = s.heads_[kind];
      if (s.feet_[kind]) p.foot = s.feet_[kind];
      Object.assign(p, { wide: s.wide, high: s.high, margins: s.margins });
    }
    was = n;
    delete p.section;
    delete p.more;
  }
  return paper;
}
