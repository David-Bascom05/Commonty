// The guides' search, as the app and commonty.org both do it: which guides
// hold what is asked for, where in each it is best said, and a line or two of
// that with the words to mark. No page elements here

const MARKS = [[/!?\[([^\]]*)\]\([^)]*\)/g, "$1"], [/\*\*|`/g, ""], [/\s+/g, " "]];
const said = (s) => MARKS.reduce((t, [was, now]) => t.replace(was, now), s).trim();

// a page's Markdown as its passages: a heading, a paragraph, an item of a
// list, a row of a table or a line of code, each with the heading it is under
export function passages(body) {
  const out = [];
  let head = "", now = "", code = false;
  const end = () => { const text = said(now); if (text) out.push({ head, text }); now = ""; };
  for (const line of body.split("\n")) {
    if (/^\s*```/.test(line)) { end(); code = !code; continue; }
    if (code) { end(); now = line; continue; }
    const h = /^#{2,3} (.+)/.exec(line);
    if (h) { end(); head = said(h[1]); out.push({ head, text: head }); continue; }
    if (/^\s*\|/.test(line)) {
      end();
      if (!/^[\s|:-]+$/.test(line)) now = line.replace(/^\s*\||\|\s*$/g, "").replace(/\s*\|\s*/g, ", ");
      continue;
    }
    if (!line.trim() || /^\s*([-*]|\d+\.) /.test(line)) end();
    now += ` ${line.replace(/^\s*(>|[-*]|\d+\.) /, "")}`;
  }
  end();
  return out;
}

export const wordsOf = (query) => [...new Set(query.toLowerCase().split(/\s+/).filter(Boolean))];

// `text` in pieces, those that are one of the words marked
export function marked(text, words) {
  const out = [];
  const low = text.toLowerCase();
  // where one letter becomes two in small letters, the places would not fit
  if (low.length !== text.length) return [{ text, hit: false }];
  const put = (t, hit) => { if (!t) return; if (out.at(-1)?.hit === hit) out.at(-1).text += t; else out.push({ text: t, hit }); };
  for (let i = 0; i < text.length;) {
    const w = words.filter((x) => low.startsWith(x, i)).sort((a, b) => b.length - a.length)[0];
    put(text.slice(i, i + (w?.length ?? 1)), Boolean(w));
    i += w?.length ?? 1;
  }
  return out;
}

const LONG = 150; // letters: more than two lines of a wide result
const BEFORE = 24; // letters kept before the first word marked: it stays on the first line

// the part of a passage with the most of the words, from a word's beginning
function around(text, words) {
  const low = text.toLowerCase();
  const holds = (from) => words.filter((w) => low.slice(from, from + LONG - BEFORE).includes(w)).length;
  let at = 0, most = 0;
  for (const w of words) {
    for (let i = low.indexOf(w); i >= 0; i = low.indexOf(w, i + 1)) {
      const n = holds(i);
      if (n > most || (n === most && i < at)) { most = n; at = i; }
    }
  }
  if (at <= BEFORE) at = 0;
  else at = text.indexOf(" ", at - BEFORE - 1) + 1;
  const end = text.length - at <= LONG ? text.length : text.lastIndexOf(" ", at + LONG);
  return `${at ? "… " : ""}${text.slice(at, end)}${end < text.length ? " …" : ""}`;
}

// `pages`: { title, description, passages, ... } each. Those that hold every
// word, one result a page: { page, head, title, text }, title and text in
// pieces, `head` the heading the text is under ("" at the top). In the title
// first, then in a heading, then in the text
export function find(pages, query) {
  const words = wordsOf(query);
  if (!words.length) return [];
  const count = (text) => { const low = text.toLowerCase(); return words.filter((w) => low.includes(w)).length; };
  const all = words.length;
  const found = [];
  for (const page of pages) {
    if (count([page.title, page.description, ...page.passages.map((p) => p.text)].join("\n")) < all) continue;
    const titled = count(page.title) === all;
    let best = null, most = 0;
    for (const p of page.passages) {
      // a heading alone says little: what is under it is as good
      const n = count(p.text) - (p.text === p.head ? 0.5 : 0);
      if (n > most) { most = n; best = p; }
    }
    const heads = page.passages.some((p) => p.text === p.head && count(p.text) === all);
    // the description where the text says nothing of it
    const text = best && !(titled && count(page.description) >= most) ? best.text : page.description;
    found.push({ page, head: titled || text !== best?.text ? "" : best.head, title: marked(page.title, words), text: marked(around(text, words), words), rank: titled ? 0 : heads ? 1 : 2 });
  }
  return found.sort((a, b) => a.rank - b.rank || a.page.title.localeCompare(b.page.title));
}
