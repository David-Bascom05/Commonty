// Projects (docs/design/projects.md, Screens): issues, boards, triage,
// cycles, projects and the roadmap, keyboard-first. Every place draws at
// once from the last answer the app gave for it, and asks again behind; a
// change is painted in the same frame and saved behind. The app does the
// work (core/projects): this page only draws and sends small commands
"use strict";

import { el, icon } from "../../shared/kit/dom.js";
import { popup } from "../../shared/kit/popup.js";
import { invoke, go, fail, toast, when } from "../../app.js";
import { timeline } from "./timeline.js";
import { drawCalendar, forgetCalendar } from "./calendar.js";
import * as inbox from "./inbox.js";
import * as links from "./links.js";
import * as ex from "./extras.js";

const ask = (action) => invoke("projects", { action });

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
  home = null; metas.clear(); lists.clear(); issues.clear(); roadmapAns = null; projectAns.clear(); cycleAns.clear();
  place = { kind: "mine" }; root = null; selected = new Set(); cursor = 0; anchor = null; shownRows = []; pendingG = 0;
  boardMemo = null; cards = new Map();
  inbox.forget(); links.forget(); ex.forget(); forgetCalendar();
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
      : { layout: p.scope === "cycle" ? "board" : "list", group: p.kind === "mine" ? "status" : "status", lanes: "", order: "manual", filter: "", hide: [] });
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
  let ans = await ask(listAction(p));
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
    else if (p.kind === "roadmap") roadmapAns = await ask({ do: "roadmap" });
    else if (p.kind === "projects") await Promise.all((home?.teams ?? []).filter((t) => !p.team || t.id === p.team).map((t) => ask({ do: "team", team: t.id }).then((m) => metas.set(t.id, m))));
    else if (p.kind === "cycles") cycleAns.set(p.team, await ask({ do: "cycles", team: p.team }));
    if (p.kind === "project") projectAns.set(p.project, await ask({ do: "project", id: p.project }));
    if (["list", "mine", "project"].includes(p.kind)) await loadList(p);
    await Promise.all([inbox.load(p), links.load(p)]);
    if (ex.EXTRA_KINDS.includes(p.kind)) await ex.load(p);
  } catch (e) { fail(e); }
  if (placeKey(place) === k && root?.isConnected) draw();
}

// ---- the screen ----

const kit = { ask, picker: (...a) => picker(...a), moveTo: (p) => moveTo(p), openIssue: (id) => openIssue(id), draw: () => draw(), refresh: () => refresh(), fail, toast };
inbox.init(kit);
links.init(kit);

export const screens = {
  projects: {
    frame: "app", service: "Projects", placeholder: "Search issues",
    render: (params) => {
      if (params.place) place = params.place;
      root = el("div", { className: "pj-page" });
      if (!keysOn) { document.addEventListener("keydown", onKey); keysOn = true; }
      draw();
      refresh();
      return root;
    },
    leave: () => { document.removeEventListener("keydown", onKey); keysOn = false; },
    onSearch: (text) => openSearch(text),
  },
};

function moveTo(p) {
  place = p;
  selected = new Set();
  cursor = 0;
  draw();
  refresh();
}

function draw() {
  if (!root) return;
  const nav = drawNav();
  const main = el("section", { className: "pj-main", ariaLabel: "Issues" });
  if (!home) main.append(el("div", { className: "pj-empty", text: "" }));
  else if (!home.teams.length) main.append(firstTeam());
  else if (place.kind === "issue") main.append(drawIssue());
  else if (place.kind === "roadmap") main.append(drawRoadmap());
  else if (place.kind === "projects") main.append(drawProjects());
  else if (place.kind === "project") main.append(drawProject());
  else if (place.kind === "cycles") main.append(drawCycles());
  else if (place.kind === "inbox") main.append(inbox.drawInbox());
  else if (place.kind === "notify") main.append(inbox.drawSettings());
  else if (ex.EXTRA_KINDS.includes(place.kind)) main.append(ex.draw(place));
  else main.append(drawList());
  root.replaceChildren(nav, main);
}

function navItem(label, p, { count, ic, sub } = {}) {
  const on = placeKey(p) === placeKey(place) || (place.kind === "issue" && false);
  return el("button", { type: "button", className: `pj-nav-item${sub ? " sub" : ""}${on ? " on" : ""}`, ariaCurrent: on ? "page" : undefined,
    onclick: () => moveTo(p) },
  ic ? icon(ic, 16) : null, el("span", { className: "label", text: label }), count ? el("span", { className: "count", text: String(count) }) : null);
}

function drawNav() {
  const nav = el("nav", { className: "pj-nav", ariaLabel: "Projects" });
  // a guest sees the projects it was added to, and nothing else of a team
  if (home?.guest) {
    nav.append(el("div", { className: "pj-team", text: "Shared with me" }));
    for (const t of home.teams) for (const p of meta(t.id)?.projects ?? []) nav.append(navItem(p.name, { kind: "project", team: t.id, project: p.id }, { ic: "repo", sub: true }));
    return nav;
  }
  nav.append(
    el("button", { type: "button", className: "pj-new", onclick: () => createIssue() }, icon("plus", 16), el("span", { text: "New issue" }), el("kbd", { text: "C" })),
    navItem("Inbox", { kind: "inbox" }, { ic: "inbox", count: home?.unread }),
    navItem("My issues", { kind: "mine" }, { ic: "person", count: home?.mine }),
    navItem("Roadmap", { kind: "roadmap" }, { ic: "clock" }),
  );
  for (const t of home?.teams ?? []) {
    nav.append(el("div", { className: "pj-team", text: t.name, title: `${t.name} (${t.prefix})` }),
      navItem("Triage", { kind: "list", team: t.id, scope: "triage" }, { ic: "inbox", count: t.triage, sub: true }),
      navItem("Issues", { kind: "list", team: t.id, scope: "" }, { ic: "issue", sub: true }),
      ...(t.cycle ? [navItem(`Cycle ${t.cycle}`, { kind: "list", team: t.id, scope: "cycle" }, { ic: "pull", sub: true })] : []),
      navItem("Backlog", { kind: "list", team: t.id, scope: "backlog" }, { ic: "label", sub: true }),
      navItem("Projects", { kind: "projects", team: t.id }, { ic: "repo", sub: true }),
      navItem("Cycles", { kind: "cycles", team: t.id }, { ic: "clock", sub: true }),
      ...ex.navItems(t, navItem),
      ...t.views.map((v) => navItem(v.name, { kind: "list", team: t.id, scope: "", view: v.id }, { ic: "filter", sub: true })));
  }
  nav.append(el("div", { className: "pj-team-you", text: "You" }), navItem("Notifications", { kind: "notify" }, { ic: "bell", sub: true }));
  nav.append(el("button", { type: "button", className: "pj-nav-item quiet", onclick: () => newTeam() }, icon("plus", 16), el("span", { className: "label", text: "New team" })),
    el("button", { type: "button", className: "pj-nav-item quiet", onclick: () => go("settings", { tab: "projects", team: place.team ?? home?.teams[0]?.id }) }, icon("menu", 16), el("span", { className: "label", text: "Settings" })));
  return nav;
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
  const word = { triage: "Triage", cycle: `Cycle ${t?.cycle ?? ""}`, backlog: "Backlog", "": "Issues" }[place.scope ?? ""] ?? "Issues";
  return `${t?.name ?? ""} · ${word}`;
}

function select(label, value, options, onchange, cls = "") {
  return el("label", { className: `pj-select ${cls}` }, el("span", { text: label }),
    el("select", { ariaLabel: label, onchange: (e) => onchange(e.target.value) },
      ...options.map(([v, t]) => el("option", { value: v, text: t, selected: v === value }))));
}

const GROUPS = [["status", "Status"], ["assignee", "Assignee"], ["priority", "Priority"], ["label", "Label"], ["project", "Project"], ["cycle", "Cycle"], ["none", "None"]];
const ORDERS = [["manual", "Manual"], ["priority", "Priority"], ["updated", "Updated"], ["created", "Created"], ["due", "Due date"], ["number", "Number"], ["title", "Title"]];

function toolbar(s, triage) {
  // its value as the default one: setting `value` lays the whole page out
  // first, the rows about to go with it (50 ms of a board's 100)
  const filter = el("input", { className: "pj-filter", type: "search", defaultValue: s.filter, placeholder: "Filter: assignee:me status:started label:bug due:<2w",
    ariaLabel: "Filter", spellcheck: false,
    onkeydown: (e) => { if (e.key === "Enter") { s.filter = filter.value; refresh(); } if (e.key === "Escape") filter.blur(); } });
  const bar = el("div", { className: "pj-bar" },
    el("h1", { className: "pj-title", text: title() }), filter);
  if (!triage && place.kind !== "mine") {
    bar.append(el("div", { className: "pj-seg", role: "group", ariaLabel: "Layout" },
      ...[["list", "List"], ["board", "Board"], ["calendar", "Calendar"]].map(([v, t]) => el("button", { type: "button", text: t, ariaPressed: String(s.layout === v),
        onclick: () => { s.layout = v; draw(); refresh(); } }))));
  }
  if (s.layout === "calendar" && place.kind !== "mine") {
    if (place.team && place.kind === "list") bar.append(...viewButtons(s));
    return bar;
  }
  const groups = [...GROUPS.slice(0, -1), ...(meta(place.team)?.fields ?? []).filter((f) => f.kind === "select").map((f) => [`field:${f.id}`, f.name]), GROUPS.at(-1)];
  bar.append(select("Group", s.group, groups, (v) => { s.group = v; draw(); refresh(); }));
  if (s.layout === "board" && place.kind !== "mine") bar.append(select("Lanes", s.lanes, [["", "None"], ...groups.filter((g) => g[0] !== "none")], (v) => { s.lanes = v; draw(); refresh(); }));
  bar.append(select("Order", s.order, ORDERS, (v) => { s.order = v; draw(); refresh(); }));
  if (s.layout === "list") bar.append(el("button", { type: "button", className: "pj-act", text: "Show", onclick: () => pickShown(s) }));
  if (place.team && place.kind === "list") bar.append(...viewButtons(s));
  return bar;
}

const viewNow = () => home?.teams.find((t) => t.id === place.team)?.views.find((v) => v.id === place.view);

// a list saved as a view; an open view saved again, shared or deleted
function viewButtons(s) {
  const v = viewNow();
  const b = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick });
  if (!v) return [b("Save view", () => saveView(s))];
  return [b("Save", () => sendView(s, v.name, v.mine, v.id)), v.mine ? b("Share with the team", () => sendView(s, v.name, false, v.id)) : null,
    b("Delete view", async () => {
      try { await ask({ do: "deleteView", team: place.team, id: v.id }); } catch (e) { fail(e); return; }
      await loadHome();
      moveTo({ kind: "list", team: place.team, scope: "" });
    }, "quiet")].filter(Boolean);
}

async function sendView(s, name, mine, id) {
  try {
    const r = await ask({ do: "saveView", id, mine: !!mine, team: place.team, name, filter: s.filter, group: s.group, lanes: s.lanes, order: s.order, layout: s.layout, hide: s.hide });
    toast(mine ? "Saved for you" : "Saved for the team");
    await loadHome();
    draw();
    return r.id;
  } catch (e) { fail(e); return null; }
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

function rowEl(r, depth, triage) {
  const m = meta(r.team);
  const st = statusOf(m, r.status);
  const labels = (r.labels ?? []).map((l) => m?.labels.find((x) => x.id === l)).filter(Boolean);
  const on = selected.has(r.id);
  const row = el("div", { className: `pj-row${on ? " picked" : ""}${r.clash ? " clash" : ""}`, role: "row", tabIndex: -1, dataset: { id: r.id }, ariaSelected: String(on), title: `${r.key} ${r.title}`,
    onclick: (e) => {
      if (e.target.closest("button")) return;
      if (e.shiftKey || e.metaKey || e.ctrlKey) { toggle(r.id, e.shiftKey); return; }
      openIssue(r.id);
    } },
  el("span", { className: "pj-cell prio", title: PRIORITY[r.priority], text: PRIORITY_MARK[r.priority] }),
  el("span", { className: "pj-cell key", text: r.key }),
  el("span", { className: `pj-dot k-${st?.kind ?? "backlog"}`, title: st?.name ?? "" }),
  el("span", { className: "pj-cell title", style: depth ? `padding-left:${depth * 20}px` : undefined },
    depth ? el("span", { className: "pj-sub", text: "↳ " }) : null, r.title,
    r.subs ? el("span", { className: "pj-subcount", text: `${r.subsDone}/${r.subs}` }) : null,
    r.carried ? el("span", { className: "pj-tag", text: "Carried over" }) : null,
    r.clash ? el("span", { className: "pj-tag bad", text: "Number clash" }) : null),
  el("span", { className: "pj-cell labels" }, ...labels.map((l) => el("span", { className: "pj-label", style: `--c:${l.color}`, text: l.name }))),
  el("span", { className: "pj-cell due", text: r.due ? shortDate(r.due) : "" }),
  el("span", { className: "pj-cell who", title: r.assignee ? personName(m, r.assignee) : "No assignee" },
    r.assignee ? el("span", { className: "pj-avatar", text: initials(personName(m, r.assignee)) }) : null));
  if (triage) {
    row.append(el("span", { className: "pj-cell acts" },
      el("button", { type: "button", className: "pj-act ok", text: "Accept", onclick: () => triageDo(r, "accept") }),
      el("button", { type: "button", className: "pj-act", text: "Decline", onclick: () => triageDo(r, "decline") }),
      el("button", { type: "button", className: "pj-act", text: "Duplicate", onclick: () => triageDo(r, "duplicate") }),
      el("button", { type: "button", className: "pj-act", text: "Snooze", onclick: () => triageDo(r, "snooze") })));
  }
  return row;
}

function drawRows(ans, triage) {
  const list = el("div", { className: ["pj-list", ...(shape().hide ?? []).map((h) => `no-${h}`)].join(" "), role: "grid", ariaLabel: "Issues", ariaMultiselectable: "true" });
  shownRows = [];
  const frag = document.createDocumentFragment();
  const m = meta(place.team);
  for (const g of ans.groups) {
    if (!g.rows.length && g.key === "") continue;
    // Triage has its own page: its empty column is not a group of the list
    if (!g.rows.length && !triage && m?.statuses.find((x) => x.id === g.key)?.kind === "triage") continue;
    if (shape().group !== "none") {
      frag.append(el("div", { className: `pj-group${g.over ? " over" : ""}`, role: "rowgroup" },
        el("span", { className: "name", text: g.name || "Issues" }), el("span", { className: "n", text: String(g.count) }),
        g.wip ? el("span", { className: "wip", text: `limit ${g.wip}` }) : null,
        place.team ? el("button", { type: "button", className: "pj-add", ariaLabel: `New issue in ${g.name}`, onclick: () => createIssue(groupDefaults(g)) }, icon("plus", 14)) : null));
    }
    for (const [id, depth] of g.rows) {
      const r = ans.rows[id];
      if (!r) continue;
      shownRows.push(id);
      frag.append(rowEl(r, depth, triage));
    }
  }
  if (!shownRows.length) frag.append(el("div", { className: "pj-none", text: triage ? "Nothing to triage" : "No issues here" }));
  list.append(frag);
  cursor = Math.min(cursor, Math.max(0, shownRows.length - 1));
  queueMicrotask(() => markCursor(false));
  return list;
}

function groupDefaults(g) {
  const s = shape();
  if (!g.key || s.group.startsWith("field:")) return {};
  return { status: "status", assignee: "assignee", priority: "priority", project: "project", cycle: "cycle" }[s.group]
    ? { [s.group]: s.group === "priority" ? Number(g.key) : g.key } : {};
}

// A card, cloned from one made once: a board holds hundreds, and a clone is
// one call where building each element would be many. Its clicks and drags are
// heard by the board (drawBoard), not by each card
let cardTemplate = null;

function cardEl(r, used) {
  cardTemplate ??= el("div", { className: "pj-card", draggable: true, tabIndex: -1 },
    el("div", { className: "top" }, el("span", { className: "key" }), el("span", { className: "prio" })),
    el("div", { className: "title" }), el("div", { className: "foot" }));
  const m = meta(r.team);
  const shown = [r.key, r.title, r.priority, r.labels, r.estimate, r.assignee, m?.version].join("\n");
  const old = cards.get(r.id);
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

// The board last built, kept while nothing it shows has changed: going
// List then Board again puts the same cards back instead of making hundreds.
// When something has, the cards that show the same are put in the new board
// (an issue in two columns, by label, has one card kept)
let boardMemo = null;
let cards = new Map(); // issue id -> { card, shown }
let rev = 0;

function drawBoard(ans, s) {
  const metaNow = [...metas.values()].map((m) => m.version).join();
  const picked = [...selected].join();
  if (boardMemo?.ans === ans && boardMemo.rev === rev && boardMemo.meta === metaNow) {
    shownRows = boardMemo.shown;
    if (boardMemo.picked !== picked) for (const c of boardMemo.node.querySelectorAll(".pj-card")) c.classList.toggle("picked", selected.has(c.dataset.id));
    boardMemo.picked = picked;
    return boardMemo.node;
  }
  const node = buildBoard(ans, s);
  boardMemo = { ans, rev, meta: metaNow, picked, node, shown: shownRows };
  return node;
}

function buildBoard(ans, s) {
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
  shownRows = [];
  const used = new Map();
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
      const frag = document.createDocumentFragment();
      for (const id of ids) {
        const r = ans.rows[id];
        if (!r) continue;
        shownRows.push(id);
        frag.append(cardEl(r, used));
      }
      cell.append(frag);
      row.append(cell);
    });
    lane.append(row);
    wrap.append(lane);
  }
  cards = used;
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
  // a select field's column: the option set beside the move
  if (field.startsWith("field:")) ask({ do: "setCustom", ids: [id], field: field.slice(6), value: col.key || null }).then(refresh, fail);
  if (["status", "assignee", "priority", "project", "cycle"].includes(field)) a[field] = field === "priority" ? Number(col.key) : col.key;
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
  const rows = root?.querySelectorAll(".pj-row, .pj-card");
  if (!rows?.length) return;
  rows.forEach((r) => r.classList.remove("cursor"));
  const id = shownRows[cursor];
  const r = [...rows].find((x) => x.dataset.id === id);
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
  if (!root?.isConnected) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); commandMenu(); return; }
  if (document.querySelector(".c-veil")) return;
  if (typing(e)) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") { e.preventDefault(); copyBranch(); return; }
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
    g: () => { pendingG = Date.now(); }, "/": () => root.querySelector(".pj-filter")?.focus(), "?": () => keyList(),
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
  if (place.kind === "issue") moveTo(place.from ?? { kind: "mine" });
}

const KEYS = [
  ["C", "New issue"], ["J / K", "Move down / up"], ["X", "Pick"], ["Shift X", "Pick a range"], ["Enter", "Open"], ["Esc", "Back"],
  ["S", "Status"], ["P", "Priority"], ["A", "Assign"], ["I", "Assign to me"], ["L", "Labels"], ["E", "Estimate"], ["Shift D", "Due date"],
  ["Ctrl B", "Copy branch name"], ["G then I", "Inbox"], ["G then M", "My issues"], ["G then T", "Triage"], ["G then R", "Roadmap"], ["/", "Filter"], ["Ctrl K", "Commands"], ["?", "These keys"],
];

function keyList() {
  popup({ title: "Keys", className: "pj-keys", body: el("dl", {}, ...KEYS.flatMap(([k, w]) => [el("dt", {}, el("kbd", { text: k })), el("dd", { text: w })])) });
}

// ---- changing issues: painted at once, saved behind ----

function paint(ids, change) {
  rev++;
  for (const ans of lists.values()) for (const id of ids) if (ans.rows?.[id]) Object.assign(ans.rows[id], change);
  for (const id of ids) { const v = issues.get(id); if (v) Object.assign(v.issue, change); }
  draw();
}

async function setField(ids, field, value) {
  if (!ids.length) return;
  paint(ids, { [field]: value });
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

// a list to pick from, typed into to narrow it
function picker(title, options, { multi = false, current = [], onpick }) {
  const input = el("input", { className: "pj-pick-find", placeholder: "Type to filter", ariaLabel: "Filter", autofocus: true });
  const list = el("div", { className: "pj-pick", role: "listbox", ariaMultiselectable: String(multi) });
  let at = 0;
  let shown = options;
  const chosen = new Set(current);
  const fill = () => {
    const q = input.value.toLowerCase();
    shown = options.filter((o) => o.label.toLowerCase().includes(q));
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
  return p;
}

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
  const first = issues.get(ids[0])?.issue ?? [...lists.values()].map((a) => a.rows?.[ids[0]]).find(Boolean);
  picker("Labels", m.labels.map((l) => ({ value: l.id, label: l.name, mark: el("span", { className: "pj-swatch", style: `--c:${l.color}` }) })),
    { multi: true, current: first?.labels ?? [], onpick: async (label, on) => {
      for (const id of ids) {
        const r = first && id === ids[0] ? first : null;
        if (r) r.labels = on ? [...new Set([...(r.labels ?? []), label])] : (r.labels ?? []).filter((x) => x !== label);
      }
      draw();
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
  const input = el("input", { type: "date", ariaLabel: "Due date", autofocus: true });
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

async function copyBranch() {
  const id = targets()[0];
  if (!id) return;
  const v = issues.get(id) ?? await ask({ do: "issue", id }).catch(fail);
  if (!v) return;
  try { await navigator.clipboard.writeText(v.branch); toast(`Copied ${v.branch}`); } catch { fail("Could not copy"); }
}

// ---- making things ----

function createIssue(defaults = {}) {
  const team = defaults.team ?? place.team ?? home?.teams[0]?.id;
  const m = meta(team);
  if (!m) { newTeam(); return; }
  const titleIn = el("input", { className: "pj-in-title", placeholder: "Issue title", ariaLabel: "Title", autofocus: true, maxLength: 500 });
  const desc = el("textarea", { className: "pj-in-desc", placeholder: "Add a description", ariaLabel: "Description", rows: 4 });
  const teamSel = el("select", { ariaLabel: "Team" }, ...home.teams.map((t) => el("option", { value: t.id, text: t.name, selected: t.id === team })));
  const statusSel = el("select", { ariaLabel: "Status" }, ...m.statuses.map((s) => el("option", { value: s.id, text: s.name, selected: defaults.status ? s.id === defaults.status : s.kind === "unstarted" })));
  const prioSel = el("select", { ariaLabel: "Priority" }, ...[0, 1, 2, 3, 4].map((p) => el("option", { value: p, text: PRIORITY[p], selected: p === (defaults.priority ?? 0) })));
  const whoSel = el("select", { ariaLabel: "Assignee" }, el("option", { value: "", text: "No assignee" }), ...m.people.filter((p) => p.kind !== "guest").map((p) => el("option", { value: p.account, text: p.name, selected: p.account === defaults.assignee })));
  const make = async (again) => {
    const t = titleIn.value.trim();
    if (!t) { titleIn.focus(); return; }
    const a = { do: "create", team: teamSel.value, title: t, description: desc.value, status: statusSel.value, priority: Number(prioSel.value), assignee: whoSel.value || undefined };
    if (defaults.project) a.project = defaults.project;
    if (defaults.cycle) a.cycle = defaults.cycle;
    if (defaults.parent) a.parent = defaults.parent;
    if (defaults.due) a.due = defaults.due;
    try {
      const r = await ask(a);
      toast(`${r.key} made`);
      if (again) { titleIn.value = ""; desc.value = ""; titleIn.focus(); } else p.close();
      refresh();
    } catch (e) { fail(e); }
  };
  const p = popup({ title: defaults.parent ? "New sub-issue" : "New issue", className: "pj-create",
    body: el("div", { className: "pj-create-body", onkeydown: (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); make(false); } } },
      titleIn, desc, el("div", { className: "pj-create-fields" }, teamSel, statusSel, prioSel, whoSel)),
    foot: [el("c-button", { label: "Create and another", variant: "secondary", onclick: () => make(true) }), el("c-button", { label: "Create", onclick: () => make(false) })] });
  titleIn.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) { e.preventDefault(); make(false); } });
}

function newTeam() {
  const name = el("input", { placeholder: "Name", ariaLabel: "Name", autofocus: true, maxLength: 100 });
  const prefix = el("input", { placeholder: "ENG", ariaLabel: "Prefix", maxLength: 6, className: "pj-prefix" });
  name.addEventListener("input", () => { if (!prefix.dataset.typed) prefix.value = name.value.replace(/[^a-z0-9]/giu, "").slice(0, 3).toUpperCase(); });
  prefix.addEventListener("input", () => { prefix.dataset.typed = "1"; });
  const make = async () => {
    try {
      const r = await ask({ do: "newTeam", name: name.value, prefix: prefix.value });
      p.close();
      await loadHome();
      moveTo({ kind: "list", team: r.id, scope: "" });
    } catch (e) { fail(e); }
  };
  const p = popup({ title: "New team", className: "small", body: el("div", { className: "pj-form" }, name, prefix),
    foot: el("c-button", { label: "Create team", onclick: make }) });
}

function saveView(s) {
  const name = el("input", { placeholder: "Name", ariaLabel: "Name", autofocus: true, maxLength: 100 });
  const save = async (mine) => { if (await sendView(s, name.value, mine)) p.close(); };
  const p = popup({ title: "Save view", className: "small", body: name,
    foot: [el("c-button", { label: "For the team", variant: "secondary", onclick: () => save(false) }), el("c-button", { label: "For me", onclick: () => save(true) })] });
}

async function triageDo(r, action) {
  if (action === "accept") {
    const m = meta(r.team);
    picker("Accept to", m.statuses.filter((s) => s.kind !== "triage").map((s) => ({ value: s.id, label: s.name, mark: el("span", { className: `pj-dot k-${s.kind}` }) })), {
      onpick: (status) => triageSend({ do: "triage", id: r.id, action, status, assignee: r.assignee ?? undefined }),
    });
    return;
  }
  if (action === "decline") {
    const reason = el("input", { placeholder: "Why (shown on the issue)", ariaLabel: "Reason", autofocus: true });
    const p = popup({ title: `Decline ${r.key}`, className: "small", body: reason,
      foot: el("c-button", { label: "Decline", variant: "danger", onclick: () => { p.close(); triageSend({ do: "triage", id: r.id, action, reason: reason.value }); } }) });
    return;
  }
  if (action === "duplicate") {
    const ans = await ask({ do: "list", team: r.team, scope: "active", filter: "" });
    picker(`${r.key} duplicates`, Object.values(ans.rows).filter((x) => x.id !== r.id).map((x) => ({ value: x.id, label: `${x.key} ${x.title}` })), {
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
    draw();
  }
  try { await ask(a); } catch (e) { fail(e); }
  refresh();
}

// ---- one issue ----

function openIssue(id) {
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
  if (!v) { wrap.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return wrap; }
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
  const desc = el("textarea", { className: "pj-issue-desc", value: v.description, placeholder: "Add a description", ariaLabel: "Description",
    onblur: (e) => { if (e.target.value !== v.description) { v.description = e.target.value; ask({ do: "set", ids, field: "description", value: e.target.value }).catch(fail); } } });
  const bar = el("aside", { className: "pj-props", ariaLabel: "Properties" },
    prop("Status", [el("span", { className: `pj-dot k-${st?.kind}` }), st?.name ?? ""], () => pickStatus(ids), "S"),
    prop("Priority", [el("span", { className: "pj-prio-mark", text: PRIORITY_MARK[r.priority] }), PRIORITY[r.priority]], () => pickPriority(ids), "P"),
    prop("Assignee", r.assignee ? [el("span", { className: "pj-avatar", text: initials(personName(m, r.assignee)) }), personName(m, r.assignee)] : "Nobody", () => pickAssignee(ids), "A"),
    prop("Labels", labels.length ? labels.map((l) => el("span", { className: "pj-label", style: `--c:${l.color}`, text: l.name })) : "None", () => pickLabels(ids), "L"),
    m.scale.length ? prop("Estimate", r.estimate ? (m.scale.find((s) => s.value === r.estimate)?.word ?? String(r.estimate)) : "None", () => pickEstimate(ids), "E") : null,
    prop("Cycle", cyc ? `Cycle ${cyc.number}${r.carried ? " (carried over)" : ""}` : "None", () => pickCycle(ids)),
    prop("Project", proj?.name ?? "None", () => pickProject(ids)),
    prop("Due", r.due ? shortDate(r.due) : "None", () => pickDue(ids), "Shift D"),
    ...ex.issueProps(v, prop, ids),
    el("div", { className: "pj-prop" }, el("span", { className: "k", text: "Created" }), el("span", { className: "plain", text: `${v.creatorName}, ${when(r.created)}` })));
  const head = el("div", { className: "pj-issue-head" },
    el("button", { type: "button", className: "pj-back", onclick: () => back() }, icon("back", 16), el("span", { text: "Back" })),
    el("span", { className: "pj-crumb", text: `${m.name} › ${r.key}` }),
    v.parentIssue ? el("button", { type: "button", className: "pj-parent", onclick: () => openIssue(v.parentIssue.id), text: `Sub-issue of ${v.parentIssue.key} ${v.parentIssue.title}` }) : null,
    el("button", { type: "button", className: "pj-branch", title: "Copy branch name (Ctrl B)", onclick: () => copyBranch() }, icon("branch", 14), el("span", { text: v.branch })),
    ...links.issueButtons(r.id));
  const notes = [];
  if (r.triage) notes.push(el("p", { className: "pj-note", text: "In triage: someone with Write accepts it before it is planned." }));
  if (r.clash) notes.push(el("p", { className: "pj-note bad", text: `Another issue holds ${r.key}: the number counter signed it twice.` }));
  if (v.declineReason) notes.push(el("p", { className: "pj-note", text: `Declined: ${v.declineReason}` }));
  notes.push(...ex.issueNotes(v));
  const subs = el("section", { className: "pj-subs" }, el("h3", { text: `Sub-issues${v.subs.length ? ` · ${v.subs.filter((s) => s.kind === "completed").length}/${v.subs.length}` : ""}` }),
    ...v.subs.map((s) => rowEl(s, 0, false)),
    el("button", { type: "button", className: "pj-addline", onclick: () => createIssue({ team: m.id, parent: r.id, project: r.project }) }, icon("plus", 14), el("span", { text: "Add sub-issue" })));
  const rels = el("section", { className: "pj-rels" }, el("h3", { text: "Relations" }),
    ...v.relations.map((x) => el("div", { className: "pj-rel" },
      el("span", { className: "kind", text: relWord(x) }),
      el("button", { type: "button", className: "pj-link", text: `${x.key ?? ""} ${x.title ?? ""}`, onclick: () => openIssue(x.other) }),
      el("button", { type: "button", className: "pj-x", ariaLabel: "Remove relation", onclick: async () => { await ask({ do: "unrelate", issue: r.id, id: x.id }).catch(fail); refresh(); } }, icon("x", 12)))),
    el("button", { type: "button", className: "pj-addline", onclick: () => addRelation(r) }, icon("plus", 14), el("span", { text: "Add relation" })));
  wrap.append(head, el("div", { className: "pj-issue-cols" },
    el("div", { className: "pj-issue-main" }, titleIn, ...notes, desc, links.issueSection(r.id, m.id), subs, rels, ex.issueTime(v), drawThread(v)), bar));
  return wrap;
}

function relWord(x) {
  const w = { blocks: ["Blocks", "Blocked by"], relates: ["Related to", "Related to"], duplicates: ["Duplicates", "Duplicated by"], follows: ["Follows", "Followed by"] }[x.kind];
  return x.outgoing ? w[0] : w[1];
}

async function addRelation(r) {
  picker("Relation", [["blocks", "Blocks"], ["relates", "Related to"], ["duplicates", "Duplicates"], ["follows", "Follows"]].map(([value, label]) => ({ value, label })), {
    onpick: async (kind) => {
      const ans = await ask({ do: "list", team: r.team, scope: "active", filter: "" });
      picker(`${r.key} ${kind}`, Object.values(ans.rows).filter((x) => x.id !== r.id).map((x) => ({ value: x.id, label: `${x.key} ${x.title}` })), {
        onpick: async (to) => { try { await ask({ do: "relate", from: r.id, to, kind }); } catch (e) { fail(e); } refresh(); },
      });
    },
  });
}

const FIELD_WORD = { title: "renamed it", description: "edited the description", status: "set the status", assignee: "assigned", priority: "set the priority",
  estimate: "set the estimate", cycle: "moved it to a cycle", project: "moved it to a project", due: "set the due date", parent: "moved it under an issue",
  accepted: "accepted it", declineReason: "declined it", snoozed: "snoozed it", archived: "archived it", deleted: "deleted it", milestone: "set the milestone" };

function activityWords(a, m) {
  if (a.field.startsWith("label:")) {
    const l = m.labels.find((x) => x.id === a.field.slice(6));
    return a.to === true ? `added ${l?.name ?? "a label"}` : `removed ${l?.name ?? "a label"}`;
  }
  if (a.field === "status") return `set the status to ${statusOf(m, a.to)?.name ?? a.to}`;
  if (a.field === "assignee") return a.to ? `assigned ${personName(m, a.to)}` : "took the assignee off";
  if (a.field === "priority") return `set the priority to ${PRIORITY[a.to] ?? "none"}`;
  return FIELD_WORD[a.field] ?? `changed ${a.field}`;
}

// a comment's text in a field where it stood; it stays there when it could
// not be saved
function editComment(issue, c, item) {
  const box = el("textarea", { className: "pj-comment-in", ariaLabel: "Edit comment", rows: 3, value: c.text });
  const save = async () => {
    if (!box.value.trim()) return;
    try { await ask({ do: "editComment", issue, id: c.id, text: box.value.trim() }); } catch (e) { fail(e); return; }
    refresh();
  };
  box.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); }
    if (e.key === "Escape") { e.stopPropagation(); draw(); }
  });
  item.querySelector("p").replaceWith(el("div", { className: "pj-comment-box" }, box,
    el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => draw() }), el("c-button", { label: "Save", size: "small", onclick: save })));
  box.focus();
}

function drawThread(v) {
  const m = v.team;
  const items = [
    ...v.activity.map((a) => ({ at: a.at, el: el("li", { className: "pj-act-line" }, el("strong", { text: a.name }), ` ${activityWords(a, m)} `, el("time", { text: when(a.at) })) })),
    ...v.comments.map((c) => ({ at: c.at, el: el("li", { className: "pj-comment" },
      el("div", { className: "who" }, el("span", { className: "pj-avatar", text: initials(c.name) }), el("strong", { text: c.name }), el("time", { text: when(c.at) }), c.edited ? el("span", { className: "edited", text: "edited" }) : null,
        c.mine && !c.deleted ? el("button", { type: "button", className: "pj-edit", text: "Edit", onclick: (e) => editComment(v.issue.id, c, e.target.closest(".pj-comment")) }) : null,
        c.mine && !c.deleted ? el("button", { type: "button", className: "pj-x", ariaLabel: "Delete comment", onclick: async () => { await ask({ do: "deleteComment", issue: v.issue.id, id: c.id }).catch(fail); refresh(); } }, icon("trash", 12)) : null),
      el("p", { className: c.deleted ? "gone" : "", text: c.deleted ? "Comment deleted" : c.text })) })),
  ].sort((a, b) => a.at - b.at);
  const box = el("textarea", { className: "pj-comment-in", placeholder: "Leave a comment", ariaLabel: "Comment", rows: 3 });
  const send = async () => {
    const t = box.value.trim();
    if (!t) return;
    v.comments.push({ id: "new", text: t, by: home.me, name: personName(m, home.me), at: Math.floor(Date.now() / 1000), mine: true });
    box.value = "";
    draw();
    try { await ask({ do: "comment", id: v.issue.id, text: t }); } catch (e) {
      // refused: what they wrote is in the field again
      fail(e);
      await refresh();
      const again = root?.querySelector(".pj-comment-in");
      if (again && !again.value) again.value = t;
      return;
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
const HEALTH_WORD = { onTrack: "On track", atRisk: "At risk", offTrack: "Off track" };

function drawProjects() {
  const m = meta(place.team);
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: `${m?.name ?? ""} · Projects` }),
    el("c-button", { label: "New project", size: "small", onclick: () => newProject() })));
  const rows = (roadmapAns?.projects ?? []).filter((p) => p.team === place.team);
  const known = m?.projects ?? [];
  const list = el("div", { className: "pj-projects" });
  for (const p of known) {
    const r = rows.find((x) => x.id === p.id) ?? { ...p, issues: 0, done: 0 };
    list.append(el("button", { type: "button", className: "pj-project-row", onclick: () => moveTo({ kind: "project", team: place.team, project: p.id }) },
      el("span", { className: "name", text: p.name }), el("span", { className: `pj-state s-${p.state}`, text: STATE_WORD[p.state] }),
      r.health ? el("span", { className: `pj-health h-${r.health}`, text: HEALTH_WORD[r.health] }) : el("span"),
      progress(r.done, r.issues), el("span", { className: "lead", text: p.lead ? personName(m, p.lead) : "" }),
      el("span", { className: "target", text: p.target ? shortDate(p.target) : "" })));
  }
  if (!known.length) list.append(el("div", { className: "pj-none", text: "No projects yet" }));
  if (!roadmapAns) ask({ do: "roadmap" }).then((a) => { roadmapAns = a; if (place.kind === "projects") draw(); }, fail);
  box.append(list);
  return box;
}

function newProject() {
  const name = el("input", { placeholder: "Name", ariaLabel: "Name", autofocus: true, maxLength: 100 });
  const start = el("input", { type: "date", ariaLabel: "Start" });
  const target = el("input", { type: "date", ariaLabel: "Target date" });
  const p = popup({ title: "New project", className: "small", body: el("div", { className: "pj-form" }, name, el("label", {}, "Start ", start), el("label", {}, "Target ", target)),
    foot: el("c-button", { label: "Create project", onclick: async () => {
      try {
        const r = await ask({ do: "newProject", team: place.team, name: name.value, start: start.value, target: target.value, lead: home.me });
        p.close();
        roadmapAns = null;
        moveTo({ kind: "project", team: place.team, project: r.id });
      } catch (e) { fail(e); }
    } }) });
}

function drawProject() {
  const v = projectAns.get(place.project);
  const box = el("div", { className: "pj-project" });
  if (!v) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const p = v.project;
  const m = v.team;
  const stateSel = el("select", { ariaLabel: "State", onchange: (e) => setProject("state", e.target.value) },
    ...Object.entries(STATE_WORD).map(([k, w]) => el("option", { value: k, text: w, selected: k === p.state })));
  const dateIn = (field, label) => el("label", { className: "pj-date" }, el("span", { text: label }), el("input", { type: "date", value: p[field] ?? "", onchange: (e) => setProject(field, e.target.value) }));
  const head = el("div", { className: "pj-bar" },
    el("button", { type: "button", className: "pj-back", onclick: () => moveTo({ kind: "projects", team: place.team }) }, icon("back", 16), el("span", { text: "Projects" })),
    el("h1", { className: "pj-title", text: p.name }), stateSel, dateIn("start", "Start"), dateIn("target", "Target"), progress(p.done, p.issues),
    el("c-button", { label: "New issue", size: "small", onclick: () => createIssue({ team: m.id, project: p.id }) }));
  const miles = el("section", { className: "pj-miles" }, el("h3", { text: "Milestones" }),
    ...v.milestones.map((x) => el("div", { className: "pj-mile" }, el("span", { className: "name", text: x.name }), el("span", { className: "date", text: x.date ? shortDate(x.date) : "" }), progress(x.done, x.issues))),
    el("button", { type: "button", className: "pj-addline", onclick: () => addMilestone(p) }, icon("plus", 14), el("span", { text: "Add milestone" })));
  const ups = el("section", { className: "pj-updates" }, el("h3", { text: "Updates" }),
    el("button", { type: "button", className: "pj-addline", onclick: () => postUpdate(p) }, icon("plus", 14), el("span", { text: "Write an update" })),
    ...v.updates.map((u) => el("div", { className: "pj-update" }, el("span", { className: `pj-health h-${u.health}`, text: HEALTH_WORD[u.health] }),
      el("strong", { text: u.name }), el("time", { text: when(u.at) }), el("p", { text: u.text }))));
  const s = shape();
  const ans = listNow();
  const issuesBox = el("section", { className: "pj-project-issues" }, el("h3", { text: "Issues" }), ans ? drawRows(ans, false) : el("div", { className: "pj-loading" }));
  if (!ans) loadList().then(() => { if (place.kind === "project") draw(); }, fail);
  box.append(head, el("div", { className: "pj-project-cols" }, issuesBox, el("div", { className: "pj-project-side" }, miles, ups, links.projectSection(p.id, m.id))));
  void s;
  return box;
}

async function setProject(field, value) {
  try { await ask({ do: "setProject", id: place.project, field, value }); } catch (e) { fail(e); }
  roadmapAns = null;
  refresh();
}

function addMilestone(p) {
  const name = el("input", { placeholder: "Name", ariaLabel: "Name", autofocus: true, maxLength: 100 });
  const date = el("input", { type: "date", ariaLabel: "Date" });
  const pp = popup({ title: "New milestone", className: "small", body: el("div", { className: "pj-form" }, name, date),
    foot: el("c-button", { label: "Add", onclick: async () => { try { await ask({ do: "milestone", project: p.id, name: name.value, date: date.value }); pp.close(); refresh(); } catch (e) { fail(e); } } }) });
}

function postUpdate(p) {
  const health = el("select", { ariaLabel: "Health" }, ...Object.entries(HEALTH_WORD).map(([k, w]) => el("option", { value: k, text: w })));
  const text = el("textarea", { placeholder: "How is it going?", ariaLabel: "Update", rows: 4, autofocus: true });
  const pp = popup({ title: "Project update", body: el("div", { className: "pj-form" }, health, text),
    foot: el("c-button", { label: "Post", onclick: async () => { try { await ask({ do: "postUpdate", project: p.id, health: health.value, text: text.value }); pp.close(); refresh(); } catch (e) { fail(e); } } }) });
}

function drawRoadmap() {
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: "Roadmap" })));
  if (!roadmapAns) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const items = roadmapAns.projects.map((p) => ({ id: p.id, group: p.teamName, label: p.name, start: p.start, end: p.target, done: p.issues ? p.done / p.issues : 0,
    tone: p.health ?? p.state, open: () => moveTo({ kind: "project", team: p.team, project: p.id }),
    move: async (start, end) => {
      p.start = start; p.target = end;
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
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: `${m?.name ?? ""} · Cycles` })));
  if (m && !m.cycleWeeks) {
    const weeks = el("select", { ariaLabel: "Length" }, el("option", { value: 1, text: "1 week" }), el("option", { value: 2, text: "2 weeks", selected: true }));
    const start = el("input", { type: "date", ariaLabel: "First cycle starts" });
    box.append(el("div", { className: "pj-first" }, el("h2", { text: "Cycles are off" }), el("div", { className: "pj-form row" }, weeks, start,
      el("c-button", { label: "Turn on cycles", onclick: async () => {
        try {
          await ask({ do: "setTeam", team: place.team, field: "cycleStart", value: start.value });
          await ask({ do: "setTeam", team: place.team, field: "cycleWeeks", value: Number(weeks.value) });
          refresh();
        } catch (e) { fail(e); }
      } }))));
    return box;
  }
  if (!v) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  box.append(el("div", { className: "pj-cycles" }, ...v.cycles.map((c) => el("button", { type: "button", className: `pj-cycle${c.current ? " now" : ""}${c.past ? " past" : ""}`,
    onclick: () => moveTo({ kind: "list", team: place.team, scope: `cycle:${c.id}` }) },
  el("span", { className: "name", text: `Cycle ${c.number}` }), el("span", { className: "dates", text: `${shortDate(c.start)} to ${shortDate(c.end)}` }),
  progress(c.done, c.issues), c.carried ? el("span", { className: "pj-tag", text: `${c.carried} carried over` }) : el("span")))));
  return box;
}

// ---- search and the command menu ----

async function openSearch(text) {
  if (!text?.trim()) return;
  try {
    const r = await ask({ do: "search", text });
    picker(`Issues matching "${text}"`, r.rows.map((x) => ({ value: x.id, label: `${x.key} ${x.title}` })), { onpick: (id) => openIssue(id) });
  } catch (e) { fail(e); }
}

function commandMenu() {
  if (document.querySelector(".c-veil")) return;
  const ids = targets();
  const cmds = [
    ["New issue", () => createIssue()], ["New team", () => newTeam()], ["New project", () => place.team && newProject()],
    ["Go to Inbox", () => moveTo({ kind: "inbox" })], ["Notification settings", () => moveTo({ kind: "notify" })],
    ["Go to My issues", () => moveTo({ kind: "mine" })], ["Go to Roadmap", () => moveTo({ kind: "roadmap" })],
    ...(home?.teams ?? []).flatMap((t) => [
      [`Go to ${t.name} triage`, () => moveTo({ kind: "list", team: t.id, scope: "triage" })],
      [`Go to ${t.name} issues`, () => moveTo({ kind: "list", team: t.id, scope: "" })],
      [`Go to ${t.name} projects`, () => moveTo({ kind: "projects", team: t.id })],
      [`Go to ${t.name} cycles`, () => moveTo({ kind: "cycles", team: t.id })],
      [`Go to ${t.name} Gantt`, () => moveTo({ kind: "gantt", team: t.id })],
      [`Go to ${t.name} time and money`, () => moveTo({ kind: "time", team: t.id })],
      [`Go to ${t.name} reports`, () => moveTo({ kind: "reports", team: t.id })],
      [`Import into ${t.name}`, () => moveTo({ kind: "import", team: t.id })],
    ]),
  ];
  if (ids.length) {
    cmds.unshift(["Change status", () => pickStatus(ids)], ["Set priority", () => pickPriority(ids)], ["Assign", () => pickAssignee(ids)],
      ["Assign to me", () => setField(ids, "assignee", home?.me)], ["Labels", () => pickLabels(ids)], ["Estimate", () => pickEstimate(ids)],
      ["Due date", () => pickDue(ids)], ["Move to cycle", () => pickCycle(ids)], ["Move to project", () => pickProject(ids)],
      ["Copy branch name", () => copyBranch()], ["Link pull request", () => links.linkPull(ids[0])],
      ["Start timer", async () => { try { await ask({ do: "timerStart", issue: ids[0] }); toast("Timer started"); } catch (e) { fail(e); } refresh(); }],
      ["Subscribe or unsubscribe", () => (place.kind === "issue" ? links.toggleSubscribe(ids[0]) : openIssue(ids[0]))], ["Delete", async () => { try { await ask({ do: "delete", ids }); } catch (e) { fail(e); } if (place.kind === "issue") back(); refresh(); }]);
  }
  picker("Commands", cmds.map(([label, run], i) => ({ value: i, label })), { onpick: (i) => setTimeout(() => cmds[i][1](), 0) });
}

ex.lend({
  moveTo, meta, shortDate, picker, openIssue: (id) => openIssue(id), refresh: () => refresh(),
  redraw: (p) => { if (placeKey(place) === placeKey(p) && root?.isConnected) draw(); },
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
