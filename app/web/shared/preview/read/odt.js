// OpenDocument texts (ISO 26300) as pages of blocks (paper.js). Its pages end
// where the document says so, or where its program ended them when it last saved.
"use strict";

import { Bad } from "./bytes.js";
import { DAMAGED, address, long, skipped, words } from "./office.js";
import { Styles, readable, unpacked } from "./odf.js";
import { DEEPEST, Flow, Paper, counted, lettering, signs } from "./paper.js";
import { Tags } from "./xml.js";

const NAMES = ["p", "h", "span", "a", "s", "tab", "line-break", "soft-page-break", "list", "list-item", "list-header", "section", "table", "table-column", "table-row", "table-header-rows", "table-rows", "table-row-group", "table-cell", "covered-table-cell", "frame", "image", "text-box", "object", "object-ole", "plugin",
  "note", "note-citation", "note-body", "annotation", "annotation-end", "tracked-changes", "page-number", "page-count", "bookmark", "bookmark-start", "bookmark-ref", "ruby", "ruby-base", "ruby-text", "custom-shape", "line", "rect", "ellipse", "path", "g", "polyline", "polygon", "connector", "desc", "title", "text", "body",
  "table-of-content", "index-body", "index-title", "alphabetical-index", "illustration-index", "table-index", "object-index", "user-index", "bibliography", "numbered-paragraph", "meta", "meta-field", "script", "change", "change-start", "change-end", "forms", "sequence-decls", "variable-decls", "user-field-decls", "dde-connection-decls",
  "list-style", "list-level-style-bullet", "list-level-style-number", "list-level-style-image", "list-level-properties", "list-level-label-alignment", "outline-style", "outline-level-style", "text-properties", "font-face", "master-page", "page-layout", "page-layout-properties", "header", "footer", "header-first", "footer-first", "header-left", "footer-left", "header-style", "footer-style", "header-footer-properties"];
const HOW = { 1: "decimal", a: "lowerLetter", A: "upperLetter", i: "lowerRoman", I: "upperRoman", "": "none" };
const SHAPES = new Set(["custom-shape", "line", "rect", "ellipse", "path", "polyline", "polygon", "connector"]);
const ASIDE = new Set(["tracked-changes", "forms", "sequence-decls", "variable-decls", "user-field-decls", "dde-connection-decls", "script"]);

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

class Text {
  constructor(paper, styles) { Object.assign(this, { paper, styles, lists: new Map(), faces: new Map(), masters: new Map(), layouts: new Map(), counts: new Map(), noted: 0, ends: [], master: null }); }

  // lists, fonts and pages, which the plain styles (odf.js) leave out
  read(b) {
    const t = new Tags(b, NAMES);
    let list = null, level = null, layout = null, master = null;
    while (t.next()) {
      if (t.close) { if (t.name === "list-style" || t.name === "outline-style") list = null; if (t.name === "page-layout") layout = null; if (t.name === "master-page") master = null; continue; }
      switch (t.name) {
        case "font-face": this.faces.set(t.text("name") ?? "", (t.text("font-family") ?? "").replace(/^'|'$/g, "")); break;
        case "list-style": case "outline-style": if (this.lists.size > 50_000) throw new Bad(DAMAGED); this.lists.set(t.name === "outline-style" ? "\0outline" : t.text("name") ?? "", list = []); break;
        case "list-level-style-bullet": case "list-level-style-number": case "list-level-style-image": case "outline-level-style": {
          if (!list) break;
          const n = Math.max(1, Math.min(10, t.num("level") || 1)), how = t.text("num-format");
          list[n] = level = { how: t.name === "list-level-style-bullet" ? "bullet" : t.name === "list-level-style-image" ? "bullet" : HOW[how ?? ""] ?? null, char: t.text("bullet-char") ?? "•", before: t.text("num-prefix") ?? "", after: t.text("num-suffix") ?? "", start: t.num("start-value"), show: Math.max(1, Math.min(10, t.num("display-levels") || 1)) };
          break;
        }
        case "list-level-label-alignment": if (level) { level.left = long(t.text("margin-left")) ?? 0; level.first = long(t.text("text-indent")) ?? 0; } break;
        case "list-level-properties": if (level) { const wide = long(t.text("min-label-width")) ?? 0; level.left = (long(t.text("space-before")) ?? 0) + wide; level.first = -wide; } break;
        case "text-properties": if (level && list) level.font = t.text("font-name") ?? t.text("font-family") ?? undefined; break;
        case "page-layout": this.layouts.set(t.text("name") ?? "", layout = {}); break;
        case "page-layout-properties": if (layout) { layout.wide = long(t.text("page-width")) ?? undefined; layout.high = long(t.text("page-height")) ?? undefined; const all = long(t.text("margin")); layout.margins = ["top", "right", "bottom", "left"].map((k) => Math.max(0, Math.min(400, long(t.text(`margin-${k}`)) ?? all ?? 76))); } break;
        case "master-page": this.masters.set(t.text("name") ?? "", master = { layout: t.text("page-layout-name"), next: t.text("next-style-name"), at: {} }); if (t.empty) master = null; break;
        case "header": case "footer": case "header-first": case "footer-first": case "header-left": case "footer-left": {
          if (!master) break;
          if (t.text("display") !== "false" && !t.empty) { const flow = new Flow(this.paper); master.at[t.name] = flow.blocks; this.blocks(t, { flow, deep: 1, list: null }); } else skipped(t);
          break;
        }
        default:
      }
    }
  }

  look(o) {
    const l = {};
    for (const k of ["bold", "italic", "under", "struck", "caps", "small"]) if (o[k]) l[k] = true;
    if (o.colour && o.colour !== "#000000") l.colour = o.colour;
    if (o.mark) l.mark = o.mark;
    l.size = Math.min(400, Math.max(1, (o.size ?? 12) * (o.by ?? 1)));
    if (o.place) l.place = o.place;
    const face = lettering(this.faces.get(o.font) ?? o.font);
    if (face) l.face = face;
    return this.paper.look(l);
  }

  blocks(t, at) {
    if (at.deep > DEEPEST) throw new Bad("This document is nested too deeply to be shown here.");
    kids(t, (n) => this.block(t, n, at));
  }
  block(t, n, at) {
    if (ASIDE.has(n)) { if (n === "tracked-changes" && !t.empty) this.paper.left.add("text deleted in tracked changes"); return false; }
    if (SHAPES.has(n)) { this.paper.left.add("drawn shapes"); return false; }
    switch (n) {
      case "p": case "h": this.words(t, n, at); return true;
      case "list": this.list(t, at); return true;
      case "table": this.table(t, at); return true;
      case "soft-page-break": at.flow.turn(false); return false;
      case "section": case "table-of-content": case "index-body": case "index-title": case "alphabetical-index": case "illustration-index": case "table-index": case "object-index": case "user-index": case "bibliography": case "numbered-paragraph": this.blocks(t, at); return true;
      case "frame": case "g": { const runs = []; this.frame(t, at, (r) => { runs.push(r); at.flow.seen(); }); if (runs.length) at.flow.add({ is: "p", kind: "", size: 12, runs }); return true; }
      default: return false;
    }
  }

  list(t, at) {
    const had = at.list, name = t.text("style-name") ?? had?.name ?? null, level = (had?.level ?? 0) + 1, id = t.text("id"), after = t.text("continue-list"), goes = t.text("continue-numbering") === "true";
    if (level > DEEPEST) throw new Bad("This document is nested too deeply to be shown here.");
    // counted with the one it goes on from, or its own
    const now = had?.now ?? (after ? this.counts.get(after) : goes ? this.counts.get(` ${name}`) : null) ?? [];
    if (!had) { if (this.counts.size < 100_000) { if (id) this.counts.set(id, now); this.counts.set(` ${name}`, now); } }
    if (had) now[level] = undefined;
    const list = at.list = { name, level, now, first: false };
    kids(t, (n) => {
      if (n !== "list-item" && n !== "list-header") return false;
      const start = t.num("start-value"), l = this.lists.get(name ?? "")?.[Math.min(10, level)];
      if (n === "list-item") { now[level] = start >= 0 ? start : now[level] === undefined ? (l?.start >= 0 ? l.start : 1) : now[level] + 1; for (let k = level + 1; k < now.length; k++) now[k] = undefined; }
      list.first = n === "list-item";
      this.blocks(t, at);
      return true;
    });
    at.list = had;
  }
  mark(lists, level, now, o) {
    const l = lists?.[Math.min(10, level)];
    if (!l) return null;
    let text = "";
    if (l.how === "bullet") text = signs(this.faces.get(l.font) ?? l.font, l.char).map((s) => s ?? "•").join("");
    else {
      const all = [];
      for (let k = Math.max(1, level - l.show + 1); k <= level; k++) { const of = lists[k]; if (!of || (of.how === "none" && k !== level)) continue; const s = of.how && counted(now[k] ?? (of.start >= 0 ? of.start : 1), of.how); if (s === null || s === undefined) { this.paper.left.add("some list numbers"); return { l, text: "" }; } if (s) all.push(s); }
      text = all.length ? l.before + all.join(".") + l.after : "";
    }
    return { l, text: text.slice(0, 200), look: this.look({ ...o, under: false, place: null }) };
  }

  words(t, tag, at) {
    const { paper, styles } = this, { flow } = at, name = t.text("style-name") ?? "", o = styles.of("paragraph", name), own = styles.raw("paragraph", name), deep = tag === "h" ? Math.max(1, Math.min(6, t.num("outline-level") || 1)) : /title/i.test(name) && name === "Title" ? 1 : 0;
    let runs = [], block = { is: "p", kind: own?.after && /^P\d+$/.test(name) ? own.after : name, size: Math.min(400, (o.size ?? 12) * (o.by ?? 1)) }, on = false;
    // another kind of page begins here
    let master = own?.master;
    for (let n = 0, up = own; !master && up?.after && n < 32; n++) { up = styles.raw("paragraph", up.after); master = up?.master; }
    if (flow.main && master && this.masters.has(master)) { if (!flow.fresh) flow.turn(true); this.master = master; flow.page.section = master; } else if (o.page && flow.main && !flow.fresh) flow.turn(true);
    for (const k of ["across", "left", "right", "first", "above", "below", "line", "ground", "rtl", "close", "b-left", "b-right", "b-top", "b-bottom"]) if (o[k]) block[k] = o[k];
    if (block.ground === null) delete block.ground;
    if (deep) block.level = deep;
    if (o.rightTab) block.stops = o.midTab ? "three" : o.rightTab === "dots" ? "dots" : "two";
    if (at.list) {
      const { first, level, now } = at.list, lists = this.lists.get(at.list.name ?? own?.list ?? "") ?? this.lists.get(own?.list ?? "");
      const mark = this.mark(lists, level, now, o);
      if (mark) { if (mark.l.left !== undefined && !styles.raw("paragraph", name)?.of.left) { block.left = mark.l.left; block.first = first ? mark.l.first : 0; } if (first && mark.text) block.mark = { text: mark.text, look: mark.look }; }
      at.list.first = false;
    } else if (tag === "h" && t.text("is-list-header") !== "true" && flow.main) {
      const now = this.outline ??= [], lists = this.lists.get("\0outline"), start = t.num("start-value");
      const level = Math.max(1, Math.min(10, t.num("outline-level") || 1));
      now[level] = start >= 0 ? start : now[level] === undefined ? (lists?.[level]?.start >= 0 ? lists[level].start : 1) : now[level] + 1;
      for (let k = level + 1; k < 11; k++) now[k] = undefined;
      const mark = lists?.[level]?.how && lists[level].how !== "none" ? this.mark(lists, level, now, o) : null;
      if (mark?.text) block.mark = { text: mark.text, look: mark.look };
    }
    const put = (r) => { paper.things.take(); if (r.text === undefined || r.text.trim() || r.note) flow.seen(); runs.push(r); };
    const say = (s, l, to) => {
      const last = runs[runs.length - 1];
      if (last?.text !== undefined && last.look === l && last.to === to && !last.note) { last.text += paper.text(s); if (s.trim()) flow.seen(); } else put({ text: paper.text(s), look: l, ...(to ? { to } : {}) });
    };
    const flush = () => { flow.add({ ...block, runs }); runs = []; };
    // spaces and line ends in the file are one space, none at the start or after another
    let gap = true;
    const plain = (l, to) => { const s = words(t).replace(/[ \t\r\n]+/g, " "); if (!s) return; const cut = gap && s[0] === " " ? s.slice(1) : s; if (!cut) return; gap = cut.endsWith(" "); say(cut, l, to); };
    const inside = (o_, to, n) => {
      if (t.empty) return;
      const l = this.look(o_);
      if (n > DEEPEST * 4) throw new Bad("This document is nested too deeply to be shown here.");
      plain(l, to);
      for (;;) {
        if (!t.next()) throw new Bad(DAMAGED);
        if (t.close) return;
        const { name: k } = t;
        if (k === "span") { const s = t.text("style-name"), more = s ? styles.of("text", s) : {}; if (more.hidden) skipped(t); else inside({ ...o_, ...more, ...(more.by && !more.size ? { by: (o_.by ?? 1) * more.by } : {}) }, to, n + 1); } else if (k === "a") {
          const href = t.text("href") ?? "", out = address(href);
          inside(o_, out ? { address: out } : href.startsWith("#") ? { name: href.slice(1).split("|")[0].slice(0, 200) } : to, n + 1);
        } else if (k === "s") { say(" ".repeat(Math.max(1, Math.min(1000, Math.floor(t.num("c")) || 1))), l, to); gap = false; skipped(t); } else if (k === "tab") { put({ tab: true }); gap = false; skipped(t); } else if (k === "line-break") { put({ br: true }); gap = true; skipped(t); } else if (k === "soft-page-break") {
          skipped(t);
          if (flow.main && !flow.fresh) { if (runs.length) flush(); const { mark, above, "b-top": _, ...more } = block; void mark; void above; void _; if (flow.turn(false)) { block = { ...more, first: 0 }; on = true; } } else flow.turn(false);
        } else if (k === "note") {
          const end = t.text("note-class") === "endnote", no = ++this.noted, body = new Flow(paper);
          let cited = "";
          kids(t, (m) => { if (m === "note-citation") { if (!t.empty) cited = words(t); return false; } if (m !== "note-body") return false; this.blocks(t, { flow: body, deep: at.deep + 1, list: null }); return true; });
          put({ text: (cited || String(no)).slice(0, 20), note: no, look: this.look({ ...o_, place: "super" }) });
          const page = paper.pages[paper.pages.length - 1], one = { no, said: cited.slice(0, 20), blocks: body.blocks };
          if (end || !page) this.ends.push(one); else page.notes.push(one);
        } else if (k === "annotation") { paper.left.add("comments"); skipped(t); } else if (k === "page-number" || k === "page-count") { put({ field: k === "page-number" ? "page" : "numpages", look: l }); gap = false; skipped(t); } else if (k === "bookmark" || k === "bookmark-start") { const m = t.text("name"); if (m && (block.names ??= []).length < 100) block.names.push(m.slice(0, 200)); skipped(t); } else if (k === "frame" || k === "g") { this.frame(t, at, put); gap = false; } else if (SHAPES.has(k)) { paper.left.add("drawn shapes"); skipped(t); } else if (ASIDE.has(k) || k === "ruby-text") skipped(t);
        else inside(o_, to, n + 1); // a field, or something about these words: the words themselves
        plain(l, to);
      }
    };
    inside(o, undefined, 0);
    if (!on || runs.length) flush();
    if (o.pageAfter && flow.main) flow.turn(true);
  }

  frame(t, at, put) {
    const { paper } = this;
    if (t.empty) return;
    if (t.name === "g") { kids(t, (n) => { if (n === "frame" || n === "g") { this.frame(t, { ...at, deep: at.deep + 1 }, put); return true; } if (SHAPES.has(n)) paper.left.add("drawn shapes"); return false; }); return; }
    if (at.deep > DEEPEST) throw new Bad("This document is nested too deeply to be shown here.");
    const wide = long(t.text("width")), high = long(t.text("height")), o = this.styles.of("graphic", t.text("style-name")), across = { center: "center", right: "right" }[o.across];
    // several ways to show one thing, the best first: the first we can
    let done = false, alt = "", run = null;
    const tried = new Set();
    kids(t, (n) => {
      if (n === "desc" || (n === "title" && !alt)) { if (!t.empty) alt = words(t).slice(0, 500); return false; }
      if (done) return false;
      if (n === "image") {
        const href = t.text("href") ?? "", before = new Set(paper.left), pic = /^[a-z]+:/i.test(href) ? (paper.left.add("pictures kept elsewhere"), null) : paper.picture(href.replace(/^\.\//, ""));
        if (pic === null) { for (const s of paper.left) if (!before.has(s)) { paper.left.delete(s); tried.add(s); } return false; }
        const clip = /^rect\(([^)]*)\)/.exec(o.clip ?? "")?.[1].split(/[\s,]+/).map(long);
        done = true;
        if (clip?.some((v) => v > 1)) paper.left.add("how some pictures are cut");
        if (wide > 0 && high > 0) run = { picture: pic, wide: Math.min(3000, wide), high: Math.min(3000, high), ...(across ? { across } : {}) };
      } else if (n === "text-box") {
        done = true;
        const flow = new Flow(paper);
        this.blocks(t, { flow, deep: at.deep + 1, list: null });
        run = { box: flow.blocks, ...(wide > 0 ? { wide: Math.min(3000, wide) } : {}) };
        return true;
      } else if (n === "object" || n === "object-ole") tried.add("charts and embedded objects");
      return false;
    });
    if (run) { if (alt && run.picture !== undefined) run.alt = alt; put(run); if (tried.has("charts and embedded objects") && run.box) paper.left.add("charts and embedded objects"); } else for (const s of tried) paper.left.add(s);
  }

  table(t, at) {
    const { paper, styles } = this, { flow } = at, o = styles.of("table", t.text("style-name")), widths = [];
    let rows = [], columns = 0;
    if (o.page && flow.main && !flow.fresh) flow.turn(true);
    const close = () => { if (!rows.length) return; flow.add({ is: "table", widths, columns: Math.max(columns, widths.length), ...(o.align === "center" || o.align === "right" ? { across: o.align } : {}), rows }); flow.seen(); rows = []; };
    const inner = (head) => (n) => {
      if (n === "table-column") { const k = Math.max(1, Math.min(1000, Math.floor(t.num("number-columns-repeated")) || 1)), w = styles.of("table-column", t.text("style-name")).wide ?? 0; for (let i = 0; i < k && widths.length < 1000; i++) widths.push(Math.max(0, w)); return false; }
      if (n === "soft-page-break") { if (flow.main && !flow.fresh) { close(); flow.turn(false); } else flow.turn(false); return false; }
      if (n === "table-header-rows" || n === "table-rows" || n === "table-row-group") { kids(t, inner(n === "table-header-rows")); return true; }
      if (n !== "table-row") return false;
      const row = { cells: [], ...(head ? { head: true } : {}) }, high = styles.of("table-row", t.text("style-name")).high;
      if (high > 0) row.high = high;
      let c = 0, breaks = 0;
      kids(t, (k) => {
        const n_ = Math.max(1, Math.min(1000, Math.floor(t.num("number-columns-repeated")) || 1));
        if (k === "covered-table-cell") { c += n_; return false; }
        if (k !== "table-cell") return false;
        paper.things.take();
        const s = styles.of("table-cell", t.text("style-name")), cell = { from: c, columns: Math.max(1, Math.min(1000, Math.floor(t.num("number-columns-spanned")) || 1)), rows: Math.max(1, Math.min(100_000, Math.floor(t.num("number-rows-spanned")) || 1)) }, inside = new Flow(paper);
        if (s.ground) cell.ground = s.ground;
        if (s.down === "center") cell.stands = "center";
        for (const side of ["left", "right", "top", "bottom"]) if (s[`b-${side}`]) cell[`b-${side}`] = s[`b-${side}`];
        this.blocks(t, { flow: inside, deep: at.deep + 1, list: null });
        cell.blocks = inside.blocks;
        breaks = Math.max(breaks, inside.breaks);
        row.cells.push(cell);
        for (let i = 1; i < n_; i++) { paper.things.take(); row.cells.push({ ...cell, from: c + i, blocks: [] }); }
        c += n_;
        return true;
      });
      columns = Math.max(columns, c);
      rows.push(row);
      flow.seen();
      if (flow.main) flow.page.more = (flow.page.more ?? 0) + breaks; else flow.breaks += breaks;
      return true;
    };
    if (t.text("is-sub-table") === "true") paper.left.add("tables in cells");
    kids(t, inner(false));
    close();
  }
}

export async function odt(b) {
  const zip = unpacked(b);
  await readable(zip);
  const styles = new Styles(), paper = new Paper(zip), text = await zip.read("content.xml"), w = new Text(paper, styles), more = zip.has("styles.xml") ? await zip.read("styles.xml") : null;
  if (more) styles.read(more);
  styles.read(text);
  if (more) w.read(more);
  // (its own lists and fonts stand before its words)
  const t = new Tags(text, [...NAMES, "automatic-styles", "font-face-decls"]);
  let to = -1;
  while (t.next()) if (!t.close && t.name === "body") { to = t.at; break; }
  if (to < 0) throw new Bad(DAMAGED);
  w.read(text.subarray(0, text.lastIndexOf(60, to - 1)));
  const flow = new Flow(paper, true), u = new Tags(text, NAMES);
  u.at = to;
  let found = false;
  while (u.next()) if (!u.close && u.name === "text") { found = true; w.blocks(u, { flow, deep: 1, list: null }); break; }
  if (!found) throw new Bad("This file is not a text document.");
  paper.pages[paper.pages.length - 1].notes.push(...w.ends);
  if ([...zip.files.keys()].some((n) => n.startsWith("basic/") && !n.endsWith("/"))) paper.left.add("macros");
  // each page has the look of the kind it is, the next one that kind says
  let kind = w.masters.has("Standard") ? "Standard" : [...w.masters.keys()][0], fresh = true;
  for (const p of paper.pages) {
    if (typeof p.section === "string") { kind = p.section; fresh = true; } else if (!fresh || p.no > 1) { const next = w.masters.get(kind)?.next; if (next && w.masters.has(next)) kind = next; }
    const m = w.masters.get(kind), l = w.layouts.get(m?.layout ?? "");
    if (m) for (const [k, side] of [["head", "header"], ["foot", "footer"]]) { const as = (fresh && m.at[`${side}-first`]) || (p.no % 2 === 0 && m.at[`${side}-left`]) || m.at[side]; if (as) p[k] = as; }
    if (l) Object.assign(p, l);
    fresh = false;
    delete p.section;
    delete p.more;
  }
  return paper;
}
