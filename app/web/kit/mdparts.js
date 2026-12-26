// What Markdown is told by: the patterns of its lines, and its links and emphasis.
// For what draws it (markdown.js) and what writes it (shared/editor/lines.js)
"use strict";

// No pattern here lets two neighbours take the same characters: a long run
// of them would be tried in every split
export const FENCE = /^ {0,3}(`{3,}|~{3,}(?!~))\s*(?!\s)([^`\s]*)(?![^`\s])[^`]*$/;
export const HEADING = /^ {0,3}(#{1,6})(?=[ \t]|$)/;
export const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
export const QUOTE = /^ {0,3}> ?(.*)$/;
export const ITEM = /^( {0,3})([-*+]|\d{1,9}[.)])([ \t]+([\s\S]*))?$/;
export const TABLE_SEP = /^(?: {0,3}\|)?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*(?:\|\s*)?$/;
export const SETEXT = /^ {0,3}(=+|-+)\s*$/;

// a heading's words: without the spaces around them, or the "#"s that close it
export function headingText(s) {
  const space = (c) => c === " " || c === "\t";
  let a = 0;
  let b = s.length;
  while (a < b && space(s[a])) a++;
  while (b > a && space(s[b - 1])) b--;
  let c = b;
  while (c > a && s[c - 1] === "#") c--;
  if (c < b && (c === a || space(s[c - 1]))) b = c;
  while (b > a && space(s[b - 1])) b--;
  return s.slice(a, b);
}

export function cells(line) {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|") && !s.endsWith("\\|")) s = s.slice(0, -1);
  const out = [];
  let cur = "";
  for (let k = 0; k < s.length; k++) {
    if (s[k] === "\\" && s[k + 1] === "|") { cur += "|"; k++; }
    else if (s[k] === "|") { out.push(cur.trim()); cur = ""; }
    else cur += s[k];
  }
  out.push(cur.trim());
  return out;
}

// where the "[" at each place closes, the brackets between balanced
export function brackets(src) {
  const open = [];
  const pairs = new Map();
  for (let k = 0; k < src.length; k++) {
    if (src[k] === "\\") k++;
    else if (src[k] === "[") open.push(k);
    else if (src[k] === "]" && open.length) pairs.set(open.pop(), k);
  }
  return pairs;
}

// [label](url "title") from `at`
export function bracket(src, at, pairs) {
  const k = pairs.get(at);
  if (k === undefined || src[k + 1] !== "(") return null;
  const m = /^\(\s*(?!\s)(<[^>]*>|[^\s()]*(?:\([^\s()]*\)[^\s()]*)*)(?:\s+("[^"]*"|'[^']*'|\([^)]*\)))?\s*\)/.exec(src.slice(k + 1));
  if (!m) return null;
  return { close: k, url: m[1].replace(/^<|>$/g, ""), end: k + 1 + m[0].length };
}

export function emphasis(s, unclosed) {
  const forms = [["**", "strong"], ["__", "strong"], ["~~", "del"], ["*", "em"], ["_", "em"]];
  for (const [mark, tag] of forms) {
    if (!s.startsWith(mark) || unclosed.has(mark)) continue;
    const body = s.slice(mark.length);
    if (!body || /^\s/.test(body)) continue;
    let from = mark.length;
    for (;;) {
      const k = s.indexOf(mark, from);
      if (k < 0) break;
      from = k + 1;
      // the closing mark follows a word, and `_` closes only before a non-word
      if (k > mark.length && !/\s/.test(s[k - 1]) && !(mark[0] === "_" && /\w/.test(s[k + mark.length] ?? ""))
        && !(mark.length === 1 && s[k + 1] === mark)) {
        return { tag, inner: s.slice(mark.length, k), length: k + mark.length };
      }
    }
    // what closed none here closes none further on either
    unclosed.add(mark);
  }
  return null;
}

// an address in a sentence, without what ends the sentence
export const ADDRESS = /^https?:\/\/[^\s<>]+/i;
export function addressIn(url) {
  let n = url.length;
  while (".,;:!?'\"*_~`".includes(url[n - 1]) || (url[n - 1] === ")" && !url.includes("("))) n--;
  return url.slice(0, n);
}
