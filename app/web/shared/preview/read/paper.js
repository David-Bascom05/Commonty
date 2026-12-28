// A written document as it is shown, whichever file it came from: pages of
// blocks. A block is a paragraph of runs, a table or a box, of nothing but what
// is named here; the page makes its own elements of them (paper.js beside).
"use strict";

import { Bad, Budget } from "./bytes.js";
import { pictureOf } from "./image.js";

const TOO_LONG = "This document is too long to be shown here.";
const MOST = 1_000_000; // blocks, runs and cells of a file
const MOST_WORDS = 40_000_000; // characters
export const DEEPEST = 24; // tables in tables, boxes in boxes

export class Paper {
  constructor(zip) {
    this.zip = zip;
    this.things = new Budget(MOST, TOO_LONG);
    this.letters = new Budget(MOST_WORDS, TOO_LONG);
    this.looks = [];
    this.known = new Map();
    this.pictures = [];
    this.byName = new Map();
    this.left = new Set();
    this.pages = [];
    this.sections = [];
    this.hinted = false; // whether the file says where its pages ended
  }
  // how letters look, each way once
  look(l) {
    const key = JSON.stringify(l);
    let n = this.known.get(key);
    if (n === undefined) { this.known.set(key, n = this.looks.length); this.looks.push(l); }
    return n;
  }
  text(s) { this.letters.take(s.length); return s; }
  // a picture of the package, by its name there: its number, or null for one that can't be shown
  picture(name) {
    if (!name || !this.zip.has(name)) { this.left.add("pictures kept elsewhere"); return null; }
    if (!/\.(png|jpe?g|gif|bmp|webp)$/i.test(name)) { this.left.add("pictures of a kind that can't be shown"); return null; }
    if (!this.byName.has(name)) this.byName.set(name, this.pictures.push(name) - 1);
    return this.byName.get(name);
  }
  // looked through before anything decodes it, as every picture is
  async bytes(n) {
    if (!(n >= 0 && n < this.pictures.length)) throw new Bad("This file can't be read.");
    this.zip.left = Math.max(this.zip.left, 64 << 20); // one at a time, and none of them kept
    return pictureOf(await this.zip.read(this.pictures[n]));
  }
}

// Where blocks go: the pages of the document itself, or a list of their own in
// a cell, a box or a note, which no page can end in
export class Flow {
  constructor(paper, main = false) { this.paper = paper; this.main = main; this.blocks = []; this.breaks = 0; this.fresh = true; this.begun = false; if (main) this.turn(true); }
  // the next page. `hard`: the document asks for it; else its program ended one here when it was last saved
  turn(hard) {
    const { paper } = this;
    if (!this.main) { if (!hard) this.breaks++; return false; }
    if (!hard) { paper.hinted = true; if (this.fresh) return false; }
    if (paper.pages.length > 50_000) throw new Bad(TOO_LONG);
    const last = paper.pages[paper.pages.length - 1];
    paper.pages.push(this.page = { no: last ? last.no + 1 + (last.more ?? 0) : 1, section: paper.sections.length, blocks: [], notes: [] });
    this.blocks = this.page.blocks;
    this.fresh = true;
    return true;
  }
  // something that is seen stands on this page
  seen() { this.fresh = false; this.begun = true; }
  add(block) {
    this.paper.things.take();
    const last = this.blocks[this.blocks.length - 1];
    // no room between two of a kind, where the kind says so
    if (block.is === "p" && last?.is === "p" && last.kind === block.kind) { if (block.close) block.above = 0; if (last.close) last.below = 0; }
    this.blocks.push(block);
  }
}

/// Rows of cells, each { from, columns, down, ... } where `down` says a cell goes on from
/// the one above it: as they are drawn, each once with how many rows it takes
export function joined(rows) {
  const open = new Map();
  for (const row of rows) {
    const cells = [];
    const now = new Map();
    for (const c of row.cells) {
      const above = c.down ? open.get(c.from) : null;
      if (above && above.columns === c.columns) { above.rows++; now.set(c.from, above); continue; }
      c.rows = 1;
      cells.push(c);
      now.set(c.from, c);
    }
    open.clear();
    for (const [k, v] of now) open.set(k, v);
    row.cells = cells;
  }
  return rows;
}

// The letters of the fonts of signs that these programs' lists and boxes use
const GREEK = "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ", SMALL = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ";
const SYMBOL = { 0xb7: "•", 0xb1: "±", 0xb3: "≥", 0xa3: "≤", 0xb9: "≠", 0xbb: "≈", 0xa5: "∞", 0xae: "→", 0xac: "←", 0xad: "↑", 0xaf: "↓", 0xde: "⇒", 0xe5: "∑", 0xd6: "√", 0xb4: "×", 0xb8: "÷", 0xb0: "°", 0xce: "∈", 0xd2: "®", 0xd3: "©", 0xd4: "™", 0x2d: "−", 0xb2: "″", 0xa2: "′" };
const WINGS = { 0xa7: "▪", 0xd8: "➢", 0xfc: "✓", 0x76: "❖", 0x71: "❑", 0x6c: "●", 0x6e: "■", 0xa8: "◻", 0xfe: "☑", 0xfd: "☒", 0xfb: "✗", 0xe0: "→", 0xe8: "➔", 0xf0: "⇨", 0x6f: "□", 0x4a: "☺", 0x2a: "✉", 0x28: "☎", 0x9f: "•", 0x46: "☞", 0xab: "★", 0x77: "⬥", 0x75: "◆", 0xb7: "•" };
/// null for one we have no letter for
export function sign(font, code) {
  const c = code >= 0xf000 && code <= 0xf0ff ? code - 0xf000 : code;
  if (/^wingdings$/i.test(font ?? "")) return c === 0x20 ? " " : WINGS[c] ?? null;
  if (/^symbol$/i.test(font ?? "")) return c >= 0x41 && c <= 0x5a ? GREEK[c - 0x41] : c >= 0x61 && c <= 0x7a ? SMALL[c - 0x61] : SYMBOL[c] ?? (c >= 0x20 && c < 0x40 ? String.fromCharCode(c) : null);
  if (code >= 0xe000 && code <= 0xf8ff) return c === 0xb7 ? "•" : null;
  return code > 0 && code < 0xd800 ? String.fromCodePoint(code) : null;
}
// words set in such a font
export const signs = (font, s) => (/^(symbol|wingdings)$/i.test(font ?? "") || /[\ue000-\uf8ff]/.test(s) ? [...s].map((c) => { const code = c.codePointAt(0); return code < 0xe000 && !/^(symbol|wingdings)$/i.test(font ?? "") ? c : sign(font, code); }) : [s]);

// A place in a list, as it is counted there; null for a way we don't know
const ROMAN = [[1000, "m"], [900, "cm"], [500, "d"], [400, "cd"], [100, "c"], [90, "xc"], [50, "l"], [40, "xl"], [10, "x"], [9, "ix"], [5, "v"], [4, "iv"], [1, "i"]];
export function counted(n, how) {
  if (!(n >= 0 && n < 100_000)) return null;
  switch (how) {
    case "decimal": return String(n);
    case "decimalZero": return String(n).padStart(2, "0");
    case "lowerLetter": case "upperLetter": { if (!n) return ""; const s = String.fromCharCode(97 + ((n - 1) % 26)).repeat(Math.min(50, Math.floor((n - 1) / 26) + 1)); return how === "upperLetter" ? s.toUpperCase() : s; }
    case "lowerRoman": case "upperRoman": { if (n > 9999) return null; let s = "", left = n; for (const [v, r] of ROMAN) while (left >= v) { s += r; left -= v; } return how === "upperRoman" ? s.toUpperCase() : s; }
    case "ordinal": return `${n}${n % 100 > 10 && n % 100 < 14 ? "th" : ["th", "st", "nd", "rd"][n % 10] ?? "th"}`;
    case "none": return "";
    default: return null;
  }
}

// which of the page's three kinds of letters a font is nearest to
export const lettering = (name) => (!name ? undefined : /courier|consol|mono|menlo|typewriter|lucida console/i.test(name) ? "mono" : /sans/i.test(name) ? undefined : /times|cambria|georgia|garamond|roman|serif|palatino|minion|century|book antiqua|bookman|baskerville|didot|bodoni|constantia|caslon|charter/i.test(name) ? "serif" : undefined);
