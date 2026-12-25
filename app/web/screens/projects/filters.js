// The filter language (core/projects/src/filter.rs) taken apart and put
// together again: what the menu, the chips and the field all work on is one
// text, the one a view saves
"use strict";

const KEYS = { assignee: "assignee", a: "assignee", assigned: "assignee", creator: "creator", author: "creator", by: "creator",
  status: "status", s: "status", state: "status", label: "label", l: "label", labels: "label", priority: "priority", p: "priority",
  due: "due", created: "created", updated: "updated", project: "project", milestone: "milestone", cycle: "cycle",
  estimate: "estimate", e: "estimate", points: "estimate", has: "has", is: "is", number: "number", id: "number", n: "number" };

const lower = (s) => s.toLowerCase();
const bare = (s) => s.replace(/"((?:\\"|[^"])*)"/gu, (_, x) => x.replaceAll("\\\"", "\""));
const quote = (s) => (/[\s",]/u.test(s) ? `"${s.replaceAll("\"", "\\\"")}"` : s);
const QUOTED = "\"(?:\\\\\"|[^\"])*\"";
const TOKEN = new RegExp(`(?:${QUOTED}|\\S)+`, "gu");
const TERM = new RegExp(`^(-?)((?:${QUOTED}|[^":])+):(>=|<=|>|<|=)?(.+)$`, "u");
const VALUE = new RegExp(`(?:${QUOTED}|[^,])+`, "gu");

// The text as its terms, in order: { raw } for words, and for a field also
// its key (a custom field's own name), `not`, `op` and `values`. `custom`
// is the team's custom fields' names
export function terms(text, custom = []) {
  return (text.match(TOKEN) ?? []).map((raw) => {
    const [, not, k, op = "", rest] = raw.match(TERM) ?? [];
    const key = k && (KEYS[lower(k)] ?? custom.find((c) => lower(c) === lower(bare(k))));
    const values = key ? (rest.match(VALUE) ?? []).map((v) => bare(v).trim()).filter(Boolean) : [];
    return values.length ? { raw, key, not: not === "-", op: op === "=" ? "" : op, values } : { raw };
  });
}

export function term({ key, not = false, op = "", values }) {
  const raw = `${not ? "-" : ""}${quote(key)}:${op}${values.map(quote).join(",")}`;
  return { raw, key, not, op, values };
}

export const text = (list) => list.map((t) => t.raw).join(" ");

export const has = (t, value) => t.values.some((v) => lower(v) === lower(value));

// one value of a field's term at `i` turned on or off: a term with no value
// left goes, and with no term there yet one is added
export function flip(list, i, key, value, on) {
  const t = list[i] ?? { key, values: [] };
  const values = [...t.values.filter((v) => lower(v) !== lower(value)), ...(on ? [value] : [])];
  const now = values.length ? [term({ ...t, op: "", values })] : [];
  return list[i] ? list.toSpliced(i, 1, ...now) : [...list, ...now];
}
