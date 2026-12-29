// Projects' Inbox and notification settings (docs/design/projects.md,
// Notifications). Each draws at once from the last answer the app gave and
// asks again behind; a change is painted first and saved behind. What a
// person follows, reads, snoozes or mutes is theirs: the app keeps it in
// their own file, never in a team's records
"use strict";

import { el, icon } from "../../kit/dom.js";
import { dayFrom, markOfStatus, nearDay, projectIcon, statusMark } from "./symbols.js";
import { has } from "./filters.js";
import { invoke, refresh, settingsWrite, status, when } from "../../app.js";
import { noteSwitches } from "../../shared/notify/switches.js";
import { act, addLine, choice, seg } from "./parts.js";

let ctx = null; // { ask, picker, moveTo, openIssue, draw, refresh, fail, toast }

let inboxAns = null;
let archivedAns = null;
let alarmsAns = null;
let settingsAns = null;
let showArchived = false;
// a lock: what was read goes
export function forget() { inboxAns = null; archivedAns = null; alarmsAns = null; settingsAns = null; showArchived = false; front = new Set(); }

export function init(c) { ctx = c; }

export async function load(place) {
  if (place.kind === "inbox" || (place.kind === "issue" && place.from?.kind === "inbox")) {
    const [a, b] = await Promise.all([ctx.ask({ do: "inbox", archived: showArchived }), ctx.ask({ do: "alarms" })]);
    if (showArchived) archivedAns = a; else inboxAns = a;
    alarmsAns = b;
  }
  if (place.kind === "notify" || (place.kind === "settings" && !place.team)) settingsAns = await ctx.ask({ do: "notifySettings" });
}

// ---- the inbox ----

const WHAT = {
  assigned: "assigned you", unassigned: "took you off", mentioned: "mentioned you", comment: "commented",
  status: "changed the status", subIssue: "added a sub-issue", blocker: "closed a blocking issue", update: "posted an update", answered: "answered an update", triage: "filed it for triage", reminder: "Reminder",
};

function noteLine(n) {
  if (n.what === "passed") return n.detail ? `passed it on to ${n.detail}` : "handed it back";
  if (n.what === "status" && n.detail) return `set the status to ${n.detail}`;
  if (n.what === "subIssue" && n.detail) return `added ${n.detail}`;
  if (n.what === "blocker" && n.detail) return `closed ${n.detail}`;
  return WHAT[n.what] ?? n.what;
}

// what is quoted of what they wrote
const SAID = ["comment", "mentioned", "update", "answered"];

const shown = () => (showArchived ? archivedAns : inboxAns);
// the issues the inbox leads to, each once, as they stand in it
export function issues() {
  const { alarms, notes, later } = listed();
  return [...new Set([...alarms, ...ordered(notes).flat(), ...later].map((x) => x.issue).filter(Boolean))];
}
const notesOf = (issue) => (shown()?.notes ?? []).filter((n) => n.issue === issue);

const send = (notes, action, extra = {}) => ctx.ask({ do: "note", ids: notes.map((n) => n.id), action, archived: showArchived, ...extra });
function mark(notes, action, { until } = {}) {
  for (const a of [inboxAns, archivedAns]) {
    if (!a) continue;
    for (const x of a.notes) if (notes.some((n) => n.id === x.id)) x.read = action === "unread" ? false : action === "read" || x.read;
    const some = (l) => (l ?? []).filter((x) => notes.some((n) => n.id === x.id));
    if (action === "snooze" && a === inboxAns) a.later = [...some(a.notes).map((x) => ({ ...x, snoozed: until })), ...(a.later ?? [])].sort((x, y) => x.snoozed - y.snoozed);
    if (action === "unsnooze") { a.notes = [...a.notes, ...some(a.later)].sort((x, y) => y.at - x.at); a.later = a.later?.filter((x) => !notes.some((n) => n.id === x.id)); }
    if (GONE.includes(action)) a.notes = a.notes.filter((x) => !notes.some((n) => n.id === x.id));
    a.unread = rowsOf(a.notes.filter((x) => !x.read && !x.archived)).length;
  }
}
const GONE = ["archive", "snooze", "unarchive"];
async function noteDo(notes, action, extra) {
  const open = ctx.open(), before = issues();
  mark(notes, action, extra);
  const said = send(notes, action, extra);
  // the open one went: the next is read
  const left = issues();
  if (open && before.includes(open) && !left.includes(open)) {
    const next = left[before.indexOf(open)] ?? left.at(-1);
    ctx.moveTo(next ? { kind: "issue", id: next, from: { kind: "inbox" } } : { kind: "inbox" });
  } else ctx.draw();
  try {
    await said;
    if (action === "archive") ctx.toast("Archived", "", () => noteDo(notes, "unarchive"));
  } catch (e) { ctx.fail(e); }
  ctx.refresh();
}

// when the first unread word on an issue was said: it is opened there
export const since = (issue) => notesOf(issue).filter((n) => !n.read && ["comment", "mentioned"].includes(n.what)).reduce((at, n) => Math.min(at, n.at), Infinity);

// an issue was opened from here: what was said of it is read
export function seen(issue) {
  const notes = notesOf(issue).filter((n) => !n.read);
  if (!notes.length) return;
  mark(notes, "read");
  send(notes, "read").catch(ctx.fail);
}

// a key, for all that is said of the open issue
export function does(action) {
  const notes = listed().notes.filter((n) => n.issue === ctx.open());
  if (!notes.length) return;
  if (action === "snooze") snooze(notes);
  else if (action === "archive" && showArchived) noteDo(notes, "unarchive");
  else noteDo(notes, action === "unread" && notes.some((n) => !n.read) ? "read" : action);
}

function snooze(notes) {
  const now = Math.floor(Date.now() / 1000);
  const morning = new Date(); morning.setHours(9, 0, 0, 0); morning.setDate(morning.getDate() + 1);
  const monday = new Date(morning); monday.setDate(monday.getDate() + ((8 - monday.getDay()) % 7));
  ctx.picker("Snooze until", [
    { value: now + 3600, label: "In an hour" },
    { value: Math.floor(morning / 1000), label: "Tomorrow morning" },
    { value: Math.floor(monday / 1000), label: "Next week" },
  ], { onpick: (until) => noteDo(notes, "snooze", { until }) });
}

const small = (cls, name, label, onclick) => el("c-iconbutton", { className: cls, icon: name, label, size: "small", onclick });

// ---- the inbox's filter ----

// what it is filtered by that a list of issues is not
export const OWN = ["type", "team"];
const TYPES = [["assigned", "Assigned", "person"], ["mentioned", "Mentions", "at"], ["comments", "Comments", "comment"], ["status", "Status changes", "status-started"], ["subIssues", "Sub-issues", "branch"],
  ["dates", "Moved dates", "calendar"], ["blocker", "No longer blocked", "blocked"], ["updates", "Project updates", "repo"], ["triage", "Triage", "inbox"], ["due", "Due soon", "clock"]];
export function fields() {
  const ms = ctx.teams(), once = (all) => [...new Map(all.map((x) => [x[0].toLowerCase(), x])).values()];
  return [
    { key: "type", icon: "bell", name: "Type", values: TYPES },
    { key: "status", icon: "status-started", name: "Status", values: [["open", "Any open", "status-todo"], ["closed", "Any closed", "status-done"], ...once(ms.flatMap((m) => m.statuses.map((x) => [x.name, x.name, () => markOfStatus(m, x)])))] },
    { key: "project", icon: "repo", name: "Project", values: [["none", "No project", "minus"], ...once(ms.flatMap((m) => m.projects.map((p) => [p.name, p.name, projectIcon(p)])))] },
    { key: "team", icon: "team", name: "Team", values: once(ms.map((m) => [m.name, m.name, "team"])) },
  ];
}
function fits(n, list) {
  const closed = ["completed", "cancelled"].includes(n.status?.kind);
  const is = { type: [n.kind ?? "due"], team: [n.teamName], project: [n.projectName ?? "none"], status: n.status ? [n.status.name, closed ? "closed" : "open"] : [] };
  return list.every((t) => !is[t.key] || is[t.key].some((v) => v && has(t, v)) !== t.not);
}
const listed = () => { const list = ctx.filter.terms(); return { list, notes: (shown()?.notes ?? []).filter((n) => fits(n, list)), alarms: showArchived ? [] : (alarmsAns?.alarms ?? []).filter((a) => fits(a, list)),
  later: showArchived || ctx.filter.shape().hide.includes("snoozed") ? [] : (inboxAns?.later ?? []).filter((n) => fits(n, list)) }; };

// The rows as they are ordered. Unread first: one read here keeps its place
// until the inbox is left, or it would go from under the reader
let front = new Set();
export function left() { front = new Set(); }
function ordered(notes) {
  const rows = rowsOf(notes);
  if (ctx.filter.shape().order !== "unread") return rows;
  const key = (r) => r[0].issue ?? r[0].id;
  for (const r of rows) if (r.some((n) => !n.read)) front.add(key(r));
  return [...rows.filter((r) => front.has(key(r))), ...rows.filter((r) => !front.has(key(r)))];
}
const ORDERS = [["newest", "Newest first", "clock"], ["unread", "Unread first", "bell"]];
// how the inbox is shown, in the lists' own panel
export function display(shownBy, again, close) {
  const s = ctx.filter.shape(), on = !s.hide.includes("snoozed");
  return [shownBy("Order", s.order, ORDERS, (v) => { s.order = v; left(); again(); }),
    el("div", { className: "pj-select" }, el("span", { text: "Snoozed" }), el("c-toggle", { label: "Show snoozed", checked: on, onchange: (e) => { s.hide = e.detail ? [] : ["snoozed"]; again(); } })),
    el("div", { className: "foot" }, showArchived ? null : act("Mark all read", () => { close(); readAll(); }, { ic: "read" }), act("Settings", () => { close(); ctx.moveTo({ kind: "notify" }); }, { ic: "gear", title: "Notification settings" }))];
}

// how an issue stands, as its list shows it
const stand = (s) => { if (!s) return null; const i = statusMark(s.kind, s.later); i.classList.add("stand"); return el("span", { className: "standing", title: s.name, role: "img", ariaLabel: s.name }, i); };

// an issue once, by the newest said of it; a row's buttons are for all of it
function rowsOf(notes) {
  const by = new Map();
  for (const n of notes) { const k = n.issue ?? n.id; by.set(k, [...(by.get(k) ?? []), n]); }
  return [...by.values()];
}

function noteRow(all, later = false) {
  const [n] = all, unread = all.some((x) => !x.read);
  const open = () => {
    if (n.issue) { ctx.openIssue(n.issue); return; }
    if (unread) noteDo(all, "read");
    if (n.project) ctx.moveTo({ kind: "project", team: n.team, project: n.project, from: { kind: "inbox" } });
  };
  const name = n.title ?? n.projectName ?? "", said = SAID.includes(n.what) ? n.detail : "";
  return el("div", { className: `pj-note-row${unread ? " unread" : ""}${n.issue && n.issue === ctx.open() ? " on" : ""}`, role: "row", tabIndex: -1, dataset: { note: n.id },
    title: [`${n.key ? `${n.key} ` : ""}${name}`, ...all.map((x) => `${x.what === "reminder" ? "" : `${x.byName} `}${noteLine(x)}${SAID.includes(x.what) && x.detail ? `: ${x.detail}` : ""}`)].join("\n"),
    onclick: (e) => { if (!e.target.closest("button")) open(); } },
  el("span", { className: "dot", role: "img", ariaLabel: unread ? "Unread" : "Read" }), n.what === "reminder" ? icon("clock", 16) : ctx.face(n.byName),
  el("span", { className: "title" }, stand(n.status), n.key ? el("span", { className: "key", text: n.key }) : null, el("span", { className: "ttl", text: name })),
  el("span", { className: "line" }, el("span", { className: "what" }, ...(n.what === "reminder" ? [noteLine(n)] : [el("strong", { text: n.byName }), ` ${noteLine(n)}`])), said ? el("span", { className: "said", text: said }) : null),
  all.length > 1 ? el("span", { className: "more", title: `${all.length} notifications`, text: String(all.length) }) : null,
  later ? el("time", { title: "Snoozed until then", text: nearDay(dayFrom(0, new Date(n.snoozed * 1000))) }) : el("time", { text: when(n.at) }),
  el("span", { className: "acts" }, ...(showArchived || later ? [small("back", "inbox", "Back to inbox", () => noteDo(all, later ? "unsnooze" : "unarchive"))]
    : [small("read", unread ? "read" : "mail", unread ? "Read" : "Unread", () => noteDo(all, unread ? "read" : "unread")), small("snooze", "clock", "Snooze", () => snooze(all)), small("archive", "box", "Archive", () => noteDo(all, "archive"))])));
}

function dueRow(a) {
  return el("div", { className: `pj-note-row pj-due-row${a.overdue ? " late" : ""}${a.issue === ctx.open() ? " on" : ""}`, role: "row", title: `${a.key} ${a.title}: ${a.overdue ? "overdue since" : "due"} ${a.due}`, onclick: () => ctx.openIssue(a.issue) },
    el("span", { className: "dot" }), icon("clock", 16), el("span", { className: "title" }, stand(a.status), el("span", { className: "key", text: a.key }), el("span", { className: "ttl", text: a.title })),
    el("span", { className: "line" }, el("span", { className: "what", text: a.overdue ? "Overdue" : "Due" })), el("time", { text: nearDay(a.due) }));
}

async function readAll() {
  // those the filter shows, and no others
  const { list, notes } = listed();
  if (list.length) { const left = notes.filter((n) => !n.read); if (left.length) noteDo(left, "read"); return; }
  if (inboxAns) { inboxAns.notes.forEach((n) => { n.read = true; }); inboxAns.unread = 0; ctx.draw(); }
  try { inboxAns = await ctx.ask({ do: "readAll" }); } catch (e) { ctx.fail(e); }
  ctx.draw();
}

function drawInbox() {
  const ans = shown();
  const bar = el("div", { className: "pj-bar" },
    el("h1", { className: "pj-title", text: "Inbox" }),
    seg("Which", [[false, "Inbox"], [true, "Archived"]], showArchived, (v) => { showArchived = v; ctx.moveTo({ kind: "inbox" }); }),
    el("span", { className: "pj-grow" }), ctx.filter.button(),
    showArchived ? null : small("all-read", "read", "Mark all read", readAll), ctx.filter.display());
  const box = el("div", { className: "pj-listwrap pj-inbox" }, bar);
  if (ctx.filter.terms().length) bar.append(ctx.filter.chips(ctx.filter.terms()));
  if (!ans) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const { list: by, notes, alarms, later } = listed(), rows = ordered(notes), waiting = rowsOf(later);
  const list = el("div", { className: "pj-list", role: "grid", ariaLabel: "Notifications" });
  const head = (name, n) => el("div", { className: "pj-group", role: "rowgroup" }, el("span", { className: "name", text: name }), el("span", { className: "n", text: String(n) }));
  if (alarms.length) list.append(head("Due soon", alarms.length), ...alarms.map(dueRow), ...(rows.length || !by.length ? [head("Notifications", rows.length)] : []));
  list.append(...rows.map((r) => noteRow(r)));
  if (by.length && !rows.length && !alarms.length && !waiting.length) {
    import("../../kit/empty.js");
    list.append(el("c-empty", { icon: "filter", title: "Nothing matches the filter", action: el("c-button", { label: "Clear filter", variant: "secondary", onclick: () => ctx.filter.clear() }) }));
  } else if (!rows.length && !by.length) list.append(el("div", { className: "pj-none", text: showArchived ? "Nothing archived" : "Nothing new" }));
  if (waiting.length) list.append(head("Snoozed", waiting.length), ...waiting.map((r) => noteRow(r, true)));
  box.append(list);
  return box;
}

// the inbox, and beside it the issue that is open; where there is no room for
// both the open one has the page (projects.css)
export function split(open = null) {
  if (!open) import("../../kit/empty.js");
  const unread = inboxAns?.unread ?? 0;
  return el("div", { className: `pj-split${open ? " open" : ""}` }, drawInbox(),
    el("section", { className: "pj-split-open", ariaLabel: "Open issue" }, open ?? (inboxAns ? el("c-empty", { icon: "inbox", title: unread ? `${unread} unread` : "All read" }) : null)));
}

// ---- notification settings ----

const KIND_WORD = {
  assigned: "Assigned to me", mentioned: "Mentioned", comments: "Comments on issues I follow", status: "Status changes",
  subIssues: "New sub-issues", dates: "Dates moved by scheduling", blocker: "A blocking issue closed", updates: "Project updates",
  triage: "Guests' issues in triage", due: "Due dates",
};
const REACH = [["off", "Off", "minus"], ["inbox", "Inbox", "inbox"], ["popup", "Inbox and pop-up", "bell"]];

async function settingsDo(a, paint) {
  if (settingsAns && paint) { paint(settingsAns); ctx.draw(); }
  try { settingsAns = await ctx.ask(a); } catch (e) { ctx.fail(e); }
  ctx.draw();
}

function muteSomething() {
  const s = settingsAns;
  if (!s) return;
  const opts = s.teams.flatMap((t) => [{ value: { scope: { on: "team", id: t.id }, name: t.name }, label: t.name }, ...t.projects.map((p) => ({ value: { scope: { on: "project", id: p.id }, name: `${t.name} · ${p.name}` }, label: `${t.name} · ${p.name}` }))]);
  ctx.picker("Turn off", opts, {
    onpick: ({ scope, name }) => setTimeout(() => ctx.picker("Which notifications", [{ value: null, label: "Every kind" }, ...Object.entries(KIND_WORD).map(([value, label]) => ({ value, label }))], {
      onpick: (kind) => settingsDo(kind ? { do: "mute", scope, kind, on: true } : { do: "mute", scope, on: true }, () => { if (kind) s.off.push({ name, kind, scope }); else s.muted.push({ name, scope }); }),
    }), 0),
  });
}

export function drawSettings() {
  return el("div", { className: "pj-listwrap pj-notify" }, el("div", { className: "pj-bar" }, ctx.back(), el("h1", { className: "pj-title", text: "Notifications" })), settingsBody());
}

// what reaches the person: on its own page, and in Settings under "For me"
export function settingsBody() {
  const s = settingsAns;
  if (!s) return el("div", { className: "pj-loading", ariaBusy: "true" });
  const part = (name, title, ...rows) => el("section", { className: `sect ${name}` }, el("h2", { text: title }), el("div", { className: "card rows" }, ...rows.filter(Boolean)));
  const kinds = part("pj-notify-kinds", "What reaches you",
    // the pop-ups on this device alone; each kind's choice is the person's on all
    noteSwitches({ app: "projects", kinds: [["shared", "Shared with me"]], settings: status?.settings ?? {}, set: (name, value) => settingsWrite(() => invoke("set_setting", { name, value })).then(refresh, (e) => { ctx.fail(e); throw e; }) }),
    ...s.kinds.map((k) => el("div", { className: "pj-notify-row", dataset: { kind: k.kind }, title: KIND_WORD[k.kind] ?? k.kind },
      el("span", { className: "name", text: KIND_WORD[k.kind] ?? k.kind }),
      choice(KIND_WORD[k.kind] ?? k.kind, k.reach, REACH, (reach) => settingsDo({ do: "setReach", kind: k.kind, reach }, () => { k.reach = reach; })))));
  const off = [
    ...s.muted.map((m) => ({ text: `${m.name} · every kind`, on: { do: "mute", scope: m.scope, on: false }, gone: () => { s.muted = s.muted.filter((x) => x !== m); }, word: m.scope.on === "issue" ? "Unmute" : "Turn on" })),
    ...s.off.map((o) => ({ text: `${o.name} · ${(KIND_WORD[o.kind] ?? o.kind).toLowerCase()}`, on: { do: "mute", scope: o.scope, kind: o.kind, on: false }, gone: () => { s.off = s.off.filter((x) => x !== o); }, word: "Turn on" })),
  ];
  const quiet = part("pj-notify-off", "Turned off",
    ...off.map((o) => el("div", { className: "pj-notify-row", title: o.text }, el("span", { className: "name", text: o.text }),
      el("c-button", { label: o.word, variant: "secondary", size: "small", onclick: () => settingsDo(o.on, o.gone) }))),
    off.length ? null : el("p", { className: "pj-quiet", text: "Nothing turned off" }),
    addLine("Turn off a team or project", () => muteSomething()));
  const updates = s.teams.some((t) => t.projects.length) ? part("pj-notify-updates", "Project updates you follow", ...s.teams.flatMap((t) => t.projects.map((p) => el("div", { className: "pj-notify-row", title: `${t.name} · ${p.name}` }, el("span", { className: "name", text: `${t.name} · ${p.name}` }),
      el("c-toggle", { label: `Follow ${p.name}`, checked: p.subscribed, onchange: (e) => { p.subscribed = e.detail; ctx.ask({ do: "subscribeProject", project: p.id, on: e.detail }).catch(ctx.fail); } }))))) : null;
  return el("div", { className: "pj-notify-cols" }, kinds, el("div", { className: "pj-set-part" }, quiet, updates));
}
