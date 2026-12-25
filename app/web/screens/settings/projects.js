// Settings, Projects (docs/design/projects.md): a team's settings in one
// column, under Settings' own sidebar, with the way back to Projects. Drawn
// from the last answer at once, asked again behind; a change painted at once
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { extraSections } from "../projects/settings-extras.js";
import { backLink, choose, drawIdle, field } from "../projects/parts.js";

const ask = (action) => invoke("projects", { action });
let teams = null;
const metas = new Map();
let picked = null;
const follows = new Map(); // team id -> which Git steps its issues follow
let root = null;

function section(title, ...body) {
  return el("section", { className: "sect pj-set" }, el("h2", { text: title }), ...body);
}

function row(label, control) {
  return el("div", { className: "pj-set-row" }, el("span", { text: label }), control);
}

async function set(team, key, value, extra = {}) {
  try {
    metas.set(team, await ask({ do: "setTeam", team, field: key, value, ...extra }));
    if (root?.isConnected) drawIdle(root, draw);
  } catch (e) { fail(e); load(); }
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}

const SCALES = [["off", "Off"], ["points", "Points (1, 2, 3, 5, 8)"], ["tshirt", "Sizes (XS to XL)"], ["hours", "Hours"]];

function body() {
  const m = metas.get(picked);
  const out = [el("div", {}, backLink("Back to Projects", () => go("projects")))];
  if (!teams) return [...out, el("div", { className: "pj-loading", ariaBusy: "true" })];
  if (!teams.length) return [...out, el("p", { className: "pj-set-none", text: "No teams yet" })];
  if (teams.length > 1) {
    out.push(row("Team", choose("Team", picked, teams.map((t) => [t.id, t.name]), (id) => { picked = id; load(); draw(); })));
  }
  if (!m) return [...out, el("div", { className: "pj-loading", ariaBusy: "true" })];
  const manage = ["manage", "owner"].includes(m.rung);
  const name = field("Name", { bare: true, value: m.name, maxlength: 100, disabled: !manage,
    onchange: (e) => set(m.id, "name", e.target.value) });
  const scale = choose("Estimates", m.estimates, SCALES, (v) => set(m.id, "estimates", v), { disabled: !manage });
  const weeks = choose("Cycle length", m.cycleWeeks ?? 0, [[0, "Off"], [1, "One week"], [2, "Two weeks"], [3, "Three weeks"], [4, "Four weeks"]], (v) => set(m.id, "cycleWeeks", Number(v)), { disabled: !manage });
  const start = field("First cycle starts", { type: "date", bare: true, value: m.cycleStart ?? "", disabled: !manage,
    onchange: (e) => e.target.value && set(m.id, "cycleStart", e.target.value) });
  const newLabel = field("New label", { readonly: !manage,
    onkeydown: async (e) => {
      const name = newLabel.value.trim();
      if (e.key !== "Enter" || !name) return;
      m.labels.push({ id: "new", name, color: "" });
      draw();
      try { await ask({ do: "addLabel", team: m.id, name }); } catch (err) { fail(err); }
      load();
    } });
  out.push(
    section("Team",
      row("Name", name),
      row("Prefix", el("code", { text: m.prefix })),
      row("Estimates", scale),
      row("Guests may make issues (into triage)", toggle("Guests may make issues", m.guestIssues, (on) => set(m.id, "guestIssues", on))),
      row("Private: only people added", toggle("Private", m.private, (on) => set(m.id, "private", on)))),
    section("Cycles", row("Length", weeks), row("First cycle starts", start)),
    section("Git", ...(follows.get(m.id) ? [
      ["pushed", "A branch pushed or a draft opened starts the issue"],
      ["review", "Review asked for moves it to In review"],
      ["merged", "Merged into the default branch completes it"],
    ].map(([step, label]) => row(label, toggle(label, follows.get(m.id)[step], async (on) => {
      follows.get(m.id)[step] = on;
      try { follows.set(m.id, await ask({ do: "setGitFollow", team: m.id, step, on })); } catch (e) { fail(e); }
      draw();
    }))) : [])),
    section("Statuses", ...m.statuses.map((s) => row(s.name,
      field(`Limit for ${s.name}`, { type: "number", bare: true, min: 0, max: 999, value: String(s.wip ?? ""), placeholder: "No limit", className: "pj-wip", disabled: !manage,
        onchange: (e) => set(m.id, "wip", e.target.value === "" ? null : Number(e.target.value), { status: s.id }) })))),
    section("Labels", ...m.labels.map((l) => el("c-row", { icon: "label", title: l.name, action: manage ? "Remove" : "", danger: true, confirm: `Remove ${l.name} from every issue?`,
      onaction: () => { m.labels = m.labels.filter((x) => x !== l); draw(); set(m.id, "removeLabel", l.id); } })), newLabel),
    section("Roles", ...m.roles.map((r) => row(r.name, el("span", { className: "pj-set-note", text: [r.rung[0].toUpperCase() + r.rung.slice(1), ...r.limits.map((x) => `not ${LIMIT[x] ?? x}`)].join(" · ") })))),
    ...extraSections(m, manage, section, row, draw, load));
  return out;
}

const LIMIT = { deleteIssues: "delete issues", editOthers: "edit others' issues", complete: "close issues", editCycles: "edit cycles",
  editProjects: "edit projects", editSchedule: "edit the schedule", logTime: "log time", editOthersTime: "edit others' time",
  triage: "triage", manageViews: "manage views" };

function draw() {
  if (!root?.isConnected) return;
  root.replaceChildren(...body());
}

async function load() {
  try {
    const h = await ask({ do: "home" });
    teams = h.teams;
    if (!picked || !teams.some((t) => t.id === picked)) picked = teams[0]?.id ?? null;
    if (picked) {
      const [m, f] = await Promise.all([ask({ do: "team", team: picked }), ask({ do: "gitFollow", team: picked })]);
      metas.set(picked, m);
      follows.set(picked, f);
    }
  } catch (e) { fail(e); }
  if (root?.isConnected) drawIdle(root, draw);
}

// Settings' Projects page: what is known now, then asked again
export function projectsTab(p = {}) {
  if (p.team) picked = p.team;
  root = el("div", { className: "pj-settings" });
  root.append(...body());
  load();
  return root;
}
