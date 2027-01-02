// What a search inside files found (docs/design/search.md): how a result says
// it, and how the file is opened there
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";

adopt("found", `
.found-line { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--t-sm); color: var(--ink-3); }
.found-line b { font-weight: 700; color: var(--ink); }
.found-line .at { margin-right: 8px; color: var(--ink-5); }
::highlight(found) { background-color: var(--mark); color: #000; }
`);

const escaped = (w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const words = (query) => query.trim().split(/\s+/).filter(Boolean);
// a sheet's number has no commas between its thousands
const ways = (w) => (/^\d[\d,]*(\.\d+)?$/.test(w) && w.includes(",") ? [w, w.replaceAll(",", "")] : [w]);
const any = (query, flags) => new RegExp(`(${words(query).flatMap(ways).sort((a, b) => b.length - a.length).map(escaped).join("|") || "(?!)"})`, flags);

/** Where in the file: "Page 3", "Costs, row 12" */
export const placeOf = (f) => (f.page ? `Page ${f.page}` : f.sheet !== null && f.sheet !== undefined ? `${f.sheet}, row ${f.row}` : "");

/** The line found, its words marked */
export function lineOf(f) {
  const parts = f.line.split(any(f.query, "giu")), place = placeOf(f);
  return el("span", { className: "found-line", title: f.line }, place ? el("span", { className: "at", text: place }) : null,
    ...parts.map((t, i) => (i % 2 ? el("b", { text: t }) : t)).filter((t) => t !== ""));
}

/** Those of the search's words the line itself says */
export const saidIn = (f) => { const line = f.line.toLowerCase(); return words(f.query).filter((w) => ways(w.toLowerCase()).some((x) => line.includes(x))).join(" "); };

/** Files whose name says all of `query` as it is typed, and those the device
 *  found by their text, in that order: each with its line, where it has one */
export function together(things, answer, query) {
  const q = query.toLowerCase(), hits = new Map((answer?.hits ?? []).map((h) => [h.name, { query, line: h.line, number: h.number, page: h.page, sheet: h.sheet, row: h.row }]));
  const by = things.filter((t) => (t.label ?? t.name).toLowerCase().includes(q)), named = new Set(by.map((t) => t.name));
  const there = new Map(things.map((t) => [t.name, t]));
  return [...by, ...[...hits.keys()].filter((n) => !named.has(n) && there.has(n)).map((n) => there.get(n))]
    // (a picture that looks like the words says no line)
    .map((t) => (hits.get(t.name)?.line !== undefined ? { ...t, found: hits.get(t.name) } : t));
}

// the texts of `root` in one, and where each begins
function texts(root) {
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT), nodes = [];
  let all = "";
  for (let n = walk.nextNode(); n; n = walk.nextNode()) { nodes.push([all.length, n]); all += n.data; }
  const spot = (i, end) => {
    let lo = 0, hi = nodes.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (nodes[mid][0] < i || (!end && nodes[mid][0] === i)) lo = mid; else hi = mid - 1; }
    return [nodes[lo][1], i - nodes[lo][0]];
  };
  const range = (from, to) => { const r = document.createRange(); r.setStart(...spot(from, false)); r.setEnd(...spot(to, true)); return r; };
  return { all, range };
}

/** Where a file's line is in `all`, what its page says: [from, to], or null.
 *  What is between the words may be another space there, or none; and Markdown
 *  is drawn without its marks, so then only letters and digits are compared */
export function inText(all, line) {
  const bare = line.replace(/^…|…$/g, ""), exact = words(bare).map(escaped).join("\\s*");
  const at = exact ? new RegExp(exact, "u").exec(all) : null;
  if (at) return [at.index, at.index + at[0].length];
  const letters = (t) => { const is = []; let s = ""; for (const m of t.matchAll(/[\p{L}\p{N}]/gu)) { for (let k = 0; k < m[0].length; k++) is.push(m.index + k); s += m[0]; } return { s, is }; };
  const page = letters(all), said = letters(bare.replace(/^\s*(?:[-*+>]|#+|\d+[.)])\s+(?:\[[ xX]\]\s+)?/, "").replace(/\]\([^)]*\)/g, "")).s;
  const i = said ? page.s.indexOf(said) : -1;
  return i < 0 ? null : [page.is[i], page.is[i + said.length - 1] + 1];
}

/** The line found brought into view in what `root` shows, its words marked.
 *  Answers whether it is there; nothing is marked that is not */
export function bring(root, f) {
  const { all, range } = texts(root);
  const seen = inText(all, f.line);
  if (!seen) return false;
  const [from, to] = seen, there = all.slice(from, to);
  if (globalThis.Highlight && CSS.highlights) {
    const marks = [...there.matchAll(any(f.query, "giu"))].map((m) => range(from + m.index, from + m.index + m[0].length));
    CSS.highlights.set("found", new Highlight(...marks));
  }
  const r = range(from, to), e = r.startContainer.parentElement;
  // its place is known once what it is in is laid out
  e.scrollIntoView({ block: "center" });
  requestAnimationFrame(() => {
    let over = e;
    while (over && !(over.scrollHeight > over.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(over).overflowY))) over = over.parentElement;
    if (!over || !e.isConnected) return;
    const view = over.getBoundingClientRect(), is = r.getBoundingClientRect();
    if (is.top < view.top + 24 || is.bottom > view.bottom - 24) over.scrollTop += is.top - view.top - view.height / 3;
  });
  return true;
}

/** Nothing is marked any more */
export const unmark = () => globalThis.CSS?.highlights?.delete("found");
