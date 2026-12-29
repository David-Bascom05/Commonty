// Projects' own settings (docs/design/projects.md): a page of the app, what
// is each person's own first, then each team's. Drawn from the last answer
// at once, asked again behind; a change painted at once
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, status, go as toApp } from "../../app.js";
import * as device from "../../here.js";
import { extraSections } from "./settings-extras.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { CYCLE_LENGTHS, addLine, choice, dayChoice, drawIdle, field, item, seg } from "./parts.js";
import { spaceList } from "../../space.js";
import { dot, face, markOfStatus, projectIcon, thisMonday } from "./symbols.js";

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
let share = null; // moves a team into a space
// a lock: what was read goes
export function forget() { teams = null; git = false; metas.clear(); picked = null; follows.clear(); root = null; go = null; ask1Day = null; form = null; share = null; }

function section(title, ...body) {
  return el("section", { className: "sect pj-set" }, el("h2", { text: title }), el("div", { className: "card rows" }, ...body.filter(Boolean)));
}

// every team, with the pictures in its texts; a box beside those of `mine`
function onDevice() {
  return el("section", { className: "sect pj-here" }, el("h2", { text: "On this device" }), el("div", { className: "card rows" },
    el("div", { className: "pj-notify-row" }, el("span", { className: "name", text: "All of Projects" }), device.button([{ app: "projects", id: "all", title: "Projects" }]))));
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

// what a new status can count as, and the colours a label is given
const KINDS = [["backlog", "Backlog"], ["unstarted", "Not started"], ["started", "Under way"], ["completed", "Done"], ["cancelled", "Cancelled"]];
const COLOURS = [["Grey", "#5B6B7F"], ["Red", "#C0392B"], ["Orange", "#C2571A"], ["Yellow", "#B7860B"], ["Green", "#1D5C42"], ["Teal", "#0F766E"], ["Sky", "#2B7BB9"], ["Blue", "#1D4470"], ["Purple", "#6D3FA9"], ["Pink", "#B5307E"]];

const SCALES = [["off", "Off", "minus"], ["points", "Points (1, 2, 3, 5, 8)", "estimate"], ["tshirt", "Sizes (XS to XL)", "estimate"], ["hours", "Hours", "clock"]];

// a team of one's own can go to a family or an organisation, whole
function whoSees(m) {
  if (m.space || !status?.organisations) return null;
  const spaces = spaceList().filter((s) => s.id && s.sections.includes("files"));
  const elsewhere = () => toApp("settings", { tab: "orgs" });
  const shareWith = (s) => confirmPopup({ title: `Share ${m.name} with ${s.title}?`, danger: false, yes: "Share", onyes: () => share(m.id, s.id).catch((e) => { fail(e); throw e; }),
    text: `Everyone in ${s.title} sees its issues, comments and projects, and who can write there can change them. Its costs stay with you. It cannot be only yours again.` });
  // others come through a family or an organisation: the first is made there
  const add = addLine("Add people", async () => {
    if (!spaces.length) { elsewhere(); return; }
    const { picker } = await import("../../kit/picker.js"), here = () => (add.isConnected ? add : document.querySelector(".pj-add-people")); // drawn anew under the list
    if (here()) picker(here(), { label: "Add people", find: here, items: [...spaces.map((s) => ({ value: s.id, label: `Everyone in ${s.title}`, icon: s.kind === "family" ? "team" : "all" })), { value: "", label: "Another family or organisation", icon: "plus" }],
      onpick: (id) => { const s = spaces.find((x) => x.id === id); if (s) shareWith(s); else elsewhere(); } });
  });
  add.classList.add("pj-add-people");
  return section("People", row("Only you", null, face(m.people[0]?.name ?? "")), add);
}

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
  // cycles have a first day before they are on: without one there is none
  const weeks = choice("Cycle length", m.cycleWeeks, CYCLE_LENGTHS, async (v) => {
    if (v && !m.cycleStart) await set(m.id, "cycleStart", thisMonday());
    set(m.id, "cycleWeeks", v);
  }, { disabled: !manage });
  const months = [1, 3, 6, 9, 12], kept = m.archiveMonths;
  const archive = choice("Archive closed issues after", kept, (months.includes(kept) ? months : [...months, kept].sort((a, b) => a - b)).map((n) => [n, n === 1 ? "1 month" : `${n} months`, "box"]), (v) => set(m.id, "archiveMonths", v), { disabled: !manage });
  const start = dayChoice("First cycle starts", m.cycleStart, ask1Day, (d) => set(m.id, "cycleStart", d), { disabled: !manage });
  // a label's name and colour, of a new one or one there is
  const labelled = (l = null) => {
    let color = l?.color ?? COLOURS.find(([, c]) => !m.labels.some((x) => x.color.toLowerCase() === c.toLowerCase()))?.[1] ?? COLOURS[0][1];
    const name = field("Name", { value: l?.name ?? "", autofocus: true });
    const all = COLOURS.some(([, c]) => c.toLowerCase() === color.toLowerCase()) ? COLOURS : [...COLOURS, ["Its own", color]];
    const picks = el("div", { className: "pj-colours", role: "radiogroup", ariaLabel: "Colour" }, ...all.map(([word, c]) =>
      el("button", { type: "button", role: "radio", className: "pj-colour", style: `--c:${c}`, title: word, ariaLabel: word, dataset: { colour: c }, onclick: () => { color = c; shown(); } }, icon("check", 14)))); // a round of its colour: the kit has none
    const shown = () => { for (const b of picks.children) b.ariaChecked = String(b.dataset.colour.toLowerCase() === color.toLowerCase()); };
    shown();
    const done = async () => {
      const n = name.value.trim();
      if (!n) { name.focus(); return; }
      p.close();
      if (l) {
        const was = { ...l };
        Object.assign(l, { name: n, color });
        draw();
        if (n !== was.name) await set(m.id, "labelName", n, { label: l.id });
        if (color !== was.color) await set(m.id, "labelColor", color, { label: l.id });
        return;
      }
      m.labels.push({ id: "new", name: n, color });
      draw();
      try { await ask({ do: "addLabel", team: m.id, name: n, color }); } catch (err) { fail(err); }
      load();
    };
    name.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); done(); } });
    const p = popup({ title: l ? "Label" : "New label", className: "small", body: el("div", { className: "pj-form" }, name, picks), foot: el("c-button", { label: l ? "Save" : "Add", onclick: done }) });
  };
  // a status: its name, and of a new one what it counts as, which stays
  const status = (s = null) => {
    const name = field("Name", { value: s?.name ?? "", autofocus: true });
    const kind = s ? null : choice("Counts as", "started", KINDS.map(([k, word]) => [k, word, () => markOfStatus(m, { kind: k })]));
    const done = async () => {
      const n = name.value.trim();
      if (!n) { name.focus(); return; }
      p.close();
      if (s) { if (n !== s.name) { s.name = n; draw(); await set(m.id, "statusName", n, { status: s.id }); } return; }
      await set(m.id, "addStatus", n, { kind: kind.value });
    };
    name.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); done(); } });
    const p = popup({ title: s ? "Rename status" : "New status", className: "small", body: el("div", { className: "pj-form" }, name, kind ? el("div", { className: "pj-select" }, el("span", { text: "Counts as" }), kind) : null),
      foot: el("c-button", { label: s ? "Rename" : "Add", onclick: done }) });
  };
  const statusMenu = async (button, s) => {
    const like = m.statuses.filter((x) => x.kind === s.kind), at = like.indexOf(s);
    const { menu } = await import("../../kit/menu.js").catch((e) => { fail(e); return {}; });
    menu?.(button, [{ label: "Rename", icon: "pen", onpick: () => status(s) },
      ...(like.length > 1 ? [{ label: "Move up", icon: "up", disabled: !at, onpick: () => set(m.id, "statusMove", -1, { status: s.id }) }, { label: "Move down", icon: "down", disabled: at === like.length - 1, onpick: () => set(m.id, "statusMove", 1, { status: s.id }) }, "-",
        { label: "Remove", icon: "trash", danger: true, onpick: () => confirmPopup({ title: `Remove ${s.name}?`, text: `Its issues go under ${like.find((x) => x !== s).name}.`, yes: "Remove", onyes: () => set(m.id, "removeStatus", s.id) }) }] : [])], { label: s.name, align: "end" });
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
    // a shared team has the people of its space, added and removed there
    m.space && m.people.some((p) => p.account !== p.name) ? section("People", ...m.people.map((p) => row(p.name, el("span", { className: "pj-quiet", text: p.account === m.me ? "You" : p.kind === "guest" ? "Guest" : "" }), face(p.name))),
      row("Who is in the space", el("c-button", { label: "Add or remove", variant: "secondary", size: "small", onclick: () => toApp("settings", { tab: "orgs", org: m.space }) }))) : whoSees(m),
    section("Cycles", row("Length", weeks), row("First cycle starts", start)),
    section("Archive", row("Closed issues after", archive)),
    git ? section("Git", ...(follows.get(m.id) ? [
      ["pushed", "A branch pushed or a draft opened starts the issue"],
      ["review", "Review asked for moves it to In review"],
      ["merged", "Merged into the default branch completes it"],
    ].map(([step, label]) => row(label, toggle(label, follows.get(m.id)[step], async (on) => {
      follows.get(m.id)[step] = on;
      try { follows.set(m.id, await ask({ do: "setGitFollow", team: m.id, step, on })); } catch (e) { fail(e); }
      draw();
    }))) : [])) : null,
    section("Statuses", ...m.statuses.map((s) => row(s.name, el("span", { className: "pj-status-set" },
      el("input", { type: "number", min: 0, max: 999, value: s.wip ?? "", placeholder: "No limit", ariaLabel: `Limit for ${s.name}`, className: "pj-wip", disabled: !manage,
        onchange: (e) => set(m.id, "wip", e.target.value === "" ? null : Number(e.target.value), { status: s.id }) }),
      manage ? el("c-iconbutton", { icon: "more", label: `Change ${s.name}`, size: "small", onclick: (e) => statusMenu(e.currentTarget, s) }) : null), markOfStatus(m, s))), manage ? addLine("New status", () => status()) : null),
    section("Labels", ...m.labels.map((l) => item({ mark: dot(l.color), title: l.name, change: manage ? [`Change ${l.name}`, () => labelled(l)] : null, act: manage ? "trash" : null, label: `Remove ${l.name}`, sure: ["It is taken from every issue.", "Remove"],
      run: () => { m.labels = m.labels.filter((x) => x !== l); draw(); set(m.id, "removeLabel", l.id); } })), manage ? addLine("New label", () => labelled()) : null)), part(
    section("Templates", ...(m.issueTemplates ?? []).map((t) => item({ mark: "issue", title: t.name, meta: t.title, act: "pen", label: `Change ${t.name}`, run: () => template(m, t) })),
      ...(m.projectTemplates ?? []).map((t) => item({ mark: projectIcon(t), title: t.name, meta: holds(t), change: [`Rename ${t.name}`, () => projectTemplate(m, { was: t }).then(draw)], act: "trash", label: `Delete ${t.name}`, sure: ["Projects made from it stay.", "Delete"],
        run: () => { m.projectTemplates = m.projectTemplates.filter((x) => x !== t); draw(); ask({ do: "projectTemplate", team: m.id, id: t.id, deleted: true }).catch(fail).then(() => load()); } })),
      addLine("New template", () => template(m))),
    others ? section("Roles", ...m.roles.map((r) => row(r.name, el("span", { className: "pj-set-note", text: [r.rung[0].toUpperCase() + r.rung.slice(1), ...r.limits.map((x) => `not ${LIMIT[x] ?? x}`)].join(" · ") })))) : null,
    ...extraSections(m, manage, section, row, draw, load, ask1Day),
    section("Deleted", item({ mark: "clock", title: "Deleted issues", act: "down", label: "Open deleted issues", run: () => go({ kind: "list", team: m.id, scope: "deleted", from: { kind: "settings", team: m.id } }) }))));
  return out;
}

const holds = (t) => [[t.issues, "issue"], [t.milestones, "milestone"]].filter(([n]) => n).map(([n, word]) => `${n} ${word}${n === 1 ? "" : "s"}`).join(", ");

// a project saved for new ones to start from, or with `was` one renamed. A name
// there is already takes that one's place. Done once it is kept
export function projectTemplate(m, { was = null, project = null } = {}) {
  return new Promise((done) => {
    const same = () => (m.projectTemplates ?? []).find((t) => t !== was && t.name.toLowerCase() === name.value.trim().toLowerCase());
    const name = field("Name", { value: was?.name ?? project.name, autofocus: true, oninput: () => said() });
    const save = el("c-button", { onclick: () => keep() });
    const said = () => { save.label = !was && same() ? "Replace template" : was ? "Rename" : "Save template"; };
    const keep = async () => {
      const called = name.value.trim();
      if (!called) { name.focus(); return; }
      p.close();
      const over = was ?? same();
      try { await ask({ do: "projectTemplate", team: m.id, name: called, ...(over ? { id: over.id } : {}), ...(project ? { project: project.id } : {}) }); } catch (e) { fail(e); return; }
      if (was) was.name = called;
      done(called);
    };
    said();
    const p = popup({ title: was ? "Rename template" : "Save as template", className: "small", body: el("div", { className: "pj-form" }, name), foot: save });
    name.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); keep(); } });
  });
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
export function page(place, { title, names, mine, moveTo, askDay, issueForm, share: shares }) {
  go = moveTo;
  ask1Day = askDay;
  form = issueForm;
  share = shares;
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
