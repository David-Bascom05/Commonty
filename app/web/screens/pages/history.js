// What a page's past says (past.js shows it): the days, and what each time changed
"use strict";

import { cut, marked, runsOf } from "../../shared/editor/marks.js";

const same = (a, b) => ["type", "text", "checked", "name", "photo", "page", "title", "tone", "icon", "width", "align", "caption", "alt", "language"].every((k) => (a[k] ?? "") === (b[k] ?? "")) && JSON.stringify([a.spans, a.table?.rows.map((r) => r.cells.map((c) => c.text))]) === JSON.stringify([b.spans, b.table?.rows.map((r) => r.cells.map((c) => c.text))]);

// The lines of `now`, each with how it differs from `was`: "new", "changed", "gone"
// (one of `was`, where it stood) or "". Without `was` nothing is said to differ
export function changes(now, was) {
  if (!was) return now.map((b) => ({ b, how: "" }));
  const before = new Map(was.map((b) => [b.id, b])), here = new Set(now.map((b) => b.id));
  const gone = (after) => {
    const out = [];
    for (let i = after === null ? 0 : was.findIndex((b) => b.id === after) + 1; i < was.length && !here.has(was[i].id); i++) if (was[i].text || was[i].type !== "text") out.push({ b: was[i], how: "gone" });
    return out;
  };
  return [...gone(null), ...now.flatMap((b) => {
    const old = before.get(b.id);
    if (!old) return [{ b, how: b.text || b.type !== "text" ? "new" : "" }];
    return [{ b, how: same(b, old) ? "" : "changed" }, ...gone(b.id)];
  })];
}

// the times under their day, the newest first: [{ day, list: [{ v, i }] }]
export function days(versions, dayOf) {
  const out = [];
  versions.forEach((v, i) => {
    const day = dayOf(v.at);
    if (out.at(-1)?.day !== day) out.push({ day, list: [] });
    out.at(-1).list.push({ v, i });
  });
  return out;
}

export const dayName = (secs) => {
  const d = new Date(secs * 1000), at = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime(), ago = Math.round((at(new Date()) - at(d)) / 86_400_000);
  return ago === 0 ? "Today" : ago === 1 ? "Yesterday" : d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", ...(d.getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) });
};
export const clock = (secs) => new Date(secs * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
const SAID = { new: "New", changed: "Changed", gone: "Taken out" };

// The words of two texts that differ: [{ text, how: "", "new" or "gone" }]
export function words(was, now) {
  const a = was.match(/\s+|[^\s]+/g) ?? [], b = now.match(/\s+|[^\s]+/g) ?? [];
  let from = 0, ae = a.length, be = b.length;
  while (from < ae && from < be && a[from] === b[from]) from++;
  while (ae > from && be > from && a[ae - 1] === b[be - 1]) { ae--; be--; }
  const n = ae - from, m = be - from, out = [];
  const add = (text, how) => { if (!text) return; if (out.at(-1)?.how === how) out.at(-1).text += text; else out.push({ text, how }); };
  add(a.slice(0, from).join(""), "");
  if (n * m > 250_000) { // too much to compare word by word: as one piece
    add(a.slice(from, ae).join(""), "gone");
    add(b.slice(from, be).join(""), "new");
  } else {
    // the longest row of words both have, from the end
    const l = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) l[i][j] = a[from + i] === b[from + j] ? l[i + 1][j + 1] + 1 : Math.max(l[i + 1][j], l[i][j + 1]);
    let i = 0, j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && a[from + i] === b[from + j]) { add(a[from + i], ""); i++; j++; }
      else if (j >= m || (i < n && l[i + 1][j] >= l[i][j + 1])) add(a[from + i++], "gone");
      else add(b[from + j++], "new");
    }
  }
  add(a.slice(ae).join(""), "");
  return out;
}

// A line with what is new in it marked and what is gone struck, in its own looks
export function seen(b, was) {
  if (!was || (was.text ?? "") === (b.text ?? "")) return b;
  const old = runsOf(was), now = runsOf(b), runs = [];
  let i = 0, j = 0;
  for (const { text, how } of words(was.text ?? "", b.text ?? "")) {
    const n = text.length;
    if (how === "gone") runs.push(...marked(marked(cut(old, i, i + n), 0, n, "strike", true), 0, n, "color", "red"));
    else runs.push(...(how ? marked(cut(now, j, j + n), 0, n, "highlight", "green") : cut(now, j, j + n)));
    if (how !== "new") i += n;
    if (how !== "gone") j += n;
  }
  return { ...b, text: runs.map((r) => r.text).join(""), spans: runs };
}

// what a time changed, in a few words
export function said(all, first = false) {
  const list = all.filter((x) => x.how);
  if (!list.length) return first ? "The page was made" : "Lines moved";
  // what came says more than what went
  const by = ["new", "changed", "gone"].flatMap((how) => list.filter((x) => x.how === how)), { b, how } = by.find((x) => x.b.text?.trim()) ?? by[0];
  const text = (b.text || b.title || b.name?.split("/").at(-1) || { table: "a table", photo: "a photo", divider: "a divider", page: "a page", toc: "the contents", path: "a breadcrumb" }[b.type] || "a line").trim();
  return `${SAID[how]}: ${text.length > 60 ? `${text.slice(0, 60).trimEnd()}…` : text}${list.length > 1 ? `, and ${list.length - 1} more` : ""}`;
}
