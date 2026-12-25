// Projects (docs/design/projects.md, Screens): issues, boards, triage,
// cycles, projects and the roadmap, keyboard-first. Every place draws at
// once from the last answer the app gave for it, and asks again behind; a
// change is painted in the same frame and saved behind. The app does the
// work (core/projects): this page only draws and sends small commands
"use strict";

import { el, icon, link } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, go, toast, when } from "../../app.js";
import { to as gitTo } from "../git/git.js";
import { timeline } from "./timeline.js";
import { drawCalendar, forgetCalendar } from "./calendar.js";
import * as settings from "./settings.js";
import * as inbox from "./inbox.js";
import * as links from "./links.js";
import * as filters from "./filters.js";
import * as ex from "./extras.js";
import * as initiatives from "./initiatives.js";
import { description, writing, written } from "./written.js";
import { landing, moved, nudge, stays } from "./order.js";
import { act, addLine, backLink, drawIdle, field, note, seg } from "./parts.js";

const ask = (action) => invoke("projects", { action });
// a link in what someone wrote: the system's browser has it, never this window
const openSite = (url) => { ask({ do: "openSite", url }).catch(fail); };

// ---- what the device last said, by place ----
let home = null;
const metas = new Map(); // team id -> team settings and names
const lists = new Map(); // place key -> { rows, groups, board }
const issues = new Map(); // issue id -> issue view
let roadmapAns = null;
const projectAns = new Map();
const cycleAns = new Map();

// where the person is, and what is picked
let place = { kind: "mine" };
let root = null;
let broken = null; // { k, e }: what went wrong at the place `k`, asked last
let selected = new Set();
let cursor = 0;
let anchor = null;
let shownRows = [];
let keysOn = false;
let pendingG = 0;
// each list's layout, grouping, order and filter, by place key
const shapes = new Map();

// a lock: nothing the device said stays in the page (each list's shape is
// how the person lays it out, and stays)
export function forgetSession() {
  home = null; broken = null; metas.clear(); lists.clear(); issues.clear(); roadmapAns = null; projectAns.clear(); cycleAns.clear();
  place = { kind: "mine" }; root = null; selected = new Set(); cursor = 0; anchor = null; shownRows = []; pendingG = 0;
  views.clear(); held = null; seenAt.clear(); drafts.clear(); drawnAt = ""; dragged = [];
  inbox.forget(); links.forget(); ex.forget(); forgetCalendar(); settings.forget();
}

const PRIORITY = ["No priority", "Urgent", "High", "Medium", "Low"];
const PRIORITY_MARK = ["–", "!!!", "▮▮▮", "▮▮", "▮"];
const KIND_WORD = { triage: "Triage", backlog: "Backlog", unstarted: "Todo", started: "Started", completed: "Done", cancelled: "Cancelled" };

function placeKey(p = place) {
  return [p.kind, p.team ?? "", p.scope ?? "", p.view ?? "", p.project ?? "", p.tab ?? "", p.id ?? "", p.by ?? "", p.cycle ?? ""].join("|");
}

function shape(p = place) {
  const k = placeKey(p);
  if (!shapes.has(k)) {
    const v = p.view && home?.teams.find((t) => t.id === p.team)?.views.find((x) => x.id === p.view);
    shapes.set(k, v
      ? { layout: v.layout || "list", group: v.group || "status", lanes: v.swimlane || "", order: v.order || "manual", filter: v.filter || "", hide: v.hide ?? [] }
      : { layout: p.scope === "cycle" ? "board" : "list", group: p.scope === "deleted" ? "none" : "status", lanes: "", order: p.scope === "deleted" ? "updated" : "manual", filter: "", hide: [] });
  }
  return shapes.get(k);
}

const meta = (team) => metas.get(team);
const personName = (m, a) => m?.people.find((p) => p.account === a)?.name ?? a;
const initials = (name) => (name ?? "?").split(/\s+/u).map((w) => w[0]).join("").slice(0, 2).toUpperCase();
const statusOf = (m, id) => m?.statuses.find((s) => s.id === id);

// ---- loading, cache first ----

async function loadHome() {
  const h = await ask({ do: "home" });
  home = h;
  await Promise.all(h.teams.filter((t) => meta(t.id)?.version !== t.version).map(async (t) => metas.set(t.id, await ask({ do: "team", team: t.id }))));
  return h;
}

function listAction(p = place) {
  const s = shape(p);
  const a = { do: "list", layout: s.layout, group: s.layout === "calendar" ? "none" : s.group, lanes: s.lanes, order: s.order, filter: s.filter };
  if (p.kind === "mine") return { ...a, scope: "mine", layout: "list" };
  if (p.kind === "project") return { ...a, team: p.team, scope: `project:${p.project}` };
  return { ...a, team: p.team, scope: p.scope ?? "" };
}

// A place's answer is kept for each layout, so List then Board again finds its
// board; until a layout has its own, the place's latest stands in
const listKey = (p = place) => `${placeKey(p)} ${shape(p).layout}`;
const listNow = () => lists.get(listKey()) ?? lists.get(placeKey());

async function loadList(p = place) {
  const k = listKey(p);
  const a = listAction(p);
  let ans = await ask(a);
  // filtered on since: the later answer is the one to show
  if (a.filter !== shape(p).filter) return lists.get(k);
  // the same answer again: the one held stays, and what was drawn of it
  const held = lists.get(k);
  if (held && JSON.stringify(held) === JSON.stringify(ans)) ans = held;
  lists.set(k, ans);
  lists.set(placeKey(p), ans);
  return ans;
}

// draw what is known, then ask and draw again if the answer moved
async function refresh() {
  const p = place;
  const k = placeKey(p);
  try {
    await loadHome();
    if (p.kind === "issue") issues.set(p.id, await ask({ do: "issue", id: p.id }));
    else if (["roadmap", "initiatives"].includes(p.kind)) roadmapAns = await ask({ do: "roadmap" });
    else if (p.kind === "projects") await Promise.all((home?.teams ?? []).filter((t) => !p.team || t.id === p.team).map((t) => ask({ do: "team", team: t.id }).then((m) => metas.set(t.id, m))));
    else if (p.kind === "cycles") cycleAns.set(p.team, await ask({ do: "cycles", team: p.team }));
    if (p.kind === "project") projectAns.set(p.project, await ask({ do: "project", id: p.project }));
    if (["list", "mine", "project"].includes(p.kind)) await loadList(p);
    await Promise.all([inbox.load(p), links.load(p), p.kind === "settings" && p.team ? settings.load() : null]);
    if (ex.EXTRA_KINDS.includes(p.kind)) await ex.load(p);
    if (broken?.k === k) broken = null;
  } catch (e) {
    broken = { k, e };
    // said on the page while it has nothing else to show, and else over it
    if (placeKey(place) !== k || !root?.querySelector(".pj-loading, .pj-empty, .pj-broken")) fail(e);
  }
  if (placeKey(place) === k && root?.isConnected) drawIdle(root, draw);
}

// what a page still waits for, once its answer was refused
function sayBroken(main) {
  if (broken?.k !== placeKey()) return;
  const waits = main.querySelector(".pj-loading, .pj-empty");
  if (!waits) return;
  import("../../kit/empty.js");
  waits.replaceWith(el("c-empty", { className: "pj-broken", failure: broken.e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: () => refresh() }) }));
}

// ---- the screen ----

const kit = { ask, picker: (...a) => picker(...a), back: (...a) => backTo(...a), moveTo: (p) => moveTo(p), openIssue: (id) => openIssue(id), draw: () => draw(), refresh: () => refresh(), fail, toast };
inbox.init(kit);
links.init(kit);

export const screens = {
  projects: {
    frame: "app", service: "Projects", placeholder: "Search issues",
    render: (params) => {
      if (params.place) place = params.place;
      root = el("div", { className: "pj-page" });
      // read with the first screen of Projects, not at the start (kit/late.js)
      const page = root;
      import("../../kit/menu.js").then((m) => m.contextMenu(page, issueMenu, { label: "Issue" }), fail);
      if (!keysOn) { document.addEventListener("keydown", onKey); keysOn = true; }
      draw();
      refresh();
      return root;
    },
    leave: () => { liftToast(false); document.removeEventListener("keydown", onKey); keysOn = false; },
    onSearch: (text) => openSearch(text),
    // changed on another device: asked again where the person is
    changed: (services) => { if (services.includes("projects")) refresh(); },
  },
};

// `saved`: a change still being saved, which the page's answer waits for (the
// page itself is drawn now)
function moveTo(p, saved = null) {
  place = p;
  selected = new Set();
  cursor = 0;
  draw();
  if (saved) behindPage(saved); else refresh();
}

// what scrolls in the page: drawn again at the same place, it stays where it was
// (only what the page has: looking for one that is not there goes through every card)
const scrolled = (at) => [".pj-nav", ".pj-main", ...(at.endsWith(" board") ? [".pj-board"] : at.endsWith("}") ? [".pj-tl-scroll"] : [])];
let drawnAt = "";
const seenAt = new Map(); // the page as drawn -> where it was scrolled
function draw() {
  if (!root) return;
  // each layout has its own place, and comes back to it
  const page = JSON.stringify(place), at = ["list", "project", "mine"].includes(place.kind) ? `${page} ${shape().layout}` : page;
  if (root.childElementCount) seenAt.set(drawnAt, scrolled(drawnAt).map((q) => { const e = root.querySelector(q); return [q, e?.scrollLeft, e?.scrollTop]; }).filter(([, x, y]) => x || y));
  if (!drawnAt.startsWith(page)) seenAt.clear();
  const were = scrolled(at).map((q) => seenAt.get(at)?.find((s) => s[0] === q) ?? [q, 0, 0]);
  drawnAt = at;
  const nav = drawNav();
  const main = el("section", { className: "pj-main", ariaLabel: "Issues" });
  if (!home) main.append(el("div", { className: "pj-empty", text: "" }));
  else if (!home.teams.length) main.append(firstTeam());
  else if (place.kind === "issue") main.append(drawIssue());
  else if (place.kind === "roadmap") main.append(drawRoadmap());
  else if (place.kind === "initiatives") main.append(initiatives.page(roadmapAns, { ...kit, tabs: projectTabs, teams: () => home.teams.map((t) => meta(t.id)).filter(Boolean), shortDate, progress, behind: behindPage, undo: () => undoLast(),
    projectRow: (p) => projectRow(p, { kind: "initiatives" }) }));
  else if (place.kind === "projects") main.append(drawProjects());
  else if (place.kind === "project") main.append(drawProject());
  else if (place.kind === "cycles") main.append(drawCycles());
  else if (place.kind === "inbox") main.append(inbox.drawInbox());
  else if (place.kind === "notify") main.append(inbox.drawSettings());
  else if (place.kind === "settings") main.append(settings.page(place, { title: [backTo(), el("h1", { className: "pj-title", text: "Settings" })], names: home.teams, mine: inbox.settingsBody, moveTo, newTeam: () => newTeam(),
    issueForm: (m, was, save, remove) => { metas.set(m.id, m); createIssue({ ...was, team: m.id }, { name: was?.name, save, remove: was && remove }); } }));
  else if (ex.EXTRA_KINDS.includes(place.kind)) main.append(ex.draw(place));
  else main.append(drawList());
  sayBroken(main);
  if (!swapAround(nav, main)) {
    held?.spot.replaceWith(held.node);
    if (held) putAway(held.node, false);
    root.replaceChildren(nav, main);
  }
  held = null;
  for (const [q, x, y] of were) root.querySelector(q)?.scrollTo(x, y);
  if (selected.size) root.append(pickedBar());
  liftToast();
}

// The list and the board of a page stay in it, the one not shown put away: a
// window styles every row and card of what is put into it, seen or not (71 ms
// of 1,000 issues in WebKitGTK), and what never left it is there in 3. So only
// what is around them is swapped. Another place's step out, still kept: what
// looks for rows in the page finds this place's
function swapAround(nav, main) {
  const wrap = held?.spot.parentElement, live = root.querySelector(":scope > .pj-main > .pj-listwrap");
  if (!live || !wrap || wrap.parentElement !== main) return false;
  const here = [...views].filter(([k]) => k.startsWith(`${placeKey()} `)).map(([, v]) => v.node);
  const stay = [...live.children].filter((c) => here.includes(c));
  if (!stay.length) return false;
  if (!stay.includes(held.node)) { stay[0].before(held.node); stay.push(held.node); }
  for (const c of stay) putAway(c, c !== held.node);
  around(live, stay, wrap, held.spot);
  around(live.parentElement, [live], main, wrap);
  around(root, [live.parentElement], null, null, [nav]);
  return true;
}

// Out of sight and of screen readers' reach at no cost. `inert`, or
// content-visibility, would style every row again each way (35 to 50 ms of
// 300 issues), so the keyboard is kept out at the first Tab
function putAway(node, away) {
  node.classList.toggle("away", away);
  node.ariaHidden = away ? "true" : null;
  if (!away) node.inert = false;
}
document.addEventListener("keydown", (e) => {
  if (e.key === "Tab") for (const n of root?.querySelectorAll(".pj-list.away, .pj-board.away") ?? []) n.inert = true;
}, true);

// what is in `live` beside `stay` makes place for what is beside `spot` in `next`
function around(live, stay, next, spot, before = []) {
  for (const c of [...live.childNodes]) if (!stay.includes(c)) c.remove();
  const all = next ? [...next.childNodes] : [], at = all.indexOf(spot);
  live.prepend(...before, ...all.slice(0, Math.max(at, 0)));
  live.append(...all.slice(at + 1));
}

// the toasts over the bar, not on it. Set on their place itself: a rule that
// asks whether the page has a bar costs a board 60 ms at every draw
function liftToast(on = selected.size > 0) {
  document.querySelector(".c-toasts").style.bottom = !on ? "" : innerWidth <= 720 ? "230px" : "92px"; // measured, it would lay the page out
}

// What can be done to issues, one or many: the bar's, the right click's and
// Ctrl+K's. Each a name, what it does and its key
const issueActions = (ids) => [
  ["Status", () => pickStatus(ids), "S"], ["Priority", () => pickPriority(ids), "P"], ["Assignee", () => pickAssignee(ids), "A"],
  ["Labels", () => pickLabels(ids), "L"], ["Estimate", () => pickEstimate(ids), "E"], ["Due date", () => pickDue(ids), "Shift D"],
  ["Cycle", () => pickCycle(ids)], ["Project", () => pickProject(ids)], ...(milestonesOf(ids).length ? [["Milestone", () => pickMilestone(ids)]] : [])];

// the milestones these issues can take: their project's, when it is one
function milestonesOf(ids) {
  const own = new Set(ids.map((id) => rowOf(id)?.project ?? ""));
  return own.size === 1 ? (meta(teamOf(ids))?.milestones ?? []).filter((x) => own.has(x.project)) : [];
}

function pickedBar() {
  const ids = [...selected];
  if (place.scope === "deleted") return bar(ids, [act("Restore", () => restoreIssues(ids))]);
  return bar(ids, [...issueActions(ids).map(([label, run, key]) => act(label, run, { title: key && `${label} (${key})` })), act("Delete", () => deleteIssues(ids), { variant: "danger" })]);
}

function bar(ids, acts) {
  return el("div", { className: "pj-picked", role: "toolbar", ariaLabel: "Picked issues" }, el("strong", { text: `${ids.length} picked` }), ...acts,
    el("c-iconbutton", { icon: "x", label: "Pick none (Esc)", size: "small", onclick: () => { selected = new Set(); draw(); } }));
}

// a right click on an issue: for all picked when it is one of them
function issueMenu(e) {
  const id = e.target.closest?.(".pj-row, .pj-card")?.dataset.id;
  if (!id) return null;
  const ids = selected.has(id) ? [...selected] : [id];
  if (place.scope === "deleted") return [{ label: "Restore", onpick: () => restoreIssues(ids) }];
  const one = ids.length === 1;
  return [...(one ? [{ label: "Open", hint: "Enter", onpick: () => openIssue(id) }] : []),
    ...issueActions(ids).map(([label, onpick, hint]) => ({ label, onpick, hint })),
    ...(one ? [{ label: "Copy branch name", hint: "Ctrl B", onpick: () => copyBranch(id) }] : []),
    { label: selected.has(id) ? "Do not pick" : "Pick", hint: "X", onpick: () => toggle(id, false) },
    { label: "Delete", danger: true, onpick: () => deleteIssues(ids) }];
}

function navItem(label, p, { count, ic, sub, on = placeKey(p) === placeKey(place) } = {}) {
  return el("button", { type: "button", className: `pj-nav-item${sub ? " sub" : ""}${on ? " on" : ""}`, ariaCurrent: on ? "page" : undefined,
    onclick: () => moveTo(p) },
  ic ? icon(ic, 16) : null, el("span", { className: "label", text: label }), count ? el("span", { className: "count", text: String(count) }) : null);
}

// a favourite's place, and the button that makes one of what a page shows
const favouritePlace = (f) => (f.kind === "issue" ? { kind: "issue", id: f.id } : f.kind === "project" ? { kind: "project", team: f.team, project: f.id }
  : { kind: "list", team: f.team, scope: "", view: f.id });

function starButton(kind, id, team, name) {
  const on = home?.favourites.some((f) => f.id === id);
  return el("c-iconbutton", { className: "pj-star", icon: "star", label: "Favourite", size: "small", pressed: Boolean(on), onclick: () => {
    home.favourites = on ? home.favourites.filter((f) => f.id !== id) : [...home.favourites, { id, kind, team, name }].sort((a, b) => a.name.localeCompare(b.name));
    draw();
    behindPage(ask({ do: "favourite", id, on: !on }));
  } });
}

function drawNav() {
  const nav = el("nav", { className: home?.guest ? "pj-nav guest" : "pj-nav", ariaLabel: "Projects" });
  // a guest sees the projects it was added to, and nothing else of a team
  if (home?.guest) {
    nav.append(el("div", { className: "pj-team", text: "Shared with me" }));
    for (const t of home.teams) for (const p of meta(t.id)?.projects ?? []) nav.append(navItem(p.name, { kind: "project", team: t.id, project: p.id }, { ic: "repo", sub: true }));
    return nav;
  }
  const teams = home?.teams ?? [];
  nav.append(
    el("c-button", { className: "pj-new", label: "New issue", icon: "plus", variant: "secondary", size: "tiny", full: true, title: "New issue (C)", onclick: () => createIssue() }),
    navItem("Inbox", { kind: "inbox" }, { ic: "inbox", count: home?.unread }),
    navItem("My issues", { kind: "mine" }, { ic: "person", count: home?.mine }),
    navItem("Projects", { kind: "projects" }, { ic: "repo", on: ["projects", "roadmap", "initiatives", "project"].includes(place.kind) }),
  );
  // the rest: a column on a wide window, a menu on a phone
  if (teams.length) nav.append(el("c-button", { className: "pj-nav-teams", label: "Teams", icon: "team", variant: "quiet", size: "tiny", onclick: (e) => menuUnder(e, "Teams", teamsMenu()) }));
  const rest = el("div", { className: "pj-nav-rest" });
  if (home?.favourites.length) {
    rest.append(el("div", { className: "pj-team", text: "Favourites" }),
      ...home.favourites.map((f) => navItem(f.name, favouritePlace(f), { ic: { issue: "issue", project: "repo", view: "filter" }[f.kind], sub: true })));
  }
  for (const t of teams) {
    rest.append(el("div", { className: "pj-team", title: `${t.name} (${t.prefix})` }, el("span", { className: "label", text: t.name }),
      el("c-iconbutton", { icon: "more", label: `More in ${t.name}`, size: "small", onclick: (e) => menuUnder(e, `More in ${t.name}`, teamMenu(t)) })),
    ...teamPlaces(t).map(([label, p, opts]) => navItem(label, p, { ...opts, sub: true })));
  }
  rest.append(el("button", { type: "button", className: `pj-nav-item foot${place.kind === "settings" ? " on" : ""}`, ariaCurrent: place.kind === "settings" ? "page" : undefined, onclick: () => openSettings() }, icon("gear", 16), el("span", { className: "label", text: "Settings" })));
  nav.append(rest);
  return nav;
}

// a team's lists that are one place, each a tab over it
const ISSUE_TABS = ["", "planned", "backlog", "cycle"];

// A team's places in the side column, as [name, place, how it is drawn].
// Triage is there while something waits in it, cycles when the team has them
function teamPlaces(t) {
  const here = place.team === t.id && place.kind === "list" && !place.view;
  const scope = place.scope ?? "";
  return [
    t.triage || (here && scope === "triage") ? ["Triage", { kind: "list", team: t.id, scope: "triage" }, { ic: "inbox", count: t.triage }] : null,
    ["Issues", { kind: "list", team: t.id, scope: "" }, { ic: "issue", on: here && ISSUE_TABS.includes(scope) }],
    t.cycle || meta(t.id)?.cycleWeeks ? ["Cycles", { kind: "cycles", team: t.id }, { ic: "clock", on: (place.kind === "cycles" && place.team === t.id) || (here && scope.startsWith("cycle:")) }] : null,
    ...t.views.map((v) => [v.name, { kind: "list", team: t.id, scope: "", view: v.id }, { ic: "filter" }]),
  ].filter(Boolean);
}

// what a team has beside its issues: opened now and then
function teamMenu(t) {
  const to = (label, ic, p) => ({ label, icon: ic, onpick: () => moveTo({ team: t.id, ...p }) });
  return [...ex.PLACES.map(([label, kind, ic]) => to(label, ic, { kind })), to("Deleted issues", "trash", { kind: "list", scope: "deleted" }),
    "-", { label: "Team settings", icon: "gear", onpick: () => openSettings(t.id) }];
}

// every team's places, and Settings: the side column of a phone
function teamsMenu() {
  return [...home.favourites.length ? [{ heading: "Favourites" }, ...home.favourites.map((f) => ({ label: f.name, onpick: () => moveTo(favouritePlace(f)) })), "-"] : [],
    ...home.teams.flatMap((t) => [{ heading: t.name },
      ...teamPlaces(t).map(([label, p, o]) => ({ label, icon: o.ic, hint: o.count ? String(o.count) : "", onpick: () => moveTo(p) })),
      { label: `More in ${t.name}`, icon: "more", onpick: () => menuUnder(root.querySelector(".pj-nav-teams"), `More in ${t.name}`, teamMenu(t)) }, "-"]),
    { label: "Settings", icon: "gear", onpick: () => openSettings() }];
}

// A menu under a button of a page that may be drawn again while it is open:
// held to where the button was, not to the button
function menuUnder(from, label, items) {
  const button = from.currentTarget ?? from;
  const r = button.getBoundingClientRect();
  import("../../kit/menu.js").then((m) => m.menu(button, items, { label, at: { x: r.left, y: r.bottom + 4 } }), fail);
}

// Projects' own settings: those of a team, or of the one at hand, and the way
// back to here
function openSettings(team = hereTeam()) {
  if (place.kind !== "settings") moveTo({ kind: "settings", team, from: place });
  else if (team !== place.team) moveTo({ ...place, team });
}

function firstTeam() {
  return el("div", { className: "pj-first" },
    el("h2", { text: "Start a team" }),
    el("p", { text: "A team shares statuses, labels and an issue prefix." }),
    el("c-button", { label: "New team", onclick: () => newTeam() }));
}

// ---- lists and boards ----

function title() {
  if (place.kind === "mine") return "My issues";
  const t = home?.teams.find((x) => x.id === place.team);
  if (place.view) return t?.views.find((v) => v.id === place.view)?.name ?? "View";
  const one = place.scope?.startsWith("cycle:") && meta(place.team)?.cycles.find((c) => `cycle:${c.id}` === place.scope);
  if (one) return `${t?.name ?? ""} · Cycle ${one.number}`;
  const word = { triage: "Triage", planned: "Active", cycle: `Cycle ${t?.cycle ?? ""}`, backlog: "Backlog", deleted: "Deleted issues", "": "Issues" }[place.scope ?? ""] ?? "Issues";
  return `${t?.name ?? ""} · ${word}`;
}

function select(label, value, options, onchange, cls = "") {
  return el("label", { className: `pj-select ${cls}` }, el("span", { text: label }),
    el("select", { ariaLabel: label, onchange: (e) => onchange(e.target.value) },
      ...options.map(([v, t]) => el("option", { value: v, text: t, selected: v === value }))));
}

const GROUPS = [["status", "Status"], ["assignee", "Assignee"], ["priority", "Priority"], ["label", "Label"], ["project", "Project"], ["milestone", "Milestone"], ["cycle", "Cycle"], ["none", "None"]];
const ORDERS = [["manual", "Manual"], ["priority", "Priority"], ["updated", "Updated"], ["created", "Created"], ["due", "Due date"], ["number", "Number"], ["title", "Title"]];

const filterTerms = (s) => filters.terms(s.filter, fieldsHere().map((f) => f.name));

function setFilter(s, list) {
  s.filter = filters.text(list);
  draw();
  refresh();
}

// the teams whose issues the page shows, and their custom fields a menu of
// values can filter by
const teamsHere = () => (place.team ? [meta(place.team)] : (home?.teams ?? []).map((t) => meta(t.id))).filter(Boolean);
const fieldsHere = () => teamsHere().flatMap((m) => m.fields ?? []);

// What the menu can filter by: a term's key, its name, and its values as
// [text, words, mark]. `one`: a value takes the last one's place
function filterFields() {
  const ms = teamsHere();
  // the same name in two teams is one value: the text names, not ids
  const names = (key, mark) => [...new Map(ms.flatMap((m) => m[key] ?? []).map((x) => [x.name.toLowerCase(), [x.name, x.name, mark?.(x)]])).values()];
  const people = [["me", "Me"], ...names("people", (p) => el("span", { className: "pj-avatar", text: initials(p.name) }))];
  const cycles = [...new Set(ms.flatMap((m) => m.cycles.map((c) => c.number)))].sort((a, b) => b - a);
  const scale = [...new Map(ms.flatMap((m) => m.scale).map((x) => [x.value, [String(x.value), x.word]])).values()];
  return [
    { key: "status", name: "Status", values: [["open", "Any open"], ["closed", "Any closed"], ...names("statuses", (x) => el("span", { className: `pj-dot k-${x.kind}` }))] },
    { key: "assignee", name: "Assignee", values: [["none", "No assignee"], ...people] },
    { key: "priority", name: "Priority", values: [1, 2, 3, 4, 0].map((p) => [p ? PRIORITY[p].toLowerCase() : "none", PRIORITY[p], el("span", { className: "pj-prio-mark", text: PRIORITY_MARK[p] })]) },
    { key: "label", name: "Label", values: [["none", "No label"], ...names("labels", (l) => el("span", { className: "pj-swatch", style: `--c:${l.color}` }))] },
    { key: "project", name: "Project", values: [["none", "No project"], ...names("projects")] },
    { key: "milestone", name: "Milestone", values: [["none", "No milestone"], ...names("milestones")] },
    { key: "cycle", name: "Cycle", values: [["none", "No cycle"], ["current", "This cycle"], ["next", "Next cycle"], ["previous", "Last cycle"], ...cycles.map((n) => [String(n), `Cycle ${n}`])] },
    { key: "estimate", name: "Estimate", values: scale.length ? [["none", "No estimate"], ...scale] : [] },
    { key: "due", name: "Due", one: true, values: [["overdue", "Overdue"], ["today", "Today"], ["<=1w", "Within a week"], ["<=1m", "Within a month"], ["any", "Any date"], ["none", "No date"]] },
    { key: "creator", name: "Creator", values: people },
    { key: "is", name: "Issue", values: [["blocked", "Blocked"], ["sub", "Sub-issue"], ["archived", "Archived"]] },
    ...fieldsHere().filter((f) => ["select", "multiSelect", "person", "checkbox"].includes(f.kind)).map((f) => ({ key: f.name, name: f.name,
      values: f.kind === "person" ? [["none", "Nobody"], ...people] : f.kind === "checkbox" ? [["yes", "Yes"], ["no", "No"]] : [["none", "None"], ...f.options.map((o) => [o.name, o.name])] })),
  ].filter((f) => f.values.length > 1);
}

function filterMenu(s) {
  const fields = filterFields();
  picker("Filter by", fields.map((f, i) => ({ value: i, label: f.name })), { onpick: (i) => filterValues(s, fields[i]) });
}

// The values of one field, each turned on and off in its term: the one at
// `i` in the text, or a new one
function filterValues(s, f, i = -1) {
  let list = filterTerms(s);
  if (i < 0) i = list.findIndex((t) => t.key === f.key && !t.not && !t.op);
  const said = (t) => t.values.map((v) => (t.op + v).toLowerCase());
  const current = list[i] ? f.values.map(([v]) => v).filter((v) => said(list[i]).includes(v.toLowerCase())) : [];
  picker(f.name, f.values.map(([value, label, mark]) => ({ value, label, mark })), { multi: !f.one, current, onpick: (value, on = true) => {
    if (f.one) {
      const [, op, v] = value.match(/^([<>]=?)?(.*)$/u);
      const now = filters.term({ key: f.key, not: !!list[i]?.not, op, values: [v] });
      setFilter(s, list[i] ? list.with(i, now) : [...list, now]);
      return;
    }
    const n = list.length;
    list = filters.flip(list, i, f.key, value, on);
    // its last value off, the term went: the next one starts it again
    i = list.length < n ? -1 : i < 0 ? list.length - 1 : i;
    setFilter(s, list);
  } });
}

// Each field filtered by, in words: is or is not, its values, and away
function filterChips(s, list) {
  const fields = filterFields();
  const b = (label, className, onclick, aria) => el("button", { type: "button", className, ariaLabel: aria, title: label, onclick }, ...(aria ? [icon("x", 12)] : [label])); // the words of a filter, each pressed where it stands
  return el("div", { className: "pj-chips", role: "group", ariaLabel: "Filters" }, ...list.map((t, i) => {
    if (!t.key) return null;
    const f = fields.find((x) => x.key === t.key);
    const name = f?.name ?? t.key[0].toUpperCase() + t.key.slice(1);
    const word = (v) => f?.values.find((x) => x[0].toLowerCase() === (t.op + v).toLowerCase())?.[1] ?? t.op + v;
    const values = t.values.map(word).join(" or ");
    return el("span", { className: "pj-by" }, el("span", { className: "k", text: name }),
      b(t.not ? "is not" : "is", "is", () => setFilter(s, list.with(i, filters.term({ ...t, not: !t.not })))),
      f ? b(values, "v", () => filterValues(s, f, i)) : el("span", { className: "v", text: values }),
      b("Remove", "x", () => setFilter(s, list.toSpliced(i, 1)), `Remove the filter on ${name}`));
  }), act("Clear", () => setFilter(s, []), { variant: "quiet", cls: "pj-chips-clear" }));
}

function toolbar(s, triage) {
  const list = filterTerms(s);
  const words = list.filter((t) => !t.key);
  // its value as the default one: setting `value` lays the whole page out
  // first, the rows about to go with it (50 ms of a board's 100)
  const find = el("input", { className: "pj-filter", type: "search", defaultValue: filters.text(words), placeholder: "Find in this list",
    title: "Words, or terms such as assignee:me due:<2w", ariaLabel: "Find in this list", spellcheck: false,
    onkeydown: (e) => {
      if (e.key === "Enter") setFilter(s, [...list.filter((t) => t.key), ...filterTerms({ filter: find.value })]);
      if (e.key === "Escape") find.blur();
    } });
  const bar = el("div", { className: "pj-bar" },
    backTo(), el("h1", { className: "pj-title", text: title() }), issueTabs(), act("Filter", () => filterMenu(s), { ic: "filter", title: "Filter (F)" }), find);
  if (list.length > words.length) bar.append(filterChips(s, list));
  if (!triage && place.kind !== "mine" && place.scope !== "deleted") {
    bar.append(seg("Layout", [["list", "List"], ["board", "Board"], ["calendar", "Calendar"]], s.layout, (v) => { s.layout = v; draw(); refresh(); }));
  }
  if (s.layout === "calendar" && place.kind !== "mine") {
    if (place.team && place.kind === "list") bar.append(...viewButtons(s));
    return bar;
  }
  const groups = [...GROUPS.slice(0, -1), ...(meta(place.team)?.fields ?? []).filter((f) => f.kind === "select").map((f) => [`field:${f.id}`, f.name]), GROUPS.at(-1)];
  bar.append(select("Group", s.group, groups, (v) => { s.group = v; draw(); refresh(); }));
  if (s.layout === "board" && place.kind !== "mine") bar.append(select("Lanes", s.lanes, [["", "None"], ...groups.filter((g) => g[0] !== "none")], (v) => { s.lanes = v; draw(); refresh(); }));
  bar.append(select("Order", s.order, ORDERS, (v) => { s.order = v; draw(); refresh(); }));
  if (s.layout === "list") bar.append(act("Show", () => pickShown(s)));
  if (place.team && place.kind === "list" && place.scope !== "deleted") bar.append(...viewButtons(s));
  return bar;
}

// what a tab shows, as a view saved from it says it
const TAB_FILTER = { planned: "status:unstarted,started", backlog: "status:backlog", cycle: "cycle:current", triage: "status:triage" };

// all of a team's issues, those being worked on, the backlog, this cycle
function issueTabs() {
  const scope = place.scope ?? "";
  if (place.kind !== "list" || place.view || !ISSUE_TABS.includes(scope)) return null;
  const { team } = place;
  const cycle = teamHome(team)?.cycle;
  return seg("Which issues", [["", "All"], ["planned", "Active"], ["backlog", "Backlog"], ...(cycle ? [["cycle", `Cycle ${cycle}`]] : [])], scope, (to) => moveTo({ kind: "list", team, scope: to }));
}

const teamHome = (id) => home?.teams.find((t) => t.id === id);
const viewNow = () => teamHome(place.team)?.views.find((v) => v.id === place.view);

// a list saved as a view; an open view saved again, shared or deleted
function viewButtons(s) {
  const v = viewNow();
  const b = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick });
  if (!v) return [b("Save view", () => saveView({ ...s, filter: [TAB_FILTER[place.scope], s.filter].filter(Boolean).join(" ") }))];
  return [starButton("view", v.id, place.team, v.name), b("Save", () => sendView(s, v.name, v.mine, v.id)), v.mine ? b("Share with the team", () => sendView(s, v.name, false, v.id)) : null,
    b("Delete view", () => {
      const { team } = place;
      const t = teamHome(team);
      t.views = t.views.filter((x) => x.id !== v.id);
      const gone = ask({ do: "deleteView", team, id: v.id });
      moveTo({ kind: "list", team, scope: "" }, gone);
    }, "quiet")].filter(Boolean);
}

async function sendView(s, name, mine, id) {
  const { team } = place;
  const { filter, group, lanes, order, layout, hide } = s;
  // among the team's views at once, saved behind
  const views = teamHome(team).views;
  const v = views.find((x) => x.id === id);
  const now = { id: id ?? "new", name, mine: !!mine, filter, group, swimlane: lanes, order, layout, hide };
  if (v) Object.assign(v, now); else views.push(now);
  draw();
  try {
    await ask({ do: "saveView", id, mine: !!mine, team, name, filter, group, lanes, order, layout, hide });
    toast(mine ? "Saved for you" : "Saved for the team");
  } catch (e) {
    fail(e);
    if (!id) saveView(s, name);
  }
  refresh();
}

const SHOWN = [["priority", "Priority"], ["labels", "Labels"], ["due", "Due date"], ["assignee", "Assignee"]];

function pickShown(s) {
  const body = el("div", { className: "pj-form" }, ...SHOWN.map(([k, label]) => {
    const t = el("c-toggle", { label, checked: !s.hide.includes(k) });
    t.addEventListener("change", (e) => { s.hide = e.detail ? s.hide.filter((x) => x !== k) : [...s.hide, k]; draw(); });
    return el("div", { className: "pj-set-row" }, el("span", { text: label }), t);
  }));
  popup({ title: "Show in the list", className: "small", body });
}

// A tab over a team's issues has no headings for states it never shows. Asked
// group by group, not of a copy of the answer: a list is kept by its answer
const inTab = (g) => g.rows.length > 0 || shape().group !== "status" || !["planned", "backlog"].includes(place.scope) || inScope({ team: place.team, status: g.key }, place.scope);

function drawList() {
  const s = shape();
  const ans = listNow();
  const triage = place.scope === "triage";
  const box = el("div", { className: "pj-listwrap" }, toolbar(s, triage));
  if (!ans) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  if (s.layout === "board" && ans.board && place.kind !== "mine") box.append(drawBoard(ans, s));
  else if (s.layout === "calendar" && place.kind !== "mine") {
    shownRows = [];
    box.append(drawCalendar(Object.values(ans.rows), { openIssue, draw, setDue: (id, due) => setField([id], "due", due), create: (due) => createIssue({ due }),
      kindOf: (r) => statusOf(meta(r.team), r.status)?.kind ?? "backlog" }));
  } else box.append(drawRows(ans, triage));
  return box;
}

// one of `had`, the rows of the list before, when it shows the same: a change
// to one issue makes one row, not hundreds
function rowFor(r, depth, triage, had, used) {
  const shown = [depth, triage, new Date().toDateString(), meta(r.team)?.version, JSON.stringify(r)].join();
  let row = had?.get(r.id);
  if (row?.shown !== shown || used.has(r.id)) row = { card: rowEl(r, depth, triage), shown };
  else { row.card.classList.remove("cursor", "dragging", "drop-above", "drop-below"); paintPicked(row.card); }
  if (!used.has(r.id)) used.set(r.id, row);
  return row.card;
}

function rowEl(r, depth, triage) {
  const m = meta(r.team);
  const st = statusOf(m, r.status);
  const labels = (r.labels ?? []).map((l) => m?.labels.find((x) => x.id === l)).filter(Boolean);
  const on = selected.has(r.id);
  const row = el("div", { className: `pj-row${on ? " picked" : ""}${r.clash ? " clash" : ""}`, role: "row", tabIndex: -1, dataset: { id: r.id }, ariaSelected: String(on), title: `${r.key} ${r.title}`,
    onclick: (e) => {
      if (e.target.closest("button, c-button")) return;
      if (e.shiftKey || e.metaKey || e.ctrlKey) { toggle(r.id, e.shiftKey); return; }
      openIssue(r.id);
    } },
  el("button", { type: "button", className: "pj-pick-box", tabIndex: -1, role: "checkbox", ariaChecked: String(on), ariaLabel: `Pick ${r.key}`, onclick: (e) => toggle(r.id, e.shiftKey) }, icon("check", 12)), // one in each of hundreds of rows: as little as can be
  el("span", { className: "pj-cell prio", title: PRIORITY[r.priority], text: PRIORITY_MARK[r.priority] }),
  el("span", { className: "pj-cell key", text: r.key }),
  el("span", { className: `pj-dot k-${st?.kind ?? "backlog"}`, title: st?.name ?? "" }),
  el("span", { className: "pj-cell title", style: depth ? `padding-left:${depth * 20}px` : undefined },
    depth ? el("span", { className: "pj-sub", text: "↳ " }) : null, el("span", { className: "t", text: r.title }),
    r.subs ? el("span", { className: "pj-subcount", text: `${r.subsDone}/${r.subs}` }) : null,
    r.carried ? el("c-badge", { className: "pj-tag", tone: "amber", text: "Carried over" }) : null,
    r.clash ? el("c-badge", { className: "pj-tag", tone: "amber", text: "Gets a new number" }) : null),
  el("span", { className: "pj-cell labels" }, ...labels.map((l) => el("span", { className: "pj-label", style: `--c:${l.color}`, text: l.name }))),
  el("span", { className: "pj-cell due", text: r.due ? shortDate(r.due) : "" }),
  el("span", { className: "pj-cell who", title: r.assignee ? personName(m, r.assignee) : "No assignee" },
    r.assignee ? el("span", { className: "pj-avatar", text: initials(personName(m, r.assignee)) }) : null));
  if (r.deleted) row.append(el("span", { className: "pj-cell acts" }, act("Restore", () => restoreIssues([r.id]))));
  if (triage) {
    row.append(el("span", { className: "pj-cell acts" },
      act("Accept", () => triageDo(r, "accept"), { variant: "primary" }), act("Decline", () => triageDo(r, "decline")),
      act("Duplicate", () => triageDo(r, "duplicate")), act("Snooze", () => triageDo(r, "snooze"))));
  }
  return row;
}

function drawRows(ans, triage) {
  const { group, hide } = shape();
  queueMicrotask(() => markCursor(false));
  return keptView("list", ans, `${group} ${hide}`, (had, used) => buildRows(ans, triage, had, used));
}

function buildRows(ans, triage, had, used) {
  const list = el("div", { className: ["pj-list", ...(shape().hide ?? []).map((h) => `no-${h}`)].join(" "), role: "grid", ariaLabel: "Issues", ariaMultiselectable: "true" });
  const frag = document.createDocumentFragment();
  const m = meta(place.team);
  const drags = !triage && place.scope !== "deleted" && ["list", "project"].includes(place.kind);
  if (drags) dragRows(list, ans);
  for (const [gi, g] of ans.groups.entries()) {
    if ((!g.rows.length && g.key === "") || !inTab(g)) continue;
    // Triage has its own page: its empty column is not a group of the list
    if (!g.rows.length && !triage && m?.statuses.find((x) => x.id === g.key)?.kind === "triage") continue;
    if (shape().group !== "none") {
      frag.append(el("div", { className: `pj-group${g.over ? " over" : ""}`, role: "rowgroup", dataset: { g: gi } },
        el("span", { className: "name", text: g.name || "Issues" }), el("span", { className: "n", text: String(g.count) }),
        g.wip ? el("span", { className: "wip", text: `limit ${g.wip}` }) : null,
        place.team && place.scope !== "deleted" ? el("button", { type: "button", className: "pj-add", ariaLabel: `New issue in ${g.name}`, onclick: () => createIssue(groupDefaults(g)) }, icon("plus", 14)) : null));
    }
    // fifty at a time: of a long list only what is near the view is laid out and painted
    const known = g.rows.filter(([id]) => ans.rows[id]);
    for (let i = 0; i < known.length; i += 50) {
      const part = known.slice(i, i + 50);
      shownRows.push(...part.map(([id]) => id));
      frag.append(el("div", { className: "rows-block", role: "presentation", style: `--rows:${part.length}` }, ...part.map(([id, depth]) => {
        const row = rowFor(ans.rows[id], depth, triage, had, used);
        if (drags) { row.draggable = true; row.dataset.g = gi; }
        return row;
      })));
    }
  }
  if (!shownRows.length) frag.append(el("div", { className: "pj-none", text: triage ? "Nothing to triage" : place.scope === "deleted" ? "No deleted issues" : "No issues here" }));
  list.append(frag);
  return list;
}

// ---- rows moved: dragged, or a step with Alt+Shift+Up and Down ----

let dragged = []; // the issues being dragged, in the list's order: a redraw meanwhile takes the row they were picked up by

// what a move to this column or group sets, for core's `move`
function valueOf(group, key) {
  if (group.startsWith("field:")) return { custom: { field: group.slice(6), value: key || null } };
  if (!["status", "assignee", "priority", "project", "milestone", "cycle"].includes(group)) return {};
  return { [group]: group === "priority" ? Number(key) : key };
}

function dragRows(list, ans) {
  let mark = null;
  const show = (node, cls) => {
    if (mark && (mark.node !== node || mark.cls !== cls)) mark.node.classList.remove(mark.cls);
    mark = node ? { node, cls } : null;
    node?.classList.add(cls);
  };
  // where the pointer is: the group, and between which of its rows
  const over = (e) => {
    const n = e.target.closest?.(".pj-row, .pj-group");
    const g = ans.groups[n?.dataset.g];
    if (!g || !dragged.length) return null;
    const { group, order } = shape();
    const here = dragged.every((id) => g.rows.some((r) => r[0] === id));
    // an issue has many labels: a drag never takes one off
    if (!here && (group === "label" || group === "none")) return null;
    if (order !== "manual") return here ? null : { g };
    let at = 0;
    if (n.matches(".pj-row")) {
      const box = n.getBoundingClientRect();
      at = g.rows.findIndex((r) => r[0] === n.dataset.id) + (e.clientY > box.top + box.height / 2 ? 1 : 0);
    }
    return { g, spot: landing(g.rows, dragged, rowOf(dragged[0])?.parent, at) };
  };
  list.addEventListener("dragstart", (e) => {
    const id = e.target.closest?.(".pj-row")?.dataset.id;
    if (!id) return;
    dragged = selected.has(id) ? shownRows.filter((x, i) => selected.has(x) && shownRows.indexOf(x) === i) : [id];
    e.dataTransfer.setData("text/plain", id);
    e.dataTransfer.effectAllowed = "move";
    for (const r of list.querySelectorAll(".pj-row")) if (dragged.includes(r.dataset.id)) r.classList.add("dragging");
  });
  list.addEventListener("dragover", (e) => {
    // held at the top or bottom edge, the list goes on
    const page = list.closest(".pj-main"), box = page.getBoundingClientRect();
    if (dragged.length) page.scrollTop += e.clientY < box.top + 90 ? -18 : e.clientY > Math.min(box.bottom, innerHeight) - 48 ? 18 : 0;
    const to = over(e);
    if (!to) { show(null); return; }
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    // the line is where they land, not where the pointer is
    const rows = [...list.querySelectorAll(`.pj-row[data-g="${ans.groups.indexOf(to.g)}"]`)];
    const next = to.spot?.before && rows.find((r) => r.dataset.id === to.spot.before);
    if (next) show(next, "drop-above");
    else if (to.spot?.after) {
      let i = rows.findIndex((r) => r.dataset.id === to.spot.after);
      const deep = to.g.rows[i][1];
      while (to.g.rows[i + 1]?.[1] > deep) i++;
      show(rows[i], "drop-below");
    } else show(list.querySelector(`.pj-group[data-g="${ans.groups.indexOf(to.g)}"]`), "drop-in");
  });
  list.addEventListener("dragleave", (e) => { if (!list.contains(e.relatedTarget)) show(null); });
  list.addEventListener("dragend", () => { dragged = []; show(null); for (const r of list.querySelectorAll(".dragging")) r.classList.remove("dragging"); });
  list.addEventListener("drop", (e) => {
    const to = over(e), ids = dragged;
    dragged = [];
    show(null);
    if (!to) return;
    e.preventDefault();
    moveRows(ans, to.g, ids, to.spot);
  });
}

// `ids` to a group of the list, between the rows of `spot` when the order is
// the person's own; painted at once
function moveRows(ans, g, ids, spot) {
  const { group } = shape();
  const here = ids.every((id) => g.rows.some((r) => r[0] === id));
  if (here && (!spot || stays(g.rows, ids, rowOf(ids[0])?.parent, spot))) { draw(); return; }
  const set = here ? {} : valueOf(group, g.key);
  moved(group === "label" ? [g] : ans.groups, g, ids, spot);
  for (const id of ids) {
    const { custom, ...own } = set;
    if (ans.rows[id]) Object.assign(ans.rows[id], own, "project" in own ? { milestone: null } : {});
  }
  rev++;
  draw();
  behindPage(ask({ do: "move", ids, ...spot, ...set }));
}

function stepRow(by) {
  const id = shownRows[cursor], ans = listNow();
  const g = ans?.groups?.find((x) => x.rows.some((r) => r[0] === id));
  if (!g || !root.querySelector(".pj-list:not(.away) .pj-row[draggable=true]")) return;
  if (shape().order !== "manual") { toast("Order the list by Manual to move issues in it"); return; }
  const spot = nudge(g.rows, id, rowOf(id)?.parent, by);
  if (!spot) return;
  moveRows(ans, g, [id], spot);
  cursor = shownRows.indexOf(id);
  markCursor();
}

function groupDefaults(g) {
  const s = shape();
  if (!g.key || s.group.startsWith("field:")) return {};
  return { status: "status", assignee: "assignee", priority: "priority", project: "project", milestone: "milestone", cycle: "cycle" }[s.group]
    ? { [s.group]: s.group === "priority" ? Number(g.key) : g.key } : {};
}

// A card, cloned from one made once: a board holds hundreds, and a clone is
// one call where building each element would be many. Its clicks and drags are
// heard by the board (drawBoard), not by each card
let cardTemplate = null;

// one of `had`, the cards of the board before, when it shows the same (an
// issue in two columns, by label, has one card kept)
function cardEl(r, had, used) {
  cardTemplate ??= el("div", { className: "pj-card", draggable: true, tabIndex: -1 },
    el("div", { className: "top" }, el("span", { className: "key" }), el("span", { className: "prio" })),
    el("div", { className: "title" }), el("div", { className: "foot" }));
  const m = meta(r.team);
  const shown = [r.key, r.title, r.priority, r.labels, r.estimate, r.assignee, m?.version].join("\n");
  const old = had?.get(r.id);
  if (old?.shown === shown && !used.has(r.id)) {
    used.set(r.id, old);
    old.card.className = selected.has(r.id) ? "pj-card picked" : "pj-card";
    return old.card;
  }
  const card = cardTemplate.cloneNode(true);
  if (!used.has(r.id)) used.set(r.id, { card, shown });
  const [top, title, foot] = card.children;
  card.dataset.id = r.id;
  if (selected.has(r.id)) card.classList.add("picked");
  top.firstChild.textContent = r.key;
  top.lastChild.textContent = PRIORITY_MARK[r.priority];
  top.lastChild.title = PRIORITY[r.priority];
  title.textContent = r.title;
  for (const id of (r.labels ?? []).slice(0, 3)) {
    const l = m?.labels.find((x) => x.id === id);
    if (l) foot.append(el("span", { className: "pj-label", style: `--c:${l.color}`, text: l.name }));
  }
  if (r.estimate) foot.append(el("span", { className: "pj-est", text: String(r.estimate) }));
  if (r.assignee) foot.append(el("span", { className: "pj-avatar", text: initials(personName(m, r.assignee)) }));
  return card;
}

// The lists and boards last seen, each kept whole while nothing it shows has
// changed: going List then Board again puts the same page back, and draws
// nothing. `rev` counts what this page changed in the rows it holds
const VIEWS = 4;
const views = new Map(); // place and layout -> { ans, stamp, node, shown, picked, cards }
let rev = 0;
let held = null; // { spot, node }: a page of thousands of elements, put in its spot once, by draw(), when the rest is there

function keptView(kind, ans, looks, build) {
  const k = `${placeKey()} ${kind}`;
  const stamp = [rev, new Date().toDateString(), looks, ...[...metas.values()].map((m) => m.version)].join();
  const picked = [...selected].join();
  let v = views.get(k);
  if (v?.ans !== ans || v.stamp !== stamp) {
    shownRows = [];
    const cards = new Map(); // issue id -> { card, shown }: its card or row
    const node = build(v?.cards, cards);
    v = { ans, stamp, node, shown: shownRows, cards };
  } else if (v.picked !== picked) {
    for (const r of v.node.querySelectorAll(".pj-card, .pj-row")) paintPicked(r);
  }
  v.picked = picked;
  shownRows = v.shown;
  views.delete(k); // the last seen is the last let go of
  views.set(k, v);
  if (views.size > VIEWS) views.delete(views.keys().next().value);
  held = { spot: el("div"), node: v.node };
  return held.spot;
}

function paintPicked(r) {
  const on = selected.has(r.dataset.id);
  if (r.classList.contains("picked") === on) return;
  r.classList.toggle("picked", on);
  if (r.matches(".pj-row")) { r.ariaSelected = String(on); r.querySelector(".pj-pick-box").ariaChecked = String(on); }
}

const drawBoard = (ans, s) => keptView("board", ans, "", (had, cards) => buildBoard(ans, s, had, cards));

function buildBoard(ans, s, had, used) {
  const b = ans.board;
  const wrap = el("div", { className: "pj-board", role: "region", ariaLabel: "Board",
    onclick: (e) => {
      const c = e.target.closest(".pj-card");
      if (!c) return;
      if (e.shiftKey || e.metaKey || e.ctrlKey) toggle(c.dataset.id, e.shiftKey); else openIssue(c.dataset.id);
    },
    ondragstart: (e) => {
      const c = e.target.closest?.(".pj-card");
      if (!c) return;
      e.dataTransfer.setData("text/plain", c.dataset.id);
      e.dataTransfer.effectAllowed = "move";
      c.classList.add("dragging");
    },
    ondragend: (e) => e.target.closest?.(".pj-card")?.classList.remove("dragging") });
  const cols = b.columns;
  const head = el("div", { className: "pj-cols" }, ...cols.map((c) => el("div", { className: `pj-colhead${c.over ? " over" : ""}` },
    el("span", { className: "name", text: c.name || "None" }), el("span", { className: "n", text: c.wip ? `${c.count} / ${c.wip}` : String(c.count) }))));
  wrap.append(head);
  for (const [, laneName, cells] of b.lanes) {
    const lane = el("div", { className: "pj-lane" });
    if (laneName) lane.append(el("div", { className: "pj-lanehead", text: laneName }));
    const row = el("div", { className: "pj-cols" });
    cells.forEach((ids, ci) => {
      const col = cols[ci];
      const cell = el("div", { className: `pj-cell-col${col.over ? " over" : ""}`, dataset: { key: col.key },
        ondragover: (e) => { e.preventDefault(); e.dataTransfer.dropEffect = "move"; },
        ondrop: (e) => { e.preventDefault(); dropCard(e, col, s, cell); } });
      // ten at a time: only the parts near the view are styled, laid out and painted
      const known = ids.filter((id) => ans.rows[id]);
      shownRows.push(...known);
      for (let i = 0; i < known.length; i += 10) {
        const part = known.slice(i, i + 10);
        cell.append(el("div", { className: "rows-block", style: `--rows:${part.length}` }, ...part.map((id) => cardEl(ans.rows[id], had, used))));
      }
      row.append(cell);
    });
    lane.append(row);
    wrap.append(lane);
  }
  return wrap;
}

// a card let go in a column: between the cards it fell between, and to the
// column's value; painted at once
function dropCard(e, col, s, cell) {
  const id = e.dataTransfer.getData("text/plain");
  if (!id) return;
  const cards = [...cell.querySelectorAll(".pj-card")].filter((c) => c.dataset.id !== id);
  const after = cards.filter((c) => c.getBoundingClientRect().top + c.offsetHeight / 2 < e.clientY).pop();
  const before = cards.find((c) => c.getBoundingClientRect().top + c.offsetHeight / 2 >= e.clientY);
  const a = { do: "move", id, after: after?.dataset.id, before: before?.dataset.id };
  const field = s.group === "none" ? "status" : s.group;
  Object.assign(a, valueOf(field, col.key));
  const ans = listNow();
  if (ans?.board) {
    for (const lane of ans.board.lanes) for (const c of lane[2]) { const i = c.indexOf(id); if (i >= 0) c.splice(i, 1); }
    const ci = ans.board.columns.indexOf(col);
    const lane = ans.board.lanes.find((l) => l[2][ci] && cell.closest(".pj-lane")) ?? ans.board.lanes[0];
    const target = lane[2][ci];
    const at = before ? target.indexOf(before.dataset.id) : -1;
    target.splice(at < 0 ? target.length : at, 0, id);
    if (field === "status" && ans.rows[id]) ans.rows[id].status = col.key;
    rev++;
    draw();
  }
  ask(a).then(() => refresh(), (err) => { fail(err); refresh(); });
}

// ---- picking and the keys ----

function toggle(id, range) {
  if (range && anchor) {
    const [a, b] = [shownRows.indexOf(anchor), shownRows.indexOf(id)].sort((x, y) => x - y);
    for (const x of shownRows.slice(a, b + 1)) selected.add(x);
  } else if (selected.has(id)) selected.delete(id);
  else selected.add(id);
  anchor = id;
  cursor = Math.max(0, shownRows.indexOf(id));
  draw();
}

function markCursor(focus = true) {
  cursor = Math.min(cursor, Math.max(0, shownRows.length - 1));
  const shown = root?.querySelector(".pj-list:not(.away), .pj-board:not(.away)") ?? root;
  root?.querySelectorAll(".cursor").forEach((r) => r.classList.remove("cursor"));
  const id = CSS.escape(shownRows[cursor] ?? "");
  const r = shown?.querySelector(`.pj-row[data-id="${id}"], .pj-card[data-id="${id}"]`);
  if (!r) return;
  r.classList.add("cursor");
  if (focus) { r.focus({ preventScroll: true }); r.scrollIntoView({ block: "nearest" }); }
}

// the issues a key acts on: the picked ones, else the one under the cursor,
// else the open issue
function targets() {
  if (place.kind === "issue") return [place.id];
  if (selected.size) return [...selected];
  return shownRows[cursor] ? [shownRows[cursor]] : [];
}

const typing = (e) => {
  const t = e.target;
  return t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement || t?.isContentEditable;
};

function onKey(e) {
  // a key a popup took is not the page's too: Esc in one leaves the page
  if (!root?.isConnected || e.defaultPrevented) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); commandMenu(); return; }
  if (document.querySelector(".c-veil, .c-menu")) return;
  if (typing(e)) return;
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "z") { e.preventDefault(); undoLast(e.shiftKey); return; }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") { e.preventDefault(); copyBranch(); return; }
  if (e.altKey && e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); stepRow(e.key === "ArrowUp" ? -1 : 1); return; }
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const k = e.key;
  if (pendingG && Date.now() - pendingG < 1200) {
    pendingG = 0;
    const to = { i: { kind: "inbox" }, m: { kind: "mine" }, t: firstTeamPlace("triage"), r: { kind: "roadmap" } }[k.toLowerCase()];
    if (to) { e.preventDefault(); moveTo(to); }
    return;
  }
  const act = {
    c: () => createIssue(), j: () => step(1), k: () => step(-1), ArrowDown: () => step(1), ArrowUp: () => step(-1),
    x: () => shownRows[cursor] && toggle(shownRows[cursor], false), X: () => shownRows[cursor] && toggle(shownRows[cursor], true),
    Enter: () => shownRows[cursor] && openIssue(shownRows[cursor]), Escape: () => back(),
    a: () => pickAssignee(targets()), i: () => setField(targets(), "assignee", home?.me), s: () => pickStatus(targets()),
    p: () => pickPriority(targets()), l: () => pickLabels(targets()), e: () => pickEstimate(targets()), D: () => pickDue(targets()),
    f: () => root.querySelector(".pj-filter") && filterMenu(shape()), g: () => { pendingG = Date.now(); }, "/": () => root.querySelector(".pj-filter")?.focus(), "?": () => keyList(),
  }[k];
  if (!act) return;
  e.preventDefault();
  act();
}

function firstTeamPlace(scope) {
  const t = home?.teams.find((x) => x.id === place.team) ?? home?.teams[0];
  return t ? { kind: "list", team: t.id, scope } : { kind: "mine" };
}

function step(d) {
  if (!shownRows.length) return;
  cursor = Math.max(0, Math.min(shownRows.length - 1, cursor + d));
  markCursor();
}

function back() {
  if (selected.size) { selected = new Set(); draw(); return; }
  const to = behind();
  if (to) moveTo(to);
}

// the page behind this one: every page that is not in the side column has one
function behind(p = place) {
  if (p.kind === "issue") return p.from ?? { kind: "mine" };
  if (p.kind === "project") return p.from ?? (home?.guest ? null : { kind: "projects" });
  if (p.kind === "list" && p.scope?.startsWith("cycle:")) return { kind: "cycles", team: p.team };
  if (p.kind === "list" && p.scope === "deleted") return p.from ?? { kind: "list", team: p.team, scope: "" };
  if (p.kind === "notify") return { kind: "inbox" };
  if (p.kind === "settings") return p.from ?? { kind: "mine" };
  return null;
}

const BACK_WORD = { settings: "Settings", roadmap: "Roadmap", initiatives: "Initiatives", projects: "Projects", cycles: "Cycles", inbox: "Inbox", mine: "My issues", gantt: "Gantt", time: "Time and money" };

function backTo() {
  const to = behind();
  return to ? backLink(BACK_WORD[to.kind] ?? "Back", () => moveTo(to)) : null;
}

const KEYS = [
  ["C", "New issue"], ["J / K", "Move down / up"], ["Alt Shift ↑ / ↓", "Move the issue up / down"], ["X", "Pick"], ["Shift X", "Pick a range"], ["Enter", "Open"], ["Esc", "Back"],
  ["S", "Status"], ["P", "Priority"], ["A", "Assign"], ["I", "Assign to me"], ["L", "Labels"], ["E", "Estimate"], ["Shift D", "Due date"],
  ["Ctrl B", "Copy branch name"], ["Ctrl Z", "Undo"], ["Ctrl Shift Z", "Do again"], ["G then I", "Inbox"], ["G then M", "My issues"], ["G then T", "Triage"], ["G then R", "Roadmap"], ["F", "Filter"], ["/", "Find in this list"], ["Ctrl K", "Commands"], ["?", "These keys"],
];

function keyList() {
  popup({ title: "Keys", className: "pj-keys", body: el("dl", {}, ...KEYS.flatMap(([k, w]) => [el("dt", {}, el("kbd", { text: k })), el("dd", { text: w })])) });
}

// ---- changing issues: painted at once, saved behind ----

function paint(ids, change) {
  paintRows(ids, (r) => Object.assign(r, change));
}

// `change` made to every copy of these issues the page holds
function paintRows(ids, change) {
  rev++;
  const rows = new Set();
  for (const id of ids) {
    for (const ans of lists.values()) rows.add(ans.rows?.[id]);
    for (const v of issues.values()) for (const r of [v.issue, ...v.subs]) if (r.id === id) rows.add(r);
  }
  rows.delete(undefined);
  rows.forEach(change);
  draw();
}

// issues gone from every list the page holds
function paintGone(ids) {
  rev++;
  for (const ans of lists.values()) {
    for (const id of ids) delete ans.rows?.[id];
    for (const g of ans.groups ?? []) g.rows = g.rows.filter(([id]) => !ids.includes(id));
    for (const l of ans.board?.lanes ?? []) l[2] = l[2].map((c) => c.filter((id) => !ids.includes(id)));
  }
}

// issues deleted, brought back with Undo or from the team's deleted ones
function deleteIssues(ids) {
  const r = listNow()?.rows?.[ids[0]] ?? issues.get(ids[0])?.issue;
  paintGone(ids);
  const gone = ask({ do: "delete", ids });
  selected = new Set();
  if (ids.includes(place.id)) moveTo(behind(), gone); else { draw(); behindPage(gone); }
  gone.then(() => toast(ids.length > 1 ? `${ids.length} issues deleted` : `${r?.key ?? "Issue"} deleted`, "", () => undoLast()), () => {}); // behindPage says what went wrong
}

function restoreIssues(ids) {
  const v = issues.get(place.id);
  if (v && ids.includes(place.id)) v.issue.deleted = false;
  if (place.scope === "deleted") paintGone(ids);
  selected = new Set();
  draw();
  behindPage(ask({ do: "restore", ids }).then(() => toast("Restored")));
}

// the last change taken back, or done again: any kind of change, on this
// device since it was unlocked (core's undo.rs)
async function undoLast(redo = false) {
  try {
    const { keys } = await ask({ do: redo ? "redo" : "undo" });
    const of = keys.length === 1 ? `: ${keys[0]}` : keys.length ? `: ${keys.length} issues` : "";
    toast(`${redo ? "Done again" : "Undone"}${of}`);
  } catch (e) { toast(String(e)); return; }
  await refresh();
  if (place.kind === "settings") settings.load();
}

// is an issue just made in this list of its team
function inScope(r, scope) {
  const kind = statusOf(meta(r.team), r.status)?.kind;
  if (scope === "planned") return kind === "unstarted" || kind === "started";
  if (scope === "backlog") return kind === "backlog";
  return !scope || (scope.startsWith("cycle:") && scope.slice(6) === r.cycle);
}

// an issue just made, in the list it was made from until the app's answer
// has it with its number
function paintNew(r) {
  const s = shape();
  const ans = listNow();
  const here = place.kind === "project" ? r.project === place.project
    : place.kind === "list" && place.team === r.team && inScope(r, place.scope ?? "");
  if (!ans?.rows || !here || s.filter) return;
  ans.rows[r.id] = r;
  const key = s.group === "none" ? "" : String(r[s.group] ?? "");
  const g = ans.groups?.find((x) => x.key === key);
  if (g) { g.rows.push([r.id, 0]); g.count++; }
  const at = ans.board?.columns.findIndex((c) => c.key === key) ?? -1;
  if (at >= 0 && ans.board.lanes[0]) { ans.board.lanes[0][2][at].push(r.id); ans.board.columns[at].count++; }
  rev++;
  draw();
}

async function setField(ids, field, value) {
  if (!ids.length) return;
  // another project: the milestone was the last one's
  paint(ids, field === "project" ? { project: value, milestone: null } : { [field]: value });
  try {
    await ask({ do: "set", ids, field, value });
  } catch (e) { fail(e); }
  refresh();
}

function teamOf(ids) {
  const id = ids[0];
  for (const ans of lists.values()) if (ans.rows?.[id]) return ans.rows[id].team;
  return issues.get(id)?.issue.team ?? place.team;
}

// a list to pick from, typed into to narrow it. `options` may be on its way:
// the popup is there at once and fills when it comes; `none` is said when it
// comes empty
function picker(title, options, { multi = false, current = [], none = "", onpick }) {
  let all = Array.isArray(options) ? options : [];
  const input = el("input", { className: "pj-pick-find", placeholder: "Type to filter", ariaLabel: "Filter", autofocus: true });
  const list = el("div", { className: "pj-pick", role: "listbox", ariaMultiselectable: String(multi) });
  let at = 0;
  let shown = all;
  const chosen = new Set(current);
  const fill = () => {
    const q = input.value.toLowerCase();
    shown = all.filter((o) => o.label.toLowerCase().includes(q));
    at = Math.min(at, Math.max(0, shown.length - 1));
    list.replaceChildren(...shown.map((o, i) => el("button", { type: "button", role: "option", className: `pj-opt${i === at ? " at" : ""}`, ariaSelected: String(chosen.has(o.value)),
      onclick: () => choose(o) }, o.mark ?? null, el("span", { text: o.label }), multi && chosen.has(o.value) ? icon("check", 14) : null)));
  };
  const choose = (o) => {
    if (multi) { const on = !chosen.has(o.value); on ? chosen.add(o.value) : chosen.delete(o.value); onpick(o.value, on); fill(); return; }
    p.close();
    onpick(o.value);
  };
  input.addEventListener("input", () => { at = 0; fill(); });
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { at = Math.min(shown.length - 1, at + 1); fill(); e.preventDefault(); }
    if (e.key === "ArrowUp") { at = Math.max(0, at - 1); fill(); e.preventDefault(); }
    if (e.key === "Enter" && shown[at]) { e.preventDefault(); choose(shown[at]); }
  });
  fill();
  const p = popup({ title, className: "pj-picker", body: el("div", {}, input, list) });
  if (!Array.isArray(options)) {
    list.ariaBusy = "true";
    options.then((o) => {
      list.ariaBusy = "false";
      all = o;
      if (o.length || !none) { fill(); return; }
      p.close();
      toast(none);
    }, (e) => { p.close(); fail(e); });
  }
  return p;
}

const rowOf = (id) => issues.get(id)?.issue ?? [...lists.values()].map((a) => a.rows?.[id]).find(Boolean);

function pickStatus(ids) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  picker("Status", m.statuses.map((s) => ({ value: s.id, label: s.name, mark: el("span", { className: `pj-dot k-${s.kind}` }) })), { onpick: (v) => setField(ids, "status", v) });
}

function pickPriority(ids) {
  if (!ids.length) return;
  picker("Priority", [1, 2, 3, 4, 0].map((p) => ({ value: p, label: PRIORITY[p], mark: el("span", { className: "pj-prio-mark", text: PRIORITY_MARK[p] }) })), { onpick: (v) => setField(ids, "priority", v) });
}

function pickAssignee(ids) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  picker("Assign", [{ value: "", label: "No assignee" }, ...m.people.filter((p) => p.kind !== "guest").map((p) => ({ value: p.account, label: p.name, mark: el("span", { className: "pj-avatar", text: initials(p.name) }) }))],
    { onpick: (v) => setField(ids, "assignee", v || null) });
}

function pickLabels(ids) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  const first = rowOf(ids[0]);
  picker("Labels", m.labels.map((l) => ({ value: l.id, label: l.name, mark: el("span", { className: "pj-swatch", style: `--c:${l.color}` }) })),
    { multi: true, current: first?.labels ?? [], onpick: async (label, on) => {
      paintRows(ids, (r) => { r.labels = on ? [...new Set([...(r.labels ?? []), label])] : (r.labels ?? []).filter((x) => x !== label); });
      try { await ask({ do: "label", ids, label, on }); } catch (e) { fail(e); }
      refresh();
    } });
}

function pickEstimate(ids) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  if (!m.scale.length) { toast("Estimates are off for this team"); return; }
  picker("Estimate", [{ value: null, label: "No estimate" }, ...m.scale.map((s) => ({ value: s.value, label: s.word }))], { onpick: (v) => setField(ids, "estimate", v) });
}

function pickDue(ids) {
  if (!ids.length) return;
  const input = field("Due on", { type: "date", autofocus: true });
  const p = popup({ title: "Due date", className: "small", body: input,
    foot: [el("c-button", { label: "No due date", variant: "quiet", onclick: () => { p.close(); setField(ids, "due", null); } }),
      el("c-button", { label: "Set", onclick: () => { p.close(); setField(ids, "due", input.value || null); } })] });
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") { p.close(); setField(ids, "due", input.value || null); } });
}

function pickCycle(ids) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  picker("Cycle", [{ value: "", label: "No cycle" }, ...m.cycles.map((c) => ({ value: c.id, label: `Cycle ${c.number} · ${shortDate(c.start)} to ${shortDate(c.end)}` }))], { onpick: (v) => setField(ids, "cycle", v || null) });
}

function pickProject(ids) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  picker("Project", [{ value: "", label: "No project" }, ...m.projects.map((p) => ({ value: p.id, label: p.name }))], { onpick: (v) => setField(ids, "project", v || null) });
}

function pickMilestone(ids) {
  picker("Milestone", [{ value: "", label: "No milestone" }, ...milestonesOf(ids).map((x) => ({ value: x.id, label: x.name }))], { onpick: (v) => setField(ids, "milestone", v || null) });
}

async function copyBranch(id = targets()[0]) {
  if (!id) return;
  const v = issues.get(id) ?? await ask({ do: "issue", id }).catch(fail);
  if (!v) return;
  try { await navigator.clipboard.writeText(v.branch); toast(`Copied ${v.branch}`); } catch { fail("Could not copy"); }
}

// ---- making things ----

let made = 0; // issues made here, shown before the app has numbered them

const hereTeam = () => place.team ?? (place.kind === "issue" ? issues.get(place.id)?.issue.team : null) ?? home?.teams[0]?.id;

// What an issue made here starts with: the project, cycle or view that is
// open, and what its filter asks for by name, so it stays in what is shown
function fromHere() {
  const team = hereTeam();
  const m = meta(team);
  if (!m) return { team };
  const d = { team };
  if (place.kind === "project") d.project = place.project;
  if (place.kind === "list" && place.scope === "cycle") d.cycle = cycleNamed(m, "current");
  if (place.kind === "list" && place.scope?.startsWith("cycle:")) d.cycle = place.scope.slice(6);
  const kind = place.kind === "list" && { backlog: "backlog", planned: "unstarted" }[place.scope];
  if (kind) d.status = m.statuses.find((x) => x.kind === kind)?.id;
  if (!["list", "project"].includes(place.kind)) return d;
  const named = (list, v) => list.find((x) => x.name.toLowerCase() === v)?.id;
  for (const [, key, quoted, bare] of shape().filter.matchAll(/(?:^|\s)([a-z]+):(?:"([^"]*)"|([^\s",<>]+))(?=\s|$)/giu)) {
    const v = (quoted ?? bare).toLowerCase();
    const k = key.toLowerCase();
    if (k === "project") d.project ??= named(m.projects, v);
    if (k === "cycle") d.cycle ??= cycleNamed(m, v);
    if (["label", "labels", "l"].includes(k) && named(m.labels, v)) d.labels = [...(d.labels ?? []), named(m.labels, v)];
    if (["status", "state", "s"].includes(k)) d.status ??= named(m.statuses, v);
    if (["assignee", "assigned", "a"].includes(k)) d.assignee ??= v === "me" ? home.me : m.people.find((p) => p.name.toLowerCase() === v)?.account;
    if (["priority", "p"].includes(k) && PRIORITY.slice(1).some((w) => w.toLowerCase() === v)) d.priority ??= PRIORITY.findIndex((w) => w.toLowerCase() === v);
  }
  return d;
}

function cycleNamed(m, word) {
  const n = new Date();
  const today = [n.getFullYear(), String(n.getMonth() + 1).padStart(2, "0"), String(n.getDate()).padStart(2, "0")].join("-");
  const at = m.cycles.findIndex((c) => c.start <= today && today <= c.end);
  const to = { current: at, active: at, next: at + 1, upcoming: at + 1 }[word];
  return (to === undefined ? m.cycles.find((c) => String(c.number) === word) : at < 0 ? null : m.cycles[to])?.id;
}

// `given`: what it starts with beside the place's own. `tpl`: a template of
// the team's is made or changed in the same form, `tpl.save` given what it holds
function createIssue(given = {}, tpl = null) {
  const here = tpl ? {} : fromHere();
  const defaults = !given.team || given.team === here.team ? { ...here, ...given } : given;
  if (!meta(defaults.team)) { newTeam(); return; }
  const titleIn = el("input", { className: "pj-in-title", placeholder: "Issue title", ariaLabel: "Title", autofocus: true, maxLength: 500, value: defaults.title ?? "" });
  const desc = writing(el("textarea", { className: "pj-in-desc", value: defaults.description ?? "", placeholder: "Add a description", ariaLabel: "Description", rows: 4 }));
  // a dropdown under its name; `options` are [value, words]
  const drop = (label) => {
    const sel = el("select", { ariaLabel: label, onchange: () => { sel.title = sel.selectedOptions[0]?.text ?? ""; } });
    const box = el("label", { className: "pj-create-field" }, el("span", { text: label }), sel);
    const fill = (options, now) => {
      sel.replaceChildren(...options.map(([value, text]) => el("option", { value, text, selected: String(value) === String(now ?? "") })));
      sel.title = sel.selectedOptions[0]?.text ?? "";
      box.hidden = options.length < 2;
    };
    return { sel, box, fill };
  };
  const [template, team, status, prio, who, project, milestone, cycle, estimate, parent] = ["Template", "Team", "Status", "Priority", "Assignee", "Project", "Milestone", "Cycle", "Estimate", "Parent"].map(drop);
  const due = el("input", { type: "date", ariaLabel: "Due date", value: defaults.due ?? "" });
  const labelBox = el("div", { className: "pj-create-labels", role: "group", ariaLabel: "Labels" });
  const labelField = el("div", { className: "pj-create-field" }, el("span", { text: "Labels" }), labelBox);
  let labels = new Set(defaults.labels ?? []);
  const drawLabels = (m) => {
    labelField.hidden = !m.labels.length;
    labelBox.replaceChildren(...m.labels.map((l) => {
      const b = el("button", { type: "button", className: "pj-label", style: `--c:${l.color}`, text: l.name, ariaPressed: String(labels.has(l.id)),
        onclick: () => { if (!labels.delete(l.id)) labels.add(l.id); b.ariaPressed = String(labels.has(l.id)); } });
      return b;
    }));
  };
  const offerMiles = (now) => milestone.fill([["", "No milestone"], ...(meta(team.sel.value)?.milestones ?? []).filter((x) => x.project === project.sel.value).map((x) => [x.id, x.name])], now);
  project.sel.addEventListener("change", () => offerMiles());
  // what a template holds goes in; what it leaves open stays as it was
  template.sel.addEventListener("change", () => {
    const t = meta(team.sel.value).issueTemplates.find((x) => x.id === template.sel.value);
    if (!t) return;
    if (t.title) titleIn.value = t.title;
    if (t.description) desc.value = t.description;
    if (t.priority) prio.sel.value = t.priority;
    labels = new Set([...labels, ...t.labels]);
    offer(team.sel.value, { template: t.id, status: t.status ?? status.sel.value, assignee: t.assignee ?? who.sel.value, project: t.project ?? project.sel.value,
      milestone: t.project ? t.milestone : milestone.sel.value, cycle: cycle.sel.value, estimate: t.estimate ?? estimate.sel.value, parent: parent.sel.value });
    titleIn.focus();
  });
  // everything a team decides, offered anew for the one picked: a value the
  // new team has too (a status or label of that name, a person) is kept
  const offer = (id, now, before) => {
    const m = meta(id);
    const same = (list, was) => list.find((x) => x.id === was) ?? list.find((x) => x.name === before?.[list === m.statuses ? "statuses" : "labels"].find((y) => y.id === was)?.name);
    template.fill([["", "No template"], ...(tpl ? [] : m.issueTemplates ?? []).map((x) => [x.id, x.name])], now.template);
    status.fill(m.statuses.map((x) => [x.id, x.name]), (same(m.statuses, now.status) ?? m.statuses.find((x) => x.kind === "unstarted"))?.id);
    who.fill([["", "No assignee"], ...m.people.filter((p) => p.kind !== "guest").map((p) => [p.account, p.name])], now.assignee);
    project.fill([["", "No project"], ...m.projects.map((p) => [p.id, p.name])], now.project ?? m.milestones.find((x) => x.id === now.milestone)?.project);
    offerMiles(now.milestone);
    cycle.fill([["", "No cycle"], ...m.cycles.map((c) => [c.id, `Cycle ${c.number} · ${shortDate(c.start)} to ${shortDate(c.end)}`])], now.cycle);
    estimate.fill([["", "No estimate"], ...m.scale.map((x) => [x.value, x.word])], now.estimate);
    labels = new Set([...labels].map((l) => same(m.labels, l)?.id).filter(Boolean));
    drawLabels(m);
    parent.fill([["", "No parent"], ...(now.parent ? [[now.parent, "…"]] : [])], now.parent);
    others({ team: id }).then((list) => { if (team.sel.value === id) parent.fill([["", "No parent"], ...list.map((o) => [o.value, o.label])], parent.sel.value || now.parent); }, fail);
  };
  team.fill(home.teams.filter((t) => meta(t.id)).map((t) => [t.id, t.name]), defaults.team);
  prio.fill(PRIORITY.map((w, i) => [i, w]), defaults.priority ?? 0);
  offer(defaults.team, defaults);
  let shown = defaults.team;
  team.sel.addEventListener("change", () => {
    const before = meta(shown);
    shown = team.sel.value;
    offer(shown, { status: status.sel.value, assignee: who.sel.value, estimate: estimate.sel.value }, before);
  });
  const nameIn = field("Template name", { value: tpl?.name ?? "", autofocus: true });
  const make = async (again) => {
    const t = titleIn.value.trim();
    if (tpl) {
      const name = nameIn.value.trim();
      if (!name) { nameIn.focus(); return; }
      p.close();
      tpl.save(name, { title: t, description: desc.value, status: status.sel.value || null, priority: Number(prio.sel.value), assignee: who.sel.value || null, project: project.sel.value || null,
        milestone: milestone.sel.value || null, estimate: estimate.sel.value ? Number(estimate.sel.value) : null, labels: [...labels] });
      return;
    }
    if (!t) { titleIn.focus(); return; }
    const a = { do: "create", team: team.sel.value, title: t, description: desc.value, status: status.sel.value, priority: Number(prio.sel.value), assignee: who.sel.value || undefined,
      project: project.sel.value || undefined, milestone: milestone.sel.value || undefined, cycle: cycle.sel.value || undefined, parent: parent.sel.value || undefined, due: due.value || undefined,
      estimate: estimate.sel.value ? Number(estimate.sel.value) : undefined, labels: [...labels] };
    // in the list at once and the popup away, saved behind; refused: what
    // they wrote is in a popup again
    if (again) { titleIn.value = ""; desc.value = ""; titleIn.focus(); } else p.close();
    paintNew({ id: `new-${++made}`, key: "", title: t, team: a.team, status: a.status, priority: a.priority, assignee: a.assignee ?? null, project: a.project ?? null, milestone: a.milestone ?? null, cycle: a.cycle ?? null, due: a.due ?? null, estimate: a.estimate ?? null, labels: a.labels });
    try { toast(`${(await ask(a)).key} made`); } catch (e) {
      fail(e);
      p.close();
      createIssue(a);
    }
    refresh();
  };
  const p = popup({ title: tpl ? (tpl.remove ? "Template" : "New template") : given.parent ? "New sub-issue" : "New issue", className: "pj-create",
    body: el("div", { className: "pj-create-body", onkeydown: (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); make(false); } } },
      tpl ? nameIn : null, titleIn, desc, el("div", { className: "pj-create-fields" }, template.box, tpl ? null : team.box, status.box, prio.box, who.box, project.box, milestone.box, tpl ? null : cycle.box, estimate.box,
        ...(tpl ? [] : [el("label", { className: "pj-create-field" }, el("span", { text: "Due date" }), due), parent.box])), labelField),
    foot: tpl ? [tpl.remove ? el("c-button", { label: "Delete", variant: "danger", onclick: () => { p.close(); tpl.remove(); } }) : null, el("c-button", { label: "Save", onclick: () => make(false) })].filter(Boolean) : [el("c-button", { label: "Create and another", variant: "secondary", onclick: () => make(true) }), el("c-button", { label: "Create", onclick: () => make(false) })] });
  titleIn.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) { e.preventDefault(); make(false); } });
}

function newTeam(was = {}) {
  const name = field("Name", { value: was.name ?? "", autofocus: true });
  const prefix = field("Prefix", { value: was.prefix ?? "", placeholder: "ENG", mono: true });
  let typed = Boolean(was.prefix);
  name.addEventListener("input", () => { if (!typed) prefix.value = name.value.replace(/[^a-z0-9]/giu, "").slice(0, 3).toUpperCase(); });
  prefix.addEventListener("input", () => { typed = true; });
  const make = async () => {
    const team = { name: name.value.trim(), prefix: prefix.value.trim() };
    if (!team.name) { name.focus(); return; }
    p.close();
    try {
      const r = await ask({ do: "newTeam", ...team });
      await loadHome();
      moveTo({ kind: "list", team: r.id, scope: "" });
    } catch (e) { fail(e); newTeam(team); }
  };
  const p = popup({ title: "New team", className: "small", body: el("div", { className: "pj-form" }, name, prefix),
    foot: el("c-button", { label: "Create team", onclick: make }) });
}

function saveView(s, was = "") {
  const name = field("Name", { value: was, autofocus: true });
  const save = (mine) => {
    const n = name.value.trim();
    if (!n) { name.focus(); return; }
    p.close();
    sendView(s, n, mine);
  };
  const p = popup({ title: "Save view", className: "small", body: name,
    foot: [el("c-button", { label: "For the team", variant: "secondary", onclick: () => save(false) }), el("c-button", { label: "For me", onclick: () => save(true) })] });
}

// a team's open issues but this one, to pick one of
const others = (r) => ask({ do: "list", team: r.team, scope: "active", filter: "" })
  .then((ans) => Object.values(ans.rows).filter((x) => x.id !== r.id).map((x) => ({ value: x.id, label: `${x.key} ${x.title}`, row: x })));

function triageDo(r, action) {
  if (action === "accept") {
    const m = meta(r.team);
    picker("Accept to", m.statuses.filter((s) => s.kind !== "triage").map((s) => ({ value: s.id, label: s.name, mark: el("span", { className: `pj-dot k-${s.kind}` }) })), {
      onpick: (status) => triageSend({ do: "triage", id: r.id, action, status, assignee: r.assignee ?? undefined }),
    });
    return;
  }
  if (action === "decline") {
    const reason = field("Why (shown on the issue)", { autofocus: true });
    const p = popup({ title: `Decline ${r.key}`, className: "small", body: reason,
      foot: el("c-button", { label: "Decline", variant: "danger", onclick: () => { p.close(); triageSend({ do: "triage", id: r.id, action, reason: reason.value }); } }) });
    return;
  }
  if (action === "duplicate") {
    picker(`${r.key} duplicates`, others(r), { none: "No other open issue in this team",
      onpick: (of) => triageSend({ do: "triage", id: r.id, action, of }),
    });
    return;
  }
  triageSend({ do: "triage", id: r.id, action: "snooze" });
}

async function triageSend(a) {
  const ans = listNow();
  if (ans) {
    for (const g of ans.groups) g.rows = g.rows.filter(([id]) => id !== a.id);
    rev++;
    draw();
  }
  try { await ask(a); } catch (e) { fail(e); }
  refresh();
}

// ---- one issue ----

function openIssue(id) {
  // made a moment ago: it has its own id when the app answers
  if (id.startsWith("new-")) return;
  const from = place.kind === "issue" ? place.from : place;
  moveTo({ kind: "issue", id, from });
}

// one property in the issue's side column: its name, and its value as a
// button that opens the picker
function prop(label, value, onclick, key) {
  return el("div", { className: "pj-prop" }, el("span", { className: "k", text: label }),
    el("button", { type: "button", className: "v", onclick, title: key ? `${label} (${key})` : label }, value));
}

function drawIssue() {
  const v = issues.get(place.id);
  const wrap = el("article", { className: "pj-issue" });
  if (!v) { wrap.append(el("div", { className: "pj-issue-head" }, backTo()), el("div", { className: "pj-loading", ariaBusy: "true" })); return wrap; }
  const r = v.issue;
  const m = v.team;
  metas.set(m.id, m);
  const st = statusOf(m, r.status);
  const ids = [r.id];
  const labels = r.labels.map((l) => m.labels.find((x) => x.id === l)).filter(Boolean);
  const proj = m.projects.find((p) => p.id === r.project);
  const cyc = m.cycles.find((c) => c.id === r.cycle);
  const titleIn = el("input", { className: "pj-issue-title", value: r.title, ariaLabel: "Title", maxLength: 500,
    onkeydown: (e) => { if (e.key === "Enter") e.target.blur(); if (e.key === "Escape") { e.target.value = r.title; e.target.blur(); } },
    onblur: (e) => { const t = e.target.value.trim(); if (t && t !== r.title) setField(ids, "title", t); } });
  const desc = description({ text: v.description, open: openSite, save: (text) => { v.description = text; ask({ do: "set", ids, field: "description", value: text }).catch(fail); } });
  const bar = el("aside", { className: "pj-props", ariaLabel: "Properties" },
    prop("Status", [el("span", { className: `pj-dot k-${st?.kind}` }), st?.name ?? ""], () => pickStatus(ids), "S"),
    prop("Priority", [el("span", { className: "pj-prio-mark", text: PRIORITY_MARK[r.priority] }), PRIORITY[r.priority]], () => pickPriority(ids), "P"),
    prop("Assignee", r.assignee ? [el("span", { className: "pj-avatar", text: initials(personName(m, r.assignee)) }), personName(m, r.assignee)] : "Nobody", () => pickAssignee(ids), "A"),
    prop("Labels", labels.length ? labels.map((l) => el("span", { className: "pj-label", style: `--c:${l.color}`, text: l.name })) : "None", () => pickLabels(ids), "L"),
    m.scale.length ? prop("Estimate", r.estimate ? (m.scale.find((s) => s.value === r.estimate)?.word ?? String(r.estimate)) : "None", () => pickEstimate(ids), "E") : null,
    prop("Cycle", cyc ? `Cycle ${cyc.number}${r.carried ? " (carried over)" : ""}` : "None", () => pickCycle(ids)),
    prop("Project", proj?.name ?? "None", () => pickProject(ids)),
    milestonesOf(ids).length ? prop("Milestone", m.milestones.find((x) => x.id === r.milestone)?.name ?? "None", () => pickMilestone(ids)) : null,
    prop("Due", r.due ? shortDate(r.due) : "None", () => pickDue(ids), "Shift D"),
    ...ex.issueProps(v, prop, ids),
    el("div", { className: "pj-prop" }, el("span", { className: "k", text: "Created" }), el("span", { className: "plain", text: `${v.creatorName}, ${when(r.created)}` })));
  const head = el("div", { className: "pj-issue-head" },
    backTo(),
    el("span", { className: "pj-crumb", text: `${m.name} › ${r.key}` }),
    v.parentIssue ? act(`Sub-issue of ${v.parentIssue.key} ${v.parentIssue.title}`, () => openIssue(v.parentIssue.id), { cls: "pj-parent" }) : null,
    starButton("issue", r.id, m.id, `${r.key} ${r.title}`),
    act(v.branch, () => copyBranch(), { ic: "branch", cls: "pj-branch", title: "Copy branch name (Ctrl B)" }),
    ...links.issueButtons(r.id));
  const notes = [];
  if (r.deleted) notes.push(el("div", { className: "pj-gone" }, el("c-notice", { text: "This issue is deleted" }), act("Restore", () => restoreIssues(ids))));
  if (r.triage) notes.push(el("c-notice", { text: "In triage: someone with Write accepts it before it is planned." }));
  if (r.clash) notes.push(el("c-notice", { text: `Another issue made at the same time is ${r.key} too. This one gets a new number once the device it was made on syncs; ${r.key} will still find it.` }));
  if (r.was?.length) notes.push(el("p", { className: "pj-was", text: `Was ${r.was.join(", ")}. The old number still finds it.` }));
  if (v.declineReason) notes.push(el("c-notice", { text: `Declined: ${v.declineReason}` }));
  notes.push(...ex.issueNotes(v));
  const subs = el("section", { className: "pj-subs" }, el("h3", { text: `Sub-issues${v.subs.length ? ` · ${v.subs.filter((s) => s.kind === "completed").length}/${v.subs.length}` : ""}` }),
    ...v.subs.map((s) => rowEl(s, 0, false)),
    addLine("Add sub-issue", () => createIssue({ team: m.id, parent: r.id, project: r.project })));
  const rels = el("section", { className: "pj-rels" }, el("h3", { text: "Relations" }),
    ...v.relations.map((x) => el("div", { className: "pj-rel" },
      el("span", { className: "kind", text: relWord(x) }),
      el("button", { type: "button", className: "pj-link", text: `${x.key ?? ""} ${x.title ?? ""}`, onclick: () => openIssue(x.other) }),
      el("button", { type: "button", className: "pj-x", ariaLabel: "Remove relation", onclick: () => {
        v.relations = v.relations.filter((y) => y !== x);
        draw();
        behindPage(ask({ do: "unrelate", issue: r.id, id: x.id }));
      } }, icon("x", 12)))),
    addLine("Add relation", () => addRelation(v)));
  wrap.append(head, el("div", { className: "pj-issue-cols" },
    el("div", { className: "pj-issue-main" }, titleIn, ...notes, desc, links.issueSection(r.id, m.id), subs, rels, ex.issueTime(v), drawThread(v)), bar));
  return wrap;
}

function relWord(x) {
  const w = { blocks: ["Blocks", "Blocked by"], relates: ["Related to", "Related to"], duplicates: ["Duplicates", "Duplicated by"], follows: ["Follows", "Followed by"] }[x.kind];
  return x.outgoing ? w[0] : w[1];
}

function addRelation(v) {
  const r = v.issue;
  picker("Relation", [["blocks", "Blocks"], ["relates", "Related to"], ["duplicates", "Duplicates"], ["follows", "Follows"]].map(([value, label]) => ({ value, label })), {
    onpick: (kind) => {
      const list = others(r);
      picker(`${r.key} ${kind}`, list, { none: "No other open issue in this team",
        onpick: async (to) => {
          const { key, title: name } = (await list).find((o) => o.value === to).row;
          v.relations.push({ id: "new", kind, outgoing: true, other: to, key, title: name });
          draw();
          behindPage(ask({ do: "relate", from: r.id, to, kind }));
        },
      });
    },
  });
}

// saved behind what was painted: refused, it is said, and either way the
// page is asked again
async function behindPage(saved) {
  try { await saved; } catch (e) { fail(e); }
  refresh();
}

const FIELD_WORD = { title: "renamed it", description: "edited the description", status: "set the status", assignee: "assigned", priority: "set the priority",
  estimate: "set the estimate", cycle: "moved it to a cycle", project: "moved it to a project", due: "set the due date", parent: "moved it under an issue",
  accepted: "accepted it", declineReason: "declined it", snoozed: "snoozed it", archived: "archived it", deleted: "deleted it", milestone: "set the milestone" };

function activityWords(a, m) {
  if (a.field.startsWith("label:")) {
    const l = m.labels.find((x) => x.id === a.field.slice(6));
    return a.to === true ? `added ${l?.name ?? "a label"}` : `removed ${l?.name ?? "a label"}`;
  }
  if (a.field === "status") return `set the status to ${statusOf(m, a.to)?.name ?? a.to}${a.git ? " from " : ""}`;
  if (a.field === "assignee") return a.to ? `assigned ${personName(m, a.to)}` : "took the assignee off";
  if (a.field === "priority") return `set the priority to ${PRIORITY[a.to] ?? "none"}`;
  if (a.field === "deleted" && !a.to) return "brought it back";
  if (a.field === "number") return `gave it a new number, ${a.to}: another issue is ${a.from}`;
  return FIELD_WORD[a.field] ?? `changed ${a.field}`;
}

// what in Git moved an issue: a pull request by name and with the way to it,
// for those who read its repository
function movedBy(g) {
  if (!g.pull) return g.on === "branch" ? "a pushed branch" : "a linked pull request";
  const [owner, ...name] = g.repoName.split("/");
  return link(gitTo.pull(owner, name.join("/"), g.pull), { title: g.title ?? "", ongo: (e) => { e.stopPropagation(); go("git", { to: e.detail }); } }, `${g.repoName}#${g.pull}`);
}

// a comment's text in a field where it stood; it stays there when it could
// not be saved
function editComment(issue, c, item) {
  const box = writing(el("textarea", { className: "pj-comment-in", ariaLabel: "Edit comment", rows: 3, value: c.text }));
  const save = async () => {
    const text = box.value.trim();
    if (!text) return;
    const was = c.text;
    Object.assign(c, { text, edited: true });
    draw();
    try { await ask({ do: "editComment", issue, id: c.id, text }); } catch (e) {
      // refused: what they wrote is in the field again
      fail(e);
      c.text = was;
      draw();
      const again = root?.querySelector(`.pj-comment[data-id="${c.id}"]`);
      if (again) editComment(issue, { ...c, text }, again);
      return;
    }
    refresh();
  };
  box.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); }
    if (e.key === "Escape") { e.stopPropagation(); draw(); }
  });
  item.querySelector(".pj-written").replaceWith(el("div", { className: "pj-comment-box" }, box,
    el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => draw() }), el("c-button", { label: "Save", size: "small", onclick: save })));
  box.focus();
}

const drafts = new Map(); // issue id -> a comment not sent yet

function drawThread(v) {
  const m = v.team;
  const items = [
    ...v.activity.map((a) => ({ at: a.at, el: el("li", { className: "pj-act-line" }, el("strong", { text: a.name }), ` ${activityWords(a, m)}`, a.git ? movedBy(a.git) : null, " ", el("time", { text: when(a.at) })) })),
    ...v.comments.map((c) => ({ at: c.at, el: el("li", { className: "pj-comment", dataset: { id: c.id } },
      el("div", { className: "who" }, el("span", { className: "pj-avatar", text: initials(c.name) }), el("strong", { text: c.name }), el("time", { text: when(c.at) }), c.edited ? el("span", { className: "edited", text: "edited" }) : null,
        c.mine && !c.deleted ? act("Edit", (e) => editComment(v.issue.id, c, e.target.closest(".pj-comment")), { variant: "quiet", cls: "pj-edit" }) : null,
        c.mine && !c.deleted ? el("button", { type: "button", className: "pj-x", ariaLabel: "Delete comment", onclick: () => { c.deleted = true; draw(); behindPage(ask({ do: "deleteComment", issue: v.issue.id, id: c.id })); } }, icon("trash", 12)) : null),
      c.deleted ? el("p", { className: "gone", text: "Comment deleted" }) : written(c.text, { open: openSite })) })),
  ].sort((a, b) => a.at - b.at);
  // half a comment stays while the page is drawn again around it
  const box = writing(el("textarea", { className: "pj-comment-in", placeholder: "Leave a comment", ariaLabel: "Comment", rows: 3, value: drafts.get(v.issue.id) ?? "",
    oninput: () => drafts.set(v.issue.id, box.value) }));
  const send = async () => {
    const t = box.value.trim();
    if (!t) return;
    v.comments.push({ id: "new", text: t, by: home.me, name: personName(m, home.me), at: Math.floor(Date.now() / 1000), mine: true });
    drafts.delete(v.issue.id);
    draw();
    try { await ask({ do: "comment", id: v.issue.id, text: t }); } catch (e) {
      // refused: what they wrote is in the field again
      fail(e);
      if (!drafts.get(v.issue.id)) drafts.set(v.issue.id, t);
    }
    refresh();
  };
  box.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); send(); } });
  return el("section", { className: "pj-thread" }, el("h3", { text: "Activity" }), el("ol", {}, ...items.map((i) => i.el)),
    el("div", { className: "pj-comment-box" }, box, el("c-button", { label: "Comment", size: "small", onclick: send })));
}

// ---- projects, the roadmap, cycles ----

function progress(done, n) {
  const pct = n ? Math.round(done / n * 100) : 0;
  return el("span", { className: "pj-progress", title: `${done} of ${n} done` }, el("span", { className: "bar" }, el("span", { className: "fill", style: `width:${pct}%` })), el("span", { className: "n", text: `${pct}%` }));
}

const STATE_WORD = { planned: "Planned", started: "Started", paused: "Paused", completed: "Completed", cancelled: "Cancelled" };
const STATE_TONE = { started: "amber", completed: "green" };
const HEALTH_TONE = { onTrack: "green", atRisk: "amber", offTrack: "red" };
const HEALTH_WORD = { onTrack: "On track", atRisk: "At risk", offTrack: "Off track" };

const healthBadge = (h) => el("c-badge", { className: "pj-health", tone: HEALTH_TONE[h], text: HEALTH_WORD[h] });

// a project as the lists of them show it; `from`: where Back leads
function projectRow(p, from) {
  return el("button", { type: "button", className: "pj-project-row", onclick: () => { if (p.id !== "new") moveTo({ kind: "project", team: p.team, project: p.id, from }); } },
    el("span", { className: "name" }, icon(projectIcon(p), 16), el("span", { text: p.name })), el("c-badge", { className: "pj-state", tone: STATE_TONE[p.state] ?? "grey", text: STATE_WORD[p.state] }),
    p.health ? healthBadge(p.health) : el("span"),
    progress(p.done, p.issues), el("span", { className: "lead", text: p.lead ? personName(meta(p.team), p.lead) : "" }),
    el("span", { className: "target", text: p.target ? shortDate(p.target) : "" }));
}

// the projects of every team, looked at in three ways
function projectTabs() {
  return [el("h1", { className: "pj-title", text: "Projects" }),
    seg("Projects as", [["projects", "List"], ["roadmap", "Roadmap"], ["initiatives", "Initiatives"]], place.kind, (kind) => moveTo({ kind }))];
}

function drawProjects() {
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, ...projectTabs(), el("span", { className: "pj-grow" }),
    el("c-button", { label: "New project", size: "small", onclick: () => newProject() })));
  const list = el("div", { className: "pj-projects" });
  const teams = home.teams.filter((t) => meta(t.id)?.projects.length);
  for (const t of teams) {
    const known = meta(t.id).projects;
    if (home.teams.length > 1) list.append(el("div", { className: "pj-group" }, el("span", { className: "name", text: t.name }), el("span", { className: "n", text: String(known.length) })));
    for (const p of known) {
      const r = roadmapAns?.projects.find((x) => x.id === p.id) ?? { ...p, issues: 0, done: 0 };
      list.append(projectRow({ ...r, ...p, team: t.id }));
    }
  }
  if (!home.teams.every((t) => meta(t.id))) list.append(el("div", { className: "pj-loading", ariaBusy: "true" }));
  else if (!teams.length) list.append(el("div", { className: "pj-none", text: "No projects yet" }));
  if (!roadmapAns) ask({ do: "roadmap" }).then((a) => { roadmapAns = a; if (place.kind === "projects") draw(); }, fail);
  box.append(list);
  return box;
}

function newProject(was = {}) {
  const teams = home?.teams ?? [];
  const whose = el("c-select", { label: "Team", options: teams.map((t) => ({ value: t.id, label: t.name })), value: was.team ?? hereTeam() });
  const name = field("Name", { value: was.name ?? "", autofocus: true });
  const start = field("Start", { type: "date", value: was.start ?? "" });
  const target = field("Target", { type: "date", value: was.target ?? "" });
  const p = popup({ title: "New project", className: "small", body: el("div", { className: "pj-form" }, name, teams.length > 1 ? whose : null, start, target),
    foot: el("c-button", { label: "Create project", onclick: async () => {
      const team = whose.value;
      const made_ = { team, name: name.value.trim(), start: start.value, target: target.value };
      if (!made_.name) { name.focus(); return; }
      p.close();
      const m = meta(team);
      m?.projects.push({ id: "new", state: "planned", ...made_ });
      draw();
      try {
        const r = await ask({ do: "newProject", ...made_, lead: home.me });
        roadmapAns = null;
        moveTo({ kind: "project", team, project: r.id });
      } catch (e) {
        if (m) m.projects = m.projects.filter((x) => x.id !== "new");
        draw();
        fail(e);
        newProject(made_);
      }
    } }) });
}

function drawProject() {
  const v = projectAns.get(place.project);
  const box = el("div", { className: "pj-project" });
  if (!v) { box.append(el("div", { className: "pj-bar" }, backTo()), el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const p = v.project;
  const m = v.team;
  const stateSel = el("select", { ariaLabel: "State", onchange: (e) => setProject("state", e.target.value) },
    ...Object.entries(STATE_WORD).map(([k, w]) => el("option", { value: k, text: w, selected: k === p.state })));
  const dateIn = (field, label) => el("label", { className: "pj-date" }, el("span", { text: label }), el("input", { type: "date", value: p[field] ?? "", onchange: (e) => setProject(field, e.target.value) }));
  const people = m.people.filter((x) => x.kind !== "guest" || p.members.includes(x.account));
  const face = (a) => el("span", { className: "pj-avatar", title: personName(m, a), text: initials(personName(m, a)) });
  const pickLead = () => picker("Lead", [{ value: "", label: "No lead" }, ...people.map((x) => ({ value: x.account, label: x.name, mark: face(x.account) }))], { onpick: (a) => setProject("lead", a) });
  const pickMembers = () => picker("Members", people.map((x) => ({ value: x.account, label: x.name, mark: face(x.account) })), { multi: true, current: p.members, onpick: (a, on) => {
    p.members = on ? [...p.members, a] : p.members.filter((y) => y !== a);
    setProject(`member:${a}`, on);
  } });
  const who = el("aside", { className: "pj-props pj-project-people", ariaLabel: "People" },
    prop("Lead", p.lead ? [face(p.lead), personName(m, p.lead)] : "Nobody", pickLead),
    prop("Members", p.members.length ? p.members.map((a) => el("span", { className: "pj-member" }, face(a), personName(m, a))) : "Nobody", pickMembers));
  const desc = description({ text: p.description, cls: "pj-project-desc", open: openSite, save: (text) => { p.description = text; setProject("description", text); } });
  const head = el("div", { className: "pj-bar" },
    backTo(),
    el("c-iconbutton", { className: "pj-project-icon", icon: projectIcon(p), label: "Icon", size: "small", onclick: () => pickProjectIcon(p) }),
    el("h1", { className: "pj-title", text: p.name }), starButton("project", p.id, m.id, p.name), stateSel, dateIn("start", "Start"), dateIn("target", "Target"), progress(p.done, p.issues),
    el("c-button", { label: "New issue", size: "small", onclick: () => createIssue({ team: m.id, project: p.id }) }));
  const miles = el("section", { className: "pj-miles" }, el("h3", { text: "Milestones" }),
    ...v.milestones.map((x) => el("button", { type: "button", className: "pj-mile", title: "Change milestone", onclick: () => { if (x.id !== "new") addMilestone(v, x); } }, el("span", { className: "name", text: x.name }), el("span", { className: "date", text: x.date ? shortDate(x.date) : "" }), progress(x.done, x.issues))), // the whole line is the button
    addLine("Add milestone", () => addMilestone(v)));
  const ups = el("section", { className: "pj-updates" }, el("h3", { text: "Updates" }),
    addLine("Write an update", () => postUpdate(v)),
    ...v.updates.map((u) => el("div", { className: "pj-update" }, healthBadge(u.health),
      el("strong", { text: u.name }), el("time", { text: when(u.at) }), written(u.text, { open: openSite }))));
  const s = shape();
  const ans = listNow();
  const issuesBox = el("section", { className: "pj-project-issues" }, el("div", { className: "pj-project-issues-head" }, el("h3", { text: "Issues" }), select("Group", s.group, GROUPS.filter((g) => g[0] !== "project"), (g) => { s.group = g; draw(); refresh(); })), ans ? drawRows(ans, false) : el("div", { className: "pj-loading" }));
  if (!ans) loadList().then(() => { if (place.kind === "project") draw(); }, fail);
  box.append(head, el("div", { className: "pj-project-cols" }, el("div", { className: "pj-project-main" }, desc, issuesBox), el("div", { className: "pj-project-side" }, who, miles, ups, links.projectSection(p.id, m.id))));
  return box;
}

// a project's icon: one of the kit's, by name; what a project without one shows
const PROJECT_ICONS = ["repo", "box", "folder", "issue", "clock", "globe", "team", "person", "code", "terminal", "branch", "laptop", "phone", "photos", "film", "music", "game", "camera", "comment", "mail", "bell", "key", "lock", "label", "gear", "pen"];
const projectIcon = (p) => (PROJECT_ICONS.includes(p.icon) ? p.icon : "repo");

function pickProjectIcon(p) {
  const at = projectIcon(p);
  const pp = popup({ title: "Icon", className: "small", body: el("div", { className: "pj-icons" }, ...PROJECT_ICONS.map((n) =>
    el("c-iconbutton", { icon: n, label: n, size: "large", variant: "edge", pressed: n === at, onclick: () => { pp.close(); setProject("icon", n); } }))) });
}

async function setProject(field_, value) {
  const v = projectAns.get(place.project);
  if (v) { v.project[field_] = value; draw(); }
  try { await ask({ do: "setProject", id: place.project, field: field_, value }); } catch (e) { fail(e); }
  roadmapAns = null;
  refresh();
}

// `was`: one to change, or what was typed when a new one could not be saved
function addMilestone(v, was = {}) {
  const name = field("Name", { value: was.name ?? "", autofocus: true });
  const date = field("Date", { type: "date", value: was.date ?? "" });
  const send = (m) => {
    pp.close();
    const kept = v.milestones;
    v.milestones = m.deleted ? kept.filter((x) => x.id !== was.id) : was.id ? kept.map((x) => (x.id === was.id ? { ...x, ...m } : x)) : [...kept, { id: "new", done: 0, issues: 0, ...m }];
    draw();
    ask({ do: "milestone", project: v.project.id, id: was.id, ...m }).then(() => { if (m.deleted) toast(`${was.name} deleted`, "", () => undoLast()); },
      (e) => { v.milestones = kept; draw(); fail(e); if (!m.deleted) addMilestone(v, { ...was, ...m }); }).then(refresh);
  };
  const pp = popup({ title: was.id ? "Milestone" : "New milestone", className: "small", body: el("div", { className: "pj-form" }, name, date),
    foot: [was.id ? el("c-button", { label: "Delete", variant: "danger", onclick: () => send({ deleted: true }) }) : null, el("c-button", { label: was.id ? "Save" : "Add", onclick: () => {
      const m = { name: name.value.trim(), date: date.value };
      if (!m.name) { name.focus(); return; }
      send(m);
    } })].filter(Boolean) });
}

function postUpdate(v, was = {}) {
  const health = el("select", { ariaLabel: "Health" }, ...Object.entries(HEALTH_WORD).map(([k, w]) => el("option", { value: k, text: w, selected: k === was.health })));
  const text = el("textarea", { placeholder: "How is it going?", ariaLabel: "Update", rows: 4, autofocus: true, value: was.text ?? "" });
  const pp = popup({ title: "Project update", body: el("div", { className: "pj-form" }, health, text),
    foot: el("c-button", { label: "Post", onclick: () => {
      const u = { health: health.value, text: text.value.trim() };
      if (!u.text) { text.focus(); return; }
      pp.close();
      v.updates.unshift({ ...u, name: personName(v.team, home.me), at: Math.floor(Date.now() / 1000) });
      draw();
      ask({ do: "postUpdate", project: v.project.id, ...u }).catch((e) => { fail(e); postUpdate(v, u); }).then(refresh);
    } }) });
}

function drawRoadmap() {
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, ...projectTabs()));
  if (!roadmapAns) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const items = roadmapAns.projects.map((p) => ({ id: p.id, group: p.teamName, label: p.name, start: p.start, end: p.target, done: p.issues ? p.done / p.issues : 0,
    tone: p.health ?? p.state, open: () => moveTo({ kind: "project", team: p.team, project: p.id, from: { kind: "roadmap" } }),
    move: async (start, end) => {
      p.start = start; p.target = end;
      draw();
      try {
        await ask({ do: "setProject", id: p.id, field: "start", value: start });
        await ask({ do: "setProject", id: p.id, field: "target", value: end });
      } catch (e) { fail(e); }
      refresh();
    } }));
  box.append(timeline(items, roadmapAns.today));
  return box;
}

function drawCycles() {
  const m = meta(place.team);
  const v = cycleAns.get(place.team);
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: `${teamHome(place.team)?.name ?? ""} · Cycles` })));
  if (m && !m.cycleWeeks) {
    const weeks = el("select", { ariaLabel: "Length" }, el("option", { value: 1, text: "1 week" }), el("option", { value: 2, text: "2 weeks", selected: true }));
    const start = field("First cycle starts", { type: "date" });
    box.append(el("div", { className: "pj-first" }, el("h2", { text: "Cycles are off" }), el("div", { className: "pj-form row" }, weeks, start,
      el("c-button", { label: "Turn on cycles", onclick: async () => {
        const { team } = place;
        m.cycleWeeks = Number(weeks.value);
        draw();
        try {
          await ask({ do: "setTeam", team, field: "cycleStart", value: start.value });
          await ask({ do: "setTeam", team, field: "cycleWeeks", value: Number(weeks.value) });
        } catch (e) { fail(e); m.cycleWeeks = 0; draw(); }
        refresh();
      } }))));
    return box;
  }
  if (!v) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  box.append(el("div", { className: "pj-cycles" }, ...v.cycles.map((c) => el("button", { type: "button", className: `pj-cycle${c.current ? " now" : ""}${c.past ? " past" : ""}`,
    onclick: () => moveTo({ kind: "list", team: place.team, scope: `cycle:${c.id}` }) },
  el("span", { className: "name", text: `Cycle ${c.number}` }), el("span", { className: "dates", text: `${shortDate(c.start)} to ${shortDate(c.end)}` }),
  progress(c.done, c.issues), c.carried ? el("c-badge", { className: "pj-tag", tone: "amber", text: `${c.carried} carried over` }) : el("span")))));
  return box;
}

// ---- search and the command menu ----

function openSearch(text) {
  if (!text?.trim()) return;
  picker(`Issues matching "${text}"`, ask({ do: "search", text }).then((r) => r.rows.map((x) => ({ value: x.id, label: `${x.key} ${x.title}` }))),
    { none: `No issue matches "${text}"`, onpick: (id) => openIssue(id) });
}

function commandMenu() {
  if (document.querySelector(".c-veil")) return;
  const ids = targets();
  const cmds = [
    ["New issue", () => createIssue()], ...(root.querySelector(".pj-filter") ? [["Filter", () => filterMenu(shape())]] : []), ["Undo", () => undoLast()], ["Do again", () => undoLast(true)], ["New team", () => newTeam()], ["New project", () => newProject()],
    ["Go to Inbox", () => moveTo({ kind: "inbox" })], ["Notification settings", () => moveTo({ kind: "notify" })], ["Settings", () => openSettings()],
    ["Go to My issues", () => moveTo({ kind: "mine" })], ["Go to Projects", () => moveTo({ kind: "projects" })], ["Go to Roadmap", () => moveTo({ kind: "roadmap" })], ["Go to Initiatives", () => moveTo({ kind: "initiatives" })],
    ...(home?.teams ?? []).flatMap((t) => [
      [`Go to ${t.name} triage`, () => moveTo({ kind: "list", team: t.id, scope: "triage" })],
      [`Go to ${t.name} issues`, () => moveTo({ kind: "list", team: t.id, scope: "" })],
      [`Go to ${t.name} deleted issues`, () => moveTo({ kind: "list", team: t.id, scope: "deleted" })],
      [`Go to ${t.name} cycles`, () => moveTo({ kind: "cycles", team: t.id })],
      [`Go to ${t.name} Gantt`, () => moveTo({ kind: "gantt", team: t.id })],
      [`Go to ${t.name} time and money`, () => moveTo({ kind: "time", team: t.id })],
      [`Go to ${t.name} reports`, () => moveTo({ kind: "reports", team: t.id })],
      [`Import into ${t.name}`, () => moveTo({ kind: "import", team: t.id })],
    ]),
  ];
  if (ids.length) {
    cmds.unshift(...issueActions(ids).map(([label, run]) => [`Set ${label.toLowerCase()}`, run]), ["Assign to me", () => setField(ids, "assignee", home?.me)],
      ["Copy branch name", () => copyBranch()], ["Link pull request", () => links.linkPull(ids[0])],
      ["Start timer", () => { toast("Timer started"); behindPage(ask({ do: "timerStart", issue: ids[0] })); }],
      ["Subscribe or unsubscribe", () => (place.kind === "issue" ? links.toggleSubscribe(ids[0]) : openIssue(ids[0]))], ["Delete", () => deleteIssues(ids)]);
  }
  picker("Commands", cmds.map(([label, run], i) => ({ value: i, label })), { onpick: (i) => setTimeout(() => cmds[i][1](), 0) });
}

ex.lend({
  moveTo, meta, shortDate, picker, paintRows, draw: () => draw(), back: () => backTo(), openIssue: (id) => openIssue(id), refresh: () => refresh(),
  redraw: (p) => { if (placeKey(place) === placeKey(p) && root?.isConnected) draw(); },
  at: (p) => placeKey(place) === placeKey(p),
  reloadMeta: async (team) => { metas.set(team, await ask({ do: "team", team })); },
  // one value asked in a small popup: Enter or Set sets it, Clear clears it
  ask1: (title, input, onset, onclear) => {
    const set = () => { p.close(); onset(input.value); };
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") set(); });
    const p = popup({ title, className: "small", body: input,
      foot: [onclear ? el("c-button", { label: "Clear", variant: "quiet", onclick: () => { p.close(); onclear(); } }) : null, el("c-button", { label: "Set", onclick: set })].filter(Boolean) });
  },
});

// ---- words ----

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
export function shortDate(d) {
  const [y, m, day] = d.split("-").map(Number);
  const thisYear = new Date().getUTCFullYear();
  return `${day} ${MONTHS[m - 1]}${y !== thisYear ? ` ${y}` : ""}`;
}
