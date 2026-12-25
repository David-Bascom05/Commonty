// Reports (docs/design/projects.md, Reports): the team's current cycle as a
// burndown and burnup, issues created and closed per week with cycle times,
// and one project's progress against a projection from the last four
// weeks. Computed by the app from the issues and their activity; each
// report's table exports as CSV
"use strict";

import { el } from "../../kit/dom.js";
import { fail } from "../../app.js";
import { ask, x, bar, loading, save } from "./extras.js";
import { reportView } from "./charts.js";
import { act, choose } from "./parts.js";

function projectOf(p) {
  return p.id ?? x.meta(p.team)?.projects[0]?.id;
}

export async function load(p) {
  const m = x.meta(p.team);
  const project = projectOf(p);
  const [team, cycle, proj] = await Promise.all([
    ask({ do: "report", team: p.team, kind: "team" }),
    m?.cycleWeeks ? ask({ do: "report", team: p.team, kind: "cycle", id: p.cycle }).catch(fail) : null,
    project ? ask({ do: "report", kind: "project", id: project }).catch(fail) : null,
  ]);
  return { team, cycle, project: proj };
}

export function draw(p, ans) {
  const m = x.meta(p.team);
  const project = projectOf(p);
  const pick = (m?.projects ?? []).length ? choose("Project", project, m.projects.map((q) => [q.id, q.name]), (id) => x.moveTo({ ...p, id }), { shown: true }) : null;
  const cyc = m?.cycles?.length ? choose("Cycle", p.cycle, [["", "Current"], ...m.cycles.map((c) => [c.id, `Cycle ${c.number}`])], (cycle) => x.moveTo({ ...p, cycle }), { shown: true }) : null;
  const box = el("div", { className: "pj-listwrap pj-reports" }, bar(`${m?.name ?? ""} · Reports`, cyc, pick));
  if (!ans) { box.append(loading()); return box; }
  const tile = (title, report, csv) => el("div", { className: "pj-tile" }, el("h3", {}, title, act("CSV", () => save(csv))), reportView(report, { bare: true, table: false }));
  box.append(el("div", { className: "pj-grid" },
    ans.cycle ? tile(`${ans.cycle.title} · burndown`, ans.cycle, { do: "csv", of: "report", kind: "cycle", team: p.team, id: p.cycle }) : el("div", { className: "pj-tile" }, el("h3", { text: "Cycles" }), el("p", { className: "pj-quiet", text: "Cycles are off for this team" })),
    tile("Created and closed per week", ans.team, { do: "csv", of: "report", kind: "team", team: p.team }),
    ans.project ? tile(`${ans.project.title} · progress`, ans.project, { do: "csv", of: "report", kind: "project", id: project }) : null));
  return box;
}
