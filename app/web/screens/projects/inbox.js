// Projects' Inbox and notification settings (docs/design/projects.md,
// Notifications). Each draws at once from the last answer the app gave and
// asks again behind; a change is painted first and saved behind. What a
// person follows, reads, snoozes or mutes is theirs: the app keeps it in
// their own file, never in a team's records
"use strict";

import { el, icon } from "../../shared/kit/dom.js";
import { when } from "../../app.js";

let ctx = null; // { ask, picker, moveTo, openIssue, draw, refresh, fail, toast }

let inboxAns = null;
let archivedAns = null;
let alarmsAns = null;
let settingsAns = null;
let showArchived = false;
// a lock: what was read goes
export function forget() { inboxAns = null; archivedAns = null; alarmsAns = null; settingsAns = null; showArchived = false; }

export function init(c) { ctx = c; }

export async function load(place) {
  if (place.kind === "inbox") {
    const [a, b] = await Promise.all([ctx.ask({ do: "inbox", archived: showArchived }), ctx.ask({ do: "alarms" })]);
    if (showArchived) archivedAns = a; else inboxAns = a;
    alarmsAns = b;
  }
  if (place.kind === "notify") settingsAns = await ctx.ask({ do: "notifySettings" });
}

// ---- the inbox ----

const WHAT = {
  assigned: "assigned you", unassigned: "took you off", mentioned: "mentioned you", comment: "commented",
  status: "changed the status", subIssue: "added a sub-issue", blocker: "closed a blocking issue", update: "posted an update", triage: "filed it for triage",
};

function noteLine(n) {
  if (n.what === "status" && n.detail) return `set the status to ${n.detail}`;
  if (n.what === "subIssue" && n.detail) return `added ${n.detail}`;
  if (n.what === "blocker" && n.detail) return `closed ${n.detail}`;
  return WHAT[n.what] ?? n.what;
}

async function noteDo(n, action, extra = {}) {
  const gone = ["archive", "snooze", "unarchive"].includes(action);
  for (const a of [inboxAns, archivedAns]) {
    if (!a) continue;
    const x = a.notes.find((y) => y.id === n.id);
    if (x && action === "read") x.read = true;
    if (x && action === "unread") x.read = false;
    if (gone) a.notes = a.notes.filter((y) => y.id !== n.id);
    a.unread = a.notes.filter((y) => !y.read && !y.archived).length;
  }
  ctx.draw();
  try { await ctx.ask({ do: "note", id: n.id, action, archived: showArchived, ...extra }); } catch (e) { ctx.fail(e); }
  ctx.refresh();
}

function snooze(n) {
  const now = Math.floor(Date.now() / 1000);
  const morning = new Date(); morning.setHours(9, 0, 0, 0); morning.setDate(morning.getDate() + 1);
  const monday = new Date(morning); monday.setDate(monday.getDate() + ((8 - monday.getDay()) % 7));
  ctx.picker("Snooze until", [
    { value: now + 3600, label: "In an hour" },
    { value: Math.floor(morning / 1000), label: "Tomorrow morning" },
    { value: Math.floor(monday / 1000), label: "Next week" },
  ], { onpick: (until) => noteDo(n, "snooze", { until }) });
}

function noteRow(n) {
  const open = () => {
    if (!n.read) noteDo(n, "read");
    if (n.issue) ctx.openIssue(n.issue);
    else if (n.project) ctx.moveTo({ kind: "project", team: n.team, project: n.project });
  };
  const act = (text, run) => el("button", { type: "button", className: "pj-act", text, onclick: run });
  return el("div", { className: `pj-row pj-note-row${n.read ? "" : " unread"}`, role: "row", tabIndex: -1, dataset: { note: n.id },
    title: `${n.byName} ${noteLine(n)}: ${n.key ? `${n.key} ` : ""}${n.title ?? n.projectName ?? ""}${n.detail && ["comment", "mentioned", "update"].includes(n.what) ? ` · ${n.detail}` : ""}`,
    onclick: (e) => { if (!e.target.closest("button")) open(); } },
  el("span", { className: "pj-cell prio dot", ariaLabel: n.read ? "Read" : "Unread", text: n.read ? "" : "●" }),
  el("span", { className: "pj-cell key", text: n.key ?? "" }),
  el("span", { className: "pj-cell title" },
    el("span", { className: "ttl", text: n.title ?? n.projectName ?? "" }),
    ["comment", "mentioned", "update"].includes(n.what) && n.detail ? el("span", { className: "said", text: n.detail }) : null),
  el("span", { className: "pj-cell what" }, el("strong", { text: n.byName }), ` ${noteLine(n)}`),
  el("span", { className: "pj-cell due", text: when(n.at) }),
  el("span", { className: "pj-cell acts" }, ...(showArchived
    ? [act("Back to inbox", () => noteDo(n, "unarchive"))]
    : [act(n.read ? "Unread" : "Read", () => noteDo(n, n.read ? "unread" : "read")), act("Snooze", () => snooze(n)), act("Archive", () => noteDo(n, "archive"))])));
}

export function drawInbox() {
  const ans = showArchived ? archivedAns : inboxAns;
  const bar = el("div", { className: "pj-bar" },
    el("h1", { className: "pj-title", text: "Inbox" }),
    el("div", { className: "pj-seg", role: "group", ariaLabel: "Which" },
      ...[[false, "Inbox"], [true, "Archived"]].map(([v, t]) => el("button", { type: "button", text: t, ariaPressed: String(showArchived === v),
        onclick: () => { showArchived = v; ctx.draw(); ctx.refresh(); } }))),
    el("span", { className: "pj-grow" }),
    showArchived ? null : el("c-button", { label: "Mark all read", variant: "secondary", size: "small", onclick: async () => {
      if (inboxAns) { inboxAns.notes.forEach((n) => { n.read = true; }); inboxAns.unread = 0; ctx.draw(); }
      try { inboxAns = await ctx.ask({ do: "readAll" }); } catch (e) { ctx.fail(e); }
      ctx.draw();
    } }),
    el("c-button", { label: "Settings", variant: "secondary", size: "small", onclick: () => ctx.moveTo({ kind: "notify" }) }));
  const box = el("div", { className: "pj-listwrap pj-inbox" }, bar);
  if (!ans) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const alarms = showArchived ? [] : alarmsAns?.alarms ?? [];
  const list = el("div", { className: "pj-list", role: "grid", ariaLabel: "Notifications" });
  if (alarms.length) {
    list.append(el("div", { className: "pj-group", role: "rowgroup" }, el("span", { className: "name", text: "Due soon" }), el("span", { className: "n", text: String(alarms.length) })),
      ...alarms.map((a) => el("div", { className: `pj-row pj-due-row${a.overdue ? " late" : ""}`, role: "row", title: `${a.key} ${a.title}: ${a.overdue ? "overdue since" : "due"} ${a.due}`, onclick: () => ctx.openIssue(a.issue) },
        el("span", { className: "pj-cell prio" }, icon("clock", 14)), el("span", { className: "pj-cell key", text: a.key }),
        el("span", { className: "pj-cell title", text: a.title }), el("span", { className: "pj-cell what", text: a.overdue ? "Overdue" : "Due" }),
        el("span", { className: "pj-cell due", text: a.due }))),
      el("div", { className: "pj-group", role: "rowgroup" }, el("span", { className: "name", text: "Notifications" }), el("span", { className: "n", text: String(ans.notes.length) })));
  }
  list.append(...ans.notes.map(noteRow));
  if (!ans.notes.length) list.append(el("div", { className: "pj-none", text: showArchived ? "Nothing archived" : "Nothing new" }));
  box.append(list);
  return box;
}

// ---- notification settings ----

const KIND_WORD = {
  assigned: "Assigned to me", mentioned: "Mentioned", comments: "Comments on issues I follow", status: "Status changes",
  subIssues: "New sub-issues", dates: "Dates moved by scheduling", blocker: "A blocking issue closed", updates: "Project updates",
  triage: "Guests' issues in triage", due: "Due dates",
};
const REACH = [["off", "Off"], ["inbox", "Inbox"], ["popup", "Inbox and pop-up"]];

async function settingsDo(a, paint) {
  if (settingsAns && paint) { paint(settingsAns); ctx.draw(); }
  try { settingsAns = await ctx.ask(a); } catch (e) { ctx.fail(e); }
  ctx.draw();
}

function muteSomething() {
  const s = settingsAns;
  if (!s) return;
  const opts = s.teams.flatMap((t) => [{ value: { on: "team", id: t.id }, label: t.name }, ...t.projects.map((p) => ({ value: { on: "project", id: p.id }, label: `${t.name} · ${p.name}` }))]);
  ctx.picker("Turn off", opts, {
    onpick: (scope) => setTimeout(() => ctx.picker("Which notifications", [{ value: null, label: "Every kind" }, ...Object.entries(KIND_WORD).map(([value, label]) => ({ value, label }))], {
      onpick: (kind) => settingsDo(kind ? { do: "mute", scope, kind, on: true } : { do: "mute", scope, on: true }),
    }), 0),
  });
}

export function drawSettings() {
  const s = settingsAns;
  const bar = el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: "Notifications" }));
  const box = el("div", { className: "pj-listwrap pj-notify" }, bar);
  if (!s) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const kinds = el("section", { className: "pj-box pj-notify-kinds" }, el("h3", { text: "What reaches you" }),
    ...s.kinds.map((k) => el("div", { className: "pj-notify-row", dataset: { kind: k.kind }, title: KIND_WORD[k.kind] ?? k.kind },
      el("span", { className: "name", text: KIND_WORD[k.kind] ?? k.kind }),
      el("div", { className: "pj-seg small", role: "group", ariaLabel: KIND_WORD[k.kind] },
        ...REACH.map(([v, t]) => el("button", { type: "button", text: t, ariaPressed: String(k.reach === v),
          onclick: () => settingsDo({ do: "setReach", kind: k.kind, reach: v }, () => { k.reach = v; }) }))))));
  const off = [
    ...s.muted.map((m) => ({ text: `${m.name} · every kind`, on: { do: "mute", scope: m.scope, on: false }, word: m.scope.on === "issue" ? "Unmute" : "Turn on" })),
    ...s.off.map((o) => ({ text: `${o.name} · ${(KIND_WORD[o.kind] ?? o.kind).toLowerCase()}`, on: { do: "mute", scope: o.scope, kind: o.kind, on: false }, word: "Turn on" })),
  ];
  const quiet = el("section", { className: "pj-box pj-notify-off" }, el("h3", { text: "Turned off" }),
    ...off.map((o) => el("div", { className: "pj-notify-row", title: o.text }, el("span", { className: "name", text: o.text }),
      el("c-button", { label: o.word, variant: "secondary", size: "small", onclick: () => settingsDo(o.on) }))),
    off.length ? null : el("p", { className: "pj-quiet", text: "Nothing turned off" }),
    el("button", { type: "button", className: "pj-addline", onclick: () => muteSomething() }, icon("plus", 14), el("span", { text: "Turn off a team or project" })),
    el("h3", { text: "Project updates you follow" }),
    ...s.teams.flatMap((t) => t.projects.map((p) => el("div", { className: "pj-notify-row", title: `${t.name} · ${p.name}` }, el("span", { className: "name", text: `${t.name} · ${p.name}` }),
      el("div", { className: "pj-seg small", role: "group", ariaLabel: p.name },
        ...[[true, "Follow"], [false, "Don't"]].map(([v, w]) => el("button", { type: "button", text: w, ariaPressed: String(p.subscribed === v),
          onclick: () => { p.subscribed = v; ctx.draw(); ctx.ask({ do: "subscribeProject", project: p.id, on: v }).catch(ctx.fail); } })))))));
  box.append(el("div", { className: "pj-notify-cols" }, kinds, quiet));
  return box;
}
