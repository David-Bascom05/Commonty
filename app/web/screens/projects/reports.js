// Reports (docs/design/projects.md, Reports): the team's current cycle as a
// burndown and burnup, issues created and closed per week with cycle times,
// and one project's progress against a projection from the last four
// weeks. Computed by the app from the issues and their activity; each
// report's table exports as CSV
"use strict";

import { el } from "../../shared/kit/dom.js";
import { ask, x, bar, loading, save } from "./extras.js";
import { reportView } from "./charts.js";

function projectOf(p) {
  return p.id ?? x.meta(p.team)?.projects[0]?.id;
}

export async function load(p) {
  const m = x.meta(p.team);
  const project = projectOf(p);
  const [team, cycle, proj] = await Promise.all([
    ask({ do: "report", team: p.team, kind: "team" }),
    m?.cycleWeeks ? ask({ do: "report", team: p.team, kind: "cycle", id: p.cycle }).catch(() => null) : null, // the page stands without it; under Recent errors
    project ? ask({ do: "report", kind: "project", id: project }).catch(() => null) : null, // the same
  ]);
  return { team, cycle, project: proj };
}

export function draw(p, ans) {
  const m = x.meta(p.team);
  const project = projectOf(p);
  const pick = (m?.projects ?? []).length ? el("label", { className: "pj-select" }, el("span", { text: "Project" }),
    el("select", { ariaLabel: "Project", onchange: (e) => x.moveTo({ ...p, id: e.target.value }) },
      ...m.projects.map((q) => el("option", { value: q.id, text: q.name, selected: q.id === project })))) : null;
  const cyc = m?.cycles?.length ? el("label", { className: "pj-select" }, el("span", { text: "Cycle" }),
    el("select", { ariaLabel: "Cycle", onchange: (e) => x.moveTo({ ...p, cycle: e.target.value }) },
      el("option", { value: "", text: "Current" }), ...m.cycles.map((c) => el("option", { value: c.id, text: `Cycle ${c.number}`, selected: c.id === p.cycle })))) : null;
  const box = el("div", { className: "pj-listwrap pj-reports" }, bar(`${m?.name ?? ""} · Reports`, cyc, pick));
  if (!ans) { box.append(loading()); return box; }
  const tile = (title, report, csv) => el("div", { className: "pj-tile" }, el("h3", {}, title, el("button", { type: "button", className: "pj-act", text: "CSV", onclick: () => save(csv) })), reportView(report, { bare: true, table: false }));
  box.append(el("div", { className: "pj-grid" },
    ans.cycle ? tile(`${ans.cycle.title} · burndown`, ans.cycle, { do: "csv", of: "report", kind: "cycle", team: p.team, id: p.cycle }) : el("div", { className: "pj-tile" }, el("h3", { text: "Cycles" }), el("p", { className: "pj-quiet", text: "Cycles are off for this team" })),
    tile("Created and closed per week", ans.team, { do: "csv", of: "report", kind: "team", team: p.team }),
    ans.project ? tile(`${ans.project.title} · progress`, ans.project, { do: "csv", of: "report", kind: "project", id: project }) : null));
  return box;
}
