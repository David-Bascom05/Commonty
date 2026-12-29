// An issue's properties as symbols: each an icon, an avatar or a coloured dot,
// with a word only where the symbol does not say it all, and the list it opens.
// One table for a row, a card, New issue and the issue's own page, so a
// property looks and answers the same in each of them
"use strict";

import { el, icon } from "../../kit/dom.js";

export const PRIORITY = ["No priority", "Urgent", "High", "Medium", "Low"];
const PRIORITY_ICON = ["none", "urgent", "high", "medium", "low"];
const STATUS_ICON = { triage: "triage", backlog: "backlog", unstarted: "todo", started: "started", completed: "done", cancelled: "cancelled" };
const PROJECT_ICONS = ["repo", "box", "folder", "issue", "clock", "globe", "team", "person", "code", "terminal", "branch", "laptop", "phone", "photos", "film", "music", "game", "camera", "comment", "mail", "bell", "key", "lock", "label", "gear", "pen"];

export { PROJECT_ICONS };
// a project's icon: one of the kit's, by name; what a project without one shows
export const projectIcon = (p) => (PROJECT_ICONS.includes(p?.icon) ? p.icon : "repo");
export const initials = (name) => (name ?? "?").split(/\s+/u).map((w) => w[0]).join("").slice(0, 2).toUpperCase();

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
export function shortDate(d) {
  const [y, m, day] = d.split("-").map(Number);
  // the year only where the day could be another year's: over half a year away
  const far = Math.abs(Date.UTC(y, m - 1, day) - Date.now()) > 183 * 864e5;
  return `${day} ${MONTHS[m - 1]}${far ? ` ${y}` : ""}`;
}
// the person's own day, as core writes one; `days` from now
export function dayFrom(days, now = new Date()) {
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + days);
  return [d.getFullYear(), String(d.getMonth() + 1).padStart(2, "0"), String(d.getDate()).padStart(2, "0")].join("-");
}

// the Monday of this week: a first cycle that starts there is under way at once
export const thisMonday = (now = new Date()) => dayFrom(-((now.getDay() + 6) % 7), now);

// ---- the marks ----

// `later`: a second or third status of work under way is further round
export const statusMark = (kind = "backlog", later = false) => { const i = icon(`status-${later ? "later" : STATUS_ICON[kind] ?? "backlog"}`, 16); i.classList.add("pj-dot", `k-${kind}`); return i; };
export const priorityMark = (p) => { const i = icon(`priority-${PRIORITY_ICON[p] ?? "none"}`, 16); i.classList.add("pj-prio", `p${p}`); return i; };
export const face = (name) => el("span", { className: "pj-avatar", text: initials(name) });
export const dot = (color) => el("span", { className: "pj-swatch", style: `--c:${color}` });

// something of note, said by a symbol: its words are its name and its tooltip
export const sign = (name, words, n = null) => el("span", { className: "pj-sign", role: "img", ariaLabel: words, title: words }, icon(name, 14), n === null ? null : el("span", { className: "w", text: String(n) }));
// a day near today as people say it
export function nearDay(d) {
  const at = [-1, 0, 1].find((n) => dayFrom(n) === d);
  return at === undefined ? shortDate(d) : ["Yesterday", "Today", "Tomorrow"][at + 1];
}

const statusOf = (m, id) => m?.statuses.find((s) => s.id === id);
export const markOfStatus = (m, s) => statusMark(s?.kind, s?.kind === "started" && m.statuses.find((x) => x.kind === "started") !== s);
const nameIn = (list, id) => list?.find((x) => x.id === id)?.name ?? "";

// the first nine by digit, and 0 for none of them
const digits = (items) => { let n = 0; return items.map((o) => (o.value === null || o.none ? { ...o, key: "0" } : n < 9 ? { ...o, key: String(++n) } : o)); };

export const OTHER_DAY = "other"; // the choice that asks for a date
function days(now) {
  const today = new Date();
  const friday = (5 - today.getDay() + 7) % 7 || 7;
  const near = [["Today", 0], ["Tomorrow", 1], ["Friday", friday], ["In a week", 7], ["In two weeks", 14]]
    .filter(([, n], i, all) => all.findIndex((x) => x[1] === n) === i)
    .map(([label, n]) => ({ value: dayFrom(n), label, hint: shortDate(dayFrom(n)), icon: "calendar" }));
  return [...(now && !near.some((d) => d.value === now) ? [{ value: now, label: shortDate(now), icon: "calendar" }] : []), ...near, { value: OTHER_DAY, label: "Another day…", icon: "calendar" }];
}

// ---- the properties ----
// `key`: its field; `hot`: the key that opens it; `mark(m, v)`, `word(m, v)`:
// how a value looks and what it says ("" for none; `short`: beside the mark; `few`: in a row); `items(m, r)`: its list
export const SYMBOLS = {
  Status: { key: "status", hot: "S", mark: (m, v) => markOfStatus(m, statusOf(m, v)), word: (m, v) => statusOf(m, v)?.name ?? "",
    items: (m) => m.statuses.map((s) => ({ value: s.id, label: s.name, mark: () => markOfStatus(m, s) })) },
  Priority: { key: "priority", hot: "P", mark: (m, v) => priorityMark(v ?? 0), word: (m, v) => (v ? PRIORITY[v] : ""),
    items: () => [0, 1, 2, 3, 4].map((p) => ({ value: p, none: !p, label: PRIORITY[p], mark: () => priorityMark(p) })) },
  Assignee: { key: "assignee", hot: "A", mark: (m, v) => (v ? face(m?.people.find((p) => p.account === v)?.name ?? v) : icon("nobody", 20)), word: (m, v) => (v ? m?.people.find((p) => p.account === v)?.name ?? v : ""),
    items: (m) => [{ value: null, label: "No assignee", icon: "nobody" }, ...m.people.filter((p) => p.kind !== "guest").map((p) => ({ value: p.account, label: p.name, mark: () => face(p.name) }))] },
  Labels: { key: "labels", hot: "L", many: true, mark: () => icon("label", 16), word: (m, v) => (v ?? []).map((l) => nameIn(m?.labels, l)).filter(Boolean).join(", "),
    items: (m) => m.labels.map((l) => ({ value: l.id, label: l.name, mark: () => dot(l.color) })) },
  Project: { key: "project", mark: (m, v) => icon(projectIcon(m?.projects.find((p) => p.id === v)), 16), word: (m, v) => nameIn(m?.projects, v),
    items: (m) => [{ value: null, label: "No project", icon: "minus" }, ...m.projects.map((p) => ({ value: p.id, label: p.name, icon: projectIcon(p) }))] },
  Milestone: { key: "milestone", mark: () => icon("milestone", 16), word: (m, v) => nameIn(m?.milestones, v),
    items: (m, r) => [{ value: null, label: "No milestone", icon: "minus" }, ...m.milestones.filter((x) => x.project === r?.project).map((x) => ({ value: x.id, label: x.name, icon: "milestone", hint: x.date ? shortDate(x.date) : undefined }))] },
  Cycle: { key: "cycle", mark: () => icon("cycle", 16), word: (m, v) => { const c = m?.cycles.find((x) => x.id === v); return c ? `Cycle ${c.number}` : ""; }, few: (m, v) => String(m.cycles.find((x) => x.id === v).number),
    items: (m) => [{ value: null, label: "No cycle", icon: "minus" }, ...m.cycles.map((c) => ({ value: c.id, label: `Cycle ${c.number}`, icon: "cycle", hint: c.start && c.end ? `${shortDate(c.start)} to ${shortDate(c.end)}` : undefined }))] },
  Estimate: { key: "estimate", hot: "E", mark: () => icon("estimate", 16), word: (m, v) => (v === null || v === undefined ? "" : m?.scale.find((s) => s.value === v)?.word ?? String(v)),
    items: (m) => [{ value: null, label: "No estimate", icon: "minus" }, ...m.scale.map((s) => ({ value: s.value, label: s.word, icon: "estimate" }))] },
  "Due date": { key: "due", hot: "Shift D", mark: () => icon("calendar", 16), word: (m, v) => (v ? shortDate(v) : ""),
    items: (m, r) => [{ value: null, label: "No due date", icon: "minus" }, ...days(r?.due)] },
};
// ---- a project's ----

export const STATE_WORD = { planned: "Planned", started: "Started", paused: "Paused", completed: "Completed", cancelled: "Cancelled" };
export const HEALTH_WORD = { onTrack: "On track", atRisk: "At risk", offTrack: "Off track" };
const stateMark = (v) => (v === "paused" ? icon("pause", 16) : statusMark(v === "planned" ? "backlog" : v));
export const healthMark = (v) => { const i = icon("issue", 16); i.classList.add("pj-prio", `h-${v}`); return i; };
const personIn = (m, a) => m?.people.find((p) => p.account === a)?.name ?? a;
// a guest is offered where they are in the project
const people = (m, p) => m.people.filter((x) => x.kind !== "guest" || p.members.includes(x.account)).map((x) => ({ value: x.account, label: x.name, mark: () => face(x.name) }));
const dated = (label) => ({ mark: () => icon("calendar", 16), word: (m, v) => (v ? shortDate(v) : ""), short: (m, v) => `${label} ${shortDate(v)}` });

export const PROJECT_SYMBOLS = {
  State: { key: "state", mark: (m, v) => stateMark(v), word: (m, v) => STATE_WORD[v] ?? "", items: () => Object.entries(STATE_WORD).map(([value, label]) => ({ value, label, mark: () => stateMark(value) })) },
  Lead: { key: "lead", mark: (m, v) => (v ? face(personIn(m, v)) : icon("nobody", 20)), word: (m, v) => (v ? personIn(m, v) : ""),
    items: (m, p) => [{ value: null, label: "No lead", icon: "nobody" }, ...people(m, p)] },
  Members: { key: "members", many: true, mark: (m, v) => (v?.length ? el("span", { className: "pj-marks" }, ...v.slice(0, 4).map((a) => face(personIn(m, a)))) : icon("team", 16)),
    word: (m, v) => (v ?? []).map((a) => personIn(m, a)).join(", "), short: (m, v) => (v.length > 4 ? `+${v.length - 4}` : ""), items: people },
  Start: { key: "start", ...dated("Start"), items: (m, p) => [{ value: null, label: "No start", icon: "minus" }, ...days(p.start)] },
  Target: { key: "target", ...dated("Target"), items: (m, p) => [{ value: null, label: "No target", icon: "minus" }, ...days(p.target)] },
};

export const itemsOf = (p, m, r) => digits(p.items(m, r));

// The symbol of one property. `words`: "set" says a value beside the mark,
// "few" the least that says it, "always" the property's name where there is
// none, "" nothing. `still`: shown,
// not pressed. `of`: what several issues have ({ value }, or { values } where
// they differ, or labels some have). Its name and its tooltip say all of it,
// whatever is seen
export function symbol(name, m, value, { p = SYMBOLS[name], words = "set", still = false, of = null, onclick, cls = "" } = {}) {
  const b = still ? el("span", { role: "img" }) : el("button", { type: "button", ariaHasPopup: "dialog", tabIndex: onclick ? 0 : -1, onclick }); // hundreds in a list, heard by it: a part of the kit each would be slow
  if (of?.values || of?.some?.length) dressMixed(b, name, m, of, p); else dress(b, name, m, of ? of.value : value, { p, words });
  if (cls) b.className += ` ${cls}`;
  return b;
}

// the same element shows another value: what has the focus keeps it
export function dress(b, name, m, value, { p = SYMBOLS[name], words = "set" } = {}) {
  const word = p.word(m, value);
  const own = b.className.split(" ").filter((c) => c && c !== "pj-sym" && c !== "unset");
  b.className = ["pj-sym", ...own, ...(word ? [] : ["unset"])].join(" ");
  b.dataset.prop = name;
  b.ariaLabel = `${name}: ${word || "none"}`;
  b.title = `${name}: ${word || "none"}${p.hot && b.matches("button") ? ` (${p.hot})` : ""}`;
  if (name === "Labels" && word) b.replaceChildren(...labelMarks(m, value, words));
  else b.replaceChildren(p.mark(m, value), ...(words && word ? [(words === "few" ? p.few : p.short)?.(m, value) ?? word].filter(Boolean).map((text) => el("span", { className: "w", text })) : words === "always" ? [el("span", { className: "w", text: name })] : []));
}

// up to three that look different: a day's is a calendar, whichever day
const marksOf = (all) => all.filter((x, i) => all.findIndex((y) => y.isEqualNode(x)) === i).slice(0, 3);

// Issues that differ: up to three of the values' marks over each other and
// "Mixed"; of labels, those only some have are dashed
function dressMixed(b, name, m, { value, values, some }, p) {
  const say = (v) => p.word(m, v) || "none";
  const title = some ? [...value.map((l) => say([l])), ...some.map((l) => `${say([l])} (some)`)].join(", ") : `mixed: ${values.map(say).join(", ")}`;
  b.className = "pj-sym mixed";
  b.dataset.prop = name;
  b.ariaLabel = `${name}: ${title}`;
  b.title = `${name}: ${title}${p.hot ? ` (${p.hot})` : ""}`;
  if (!some) { b.replaceChildren(el("span", { className: "pj-marks" }, ...marksOf(values.map((v) => p.mark(m, v)))), el("span", { className: "w", text: "Mixed" })); return; }
  const part = labelMarks(m, some, "always");
  for (const x of part) x.classList.add("some");
  b.replaceChildren(...labelMarks(m, value, "always"), ...part);
}

// two labels by name; of more, their dots and how many
function labelMarks(m, ids, words) {
  const all = ids.map((id) => m?.labels.find((l) => l.id === id)).filter(Boolean);
  if (words === "always" || all.length < 3) return all.map((l) => el("span", { className: "pj-label", style: `--c:${l.color}` }, el("span", { className: "w", text: l.name })));
  return [el("span", { className: "pj-dots" }, ...all.slice(0, 4).map((l) => dot(l.color))), el("span", { className: "w", text: `${all.length} labels` })];
}
