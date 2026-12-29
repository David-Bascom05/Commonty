// Projects' own settings (docs/design/projects.md): a page of the app, what
// is each person's own first, then each team's. Drawn from the last answer
// at once, asked again behind; a change painted at once
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import * as device from "../../here.js";
import { extraSections } from "./settings-extras.js";
import { popup } from "../../kit/popup.js";
import { addLine, choice, drawIdle, field, item, seg } from "./parts.js";
import { dot, markOfStatus, shortDate } from "./symbols.js";

const ask = (action) => invoke("projects", { action });
let teams = null;
let git = false; // whether the app has Git's records to follow
const metas = new Map();
let picked = null;
const follows = new Map(); // team id -> which Git steps its issues follow
let root = null;
let go = null; // to another page of the app
let ask1Day = null; // asks for a day in a popup
let form = null; // the New issue form, for a template
// a lock: what was read goes
export function forget() { teams = null; git = false; metas.clear(); picked = null; follows.clear(); root = null; go = null; ask1Day = null; form = null; }

function section(title, ...body) {
  return el("section", { className: "sect pj-set" }, el("h2", { text: title }), ...body);
}

// every team, with the pictures in its texts; a box beside those of `mine`
function onDevice() {
  return el("section", { className: "pj-box pj-here" }, el("h3", { text: "On this device" }),
    el("div", { className: "pj-notify-row" }, el("span", { className: "name", text: "All of Projects" }), device.button([{ app: "projects", id: "all", title: "Projects" }])));
}

// `mark`: what stands before its name, as wherever else it is shown
function row(label, control, mark = null) {
  return el("div", { className: "pj-set-row" }, el("span", { className: "name" }, mark, el("span", { text: label })), control);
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

const SCALES = [["off", "Off", "minus"], ["points", "Points (1, 2, 3, 5, 8)", "estimate"], ["tshirt", "Sizes (XS to XL)", "estimate"], ["hours", "Hours", "clock"]];

function body() {
  const m = metas.get(picked);
  const out = [];
  if (!teams) return [...out, el("div", { className: "pj-loading", ariaBusy: "true" })];
  if (!teams.length) return [...out, el("p", { className: "pj-set-none", text: "No teams yet" })];
  if (!m) return [...out, el("div", { className: "pj-loading", ariaBusy: "true" })];
  const manage = ["manage", "owner"].includes(m.rung);
  const others = m.people.length > 1; // who may do what is asked only with somebody else in the team
  const name = el("input", { value: m.name, ariaLabel: "Name", maxLength: 100, disabled: !manage,
    onchange: (e) => set(m.id, "name", e.target.value) });
  const scale = choice("Estimates", m.estimates, SCALES, (v) => set(m.id, "estimates", v), { disabled: !manage });
  const weeks = choice("Cycle length", m.cycleWeeks, [[0, "Off", "minus"], [1, "One week", "cycle"], [2, "Two weeks", "cycle"], [3, "Three weeks", "cycle"], [4, "Four weeks", "cycle"]], (v) => set(m.id, "cycleWeeks", v), { disabled: !manage });
  const said = `First cycle starts: ${m.cycleStart ? shortDate(m.cycleStart) : "none"}`;
  const start = el("button", { type: "button", className: "pj-sym pj-chooser", ariaHasPopup: "dialog", ariaLabel: said, title: said, disabled: !manage, dataset: { choice: "First cycle starts" }, // as every symbol of Projects (symbols.js)
    onclick: () => ask1Day(m.cycleStart, (d) => d && set(m.id, "cycleStart", d), "First cycle starts") }, icon("calendar", 16), el("span", { className: "w", text: m.cycleStart ? shortDate(m.cycleStart) : "Pick a day" }));
  const newLabel = () => {
    const name = field("Name", { autofocus: true });
    const add = async () => {
      const n = name.value.trim();
      if (!n) { name.focus(); return; }
      p.close();
      m.labels.push({ id: "new", name: n, color: "var(--ink-off)" });
      draw();
      try { await ask({ do: "addLabel", team: m.id, name: n }); } catch (err) { fail(err); }
      load();
    };
    name.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); add(); } });
    const p = popup({ title: "New label", className: "small", body: el("div", { className: "pj-form" }, name), foot: el("c-button", { label: "Add", onclick: add }) });
  };
  // two columns over the page's width; a section stays in its own whatever is added
  const part = (...all) => el("div", { className: "pj-set-part" }, ...all.filter(Boolean));
  out.push(part(
    section("Team",
      row("Name", name),
      row("Prefix", el("code", { text: m.prefix })),
      row("Estimates", scale),
      ...(others ? [row("Guests may make issues (into triage)", toggle("Guests may make issues", m.guestIssues, (on) => set(m.id, "guestIssues", on))),
      row("Private: only people added", toggle("Private", m.private, (on) => set(m.id, "private", on)))] : [])),
    section("Cycles", row("Length", weeks), row("First cycle starts", start)),
    git ? section("Git", ...(follows.get(m.id) ? [
      ["pushed", "A branch pushed or a draft opened starts the issue"],
      ["review", "Review asked for moves it to In review"],
      ["merged", "Merged into the default branch completes it"],
    ].map(([step, label]) => row(label, toggle(label, follows.get(m.id)[step], async (on) => {
      follows.get(m.id)[step] = on;
      try { follows.set(m.id, await ask({ do: "setGitFollow", team: m.id, step, on })); } catch (e) { fail(e); }
      draw();
    }))) : [])) : null,
    section("Statuses", ...m.statuses.map((s) => row(s.name,
      el("input", { type: "number", min: 0, max: 999, value: s.wip ?? "", placeholder: "No limit", ariaLabel: `Limit for ${s.name}`, className: "pj-wip", disabled: !manage,
        onchange: (e) => set(m.id, "wip", e.target.value === "" ? null : Number(e.target.value), { status: s.id }) }), markOfStatus(m, s)))),
    section("Labels", ...m.labels.map((l) => item({ mark: dot(l.color), title: l.name, act: manage ? "trash" : null, label: `Remove ${l.name}`, sure: ["It is taken from every issue.", "Remove"],
      run: () => { m.labels = m.labels.filter((x) => x !== l); draw(); set(m.id, "removeLabel", l.id); } })), manage ? addLine("New label", newLabel) : null)), part(
    section("Templates", ...(m.issueTemplates ?? []).map((t) => item({ mark: "issue", title: t.name, meta: t.title, act: "pen", label: `Change ${t.name}`, run: () => template(m, t) })),
      addLine("New template", () => template(m))),
    others ? section("Roles", ...m.roles.map((r) => row(r.name, el("span", { className: "pj-set-note", text: [r.rung[0].toUpperCase() + r.rung.slice(1), ...r.limits.map((x) => `not ${LIMIT[x] ?? x}`)].join(" · ") })))) : null,
    ...extraSections(m, manage, section, row, draw, load, ask1Day),
    section("Deleted", item({ mark: "clock", title: "Deleted issues", act: "down", label: "Open deleted issues", run: () => go({ kind: "list", team: m.id, scope: "deleted", from: { kind: "settings", team: m.id } }) }))));
  return out;
}

// a template made, changed or deleted, shown at once
function template(m, was) {
  const send = (list, action) => {
    const kept = m.issueTemplates;
    m.issueTemplates = list;
    draw();
    ask({ do: "issueTemplate", team: m.id, id: was?.id, ...action }).catch((e) => { m.issueTemplates = kept; fail(e); }).then(() => load());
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

// `id`: the team asked for, which the page drawn may not have said yet
export async function load(id = picked) {
  try {
    const h = await ask({ do: "home" });
    teams = h.teams;
    git = !!h.links?.git;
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
export function page(place, { title, names, mine, moveTo, askDay, issueForm }) {
  go = moveTo;
  ask1Day = askDay;
  form = issueForm;
  const tabs = seg("Whose settings", [["", "For me"], ...names.map((t) => [t.id, t.name])], place.team ?? "", (id) => moveTo({ ...place, team: id || undefined }));
  const box = el("div", { className: "pj-listwrap pj-settings-page" }, el("div", { className: "pj-bar" }, ...title, tabs));
  if (!place.team) { const own = mine(); own.append(onDevice()); box.append(own); return box; }
  if (picked !== place.team || !root) {
    picked = place.team;
    root = el("div", { className: "pj-settings" });
    root.append(...body());
  }
  box.append(root);
  return box;
}
