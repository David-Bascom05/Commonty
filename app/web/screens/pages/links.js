// Links to pages in a text: finding what is asked for behind "@" or "[[", and
// what a pasted link leads to
"use strict";

// (behind the "#" one line of it, by its lasting name)
const PAGE = /^\s*commonty:\/\/page\/([0-9a-f]{32})(?:#(\d{1,20}@\d{1,20}))?\s*$/;
export const linkOf = (page, line = null) => `commonty://page/${page}${line ? `#${line}` : ""}`;
export const lineIn = (text) => PAGE.exec(text)?.[2] ?? null;
export const pageIn = (text) => PAGE.exec(text)?.[1] ?? null;

// what is being asked for right before the cursor: where it starts, and the words
export function asked(text, at) {
  const m = /(?:^|[\s(])@([^\s@][^\n@]{0,40})?$|\[\[([^\]\n]{0,40})$/.exec(text.slice(0, at));
  if (!m) return null;
  const query = m[1] ?? m[2] ?? "";
  return { from: at - query.length - (m[2] === undefined ? 1 : 2), query };
}

// the pages for it: titles that begin with the words, then those that hold them
export function pagesFor(tree, query, most = 8) {
  const q = query.trim().toLowerCase();
  const title = (n) => (n.title || "Untitled").toLowerCase();
  const by = [tree.filter((n) => title(n).startsWith(q)), tree.filter((n) => title(n).includes(q))];
  return [...new Set(by.flat())].slice(0, most);
}

// every page inside a page, at any depth
export const inside = (tree, page) => tree.filter((n) => n.parent === page).flatMap((n) => [n, ...inside(tree, n.id)]);

// what is said once a page is deleted: the pages inside it went along
export function goneWords(tree, page, title) {
  const name = title || "Untitled", n = inside(tree, page).filter((x) => !x.row).length;
  return n ? `${name} and the ${n === 1 ? "page" : `${n} pages`} inside it are in Deleted` : `${name} is in Deleted`;
}

// The pages `page` can go inside, those named so: of its own section, never
// itself or what is in it, nor where it is. Each with the pages it is in, as words.
// `lines`: the pages among lines of `page` that go to another: not into those, nor a table
export function places(tree, page, query = "", most = 50, lines = null) {
  const n = tree.find((x) => x.id === page), not = new Set([page, ...(lines ? [...lines, ...lines.flatMap((l) => inside(tree, l).map((x) => x.id)), ...tree.filter((x) => x.kind === "database").map((x) => x.id)] : [n?.parent, ...inside(tree, page).map((x) => x.id)])]), q = query.trim().toLowerCase();
  const path = (x) => { const up = tree.find((y) => y.id === x.parent); return up ? [...path(up), up.title || "Untitled"] : []; };
  return tree.filter((x) => x.section === n?.section && !x.row && !not.has(x.id) && (x.title || "Untitled").toLowerCase().includes(q)).slice(0, most).map((x) => ({ ...x, in: path(x).join(" / ") }));
}
