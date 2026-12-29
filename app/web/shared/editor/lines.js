// A text kept as Markdown, as the editor's lines and back. A line nobody changed
// goes back letter for letter as it came, with the space around it; one that was
// changed is written anew. What Markdown has and the editor has not (a list with
// code in it, HTML) stands as it is written, and is edited so. It is read as the
// kit draws it (kit/markdown.js): what is typed here reads the same there
"use strict";

import { FENCE, HEADING, ITEM, QUOTE, RULE, SETEXT, TABLE_SEP, bracket, brackets, cells, emphasis, headingText, ADDRESS, addressIn } from "../../kit/mdparts.js";
import { address, runsOf, tidy } from "./marks.js";
import { depths } from "./nest.js";

const LISTS = ["bullet", "number", "todo"];
const NAMES = { strong: "bold", em: "italic", del: "strike" };
const IMAGE = /^!\[([^\]\n]*)\]\(([^()\s]+)\)$/;
// a person's own emoji is a picture whose words are its name between colons: seen
// small in its line, and a picture to every other program
const EMOJI = /^!\[(:[^:\s[\]]+:)\]\(([^()\s]+)\)$/;
const blank = (l) => l === undefined || !l.trim();

// ---- the words of a line ----

export function wordsOf(src, look = { marks: [] }) {
  const out = [], pairs = brackets(src), unclosed = new Set();
  const add = (text, more = look) => out.push({ ...more, text });
  for (let i = 0; i < src.length;) {
    const c = src[i];
    if (c === "\\" && /^[\\`*_{}[\]()#+\-.!|~<>"']/.test(src[i + 1] ?? "")) { add(src[i + 1]); i += 2; continue; }
    if (c === "`") {
      const m = /^(`+)([\s\S]*?[^`])\1(?!`)/.exec(src.slice(i));
      if (m) { add(m[2].replace(/\n/g, " ").replace(/^ (.*) $/, "$1"), { ...look, marks: [...look.marks, "code"] }); i += m[0].length; continue; }
    }
    // a picture between words stays as it is written
    if (c === "!" && src[i + 1] === "[") { const r = bracket(src, i + 1, pairs); if (r) { const e = EMOJI.exec(src.slice(i, r.end)); if (e) add(e[1], { ...look, emoji: e[2] }); else add(src.slice(i, r.end)); i = r.end; continue; } }
    if (c === "[") {
      const r = bracket(src, i, pairs), whole = r && src.slice(i, r.end);
      if (r && address(r.url) === r.url && whole.endsWith(`](${r.url})`)) { out.push(...wordsOf(src.slice(i + 1, r.close), { ...look, link: r.url })); i = r.end; continue; }
      if (r) { add(whole); i = r.end; continue; }
    }
    // an address is one as it stands, whatever signs it has
    const web = (c === "h" || c === "H") && !/\w/.test(src[i - 1] ?? "") && ADDRESS.exec(src.slice(i));
    if (web) { const url = addressIn(web[0]); add(url); i += url.length; continue; }
    const m = "*_~".includes(c) && emphasis(src.slice(i), unclosed);
    if (m) { out.push(...wordsOf(m.inner, { ...look, marks: [...look.marks.filter((k) => k !== NAMES[m.tag]), NAMES[m.tag]] })); i += m.length; continue; }
    add(c);
    i++;
  }
  const runs = [];
  for (const r of out) {
    const last = runs.at(-1);
    if (last && last.link === r.link && last.emoji === r.emoji && last.marks.join() === r.marks.join()) last.text += r.text; else runs.push({ ...r });
  }
  return runs;
}

const said = (runs) => JSON.stringify((tidy(runs) ?? [{ text: runs.map((r) => r.text).join(""), marks: [] }]).map((r) => [r.text, [...r.marks].sort(), r.link ?? "", r.emoji ?? ""]));
const escaped = (t) => t.split(/(https?:\/\/[^\s<>]+)/i).map((x, i) => (i % 2 ? x : x.replace(/[\\`*_[\]~]/g, "\\$&"))).join("");
function written(runs, safe, slant) {
  const SIGNS = [["bold", "**"], ["italic", slant], ["strike", "~~"]];
  let out = "";
  const open = [];
  const shut = (keep) => { while (open.length > keep) out += open.pop()[1]; };
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    if (r.link) {
      let n = i;
      while (runs[n + 1]?.link === r.link) n++;
      shut(0);
      out += `[${written(runs.slice(i, n + 1).map(({ link, ...x }) => x), safe, slant)}](${r.link})`;
      i = n;
      continue;
    }
    const want = SIGNS.filter(([m]) => r.marks.includes(m));
    let same = 0;
    while (same < open.length && want.some(([m]) => m === open[same][0])) same++;
    shut(same);
    for (const s of want) if (!open.some((o) => o[0] === s[0])) { open.push(s); out += s[1]; }
    if (r.marks.includes("code")) {
      const ticks = "`".repeat(1 + Math.max(0, ...(r.text.match(/`+/g) ?? []).map((x) => x.length))), edge = /^`|`$/.test(r.text) ? " " : "";
      out += ticks + edge + r.text.replace(/\n/g, " ") + edge + ticks;
    } else {
      // (two beside each other are one run)
      for (const t of r.emoji ? r.text.split(/(:[^:\s[\]]+:)/) : [r.text]) out += r.emoji && /^:.+:$/.test(t) ? `![${t}](${r.emoji})` : safe ? escaped(t) : t;
    }
  }
  shut(0);
  return out;
}
// spaces at the edge of a mark stand outside it, else it is none
function edged(runs) {
  return runs.flatMap((r, i) => {
    const [, a, w, b] = /^(\s*)([\s\S]*?)(\s*)$/.exec(r.text), beside = (n) => ({ ...r, marks: r.marks.filter((m) => m === "code" || (runs[n]?.link === r.link && runs[n].marks.includes(m))) });
    return r.marks.includes("code") ? [r] : [a && { ...beside(i - 1), text: a }, w && { ...r, text: w }, b && { ...beside(i + 1), text: b }].filter(Boolean);
  });
}
// as few signs as say the same: a word's own sign is told apart only where it must be
export function inline(b) {
  const runs = edged(tidy(runsOf(b).map((r) => ({ text: r.text, marks: r.marks.filter((m) => m !== "underline"), ...(r.link ? { link: r.link } : {}), ...(r.emoji ? { emoji: r.emoji } : {}) }))) ?? [{ text: b.text ?? "", marks: [] }]);
  const ways = [[false, "*"], [false, "_"], [true, "*"], [true, "_"]].map(([safe, slant]) => () => written(runs, safe, slant));
  for (const w of ways) { const out = w(); if (said(wordsOf(out)) === said(runs)) return out; }
  return ways[2]();
}

// ---- the lines of a text ----

const words = (b, src) => { const runs = wordsOf(src); b.text = runs.map((r) => r.text).join(""); b.spans = tidy(runs); return b; };
let made = 0;
const line = (type, src, more = {}) => words({ id: `md-${++made}`, type, ...more }, src);
const asis = (src) => ({ id: `md-${++made}`, type: "text", text: src, asis: true });

// what makes a line what it is: as long as this is the same, so is its Markdown
const key = (b) => JSON.stringify([b.type, b.text ?? "", runsOf(b), Boolean(b.checked), b.level, b.lang, b.asis, b.alt, b.url, b.table && [b.table.header, b.table.rows.map((r) => r.cells.map((c) => [c.text ?? "", runsOf(c)]))]]);

function tableOf(rows, align) {
  const cols = align.map((_, c) => `c${c}`);
  return { header: true, side: false, cols, align, rows: rows.map((r) => ({ id: `md-${++made}`, cells: cols.map((_, c) => line("cell", r[c] ?? "")) })) };
}

// one list, from line `i`: its items at every depth, or null where it holds more than those
function listOf(all, i) {
  const items = [], up = [];
  const start = i;
  let end = i, bare = false;
  for (; i < all.length; i++) {
    const l = all[i], lead = /^ */.exec(l)[0].length;
    if (blank(l)) { bare = true; continue; }
    const m = /^( *)([-*+]|\d{1,9}[.)])(?:([ \t]+)([\s\S]*))?$/.exec(l);
    const at = m && !RULE.test(l);
    if (!at) {
      if (bare && lead < 2) break; // (the list is over)
      if (bare || FENCE.test(l.trim()) || HEADING.test(l) || QUOTE.test(l.trim()) || RULE.test(l) || /\t/.test(l)) {
        if (!lead) break;
        return null;
      }
      if (SETEXT.test(l)) return null;
      items.at(-1).words += `\n${l.trim()}`;
      items.at(-1).to = end = i + 1;
      continue;
    }
    if (/\t/.test(m[3] ?? "")) return null;
    while (up.length && lead < up.at(-1).in) up.pop();
    if (up.length ? lead > up.at(-1).in + 3 : lead > 3) return null;
    const depth = up.length;
    const before = items.findLast((x) => x.depth <= depth), type = /\d/.test(m[2]) ? "number" : "bullet";
    if (before?.depth === depth && before.lead !== lead) return null;
    // another kind of list begins one of its own
    if (!depth && before && (before.kind !== type)) break;
    if (depth > 8 || (m[4] && ITEM.test(m[4]))) return null;
    const task = /^\[([ xX])\][ \t]+/.exec(m[4] ?? "");
    if (task && type === "number") return null;
    items.push({ kind: type, type: task ? "todo" : type, checked: task ? task[1] !== " " : undefined, lead, depth, words: (m[4] ?? "").slice(task?.[0].length ?? 0), from: i, to: i + 1, first: type === "number" ? parseInt(m[2], 10) : 0 });
    up.push({ in: lead + m[2].length + 1 });
    end = i + 1;
    bare = false;
  }
  if (items.some((x) => /^( {4}|#{1,6} |> ?|```|~~~)/.test(x.words))) return null;
  // (one that does not begin at 1 is left as it is)
  if (items.some((x, n) => x.kind === "number" && x.first !== 1 && !items.slice(0, n).some((y) => y.depth === x.depth))) return null;
  return { items, from: start, to: end };
}

// { blocks }: the lines, each with where it came from, and what stood before the first
export function lines(source) {
  const all = source.split("\n"), at = [0];
  for (const l of all) at.push(at.at(-1) + l.length + 1);
  const read = all.map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l));
  const blocks = [], ends = [];
  const cut = (from, to) => source.slice(at[from], Math.min(source.length, at[to] - 1)).replace(/\r$/, "");
  const push = (b, from, to, lead = 0) => { b.was = { n: blocks.length, from: at[from], src: cut(from, to), lead, depth: b.depth ?? 0 }; b.was.key = key(b); blocks.push(b); ends.push(at[from] + b.was.src.length); };
  let i = 0;
  while (i < read.length) {
    const l = read[i], from = i;
    if (blank(l)) { i++; continue; }
    let m;
    if ((m = FENCE.exec(l))) {
      const shut = new RegExp(`^ {0,3}${m[1][0] === "`" ? "`" : "~"}{${m[1].length},}\\s*$`), body = [];
      for (i++; i < read.length && !shut.test(read[i]); i++) body.push(read[i]);
      i = Math.min(read.length, i + 1);
      push({ id: `md-${++made}`, type: "code", text: body.join("\n"), lang: l.replace(/^ *(`+|~+)\s*/, "").trim() }, from, i);
      continue;
    }
    if (/^( {4}|\t)/.test(l)) {
      const body = [];
      while (i < read.length && (/^( {4}|\t)/.test(read[i]) || (blank(read[i]) && /^( {4}|\t)/.test(read[i + 1] ?? "")))) body.push(read[i++].replace(/^( {4}|\t)/, ""));
      push({ id: `md-${++made}`, type: "code", text: body.join("\n"), lang: "" }, from, i);
      continue;
    }
    if ((m = HEADING.exec(l))) {
      const n = m[1].length;
      push(line(`h${Math.min(3, n)}`, headingText(l.slice(m[0].length)), n > 3 ? { level: n } : {}), i, ++i);
      continue;
    }
    if (RULE.test(l)) { push({ id: `md-${++made}`, type: "divider" }, i, ++i); continue; }
    if (QUOTE.test(l)) {
      const body = [];
      for (; i < read.length && !blank(read[i]); i++) body.push(QUOTE.exec(read[i])?.[1] ?? read[i]);
      const plain = body.every((x) => !blank(x) && !begins(x) && !SETEXT.test(x) && !/^( {4}|\t)/.test(x)) && !body.some((x, n) => tableAt(body, n));
      push(plain ? line("quote", body.join("\n")) : asis(cut(from, i)), from, i);
      continue;
    }
    if (ITEM.test(l)) {
      const list = listOf(read, i);
      if (list) {
        for (const { type, checked, depth, words: w, from: a, to: b, lead } of list.items) push(line(type, w, { ...(checked === undefined ? {} : { checked }), ...(depth ? { depth } : {}) }), a, b, lead);
        i = list.to;
        continue;
      }
      // to the first line that is no part of it
      for (i++; i < read.length && !(blank(read[i - 1]) && !blank(read[i]) && !/^ /.test(read[i]) && !ITEM.test(read[i])); i++);
      while (blank(read[i - 1])) i--;
      push(asis(cut(from, i)), from, i);
      continue;
    }
    if (tableAt(read, i)) {
      const align = cells(read[i + 1]).map((c) => (/^:-+:$/.test(c) ? ":-:" : /-:$/.test(c) ? "-:" : /^:-/.test(c) ? ":-" : "-")), rows = [cells(l)];
      for (i += 2; i < read.length && !blank(read[i]) && read[i].includes("|"); i++) rows.push(cells(read[i]));
      // one with cells beside its head would lose them
      const wide = rows.some((r) => r.length > rows[0].length) || rows[0].length !== align.length;
      push(wide ? asis(cut(from, i)) : { id: `md-${++made}`, type: "table", table: tableOf(rows, align) }, from, i);
      continue;
    }
    for (i++; i < read.length && !blank(read[i]) && !begins(read[i]) && !SETEXT.test(read[i]); i++);
    if (i < read.length && SETEXT.test(read[i]) && !blank(read[i])) { push(asis(cut(from, ++i)), from, i); continue; }
    const text = read.slice(from, i).join("\n"), image = !EMOJI.test(text.trim()) && IMAGE.exec(text.trim());
    push(image ? { id: `md-${++made}`, type: "image", alt: image[1], url: image[2] } : line("text", text), from, i);
  }
  blocks.forEach((b, n) => { b.was.gap = source.slice(ends[n], blocks[n + 1]?.was.from ?? source.length); b.was.last = !blocks[n + 1]; });
  // (what stands before the first and behind the last, the lines only)
  return { blocks, before: source.slice(0, blocks[0]?.was.from ?? source.length) };
}
const tableAt = (all, i) => all[i].includes("|") && TABLE_SEP.test(all[i + 1] ?? "") && all[i + 1].includes("-");
// what ends the paragraph before it, as the kit has it
const begins = (l) => FENCE.test(l) || HEADING.test(l) || QUOTE.test(l) || RULE.test(l) || /^ {0,3}([-*+]|1[.)])[ \t]/.test(l);

// a paragraph's line that would be read as something else gets a sign before it
const guarded = (t) => t.split("\n").map((l) => l.replace(/^(\s*)([#>+\-=|*_]|\[(?=[ xX]\])|!(?=\[)|`(?=``)|~(?=~~)|\d{1,9}(?=[.)](\s|$)))/, (x, s, c) => (/\d/.test(c) ? `${s}${c}\\` : c === "=" ? x : `${s}\\${c}`))).join("\n");

function one(b, number, lead) {
  const pad = " ".repeat(lead);
  if (b.asis && b.type === "text") return b.text;
  switch (b.type) {
    case "h1": case "h2": case "h3": return `${"#".repeat(b.type === "h3" && b.level ? b.level : Number(b.type[1]))} ${inline(b).replace(/\n/g, " ").replace(/(#+)$/, "\\$1")}`;
    case "divider": return "---";
    case "image": return `![${b.alt}](${b.url})`;
    case "code": { const f = "`".repeat(Math.max(3, 1 + Math.max(0, ...((b.text ?? "").match(/`+/g) ?? []).map((x) => x.length)))); return `${f}${b.lang ?? ""}\n${b.text ?? ""}\n${f}`; }
    case "quote": return text(b).split("\n").map((l) => `> ${l}`).join("\n");
    case "bullet": case "todo": case "number": {
      const sign = b.type === "number" ? `${number}. ` : "- ", plain = inline(b), item = (t) => lines(`- ${t}`).blocks;
      const read = item(plain.split("\n")[0]), w = (read.length === 1 && read[0].type === "bullet" ? plain : guarded(plain)).split("\n");
      return pad + sign + (b.type === "todo" ? `[${b.checked ? "x" : " "}] ` : "") + [w[0], ...w.slice(1).map((l) => pad + " ".repeat(sign.length) + l)].join("\n");
    }
    case "table": {
      const cell = (c) => inline(c).replace(/\n/g, " ").replace(/\|/g, "\\|"), { rows, cols, align = [] } = b.table;
      // (Markdown has a head in every table: one without has an empty one)
      const all = b.table.header === false ? [cols.map(() => ""), ...rows.map((r) => r.cells.map(cell))] : rows.map((r) => r.cells.map(cell));
      const row = (r) => `| ${r.join(" | ")} |`;
      return [row(all[0]), row(cols.map((_, c) => ({ "-": "---", ":-": ":--", "-:": "--:", ":-:": ":-:" })[align[c] ?? "-"])), ...all.slice(1).map(row)].join("\n");
    }
    default: return text(b);
  }
}
function text(b) {
  const out = inline(b), back = lines(out).blocks;
  return back.length === 1 && back[0].type === "text" && !back[0].asis && back[0].text === b.text ? out : guarded(out);
}

// the Markdown of the lines, given what stood before them
export function markdownOf(blocks, before = "") {
  const kept = (b) => b.was && b.was.key === key(b) && (b.depth ?? 0) === b.was.depth;
  if (blocks[0]?.was?.n === 0 && blocks.at(-1).was?.last && blocks.every((b, i) => b.was?.n === i && kept(b))) return before + blocks.map((b) => b.was.src + b.was.gap).join("");
  const deep = depths(blocks), count = [], up = [];
  let out = "", last = null, first = true;
  for (const [i, b] of blocks.entries()) {
    const list = LISTS.includes(b.type), d = list ? Math.min(deep[i], up.length) : 0;
    up.length = d;
    count.length = d + 1;
    count[d] = b.type === "number" ? (count[d] ?? 0) + 1 : 0;
    if (!list && b.type === "text" && !(b.text ?? "").trim()) continue; // (an empty line is the space between two)
    const lead = up.at(-1)?.in ?? 0;
    // (a numbered list that lost its first begins at 1 again)
    const same = kept(b) && !(b.type === "number" && count[d] === 1 && !/^ *1[.)]/.test(b.was.src)) && (!list || (d === b.was.depth && (d ? b.was.lead >= lead && b.was.lead <= lead + 1 && (up[d - 1].kids ??= b.was.lead) === b.was.lead : b.was.lead <= 1)));
    const src = same ? b.was.src : one(b, count[d], lead);
    if (list) { if (d) up[d - 1].kids ??= lead; up.push({ in: /^ */.exec(src)[0].length + (/^ *(\S+)/.exec(src)[1].length) + 1 }); }
    if (first) out += b.was?.n === 0 ? before : ""; else if (last.was && b.was && b.was.n === last.was.n + 1) out += /\n/.test(last.was.gap) ? last.was.gap : "\n\n";
    // two lists beside each other would be one
    else out += list && LISTS.includes(last.type) ? "\n" : "\n\n";
    out += src;
    last = b;
    first = false;
  }
  if (!last) return before.trim() ? "" : before;
  // (what followed the last line stays while that is still the last)
  return last.was?.last ? out + last.was.gap : out;
}
