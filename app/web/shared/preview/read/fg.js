// ForgeCAD's language, .fg, read as far as showing it needs: its words, its
// parameters and the files it names. The words are those of its own lexer
// (interface/forge-lang/src/syntax.rs in David-Bascom05/forgeCAD); nothing is
// run, and a file it would refuse is still shown.
"use strict";

import { Bad } from "./bytes.js";

const KEYWORDS = new Set("shared param fn for in if else return expect and or not true false sketch path at component drawing harness".split(" "));
// what a file is, by the word one of its lines opens with
const KINDS = { assembly: "Assembly", robot: "Robot", machining: "Machining", schematic: "Schematic", symbol_library: "Symbol library", pcb: "Board", footprint_library: "Footprint library", drawing: "Drawing", harness: "Harness", urdf: "URDF setup", structural: "Structural study" };
const MOST_BYTES_FG = 4 << 20, MOST_LINES = 50_000, MOST_PARAMS = 5_000;
const LONG = "This file is too long to be shown in colour.";

// [kind, text] in order, nothing left out: "k" a keyword, "n" a number with its
// unit, "s" a string, "c" a comment, "f" a name that is called, "" the rest
const WORD = /(#.*)|("[^"\n]*"?)|((?:\d+(?:\.(?!\.)\d*)?|\.\d+)(?:[eE][+-]?\d+)?[A-Za-z]*)|([A-Za-z_]\w*)|(\s+)|([^\s\w"#]+|.)/gy;
export function words(line) {
  const out = [];
  const add = (kind, text) => { const last = out[out.length - 1]; if (last && last[0] === kind && kind === "") last[1] += text; else out.push([kind, text]); };
  WORD.lastIndex = 0;
  for (let m; WORD.lastIndex < line.length && (m = WORD.exec(line));) {
    if (m[1] !== undefined) add("c", m[1]);
    else if (m[2] !== undefined) add("s", m[2]);
    else if (m[3] !== undefined) add("n", m[3]);
    else if (m[4] !== undefined) add(line[m.index - 1] !== "." && KEYWORDS.has(m[4]) ? "k" : /^\s*\(/.test(line.slice(WORD.lastIndex, WORD.lastIndex + 20)) ? "f" : "", m[4]);
    else add("", m[0]);
  }
  return out;
}

// the kind a document says it is, null for a part, which says nothing
function said(lines) {
  for (const s of lines) {
    const first = /^([a-z_]+)(?=\s*(?:[({"\w]|#|$))/.exec(s)?.[1];
    if (first && Object.hasOwn(KINDS, first)) return KINDS[first];
  }
  return null;
}

// Whether a document's shape is a solid's, by its start: a drawing, a
// schematic, a board and their like have none
export function solid(start) {
  const kind = said(new TextDecoder().decode(start).split(/\r?\n/));
  return !kind || kind === "Assembly";
}

// { kind, lines, params: [{ of, name, value, note, line }] }: `of` the feature
// a parameter belongs to, null for one all may read
export function fg(b) {
  if (b.length > MOST_BYTES_FG) throw new Bad(LONG);
  const text = new TextDecoder().decode(b), lines = text.split(/\r?\n/);
  if (lines.length > 1 && !lines[lines.length - 1]) lines.pop();
  if (lines.length > MOST_LINES || lines.some((l) => l.length > 20_000)) throw new Bad(LONG);
  let parts = false;
  const params = [], read = lines.map(words);
  read.forEach((line, i) => {
    const s = lines[i];
    if (/^\w+\s*=\s*part\s*\(\s*(?:file\s*:\s*)?"/.test(s)) parts = true;
    const p = /^\s*(shared|param)\s+([\w.]+(?:\[[^\]]*\])?(?:\.\w+)*)\s*=\s*/.exec(s);
    if (!p || params.length >= MOST_PARAMS) return;
    const note = line[line.length - 1][0] === "c" ? line[line.length - 1][1] : "", cut = p[2].lastIndexOf(".");
    params.push({ of: cut < 0 ? null : p[2].slice(0, cut), name: p[2].slice(cut + 1), value: s.slice(p[0].length, s.length - note.length).trim(), note: note.replace(/^#+\s*/, ""), line: i });
  });
  return { kind: said(lines) ?? (parts ? "Assembly" : "Part"), lines: read, params };
}

// The file a string names, from the folder of the file it is in: null where it
// names none, or one outside the repository
export function named(s, from) {
  const file = s.replace(/^"|"$/g, "");
  if (!/^[^\\:?#%*"<>|]+\.[a-z0-9_]{1,12}$/i.test(file) || file[0] === "/" || !/\.(fg|step|stp|iges|igs|x_t|x_b|stl|3mf|obj|dxf|dwg|svg|png|jpg|csv|urdf|kicad_\w+)$/i.test(file)) return null;
  const at = from.split("/").slice(0, -1);
  for (const part of file.split("/")) {
    if (part === "..") { if (!at.length) return null; at.pop(); } else if (part && part !== ".") at.push(part);
  }
  return at.join("/");
}
