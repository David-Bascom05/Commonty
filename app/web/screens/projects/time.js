// Time and money (docs/design/projects.md, Time, costs and budgets;
// Workload): hours logged and the device's timer, for everyone who reads
// the team; rates, costs and budgets only on a device holding the team's
// Money grant (without it the page holds nothing of money and says so);
// each person's planned load per week against their capacity
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail, toast } from "../../app.js";
import { ask, x, again, bar, loading, save, keep } from "./extras.js";
import { reportView } from "./charts.js";
import { act, field } from "./parts.js";

const TABS = [["time", "Time"], ["money", "Money"], ["workload", "Workload"]];

export async function load(p) {
  const tab = p.tab || "time";
  if (tab === "money") return ask({ do: "money", team: p.team }).catch((e) => { if (x.meta(p.team)?.money === false) return { denied: true }; throw e; });
  if (tab === "workload") return ask({ do: "workload", team: p.team, weeks: 8 });
  return ask({ do: "time", team: p.team, by: p.by || "person" });
}

export function draw(p, ans) {
  const m = x.meta(p.team);
  const tab = p.tab || "time";
  const csv = tab === "time" ? () => save({ do: "csv", of: "report", kind: "time", team: p.team, by: p.by || "person" })
    : tab === "money" && ans && !ans.denied ? () => save({ do: "csv", of: "report", kind: "costs", team: p.team }) : null;
  const box = el("div", { className: "pj-listwrap pj-tm" }, bar(`${m?.name ?? ""} · Time and money`, el("span", { className: "pj-gap" }),
    csv ? el("c-button", { label: "Export CSV", variant: "secondary", size: "small", onclick: csv }) : null),
  el("c-tabs", { className: "pj-tabs", tabs: TABS.map(([key, label]) => ({ key, label })), active: tab, onchange: (e) => x.moveTo({ kind: "time", team: p.team, tab: e.detail }) }));
  if (!ans) { box.append(loading()); return box; }
  box.append(tab === "money" ? money(p, ans) : tab === "workload" ? workload(p, ans) : timeTab(p, ans));
  return box;
}

// ---- time ----

function timeTab(p, ans) {
  const week = ans.report.facts.find((f) => f[0] === "Hours")?.[1] ?? "0";
  const people = new Set(ans.entries.map((e) => e.person)).size;
  const by = el("select", { ariaLabel: "By", onchange: (e) => x.moveTo({ ...p, by: e.target.value }) },
    ...[["person", "Person"], ["issue", "Issue"], ["project", "Project"], ["week", "Week"]].map(([v, t]) => el("option", { value: v, text: t, selected: (p.by || "person") === v })));
  return el("div", { className: "pj-grid" },
    el("div", { className: "pj-tile" }, el("h3", {}, "Logged", timer(ans.timer, () => again(p))), el("div", { className: "pj-big", text: `${week} h` }),
      el("div", { className: "pj-quiet", text: `${ans.entries.length} entr${ans.entries.length === 1 ? "y" : "ies"} by ${people} ${people === 1 ? "person" : "people"}` })),
    el("div", { className: "pj-tile" }, el("h3", {}, "Hours by", by), reportView(ans.report, { bare: true })),
    el("div", { className: "pj-tile wide" }, el("h3", {}, "Entries", el("c-button", { label: "Log time", size: "small", onclick: () => logTime(p.team, null, ans.entries, () => again(p)) })),
      entries(ans.entries, () => again(p), true)));
}

export function timer(t, after) {
  if (!t?.running) return el("span");
  const secs = el("span", { className: "since", text: clock(t.seconds) });
  const start = Date.now() - t.seconds * 1000;
  const tick = setInterval(() => { if (!secs.isConnected) { clearInterval(tick); return; } secs.textContent = clock(Math.floor((Date.now() - start) / 1000)); }, 1000);
  return el("span", { className: "pj-timer" }, el("span", { className: "dot", ariaHidden: "true" }), secs, el("span", { text: `on ${t.key ?? "an issue"}` }),
    act("Stop", () => stop(t, after)));
}

async function stop(t, after) {
  t.running = false;
  x.draw();
  try { const r = await ask({ do: "timerStop" }); toast(r.logged ? said(r) : "Under a minute: nothing logged"); } catch (e) { notLogged(e, after); }
  after();
}

const said = (r) => `${r.hours} h logged${r.key ? ` on ${r.key}` : ""}${r.ran > r.hours ? `, the most at once: it ran ${r.ran} h` : ""}`;

// one timer runs: the hours of the one before are logged as this one starts
export async function startTimer(issue, after) {
  try { const { was } = await ask({ do: "timerStart", issue }); toast(was?.logged ? `Timer started. ${said(was)}` : "Timer started"); } catch (e) { notLogged(e, after); }
  after();
}

// refused, the timer runs on with its hours: only the person lets go of them
async function notLogged(why, after) {
  const t = await ask({ do: "timer" }).catch(() => null); // `why` is said below
  if (!t?.running) { fail(why); return; }
  const p = popup({ title: "Hours not logged", className: "small", body: el("div", { className: "pj-form" }, el("c-notice", { failure: why }), el("p", { text: `The timer on ${t.key ?? "an issue"} still runs.` })),
    foot: [el("c-button", { label: "Stop without logging", variant: "danger", onclick: async () => {
      p.close();
      try { await ask({ do: "timerStop", drop: true }); } catch (e) { fail(e); }
      after();
    } }), el("c-button", { label: "Keep it running", autofocus: true, onclick: () => p.close() })] });
}

const clock = (s) => `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;

function entries(list, after, withIssue) {
  if (!list.length) return el("p", { className: "pj-none", text: "No time logged" });
  const row = (e) => el("tr", {},
    el("td", { text: x.shortDate(e.date) }), el("td", { text: e.name }),
    withIssue ? el("td", {}, el("button", { type: "button", className: "pj-link", text: `${e.key ?? ""} ${e.title ?? ""}`, onclick: () => x.openIssue(e.issue) })) : null,
    el("td", { className: "note", text: e.note, title: e.note }), el("td", { className: "num", text: e.hours.toFixed(2) }),
    el("td", {}, e.mine ? el("button", { type: "button", className: "pj-x", ariaLabel: "Remove entry", onclick: async (ev) => { ev.target.closest("tr").remove(); try { await ask({ do: "editTime", id: e.id, deleted: true }); } catch (err) { fail(err); } after(); } }, icon("trash", 12)) : null));
  const body = el("tbody");
  const more = el("c-button", { variant: "secondary", size: "small", onclick: () => grow() });
  let shown = 0;
  const grow = () => {
    body.append(...list.slice(shown, shown + 300).map(row));
    shown = Math.min(shown + 300, list.length);
    if (shown < list.length) more.label = `Show more (${list.length - shown})`; else more.remove();
  };
  const box = el("div", { className: "pj-tablebox" }, el("table", { className: "pj-table" },
    el("thead", {}, el("tr", {}, ...["Day", "Who", ...(withIssue ? ["Issue"] : []), "Note"].map((h) => el("th", { scope: "col", text: h })), el("th", { scope: "col", className: "num", text: "Hours" }), el("th"))), body), more);
  grow();
  return box;
}

// `list`: the entries shown, which hold the new one at once
export function logTime(team, issue, list, after, was = {}) {
  const now = new Date();
  const today = [now.getFullYear(), String(now.getMonth() + 1).padStart(2, "0"), String(now.getDate()).padStart(2, "0")].join("-");
  const hours = field("Hours", { type: "number", value: String(was.hours ?? 1), autofocus: true });
  const date = field("Day", { type: "date", value: was.date ?? today });
  const note = field("What was done", { value: was.note ?? "" });
  const pick = el("select", { ariaLabel: "Issue" });
  let rows = [];
  if (!issue) {
    ask({ do: "list", team, scope: "active", filter: "" }).then((a) => {
      rows = Object.values(a.rows);
      pick.replaceChildren(...rows.map((r) => el("option", { value: r.id, text: `${r.key} ${r.title}`, selected: r.id === was.issue })));
    }, fail);
  }
  const pp = popup({ title: "Log time", className: "small", body: el("div", { className: "pj-form" }, issue ? null : pick, el("div", { className: "pj-form row" }, hours, date), note),
    foot: el("c-button", { label: "Log", onclick: async () => {
      const e = { issue: issue ?? pick.value, hours: Number(hours.value), date: date.value, note: note.value };
      if (!e.issue || !(e.hours > 0) || !e.date) { hours.focus(); return; }
      pp.close();
      const r = rows.find((q) => q.id === e.issue);
      const m = x.meta(team);
      list.unshift({ ...e, id: "new", mine: false, key: r?.key, title: r?.title, person: "", name: m?.people.length === 1 ? m.people[0].name : "You" });
      x.draw();
      try { await ask({ do: "logTime", ...e }); } catch (err) { fail(err); logTime(team, issue, list, after, e); }
      after();
    } }) });
}

// the issue page's hours, timer and log
export function issueSection(v) {
  const e = v.extras;
  const r = v.issue;
  const running = e.timer?.running && e.timer.issue === r.id;
  return el("section", { className: "pj-issue-time" }, el("h3", { text: `Time · ${e.hours} h` }),
    el("div", { className: "pj-toolrow" },
      el("c-button", { label: "Log time", size: "small", variant: "secondary", onclick: () => logTime(r.team, r.id, e.time, () => x.refresh()) }),
      el("c-button", { label: running ? "Stop timer" : "Start timer", size: "small", variant: "secondary", onclick: () => {
        if (running) { stop(e.timer, () => x.refresh()); return; }
        e.timer = { running: true, issue: r.id, key: r.key, seconds: 0 };
        x.draw();
        startTimer(r.id, () => x.refresh());
      } }),
      running ? timer(e.timer, () => x.refresh()) : null),
    entries(e.time, () => x.refresh(), false));
}

// ---- money ----

function money(p, ans) {
  if (ans.denied) return el("div", { className: "pj-first" }, el("h2", { text: "Money is kept apart" }), el("p", { text: "Rates, costs and budgets are shown to those the team shares them with." }));
  const m = x.meta(p.team);
  const people = (m?.people ?? []).filter((q) => q.kind !== "guest");
  const projects = m?.projects ?? [];
  const rows = ans.report.table.rows;
  // `paint` shows the change in the answer held; the sums are the app's
  const set = async (a, paint) => {
    paint();
    x.redraw(p);
    try { keep(p, await ask(a)); } catch (e) { fail(e); await again(p); return; }
    x.redraw(p);
  };
  const budgets = projects.filter((q) => ans.budgets[q.id] || rows.some((r) => r[0] === q.name)).map((q) => {
    const b = ans.budgets[q.id] ?? { hours: 0, labour: 0, other: 0 };
    const r = rows.find((x2) => x2[0] === q.name);
    const spent = r ? Number(r[4]) : 0;
    const planned = b.labour + b.other;
    const pct = planned ? Math.min(100, Math.round((spent / planned) * 100)) : 0;
    return el("div", { className: "pj-tile" }, el("h3", {}, q.name, ans.manage ? act("Budget", () => budget(p, q, b, (a, now) => set(a, () => { ans.budgets[q.id] = now; }))) : null),
      el("div", { className: "pj-big", text: spent.toFixed(2) }),
      el("div", { className: "pj-quiet", text: planned ? `of ${planned.toFixed(2)} planned · ${r?.[1] ?? 0} of ${b.hours} h` : `${r?.[1] ?? 0} h · no budget yet` }),
      el("span", { className: `pj-progress${spent > planned && planned ? " over" : ""}` }, el("span", { className: "bar" }, el("span", { className: "fill", style: `width:${pct}%` })), el("span", { className: "n", text: `${pct}%` })));
  });
  const who = el("select", { ariaLabel: "Person" }, ...people.map((q) => el("option", { value: q.account, text: q.name })));
  const from = field("From", { type: "date", value: ans.today });
  const per = field("An hour", { type: "number" });
  const proj = el("select", { ariaLabel: "Project" }, ...projects.map((q) => el("option", { value: q.id, text: q.name })));
  const amount = field("Amount", { type: "number" });
  const what = field("What it was");
  const rate = () => {
    if (!per.value || !from.value) { per.focus(); return; }
    const a = { person: who.value, from: from.value, perHour: Number(per.value) };
    set({ do: "setRate", team: p.team, ...a }, () => ans.rates.push({ ...a, name: people.find((q) => q.account === a.person)?.name ?? a.person }));
  };
  const cost = () => {
    if (!Number(amount.value) || !proj.value) { amount.focus(); return; }
    const a = { project: proj.value, amount: Number(amount.value), what: what.value };
    set({ do: "addCost", team: p.team, ...a }, () => ans.costs.push({ ...a, id: "new", date: ans.today }));
  };
  return el("div", { className: "pj-grid" }, ...budgets,
    el("div", { className: "pj-tile" }, el("h3", { text: "Rates" }),
      el("table", { className: "pj-table" }, el("tbody", {}, ...ans.rates.map((r) => el("tr", {}, el("td", { text: r.name }), el("td", { text: `from ${x.shortDate(r.from)}` }), el("td", { className: "num", text: `${r.perHour.toFixed(2)} an hour` }))))),
      ans.manage ? el("div", { className: "pj-form row" }, who, from, per, el("c-button", { label: "Set rate", size: "small", variant: "secondary", onclick: rate })) : null),
    el("div", { className: "pj-tile" }, el("h3", { text: "Other costs" }),
      el("table", { className: "pj-table" }, el("tbody", {}, ...ans.costs.map((c) => el("tr", {}, el("td", { text: x.shortDate(c.date) }), el("td", { text: projects.find((q) => q.id === c.project)?.name ?? "" }),
        el("td", { className: "note", text: c.what, title: c.what }), el("td", { className: "num", text: c.amount.toFixed(2) }),
        el("td", {}, el("button", { type: "button", className: "pj-x", ariaLabel: "Remove cost", onclick: () => set({ do: "deleteCost", team: p.team, id: c.id }, () => { ans.costs = ans.costs.filter((y) => y !== c); }) }, icon("trash", 12))))))),
      el("div", { className: "pj-form row" }, proj, amount, what, el("c-button", { label: "Add", size: "small", variant: "secondary", onclick: cost }))),
    el("div", { className: "pj-tile wide" }, el("h3", { text: "By project" }), reportView(ans.report, { bare: true })));
}

function budget(p, q, b, set) {
  const ins = [["hours", "Hours"], ["labour", "Labour"], ["other", "Other costs"]].map(([f, w]) => field(w, { type: "number", value: String(b[f]) }));
  const pp = popup({ title: `Budget for ${q.name}`, className: "small",
    body: el("div", { className: "pj-form" }, ...ins),
    foot: el("c-button", { label: "Save", onclick: () => {
      const [hours, labour, other] = ins.map((i) => Number(i.value));
      pp.close();
      set({ do: "setBudget", team: p.team, project: q.id, hours, labour, other }, { hours, labour, other });
    } }) });
}

// ---- workload ----

function workload(p, ans) {
  const g = ans.grid;
  const unit = ans.unit === "hours" ? "h" : "pts";
  const grid = el("div", { className: "pj-load", role: "grid", ariaLabel: "Workload", style: `grid-template-columns:180px repeat(${g.weeks.length}, minmax(96px, 1fr))` },
    el("span"), ...g.weeks.map((w) => el("span", { className: "head", text: x.shortDate(w) })));
  for (const [person, cells] of Object.entries(g.people)) {
    const name = ans.names[person] ?? person;
    grid.append(el("button", { type: "button", className: "pj-load-who", title: "Hours a week and days off", onclick: () => capacity(p, person, name, ans) },
      el("span", { text: name }), el("span", { className: "cap", text: ans.capacity[person] ? `${ans.capacity[person].hours} h` : "Set hours" })));
    cells.forEach((c, wk) => {
      const pct = c.capacity ? Math.min(100, (c.load / c.capacity) * 100) : c.load ? 100 : 0;
      grid.append(el("div", { className: `pj-load-cell${c.over ? " over" : ""}`, title: c.issues.map(([id, a]) => `${ans.issues[id]?.key ?? ""} ${ans.issues[id]?.title ?? ""}: ${a}`).join("\n"), style: `--pct:${pct}%`, dataset: { person, week: g.weeks[wk] },
        ondragover: (e) => { e.preventDefault(); e.dataTransfer.dropEffect = "move"; },
        ondrop: (e) => { e.preventDefault(); drop(p, ans, e.dataTransfer.getData("text/plain"), person, g.weeks[wk]); } },
      el("span", { className: "n", text: `${c.load} / ${c.capacity}` }),
      el("div", { className: "issues" }, ...c.issues.slice(0, 4).map(([id]) => el("button", { type: "button", className: "pj-load-issue", draggable: true, text: ans.issues[id]?.key ?? "",
        ondragstart: (e) => { e.dataTransfer.setData("text/plain", JSON.stringify({ id, from: g.weeks[wk], who: person })); e.dataTransfer.effectAllowed = "move"; },
        onclick: () => x.openIssue(id) })))));
    });
  }
  const off = !ans.on ? el("p", { className: "pj-note", text: "Shown here only: the workload view is off in the team's settings." }) : null;
  return el("div", { className: "pj-grid" }, el("div", { className: "pj-tile wide" }, el("h3", { text: `Planned against capacity, in ${unit === "h" ? "hours" : "points"}` }), off,
    Object.keys(g.people).length ? grid : el("p", { className: "pj-none", text: "No one in this team yet" })));
}

// an issue dropped on another person or week: its assignee or "not before"
async function drop(p, ans, data, person, week) {
  let d;
  try { d = JSON.parse(data); } catch { return; }
  if (!d?.id) return;
  const { weeks, people } = ans.grid;
  const [was, to] = [people[d.who]?.[weeks.indexOf(d.from)], people[person]?.[weeks.indexOf(week)]];
  const moved = was?.issues.find((i) => i[0] === d.id);
  if (moved && to && was !== to) {
    was.issues = was.issues.filter((i) => i !== moved);
    was.load -= moved[1];
    to.issues.push(moved);
    to.load += moved[1];
    x.redraw(p);
  }
  try {
    await ask({ do: "set", ids: [d.id], field: "assignee", value: person });
    if (d.from !== week) await ask({ do: "schedule", id: d.id, notBefore: week });
  } catch (e) { fail(e); }
  again(p);
}

function capacity(p, person, name, ans) {
  const c = ans.capacity[person] ?? { hours: 40, daysOff: [] };
  const hours = field("Hours a week", { type: "number", value: String(c.hours), autofocus: true });
  const off = el("textarea", { rows: 3, ariaLabel: "Days off, one a line", placeholder: "Days off, one a line: 2026-01-02", value: (c.daysOff ?? []).join("\n") });
  const pp = popup({ title: name, className: "small", body: el("div", { className: "pj-form" }, hours, off),
    foot: el("c-button", { label: "Save", onclick: async () => {
      const now = { hours: Number(hours.value), daysOff: off.value.split(/\s+/u).filter(Boolean) };
      pp.close();
      ans.capacity[person] = now;
      x.redraw(p);
      try { await ask({ do: "setCapacity", team: p.team, person, ...now }); } catch (e) { fail(e); capacity(p, person, name, ans); }
      again(p);
    } }) });
}
