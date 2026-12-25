// Projects' own settings (docs/design/projects.md): a page of the app, what
// is each person's own first, then each team's. Drawn from the last answer
// at once, asked again behind; a change painted at once
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail } from "../../app.js";
import { extraSections } from "./settings-extras.js";
import { act, actRow, addLine, drawIdle, field, seg } from "./parts.js";

const ask = (action) => invoke("projects", { action });
let teams = null;
const metas = new Map();
let picked = null;
const follows = new Map(); // team id -> which Git steps its issues follow
let root = null;
let go = null; // to another page of the app
let form = null; // the New issue form, for a template
// a lock: what was read goes
export function forget() { teams = null; metas.clear(); picked = null; follows.clear(); root = null; go = null; form = null; }

function section(title, ...body) {
  return el("section", { className: "sect pj-set" }, el("h2", { text: title }), ...body);
}

function row(label, control) {
  return el("div", { className: "pj-set-row" }, typeof label === "string" ? el("span", { text: label }) : el("span", { className: "pj-status" }, label), control);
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

const KIND = { triage: "Triage", backlog: "Backlog", unstarted: "Not started", started: "Started", completed: "Completed", cancelled: "Cancelled" };

function newStatus(m) {
  const name = field("Name", { autofocus: true });
  const kind = el("c-select", { label: "Counts as", options: Object.entries(KIND).slice(1).map(([value, label]) => ({ value, label })), value: "started" });
  const add = async () => {
    const n = name.value.trim();
    if (!n) { name.focus(); return; }
    p.close();
    const at = m.statuses.findLastIndex((s) => s.kind === kind.value);
    m.statuses.splice(at + 1, 0, { id: "new", name: n, kind: kind.value });
    draw();
    try { metas.set(m.id, await ask({ do: "addStatus", team: m.id, name: n, kind: kind.value })); draw(); } catch (e) { fail(e); load(); }
  };
  name.addEventListener("keydown", (e) => { if (e.key === "Enter") add(); });
  const p = popup({ title: "New status", className: "small", body: el("div", { className: "pj-form" }, name, kind), foot: el("c-button", { label: "Add", onclick: add }) });
}

const SCALES = [["off", "Off"], ["points", "Points (1, 2, 3, 5, 8)"], ["tshirt", "Sizes (XS to XL)"], ["hours", "Hours"]];

function body() {
  const m = metas.get(picked);
  const out = [];
  if (!teams) return [...out, el("div", { className: "pj-loading", ariaBusy: "true" })];
  if (!teams.length) return [...out, el("p", { className: "pj-set-none", text: "No teams yet" })];
  if (!m) return [...out, el("div", { className: "pj-loading", ariaBusy: "true" })];
  const manage = ["manage", "owner"].includes(m.rung);
  const name = el("input", { value: m.name, ariaLabel: "Name", maxLength: 100, disabled: !manage,
    onchange: (e) => set(m.id, "name", e.target.value) });
  const scale = el("select", { ariaLabel: "Estimates", disabled: !manage, onchange: (e) => set(m.id, "estimates", e.target.value) },
    ...SCALES.map(([v, t]) => el("option", { value: v, text: t, selected: v === m.estimates })));
  const weeks = el("select", { ariaLabel: "Cycle length", disabled: !manage, onchange: (e) => set(m.id, "cycleWeeks", Number(e.target.value)) },
    ...[[0, "Off"], [1, "One week"], [2, "Two weeks"], [3, "Three weeks"], [4, "Four weeks"]].map(([v, t]) => el("option", { value: v, text: t, selected: v === m.cycleWeeks })));
  const start = el("input", { type: "date", value: m.cycleStart ?? "", ariaLabel: "First cycle starts", disabled: !manage,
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
    section("Statuses", ...m.statuses.map((s) => row([el("span", { className: `pj-dot k-${s.kind}`, title: KIND[s.kind] }), manage ? el("input", { className: "pj-status-name", value: s.name, ariaLabel: `Name of ${s.name}`, maxLength: 100, // in its row, as the limit is
      onchange: (e) => { const v = e.target.value.trim(); if (v) { s.name = v; set(m.id, "statusName", v, { status: s.id }); } else e.target.value = s.name; } }) : el("span", { text: s.name })],
      el("input", { type: "number", min: 0, max: 999, value: s.wip ?? "", placeholder: "No limit", ariaLabel: `Limit for ${s.name}`, className: "pj-wip", disabled: !manage,
        onchange: (e) => set(m.id, "wip", e.target.value === "" ? null : Number(e.target.value), { status: s.id }) }))), manage ? addLine("Add status", () => newStatus(m)) : null),
    section("Labels", ...m.labels.map((l) => actRow({ icon: "label", title: l.name, action: manage ? "Remove" : "", danger: true, confirm: `Remove ${l.name} from every issue?` },
      () => { m.labels = m.labels.filter((x) => x !== l); draw(); set(m.id, "removeLabel", l.id); })), newLabel),
    section("Templates", ...(m.issueTemplates ?? []).map((t) => actRow({ icon: "issue", title: t.name, meta: t.title, action: "Change" }, () => template(m, t))),
      addLine("New template", () => template(m))),
    section("Roles", ...m.roles.map((r) => row(r.name, el("span", { className: "pj-set-note", text: [r.rung[0].toUpperCase() + r.rung.slice(1), ...r.limits.map((x) => `not ${LIMIT[x] ?? x}`)].join(" · ") })))),
    ...extraSections(m, manage, section, row, draw, load),
    section("Deleted", actRow({ icon: "clock", title: "Deleted issues", action: "Open" }, () => go({ kind: "list", team: m.id, scope: "deleted", from: { kind: "settings", team: m.id } }))));
  return out;
}

// a template made, changed or deleted, shown at once
function template(m, was) {
  const send = (list, action) => {
    const kept = m.issueTemplates;
    m.issueTemplates = list;
    draw();
    ask({ do: "issueTemplate", team: m.id, id: was?.id, ...action }).catch((e) => { m.issueTemplates = kept; fail(e); }).then(load);
  };
  const others = (m.issueTemplates ?? []).filter((x) => x !== was);
  form(m, was, (name, issue) => send([...others, { ...was, name, ...issue }], { name, issue }), () => send(others, { deleted: true }));
}

const LIMIT = { deleteIssues: "delete issues", editOthers: "edit others' issues", complete: "close issues", editCycles: "edit cycles",
  editProjects: "edit projects", editSchedule: "edit the schedule", logTime: "log time", editOthersTime: "edit others' time",
  triage: "triage", manageViews: "manage views" };

function draw() {
  if (!root?.isConnected) return;
  root.replaceChildren(...body());
}

export async function load() {
  try {
    const h = await ask({ do: "home" });
    teams = h.teams;
    const id = picked;
    if (teams.some((t) => t.id === id)) {
      const [m, f] = await Promise.all([ask({ do: "team", team: id }), ask({ do: "gitFollow", team: id })]);
      metas.set(id, m);
      follows.set(id, f);
    }
  } catch (e) { fail(e); }
  if (root?.isConnected) drawIdle(root, draw);
}

// The page at `place`: a team's settings, or with no team the person's own
// (`mine`, the notification settings). The team's column stays the same
// element while the page around it is drawn again
export function page(place, { title, names, mine, moveTo, issueForm, newTeam }) {
  go = moveTo;
  form = issueForm;
  const tabs = seg("Whose settings", [["", "For me"], ...names.map((t) => [t.id, t.name])], place.team ?? "", (id) => moveTo({ ...place, team: id || undefined }));
  const box = el("div", { className: "pj-listwrap pj-settings-page" }, el("div", { className: "pj-bar" }, ...title, tabs, el("span", { className: "pj-grow" }), act("New team", newTeam, { ic: "plus" })));
  if (!place.team) { box.append(mine()); return box; }
  if (picked !== place.team || !root) {
    picked = place.team;
    root = el("div", { className: "pj-settings" });
    root.append(...body());
  }
  box.append(root);
  return box;
}
