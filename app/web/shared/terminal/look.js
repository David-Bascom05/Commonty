// How a line of the reader's cells looks: pieces of text, each with one
// colour and one place. Text and numbers only, never markup
"use strict";

import { INK, PAPER, CELL, COLOUR, KIND, PALETTE, BOLD, DIM, ITALIC, UNDERLINE, INVERSE, STRIKE, HIDDEN, WIDE, TAIL } from "./reader.js";

// the sixteen a program asks for by number, each readable on PAPER
const SIXTEEN = [0x3a3f45, 0xf07167, 0x7ccba2, 0xe5b454, 0x6cb0f0, 0xd08be0, 0x5cc8c8, 0xd4d4d4,
  0x868e96, 0xff9189, 0x9fe3bf, 0xffd27a, 0x97c9ff, 0xe6aef2, 0x8be3e3, 0xffffff];
const SIX = [0, 95, 135, 175, 215, 255];

function coloured(c, none) {
  if (!(c & KIND)) return none;
  const n = c & COLOUR;
  if ((c & KIND) !== PALETTE) return n;
  if (n < 16) return SIXTEEN[n];
  if (n >= 232) return (8 + (n - 232) * 10) * 0x010101;
  const k = n - 16;
  return (SIX[Math.floor(k / 36)] << 16) | (SIX[Math.floor(k / 6) % 6] << 8) | SIX[k % 6];
}

const between = (a, b) => [16, 8, 0].reduce((s, at) => s | (Math.round(((a >> at) & 255) * 0.6 + ((b >> at) & 255) * 0.4) << at), 0);
const bright = (n) => 0.3 * (n >> 16) + 0.59 * ((n >> 8) & 255) + 0.11 * (n & 255) > 110;
const css = (n) => `#${n.toString(16).padStart(6, "0")}`;

// a cell's ink and paper as a page's style; paper null where it is the
// terminal's own
export function style(ink, paper) {
  let back = coloured(paper, PAPER);
  // where a program set the paper alone, the ink that can be read on it
  let front = coloured(ink, bright(back) ? PAPER : INK);
  if (ink & INVERSE) [front, back] = [back, front];
  if (ink & DIM) front = between(front, back);
  return { color: css(front), background: back === PAPER ? null : css(back),
    bold: Boolean(ink & BOLD), italic: Boolean(ink & ITALIC), underline: Boolean(ink & UNDERLINE), strike: Boolean(ink & STRIKE) };
}

// what stands in column `x`: a space for nothing, and for what a program
// asked to hide, so a copy never holds more than was seen
function shown(line, x) {
  const at = x * CELL, cp = line.cells[at];
  if (!cp || line.cells[at + 2] & HIDDEN) return " ";
  return String.fromCodePoint(cp) + (line.marks?.get(x) ?? "");
}

// The line's first `cols` columns: { x, text, cells, alone, ink, paper,
// picked }. Plain letters alike go together; any other character stands
// alone, to be given its own columns whatever font draws it. `from` to `to`
// is picked by the person. An empty end is left out
export function pieces(line, cols, from = 0, to = 0) {
  const out = [];
  let last = null;
  for (let x = 0; x < Math.min(cols, line.cols); x++) {
    const at = x * CELL, paper = line.cells[at + 2];
    if (paper & TAIL) continue;
    const ink = line.cells[at + 1], text = shown(line, x), cells = paper & WIDE ? 2 : 1, picked = x >= from && x < to;
    const alone = cells > 1 || text.length > 1 || text > "~";
    if (last && !alone && !last.alone && last.ink === ink && last.paper === paper && last.picked === picked) { last.text += text; last.cells += 1; continue; }
    last = { x, text, cells, alone, ink, paper, picked };
    out.push(last);
  }
  // spaces that show nothing
  const bare = (p) => !p.picked && !p.alone && !(p.paper & KIND) && !(p.ink & (INVERSE | UNDERLINE | STRIKE));
  while (out.length && bare(out.at(-1))) {
    const p = out.at(-1);
    p.text = p.text.trimEnd();
    p.cells = p.text.length;
    if (p.cells) break;
    out.pop();
  }
  return out;
}

// the line's text from one column to another, as it is copied
export function textIn(line, from, to) {
  let out = "";
  for (let x = Math.max(0, from); x < Math.min(to, line.cols); x++) if (!(line.cells[x * CELL + 2] & TAIL)) out += shown(line, x);
  return out;
}

const WORD = /[\p{L}\p{N}\p{M}_\-./~:@%+=?&#]/u;
// the word at column `x`, or what stands there alone
export function wordAt(line, cols, x) {
  const at = (i) => WORD.test(shown(line, line.cells[i * CELL + 2] & TAIL ? i - 1 : i));
  let from = x, to = x + 1;
  if (at(x)) {
    while (from > 0 && at(from - 1)) from -= 1;
    while (to < cols && at(to)) to += 1;
  }
  return whole(line, cols, from, to);
}

// no half of a wide character picked
export function whole(line, cols, from, to) {
  if (from < line.cols && line.cells[from * CELL + 2] & TAIL) from -= 1;
  if (to < Math.min(cols, line.cols) && line.cells[to * CELL + 2] & TAIL) to += 1;
  return [from, to];
}
