// The marked runs of a block's text in the window: { text, marks: [names],
// color, highlight, link, emoji: the picture of a name, date: the day meant (dates.js), mention: the person, page: the page it leads to, line: the one line of it }. The app has the last word at the next read; here
// they follow the typing, so a mark is seen the moment it is made
"use strict";

import { addressIn } from "../../kit/mdparts.js";

import { change } from "./take.js";

// as in the core: these go on under what is typed behind them, the others stop
const GROWS = ["bold", "italic", "underline", "strike", "color", "highlight"];
const STOPS = ["code", "link", "emoji", "date", "mention"];
const SAID = ["color", "highlight", "link", "emoji", "date", "mention", "page", "line"];
// a link to a page is made by an edit of its own
const TOLD = SAID.filter((k) => k !== "page" && k !== "line");
const ORDER = ["bold", "code", "italic", "strike", "underline"];

const keys = (r) => [...r.marks, ...SAID.filter((k) => r[k])];
const value = (r, key) => (SAID.includes(key) ? r[key] : r.marks.includes(key));
export const alike = (a, b) => ORDER.every((k) => a.marks.includes(k) === b.marks.includes(k)) && SAID.every((k) => (a[k] || "") === (b[k] || ""));

const bare = (text) => ({ text, marks: [] });
function put(r, key, to) {
  const out = { ...r, marks: r.marks.filter((m) => m !== key) };
  if (SAID.includes(key)) { delete out[key]; if (to) out[key] = to; } else if (to) out.marks = ORDER.filter((m) => m === key || out.marks.includes(m));
  return out;
}

// next to each other and alike is one run; none at all is undefined, as the app says it
export function tidy(runs) {
  const out = [];
  for (const r of runs) {
    if (!r.text) continue;
    const last = out.at(-1);
    if (last && alike(last, r)) last.text += r.text; else out.push({ ...r });
  }
  return out.some((r) => keys(r).length) ? out : undefined;
}

export const runsOf = (b) => b.spans ?? (b.text ? [bare(b.text)] : []);
export function cut(runs, start, end) {
  const out = [];
  let at = 0;
  for (const r of runs) {
    const text = r.text.slice(Math.max(0, start - at), Math.max(0, end - at));
    if (text) out.push({ ...r, text });
    at += r.text.length;
  }
  return out;
}
const long = (runs) => runs.reduce((n, r) => n + r.text.length, 0);

// `key` over start..end: `to` true or a value, or nothing to take it away
export function marked(runs, start, end, key, to) {
  return tidy([...cut(runs, 0, start), ...cut(runs, start, end).map((r) => put(r, key, to)), ...cut(runs, end, long(runs))]);
}

// what all of start..end carries of `key`: true or the value, else false
export function carried(runs, start, end, key) {
  const part = cut(runs, start, end);
  const first = part[0] && value(part[0], key);
  return first && part.every((r) => value(r, key) === first) ? first : false;
}

// the marks a letter typed at `at` gets by itself
export function under(runs, at) {
  const left = cut(runs, at - 1, at)[0], right = cut(runs, at, at + 1)[0];
  let r = bare("");
  if (left) for (const k of keys(left)) if (GROWS.includes(k) || (right && value(right, k) === value(left, k))) r = put(r, k, value(left, k));
  return r;
}

// the runs once `was` was typed into `now`, and where what is new stands.
// `caret`: where the cursor is, which says which of three like letters is new
export function typed(runs, was, now, caret) {
  let { from, to, by } = change(was, now);
  if (by > 0 && caret >= by && was.slice(0, caret - by) === now.slice(0, caret - by) && was.slice(caret - by) === now.slice(caret)) from = to = caret - by;
  const end = to + by;
  return { from, end, spans: tidy([...cut(runs, 0, from), { ...under(runs, from), text: now.slice(from, end) }, ...cut(runs, to, was.length)]) };
}

// What to tell the app once `was` was typed into `now`, marked `spans`. It
// marks what is new by what stands before it, as `typed` does without the
// cursor. In or beside code or a link it goes by where the person once began
// and ended it, which the window does not see: there it is always told
export function toTell(runs, was, now, spans) {
  const guess = typed(runs, was, now), say = differ(guess.spans, spans, now.length);
  const { from, end } = guess;
  if (end > from) for (const key of STOPS) {
    const beside = [cut(runs, from - 1, from)[0], cut(runs, was.length - (now.length - end), was.length)[0]];
    if (beside.some((r) => r && value(r, key)) && !say.some((d) => d.key === key)) say.push({ start: from, end, key, to: carried(spans ?? [], from, end, key) });
  }
  return say;
}

// the marks that make `now` of `was`, over the same text: [{ start, end, key, to }]
export function differ(was, now, length) {
  const out = [];
  if (!was && !now) return out;
  // where either begins a new run: between two of those all is alike
  const edges = new Set([length]);
  for (const runs of [was, now]) { let at = 0; for (const r of runs ?? []) { edges.add(at); at += r.text.length; } }
  const at = [...edges, 0].sort((a, b) => a - b).filter((x, i, l) => x !== l[i - 1]);
  for (const key of [...ORDER, ...TOLD]) {
    for (let i = 1; i < at.length; i++) {
      const [start, end] = [at[i - 1], at[i]];
      const to = carried(now ?? [], start, end, key);
      if (to === carried(was ?? [], start, end, key)) continue;
      const last = out.at(-1);
      if (last?.key === key && last.end === start && last.to === to) last.end = end; else out.push({ start, end, key, to });
    }
  }
  return out;
}

// with nothing chosen: what the next letter gets once `key` is pressed, as the
// marks that differ from what it would get anyway. null: as it would anyway
export function turned(runs, at, set, key) {
  const has = value(under(runs, at), key);
  const now = key in (set ?? {}) ? set[key] : has;
  const next = { ...set, [key]: !now };
  if (next[key] === has) delete next[key];
  return Object.keys(next).length ? next : null;
}

// an address as a link may have it, the scheme put before one typed without; "" for none
export function address(t) {
  const u = t.trim();
  if (!u || /\s/.test(u)) return "";
  const whole = /^[a-z][a-z0-9+.-]*:/i.test(u) && !/^[^/:]+\.[^/:]+:\d/.test(u) ? u : `https://${u}`;
  if (!/^https?:\/\/[^/]/i.test(whole) || whole.length > 2048) return "";
  try { return new URL(whole).hostname ? whole : ""; } catch { return ""; }
}

// Markdown's marks around words: { from, end, inner, key, to } once the letter
// just typed at `at` closed one, else null
const AROUND = [["**", "bold"], ["__", "bold"], ["~~", "strike"], ["~", "strike"], ["`", "code"], ["*", "italic"], ["_", "italic"]];
export function around(text, at) {
  const left = text.slice(0, at);
  const link = /\[([^\]\n]+)\]\(([^()\s]+)\)$/.exec(left);
  if (link && address(link[2])) return { from: at - link[0].length, end: at, inner: link[1], key: "link", to: address(link[2]) };
  for (const [sign, key] of AROUND) {
    if (!left.endsWith(sign)) continue;
    const from = left.lastIndexOf(sign, at - 2 * sign.length - 1);
    const inner = from < 0 ? "" : left.slice(from + sign.length, at - sign.length);
    // (a lone star that is half of two is not one yet, and a name_like_this is a word)
    if (!inner || /^\s|\s$|\n/.test(inner) || inner.includes(sign[0]) || left[from - 1] === sign[0] || (sign[0] === "_" && /[\p{L}\p{N}]/u.test(left[from - 1] ?? ""))) continue;
    return { from, end: at, inner, key, to: true };
  }
  return null;
}

// runs as they are seen where Markdown reads an address in the words as a link
export function addressed(runs) {
  return tidy(runs.flatMap((r) => (r.link || r.marks.includes("code") ? [r]
    : r.text.split(/(https?:\/\/[^\s<>]+)/i).flatMap((t, i) => {
      if (!(i % 2)) return t ? [{ ...r, text: t }] : [];
      const to = addressIn(t);
      return address(to) !== to ? [{ ...r, text: t }] : [{ ...r, text: to, link: to }, ...(to === t ? [] : [{ ...r, text: t.slice(to.length) }])];
    }))));
}
