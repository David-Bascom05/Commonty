// Links to pages in a text: finding what is asked for behind "@" or "[[", and
// what a pasted link leads to
"use strict";

const PAGE = /^\s*commonty:\/\/page\/([0-9a-f]{32})\s*$/;
export const linkOf = (page) => `commonty://page/${page}`;
export const pageIn = (text) => PAGE.exec(text)?.[1] ?? null;

// what is being asked for right before the cursor: where it starts, and the words
export function asked(text, at) {
  const m = /(?:^|[\s(])@([^\s@][^\n@]{0,40})?$|\[\[([^\]\n]{0,40})$/.exec(text.slice(0, at));
  if (!m) return null;
  const query = m[1] ?? m[2] ?? "";
  return { from: at - query.length - (m[2] === undefined ? 1 : 2), query };
}

// the word or words behind a "/" right before the cursor, within a line or before its words
export function commandAsked(text, at) {
  const m = /(?:^|[\s(])\/((?:[^\s/]+ )*[^\s/]*)$/.exec(text.slice(0, at));
  // (behind a space it may be a text that goes on)
  if (!m || m[1].length > 30 || m[1].endsWith(" ")) return null;
  return { from: at - m[1].length - 1, to: at, query: m[1] };
}

// the word behind a ":" right before the cursor, for an emoji
export function emojiAsked(text, at) {
  const m = /(?:^|[\s(]):(\p{L}[\p{L}\p{N}_-]{1,30})$/u.exec(text.slice(0, at));
  return m ? { from: at - m[1].length - 1, to: at, query: m[1].replace(/[_-]/g, " ") } : null;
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
// itself or what is in it, nor where it is. Each with the pages it is in, as words
export function places(tree, page, query = "", most = 50) {
  const n = tree.find((x) => x.id === page), not = new Set([page, n?.parent, ...inside(tree, page).map((x) => x.id)]), q = query.trim().toLowerCase();
  const path = (x) => { const up = tree.find((y) => y.id === x.parent); return up ? [...path(up), up.title || "Untitled"] : []; };
  return tree.filter((x) => x.section === n?.section && !x.row && !not.has(x.id) && (x.title || "Untitled").toLowerCase().includes(q)).slice(0, most).map((x) => ({ ...x, in: path(x).join(" / ") }));
}
