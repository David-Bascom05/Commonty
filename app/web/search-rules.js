// What the one search (one-search.js) decides by: chips, the apps they leave,
// and the order of what is found
"use strict";

// A chip is { app } for an app alone, or { app, kind, value } for what an app
// narrows by
export const same = (a, b) => a.app === b.app && a.kind === b.kind && a.value === b.value;
export const addChip = (chips, c) => (chips.some((x) => same(x, c)) ? chips : [...chips, c]);

/** The apps `chips` leave, or null for all of them */
export const appsOf = (chips) => (chips.length ? [...new Set(chips.map((c) => c.app))] : null);
/** What one app is asked to narrow by: its own alone */
export const chipsFor = (chips, app) => chips.filter((c) => c.app === app && c.kind).map(({ kind, value }) => ({ kind, value }));

/** An app's name typed at the beginning and a space after it: that app and
 *  the words left, or null. `names`: [key, name] of those that can be chosen */
export function namedApp(text, names) {
  const low = text.toLowerCase();
  const [key, name] = names.find(([, n]) => low.startsWith(`${n.toLowerCase()} `)) ?? [];
  return key ? { app: key, rest: text.slice(name.length + 1) } : null;
}

// how good an app's best result is: what is called exactly so, what begins
// so, then by name, by what it says, by what it looks like
const KINDS = ["named", "said", "looks"];
export function goodness(hits, words) {
  if (!hits.length) return 99;
  const q = words.trim().toLowerCase();
  return Math.min(...hits.slice(0, 20).map((h) => {
    const t = h.title.toLowerCase(), by = KINDS.indexOf(h.how);
    return by > 0 || !q ? 2 + Math.max(by, 0) : t === q ? 0 : t.startsWith(q) ? 1 : 2;
  }));
}
/** The groups, the best first. Those in `shown` keep their places: nothing
 *  moves under the pointer because a slower app answered. `groups`: { app, good } */
export function inOrder(groups, shown, order) {
  const at = (g) => { const i = order.indexOf(g.app); return i < 0 ? order.length : i; };
  const left = groups.filter((g) => !shown.includes(g.app)).sort((a, b) => a.good - b.good || at(a) - at(b));
  return [...shown.map((app) => groups.find((g) => g.app === app)).filter(Boolean), ...left];
}

/** How many, as it is said: the app's own number, or as many as it gave */
export const many = (f) => (f.n ?? f.hits.length);
export const said = (n, more) => `${n.toLocaleString()}${more ? "+" : ""}`;
