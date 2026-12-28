// A page of Pages as a stranger reads it (docs/design/links.md, Pages): its
// lines drawn one by one, all text set as text. A link leads only to a web
// address; a colour is one of the names below, and any other is left out
"use strict";

import { el } from "../kit/dom.js";
import { TONES as ALL } from "../shared/kit/tones.js";

const TONES = ALL.map(([name]) => name);
const TAGS = [["code", "code"], ["strike", "s"], ["underline", "u"], ["italic", "i"], ["bold", "b"]];
const word = (s) => (typeof s === "string" ? s : "");
const web = (u) => { try { return ["https:", "http:", "mailto:"].includes(new URL(u).protocol) ? u : null; } catch { return null; } };

function run(r) {
  let n = document.createTextNode(word(r.text));
  for (const [mark, tag] of TAGS) if (Array.isArray(r.marks) && r.marks.includes(mark)) n = el(tag, {}, n);
  const looks = [TONES.includes(r.color) && `t-${r.color}`, TONES.includes(r.highlight) && `bg-${r.highlight}`].filter(Boolean);
  if (looks.length) n = el("span", { className: looks.join(" ") }, n);
  const to = web(word(r.link));
  return to ? el("a", { href: to, target: "_blank", rel: "noopener noreferrer" }, n) : n;
}
const text = (b) => (Array.isArray(b.spans) ? b.spans.map(run) : [document.createTextNode(word(b.text))]);

function table(b) {
  const rows = Array.isArray(b.table?.rows) ? b.table.rows : [];
  return el("div", { className: "wide" }, el("table", {}, el("tbody", {}, rows.map((r, i) => el("tr", {}, (Array.isArray(r) ? r : []).map((c, j) =>
    el((b.table.header && i === 0) || (b.table.side && j === 0) ? "th" : "td", {}, text(c))))))), b.text ? el("p", {}, text(b)) : null);
}

function headings(blocks) {
  const all = blocks.filter((b) => ["h1", "h2", "h3"].includes(b.type) && word(b.text).trim());
  return el("ul", { className: "toc" }, all.map((b) => el("li", { className: b.type, text: b.text })));
}

const depthOf = (b) => (Number.isSafeInteger(b.depth) && b.depth > 0 ? Math.min(b.depth, 8) : 0);
const columnOf = (b) => (Number.isSafeInteger(b.column) && b.column > 0 ? b.column : 0);

// `file(name)`: the element of a file put into the page
export function lines(blocks, file) {
  const LISTS = { bullet: "ul", todo: "ul", number: "ol" };
  // the lines from `at` that stand at `depth` or deeper, and in one column
  const from = (at, depth, column) => {
    const out = [];
    while (at < blocks.length && (depth === 0 || depthOf(blocks[at]) >= depth) && columnOf(blocks[at]) === column) {
      const b = blocks[at];
      // what stands in it
      const inner = (next) => { const [kids, to] = next < blocks.length && depthOf(blocks[next]) > depthOf(b) ? from(next, depthOf(b) + 1, column) : [[], next]; at = to; return kids; };
      if (LISTS[b.type]) {
        const last = out.at(-1), tag = LISTS[b.type], kind = `list ${b.type}`;
        const list = last?.className === kind ? last : el(tag, { className: kind });
        if (list !== last) out.push(list);
        const box = b.type === "todo" ? el("input", { type: "checkbox", checked: b.checked === true, disabled: true, ariaLabel: "Done" }) : null; // shows whether it is done, and cannot be pressed: not a control
        list.append(el("li", {}, box, el("div", {}, el("span", {}, text(b)), inner(at + 1))));
        continue;
      }
      if (b.type === "toggle") { out.push(el("details", { open: true }, el("summary", {}, text(b)), inner(at + 1))); continue; }
      const line = { h1: () => el("h2", {}, text(b)), h2: () => el("h3", {}, text(b)), h3: () => el("h4", {}, text(b)), quote: () => el("blockquote", {}, text(b)),
        code: () => el("pre", {}, el("code", { text: word(b.text) })), divider: () => el("hr"), table: () => table(b), toc: () => headings(blocks),
        file: () => file(word(b.name)), callout: () => el("div", { className: `callout bg-${TONES.includes(b.tone) ? b.tone : "grey"}` }, b.icon ? el("span", { text: word(b.icon) }) : null, el("div", {}, text(b))) }[b.type];
      out.push(line ? line() : el("p", {}, text(b)));
      const kids = inner(at + 1);
      if (kids.length) out.push(el("div", { className: "in" }, kids));
    }
    return [out.filter(Boolean), at];
  };
  const out = [];
  let at = 0;
  while (at < blocks.length) {
    const column = columnOf(blocks[at]);
    const [got, to] = from(at, 0, column);
    at = to;
    if (!column) { out.push(...got); continue; }
    const last = out.at(-1), beside = el("div", {}, got);
    if (last?.className === "columns" && last.of < column) last.append(beside); else out.push(el("div", { className: "columns" }, beside));
    out.at(-1).of = column;
  }
  return out;
}
