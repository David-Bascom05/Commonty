// Time and money (docs/design/projects.md, Time, costs and budgets;
// Workload): hours logged and the device's timer, for everyone who reads
// the team; rates, costs and budgets only on a device holding the team's
// Money grant (without it the page holds nothing of money and says so);
// each person's planned load per week against their capacity
"use strict";

import { el, icon } from "../../shared/kit/dom.js";
import { popup } from "../../shared/kit/popup.js";
import { fail, toast } from "../../app.js";
import { ask, x, again, bar, loading, save, keep } from "./extras.js";
import { reportView } from "./charts.js";

const TABS = [["time", "Time"], ["money", "Money"], ["workload", "Workload"]];

export async function load(p) {
  const tab = p.tab || "time";
  if (tab === "money") return ask({ do: "money", team: p.team }).catch((e) => ({ denied: String(e) }));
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
  el("div", { className: "pj-tabs", role: "tablist" }, ...TABS.map(([k, t]) => el("button", { type: "button", role: "tab", text: t, ariaSelected: String(tab === k), onclick: () => x.moveTo({ kind: "time", team: p.team, tab: k }) }))));
  if (!ans) { box.append(loading()); return box; }
  box.append(tab === "money" ? money(p, ans) : tab === "workload" ? workload(p, ans) : timeTab(p, ans));
  return box;
}

// ---- time ----

function timeTab(p, ans) {
  const week = ans.report.facts.find((f) => f[0] === "Hours")?.[1] ?? "0";
  const by = el("select", { ariaLabel: "By", onchange: (e) => x.moveTo({ ...p, by: e.target.value }) },
    ...[["person", "Person"], ["issue", "Issue"], ["project", "Project"], ["week", "Week"]].map(([v, t]) => el("option", { value: v, text: t, selected: (p.by || "person") === v })));
  return el("div", { className: "pj-grid" },
    el("div", { className: "pj-tile" }, el("h3", {}, "Logged", timer(ans.timer, () => again(p))), el("div", { className: "pj-big", text: `${week} h` }),
      el("div", { className: "pj-quiet", text: `${ans.entries.length} entr${ans.entries.length === 1 ? "y" : "ies"} by ${new Set(ans.entries.map((e) => e.person)).size} people` })),
    el("div", { className: "pj-tile" }, el("h3", {}, "Hours by", by), reportView(ans.report, { bare: true })),
    el("div", { className: "pj-tile wide" }, el("h3", {}, "Entries", el("c-button", { label: "Log time", size: "small", onclick: () => logTime(p.team, null, () => again(p)) })),
      entries(ans.entries, () => again(p), true)));
}

export function timer(t, after) {
  if (!t?.running) return el("span");
  const secs = el("span", { className: "since", text: clock(t.seconds) });
  const start = Date.now() - t.seconds * 1000;
  const tick = setInterval(() => { if (!secs.isConnected) { clearInterval(tick); return; } secs.textContent = clock(Math.floor((Date.now() - start) / 1000)); }, 1000);
  return el("span", { className: "pj-timer" }, el("span", { className: "dot", ariaHidden: "true" }), secs, el("span", { text: `on ${t.key ?? "an issue"}` }),
    el("button", { type: "button", className: "pj-act", text: "Stop", onclick: async () => {
      try { const r = await ask({ do: "timerStop" }); toast(r.logged ? `${r.hours} h logged` : "Under a minute: nothing logged"); } catch (e) { fail(e); }
      after();
    } }));
}

const clock = (s) => `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;

function entries(list, after, withIssue) {
  if (!list.length) return el("p", { className: "pj-none", text: "No time logged" });
  return el("div", { className: "pj-tablebox" }, el("table", { className: "pj-table" },
    el("thead", {}, el("tr", {}, ...["Day", "Who", ...(withIssue ? ["Issue"] : []), "Note"].map((h) => el("th", { scope: "col", text: h })), el("th", { scope: "col", className: "num", text: "Hours" }), el("th"))),
    el("tbody", {}, ...list.slice(0, 300).map((e) => el("tr", {},
      el("td", { text: x.shortDate(e.date) }), el("td", { text: e.name }),
      withIssue ? el("td", {}, el("button", { type: "button", className: "pj-link", text: `${e.key ?? ""} ${e.title ?? ""}`, onclick: () => x.openIssue(e.issue) })) : null,
      el("td", { className: "note", text: e.note, title: e.note }), el("td", { className: "num", text: e.hours.toFixed(2) }),
      el("td", {}, e.mine ? el("button", { type: "button", className: "pj-x", ariaLabel: "Remove entry", onclick: async () => { try { await ask({ do: "editTime", id: e.id, deleted: true }); } catch (err) { fail(err); } after(); } }, icon("trash", 12)) : null))))));
}

export function logTime(team, issue, after) {
  const today = new Date().toISOString().slice(0, 10);
  const hours = el("input", { type: "number", min: "0.25", max: "24", step: "0.25", value: "1", ariaLabel: "Hours", autofocus: true });
  const date = el("input", { type: "date", value: today, ariaLabel: "Day" });
  const note = el("input", { placeholder: "What was done", ariaLabel: "Note", maxLength: 1000 });
  const pick = el("select", { ariaLabel: "Issue" });
  if (!issue) ask({ do: "list", team, scope: "active", filter: "" }).then((a) => pick.replaceChildren(...Object.values(a.rows).map((r) => el("option", { value: r.id, text: `${r.key} ${r.title}` }))), fail);
  const pp = popup({ title: "Log time", className: "small", body: el("div", { className: "pj-form" }, issue ? null : pick, el("div", { className: "pj-form row" }, hours, date), note),
    foot: el("c-button", { label: "Log", onclick: async () => {
      try { await ask({ do: "logTime", issue: issue ?? pick.value, hours: Number(hours.value), date: date.value, note: note.value }); pp.close(); } catch (e) { fail(e); }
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
      el("c-button", { label: "Log time", size: "small", variant: "secondary", onclick: () => logTime(r.team, r.id, () => x.refresh()) }),
      el("c-button", { label: running ? "Stop timer" : "Start timer", size: "small", variant: "secondary", onclick: async () => {
        try {
          const res = await ask(running ? { do: "timerStop" } : { do: "timerStart", issue: r.id });
          if (running) toast(res.logged ? `${res.hours} h logged` : "Under a minute: nothing logged");
        } catch (err) { fail(err); }
        x.refresh();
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
  const set = async (a) => {
    try { keep(p, await ask(a)); } catch (e) { fail(e); }
    x.redraw(p);
  };
  const budgets = projects.filter((q) => ans.budgets[q.id] || rows.some((r) => r[0] === q.name)).map((q) => {
    const b = ans.budgets[q.id] ?? { hours: 0, labour: 0, other: 0 };
    const r = rows.find((x2) => x2[0] === q.name);
    const spent = r ? Number(r[4]) : 0;
    const planned = b.labour + b.other;
    const pct = planned ? Math.min(100, Math.round((spent / planned) * 100)) : 0;
    return el("div", { className: "pj-tile" }, el("h3", {}, q.name, ans.manage ? el("button", { type: "button", className: "pj-act", text: "Budget", onclick: () => budget(p, q, b, set) }) : null),
      el("div", { className: "pj-big", text: spent.toFixed(2) }),
      el("div", { className: "pj-quiet", text: planned ? `of ${planned.toFixed(2)} planned · ${r?.[1] ?? 0} of ${b.hours} h` : `${r?.[1] ?? 0} h · no budget yet` }),
      el("span", { className: `pj-progress${spent > planned && planned ? " over" : ""}` }, el("span", { className: "bar" }, el("span", { className: "fill", style: `width:${pct}%` })), el("span", { className: "n", text: `${pct}%` })));
  });
  const who = el("select", { ariaLabel: "Person" }, ...people.map((q) => el("option", { value: q.account, text: q.name })));
  const from = el("input", { type: "date", value: ans.today, ariaLabel: "From" });
  const per = el("input", { type: "number", min: "0", step: "0.01", placeholder: "An hour", ariaLabel: "An hour" });
  const proj = el("select", { ariaLabel: "Project" }, ...projects.map((q) => el("option", { value: q.id, text: q.name })));
  const amount = el("input", { type: "number", step: "0.01", placeholder: "Amount", ariaLabel: "Amount" });
  const what = el("input", { placeholder: "What it was", ariaLabel: "What it was", maxLength: 300 });
  return el("div", { className: "pj-grid" }, ...budgets,
    el("div", { className: "pj-tile" }, el("h3", { text: "Rates" }),
      el("table", { className: "pj-table" }, el("tbody", {}, ...ans.rates.map((r) => el("tr", {}, el("td", { text: r.name }), el("td", { text: `from ${x.shortDate(r.from)}` }), el("td", { className: "num", text: `${r.perHour.toFixed(2)} an hour` }))))),
      ans.manage ? el("div", { className: "pj-form row" }, who, from, per, el("c-button", { label: "Set rate", size: "small", variant: "secondary", onclick: () => set({ do: "setRate", team: p.team, person: who.value, from: from.value, perHour: Number(per.value) }) })) : null),
    el("div", { className: "pj-tile" }, el("h3", { text: "Other costs" }),
      el("table", { className: "pj-table" }, el("tbody", {}, ...ans.costs.map((c) => el("tr", {}, el("td", { text: x.shortDate(c.date) }), el("td", { text: projects.find((q) => q.id === c.project)?.name ?? "" }),
        el("td", { className: "note", text: c.what, title: c.what }), el("td", { className: "num", text: c.amount.toFixed(2) }),
        el("td", {}, el("button", { type: "button", className: "pj-x", ariaLabel: "Remove cost", onclick: () => set({ do: "deleteCost", team: p.team, id: c.id }) }, icon("trash", 12))))))),
      el("div", { className: "pj-form row" }, proj, amount, what, el("c-button", { label: "Add", size: "small", variant: "secondary", onclick: () => set({ do: "addCost", team: p.team, project: proj.value, amount: Number(amount.value), what: what.value }) }))),
    el("div", { className: "pj-tile wide" }, el("h3", { text: "By project" }), reportView(ans.report, { bare: true })));
}

function budget(p, q, b, set) {
  const ins = ["hours", "labour", "other"].map((f) => el("input", { type: "number", min: "0", step: "0.01", value: String(b[f]), ariaLabel: f }));
  const pp = popup({ title: `Budget for ${q.name}`, className: "small",
    body: el("div", { className: "pj-form" }, ...ins.map((i, n) => el("label", { className: "pj-date" }, el("span", { text: ["Hours", "Labour", "Other costs"][n] }), i))),
    foot: el("c-button", { label: "Save", onclick: () => { pp.close(); set({ do: "setBudget", team: p.team, project: q.id, hours: Number(ins[0].value), labour: Number(ins[1].value), other: Number(ins[2].value) }); } }) });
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
        ondrop: (e) => { e.preventDefault(); drop(p, e.dataTransfer.getData("text/plain"), person, g.weeks[wk]); } },
      el("span", { className: "n", text: `${c.load} / ${c.capacity}` }),
      el("div", { className: "issues" }, ...c.issues.slice(0, 4).map(([id]) => el("button", { type: "button", className: "pj-load-issue", draggable: true, text: ans.issues[id]?.key ?? "",
        ondragstart: (e) => { e.dataTransfer.setData("text/plain", JSON.stringify({ id, from: g.weeks[wk] })); e.dataTransfer.effectAllowed = "move"; },
        onclick: () => x.openIssue(id) })))));
    });
  }
  const off = !ans.on ? el("p", { className: "pj-note", text: "Shown here only: the workload view is off in the team's settings." }) : null;
  return el("div", { className: "pj-grid" }, el("div", { className: "pj-tile wide" }, el("h3", { text: `Planned against capacity, in ${unit === "h" ? "hours" : "points"}` }), off,
    Object.keys(g.people).length ? grid : el("p", { className: "pj-none", text: "No one in this team yet" })));
}

// an issue dropped on another person or week: its assignee or "not before"
async function drop(p, data, person, week) {
  let d;
  try { d = JSON.parse(data); } catch { return; }
  if (!d?.id) return;
  try {
    await ask({ do: "set", ids: [d.id], field: "assignee", value: person });
    if (d.from !== week) await ask({ do: "schedule", id: d.id, notBefore: week });
  } catch (e) { fail(e); }
  again(p);
}

function capacity(p, person, name, ans) {
  const c = ans.capacity[person] ?? { hours: 40, daysOff: [] };
  const hours = el("input", { type: "number", min: "0", max: "168", value: String(c.hours), ariaLabel: "Hours a week", autofocus: true });
  const off = el("textarea", { rows: 3, ariaLabel: "Days off, one a line", placeholder: "Days off, one a line: 2026-01-02", value: (c.daysOff ?? []).join("\n") });
  const pp = popup({ title: name, className: "small", body: el("div", { className: "pj-form" }, el("label", { className: "pj-date" }, el("span", { text: "Hours a week" }), hours), off),
    foot: el("c-button", { label: "Save", onclick: async () => {
      try { await ask({ do: "setCapacity", team: p.team, person, hours: Number(hours.value), daysOff: off.value.split(/\s+/u).filter(Boolean) }); pp.close(); } catch (e) { fail(e); }
      again(p);
    } }) });
}
