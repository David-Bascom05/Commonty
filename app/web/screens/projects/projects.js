// Projects (docs/design/projects.md, Screens): issues, boards, triage,
// cycles, projects and the roadmap, keyboard-first. Every place draws at
// once from the last answer the app gave for it, and asks again behind; a
// change is painted in the same frame and saved behind. The app does the
// work (core/projects): this page only draws and sends small commands
"use strict";

import { el, icon, link } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, go, toast, when } from "../../app.js";
import { currentSpace, spaceList } from "../../space.js";
import { to as gitTo } from "../git/git.js";
import { movedCards } from "./order.js";
import { timeline } from "./timeline.js";
import { drawCalendar, forgetCalendar } from "./calendar.js";
import * as settings from "./settings.js";
import * as inbox from "./inbox.js";
import * as links from "./links.js";
import * as filters from "./filters.js";
import * as ex from "./extras.js";
import * as initiatives from "./initiatives.js";
import { asideRows, forgetAside, lookAside } from "./aside.js";
import { forgetGuests, guestsButton } from "./guests.js";
import { draft, draftOf, forgetDrafts, sendDraft, takeDrafts } from "./drafts.js";
import { description, forgetNamed, forgetWritten, lend as lendTexts, longText, settle, written } from "./written.js";
import { landing, moved, nudge, stays } from "./order.js";
import { HEALTH_WORD, OTHER_DAY, PRIORITY, PROJECT_ICONS, PROJECT_SYMBOLS, STATE_WORD, SYMBOLS, dayFrom, dot, dress, face, healthMark, initials, itemsOf, markOfStatus, nearDay, priorityMark, projectIcon, shortDate, sign, statusMark, symbol, thisMonday } from "./symbols.js";
import { finder } from "./finder.js";
import { CYCLE_LENGTHS, act, addLine, backLink, choice, dayChoice, drawIdle, field, growing, inPlace, note, seg } from "./parts.js";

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
let trail = []; // the list the open issue was opened from, to read on through it
// each list's layout, grouping, order and filter, by place key
const shapes = new Map();

// a lock: nothing the device said stays in the page (each list's shape is
// how the person lays it out, and stays)
export function forgetSession() {
  home = null; broken = null; metas.clear(); lists.clear(); shapes.clear(); kept.clear(); issues.clear(); roadmapAns = null; projectAns.clear(); cycleAns.clear();
  place = { kind: "mine" }; resumed = null; root = null; selected = new Set(); cursor = 0; anchor = null; shownRows = []; pendingG = 0; trail = []; recent = [];
  forgetWritten(); forgetGuests(); forgetAside(); views.clear(); changedAt.clear(); whole = 0; held = null; seenAt.clear(); forgetDrafts(); answering.clear(); unfolded.clear(); news = null; gave = EMOJI; foldedAt.clear(); saidMany = null; stopped = null; adding = null; displayButton = null; shownFor = null; drawnAt = ""; dragged = [];
  inbox.forget(); links.forget(); ex.forget(); forgetCalendar(); settings.forget();
}

const KIND_WORD = { triage: "Triage", backlog: "Backlog", unstarted: "Todo", started: "Started", completed: "Done", cancelled: "Cancelled" };

function placeKey(p = place) {
  return [p.kind, p.team ?? "", p.scope ?? "", p.view ?? "", p.project ?? "", p.tab ?? "", p.id ?? "", p.by ?? "", p.cycle ?? ""].join("|");
}

// a view as it is saved
const shapeOf = (v) => ({ layout: v.layout || "list", group: v.group || "status", lanes: v.swimlane || "", order: v.order || "manual", filter: v.filter || "", hide: [...(v.hide ?? [])] });
function shape(p = place) {
  const k = placeKey(p);
  if (!shapes.has(k)) {
    const v = p.view && home?.teams.find((t) => t.id === p.team)?.views.find((x) => x.id === p.view);
    shapes.set(k, v
      ? shapeOf(v)
      : p.kind === "inbox" ? { layout: "list", group: "none", lanes: "", order: "newest", filter: "", hide: ["snoozed"] }
      : { layout: p.scope === "cycle" ? "board" : "list", group: p.scope === "deleted" ? "none" : "status", lanes: "", order: p.scope === "deleted" ? "updated" : "manual", filter: "", hide: [] });
  }
  return shapes.get(k);
}

// How a list was last shown is remembered in the person's own file, wherever
// it was chosen; a saved view is as it was saved. A choice made elsewhere is
// taken when its page is next opened, never under the reader's eyes
// (the inbox beside an issue opened from it is the inbox)
const listAt = (p = place) => (p.kind === "issue" && p.from?.kind === "inbox" ? { kind: "inbox" } : p);
const kept = new Map(); // place -> [the time of what is stored, as it is stored]
const keptBy = (p) => (["list", "mine", "project", "projects", "inbox"].includes(p.kind) && !p.view ? [p.kind, p.team, p.scope, p.project, p.cycle, p.by].filter(Boolean).join(" ") : null);
function keepShape() {
  const at = listAt(), by = keptBy(at);
  if (!by || !home) return;
  const now = JSON.stringify({ ...shape(at), folded: foldsOf(at) });
  if (!kept.has(by)) kept.set(by, [0, now]);
  if (kept.get(by)[1] === now) return;
  // until it is answered, no older one takes its place
  const mine = [Infinity, now];
  kept.set(by, mine);
  const s = JSON.parse(now);
  ask({ do: "shape", place: by, shape: s }).then((a) => { mine[0] = a.at; if (home?.shapes) home.shapes[by] = [a.at, s]; }, (e) => { mine[0] = 0; fail(e); });
}
function takeShape(to) {
  const p = listAt(to);
  const by = keptBy(p), [at, s] = home?.shapes?.[by] ?? [];
  if (!s || at <= (kept.get(by)?.[0] ?? 0)) return;
  const now = shape(p);
  for (const [k, v] of Object.entries(s)) if (k in now && (k === "filter" || k === "lanes" || v.length || k === "hide")) now[k] = v;
  const here = `${placeKey(p)} `;
  for (const k of [...foldedAt.keys()]) if (k.startsWith(here)) foldedAt.delete(k);
  for (const [by, keys] of Object.entries(s.folded ?? {})) if (Array.isArray(keys)) foldedAt.set(here + by, new Set(keys));
  kept.set(by, [at, JSON.stringify({ ...now, folded: foldsOf(p) })]);
}

const meta = (team) => metas.get(team);
// the person as a team names them: a shared one by their account's key
const meIn = (team) => meta(team)?.me ?? home?.me;
const personName = (m, a) => m?.people.find((p) => p.account === a)?.name ?? a;
const statusOf = (m, id) => m?.statuses.find((s) => s.id === id);

// ---- loading, cache first ----

async function loadHome() {
  const h = await ask({ do: "home" }), first = !home;
  home = h;
  if (first) takeShape(place);
  lookAside(ask, () => draw());
  // an answer begun is shown where it was: under what it answers
  takeDrafts(h.drafts, (of) => { if (of.startsWith("say ")) answering.add(of.split(" ").at(-1)); });
  await Promise.all(h.teams.filter((t) => meta(t.id)?.version !== t.version).map(async (t) => metas.set(t.id, await ask({ do: "team", team: t.id }))));
  return h;
}

function listAction(p = place) {
  const s = shape(p);
  const a = { do: "list", layout: s.layout, group: s.layout === "calendar" ? "none" : s.group, lanes: s.lanes, order: s.order, filter: s.filter };
  if (p.kind === "mine") return { ...a, scope: p.scope || "mine", layout: "list" };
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

// the place Projects was left at, while it is opened there again
let resumed = null;

// draw what is known, then ask and draw again if the answer moved
async function refresh() {
  const p = place;
  const k = placeKey(p);
  try {
    await loadHome();
    // its team is gone since (deleted, on another device too): the person's
    // own issues, and no error
    if (p.team && place === p && !home.teams.some((t) => t.id === p.team)) {
      place = { kind: "mine" };
      return refresh();
    }
    if (p.kind === "issue") {
      const v = await ask({ do: "issue", id: p.id }), to = v.issue.id;
      issues.set(to, v);
      // it moved to another team: read on where it is now
      if (to !== p.id) {
        issues.delete(p.id);
        trail = trail.map((x) => (x === p.id ? to : x));
        if (place !== p) return;
        place = { ...p, id: to };
        if (resumed === p) resumed = place;
        return refresh();
      }
    }
    else if (["roadmap", "initiatives"].includes(p.kind)) roadmapAns = await ask({ do: "roadmap" });
    else if (p.kind === "projects") await Promise.all((home?.teams ?? []).filter((t) => !p.team || t.id === p.team).map((t) => ask({ do: "team", team: t.id }).then((m) => metas.set(t.id, m))));
    else if (p.kind === "cycles") cycleAns.set(p.team, await ask({ do: "cycles", team: p.team }));
    if (p.kind === "project") projectAns.set(p.project, await ask({ do: "project", id: p.project }));
    if (["list", "mine", "project"].includes(p.kind)) await Promise.all([loadList(p), cycleOf(p) ? ask({ do: "cycles", team: p.team }).then((v) => cycleAns.set(p.team, v)) : null]);
    await Promise.all([inbox.load(p), links.load(p), p.kind === "settings" && p.team ? settings.load(p.team) : null]);
    if (ex.EXTRA_KINDS.includes(p.kind)) await ex.load(p);
    if (broken?.k === k) broken = null;
    if (resumed === p) resumed = null;
  } catch (e) {
    // the issue or project it was left at is gone since: back to where that was
    // opened from, and no error. One that was pressed says that it is gone
    if (resumed === p && place === p && ["issue", "project"].includes(p.kind) && /^no such /u.test(e?.text)) {
      issues.delete(p.id); projectAns.delete(p.project);
      place = p.from ?? { kind: "mine" };
      resumed = place;
      takeShape(place);
      return refresh();
    }
    broken = { k, e };
    // said on the page while it has nothing else to show, and else over it
    if (placeKey(place) !== k || !root?.querySelector(".pj-loading, .pj-empty, .pj-broken")) fail(e);
  }
  if (placeKey(place) === k && root?.isConnected) drawIdle(root, draw);
  if (placeKey(place) === k && p.kind === "issue") readAhead();
}

// the issues beside the open one are asked for before they are gone to
async function readAhead() {
  const page = root;
  for (const id of [beside(1), beside(-1)]) {
    if (!id || issues.has(id)) continue;
    const v = await ask({ do: "issue", id }).catch(() => null); // gone to, it says what is wrong itself
    if (root !== page) return;
    if (v && !issues.has(id)) issues.set(id, v);
    await links.load({ kind: "issue", id }).catch(() => null); // as above
  }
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

const kit = { ask, picker: (...a) => picker(...a), back: (...a) => backTo(...a), moveTo: (p) => moveTo(p), openIssue: (id) => openIssue(id), draw: () => draw(), refresh: () => refresh(), fail, toast, face: (name) => face(name), open: () => (besideInbox() ? place.id : null), has: () => home?.links ?? {} };
inbox.init({ ...kit, teams: () => (home?.teams ?? []).map((t) => meta(t.id)).filter(Boolean),
  filter: { shape: () => shape(listAt()), display: () => displayFor(shape(listAt())), terms: () => filterTerms(shape(listAt())), button: () => filterButtonOf(shape(listAt())), chips: (list) => filterChips(shape(listAt()), list), clear: () => setFilter(shape(listAt()), []) } });
links.init({ ...kit, go, openSite });
// an issue named in a text by its key: one that is held, or asked for
lendTexts({
  prefixes: () => (home?.teams ?? []).map((t) => t.prefix),
  openIssue: (id) => openIssue(id),
  find: async (key) => [...[...issues.values()].map((v) => v.issue), ...[...lists.values()].flatMap((a) => Object.values(a.rows ?? {}))].find((r) => r?.key === key)
    ?? (await ask({ do: "search", text: key })).rows.find((r) => r.key === key) ?? null,
});

export const screens = {
  projects: {
    frame: "app", service: "Projects", placeholder: "Search issues", flush: settle,
    render: (params) => {
      resumed = params.place ? null : place;
      if (params.place) { place = params.place; selected = new Set(); cursor = 0; } // what was picked is the last page's
      takeShape(place);
      root = el("div", { className: "pj-page" });
      // read with the first screen of Projects, not at the start (kit/late.js)
      const page = root;
      import("../../kit/picker.js").catch(fail);
      import("../../kit/menu.js").then((m) => m.contextMenu(page, issueMenu, { label: "Issue" }), fail);
      if (!keysOn) { document.addEventListener("keydown", onKey); keysOn = true; }
      draw();
      refresh();
      return root;
    },
    leave: () => { liftToast(false); document.removeEventListener("keydown", onKey); keysOn = false; },
    onSearch: (text) => openSearch(text),
    // a phone's own back, and the arrow in the header there
    back: () => {
      if (root?.classList.contains("menu")) { onMenu(false); return true; }
      return back();
    },
    // changed on another device: asked again where the person is
    changed: (services) => { if (services.includes("projects")) refresh(); },
  },
};

// `saved`: a change still being saved, which the page's answer waits for (the
// page itself is drawn now)
function moveTo(p, saved = null) {
  forgetNamed();
  stopped = null;
  adding = null;
  const was = place;
  place = p;
  takeShape(p);
  const at = besideInbox() ? inbox.since(p.id) : Infinity;
  news = at < Infinity ? { id: p.id, at, shown: false } : null;
  if (besideInbox()) inbox.seen(p.id);
  visited(p);
  selected = new Set();
  cursor = 0;
  draw();
  // back from an issue: at its row, where the list was
  if (was.kind === "issue" && shownRows.includes(was.id)) { cursor = shownRows.indexOf(was.id); markCursor(); }
  else if (was.kind === "issue") { stopAt(was.id); stopped = was.id; }
  // and from a project or a cycle, at it
  if (was.kind === "project") stopAt(was.project);
  if (p.kind === "cycles" && was.scope?.startsWith("cycle:")) stopAt(was.scope.slice(6));
  if (saved) behindPage(saved); else refresh();
}

// What was said on an issue since the person last looked, opened from the
// inbox: marked, and gone to once it is here
let news = null;
const isNew = (issue, c) => news?.id === issue && !c.mine && !c.deleted && c.at >= news.at;
function toNews() {
  const c = news && !news.shown && place.id === news.id && root.querySelector(".pj-comment.new");
  if (!c) return;
  news.shown = true;
  c.scrollIntoView({ block: "center" });
}

// an issue opened from the inbox stands beside it, and is read on through it
const besideInbox = () => place.kind === "issue" && place.from?.kind === "inbox";
const trailNow = () => (besideInbox() ? inbox.issues() : trail);

// what scrolls in the page: drawn again at the same place, it stays where it was
// (only what the page has: looking for one that is not there goes through every card)
const scrolled = (at) => [".pj-nav", ".pj-main", ...(at.includes('"from":{"kind":"inbox"}') ? [".pj-split-open"] : []), ...(at.endsWith(" board") ? [".pj-board"] : at.endsWith("}") ? [".pj-tl-scroll"] : [])];
let drawnAt = "";
const ISSUE_PAGE = "{\"kind\":\"issue\"";
const seenAt = new Map(); // the page as drawn -> where it was scrolled
function draw() {
  if (!root) return;
  settle();
  keepShape();
  if (listAt().kind !== "inbox") inbox.left();
  // each layout has its own place, and comes back to it
  const page = JSON.stringify(place), at = ["list", "project", "mine"].includes(place.kind) ? `${page} ${shape().layout}` : page;
  if (root.childElementCount) seenAt.set(drawnAt, scrolled(drawnAt).map((q) => { const e = root.querySelector(q); return [q, e?.scrollLeft, e?.scrollTop]; }).filter(([, x, y]) => x || y));
  // an issue opened from a list leaves the list where it was, to go back to
  if (!drawnAt.startsWith(page) && place.kind !== "issue" && !drawnAt.startsWith(ISSUE_PAGE)) seenAt.clear();
  const were = scrolled(at).map((q) => seenAt.get(at)?.find((s) => s[0] === q) ?? [q, 0, 0]);
  drawnAt = at;
  const down = root.querySelector(":scope > .pj-picked")?.scrollTop ?? 0, noted = root.querySelector(".pj-inbox")?.scrollTop ?? 0;
  shownRows = []; // a page with no list has none for the keys to act on
  const stop = document.activeElement?.matches(STOPS) && root.contains(document.activeElement) ? stopId(document.activeElement) : null;
  const nav = drawNav();
  const main = el("section", { className: "pj-main", ariaLabel: "Issues" });
  if (!home) main.append(el("div", { className: "pj-bar pj-waiting" }, el("h1", { className: "pj-title", text: BACK_WORD[place.kind] ?? (place.kind === "list" ? "Issues" : "Projects") })), el("div", { className: "pj-empty", text: "" }));
  else if (!home.teams.length && place.kind !== "settings") main.append(firstTeam());
  else if (besideInbox()) main.append(inbox.split(drawIssue()));
  else if (place.kind === "issue") main.append(drawIssue());
  else if (place.kind === "roadmap") main.append(drawRoadmap());
  else if (place.kind === "initiatives") main.append(initiatives.page(roadmapAns, { ...kit, teams: () => home.teams.map((t) => meta(t.id)).filter(Boolean), shortDate, progress, openSite, openList, askDay, behind: behindPage, undo: () => undoLast(),
    projectRow: (p) => projectRow(p, { kind: "initiatives" }) }));
  else if (place.kind === "projects") main.append(drawProjects());
  else if (place.kind === "project") main.append(drawProject());
  else if (place.kind === "cycles") main.append(drawCycles());
  else if (place.kind === "inbox") main.append(inbox.split());
  else if (place.kind === "notify") main.append(inbox.drawSettings());
  else if (place.kind === "settings") main.append(settings.page(place, { title: [backTo(), el("h1", { className: "pj-title", text: "Settings" })], names: home.teams, mine: inbox.settingsBody, moveTo, askDay, share: shareTeam,
    issueForm: (m, was, save, remove) => { metas.set(m.id, m); createIssue({ ...was, team: m.id }, { name: was?.name, save, remove: was && remove }); } }));
  else if (ex.EXTRA_KINDS.includes(place.kind)) main.append(ex.draw(place));
  else main.append(drawList());
  sayBroken(main);
  onPhone(main);
  if (!swapAround(nav, main)) {
    held?.spot.replaceWith(held.node);
    if (held) putAway(held.node, false);
    root.replaceChildren(nav, main);
  }
  held = null;
  for (const [q, x, y] of were) root.querySelector(q)?.scrollTo(x, y);
  if (noted) root.querySelector(".pj-inbox")?.scrollTo(0, noted);
  toNews();
  showPicked(pickedPanel(), down);
  stopAt(stop);
  liftToast();
}

// the menu on a phone, or away; the header's arrow goes back from what is deeper in
function onMenu(open) {
  root.classList.toggle("menu", open);
  const header = document.querySelector("c-header"), sub = open || Boolean(behind());
  if (header && header.sub !== sub) header.update({ sub }); // drawn again only when it changes: a person may be typing in it
}

// On a phone each page has the window to itself: the side column is a page of
// its own, behind the first button of every page that has none behind it
function onPhone(main) {
  const deep = Boolean(behind()), bar = main.querySelector(".pj-bar");
  root.classList.toggle("alone", !home || deep || Boolean(bar)); // the first page, with no team yet, has the menu over it
  onMenu(false);
  if (deep || !bar) return;
  bar.classList.add("first");
  bar.prepend(el("c-iconbutton", { className: "pj-menu", icon: "menu", label: "Projects' pages", size: "small", onclick: () => {
    onMenu(true);
    root.querySelector(".pj-nav-item.on, .pj-nav-item")?.focus();
  } }));
  if (home && !home.guest) bar.append(el("c-iconbutton", { className: "pj-create-one", icon: "plus", label: "New issue (C)", size: "small", variant: "edge", onclick: () => createIssue() }));
}

// The list and the board of a page stay in it, the one not shown put away: a
// window styles every row and card of what is put into it, seen or not (71 ms
// of 1,000 issues in WebKitGTK), and what never left it is there in 3. So only
// what is around them is swapped
function swapAround(nav, main) {
  const wrap = held?.spot.parentElement, live = root.querySelector(":scope > .pj-main > .pj-listwrap");
  if (!live || !wrap || wrap.parentElement !== main) return false;
  // those of this page only: hidden rows of others would cost every search and layout
  const stay = [...live.children].filter((c) => [...views].some(([k, v]) => v.node === c && k.startsWith(`${placeKey()} `)));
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
  // before a menu or a popup, which keep their keys: Find is a press away from everywhere
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k" && root?.isConnected) { e.preventDefault(); e.stopPropagation(); commandMenu(); return; }
  if (e.key === "Tab") for (const n of root?.querySelectorAll(".pj-list.away, .pj-board.away") ?? []) n.inert = true;
}, true);

// what is in `live` beside `stay` makes place for what is beside `spot` in `next`
function around(live, stay, next, spot, before = []) {
  for (const c of [...live.childNodes]) if (!stay.includes(c)) c.remove();
  const all = next ? [...next.childNodes] : [], at = all.indexOf(spot);
  live.prepend(...before, ...all.slice(0, Math.max(at, 0)));
  live.append(...all.slice(at + 1));
}

// on a phone the toasts stand over the sheet of the picked issues, not on it.
// Set on their place itself: a rule that asks whether the page has a sheet
// costs a board 60 ms at every draw
const sheet = matchMedia("(max-width: 860px)"), phone = matchMedia("(max-width: 720px)");
function liftToast(on = selected.size > 0) {
  const up = on && sheet.matches ? root?.querySelector(":scope > .pj-picked")?.offsetHeight : 0;
  document.querySelector(".c-toasts").style.bottom = up ? `${up + 12}px` : "";
  // the page's end goes up by the sheet's height: its last rows can be scrolled
  // above it, and what was pressed stays where it is
  const main = root?.querySelector(":scope > .pj-main"), end = up && phone.matches;
  // a list ends with the room for Monty's corner already (monty/corner.css)
  const room = end && main ? parseFloat(getComputedStyle(main.querySelector(":scope > .pj-listwrap") ?? main).borderBottomWidth) || 0 : 0;
  if (main) main.style.paddingBottom = end ? `${Math.max(up - room, 0)}px` : "";
}
for (const m of [sheet, phone]) m.addEventListener("change", () => { if (root?.isConnected) liftToast(); });

// What can be done to issues, one or many: the right click's and Ctrl+K's.
// Each a name, what it does and its key
const issueActions = (ids) => ["Status", "Priority", "Assignee", "Labels", "Estimate", "Due date", "Cycle", "Project", ...(milestonesOf(ids).length ? ["Milestone"] : [])]
  .filter((name) => settable(ids, name)).map((name) => [name, () => pickSymbol(name, ids), SYMBOLS[name].hot]);

// the milestones these issues can take: their project's, when it is one
function milestonesOf(ids) {
  const own = new Set(ids.map((id) => shownRow(id)?.project ?? ""));
  return own.size === 1 ? (meta(teamOf(ids))?.milestones ?? []).filter((x) => own.has(x.project)) : [];
}

// an issue as the page shows it now
const shownRow = (id) => listNow()?.rows?.[id] ?? rowOf(id);

// statuses, labels, projects and the rest are a team's own: issues of several
// teams have these in common
const ANY_TEAM = ["Priority", "Assignee", "Due date"];
const oneTeam = (ids) => new Set(ids.map((id) => shownRow(id)?.team)).size < 2;
const settable = (ids, name) => ANY_TEAM.includes(name) || oneTeam(ids);

// What these issues have for a property: { value } when they agree, else
// { values }, each once. Of labels, `value` is what all have and `some` the rest
function common(ids, key, many = false) {
  const rows = ids.map(shownRow).filter(Boolean), all = rows.map((r) => r[key] ?? (many ? [] : key === "priority" ? 0 : null));
  if (many) {
    const each = [...new Set(all.flat())], value = each.filter((v) => all.every((a) => a.includes(v)));
    return { value, some: each.filter((v) => !value.includes(v)) };
  }
  const values = [...new Set(all)];
  return values.length > 1 ? { values } : { value: values[0] };
}

// The panel put beside the page, or gone from it. The next row to pick stays
// under the pointer: the bar over the list keeps its height, and where it
// needs another line the list scrolls by as much
function showPicked(panel, down) {
  if (root.classList.contains("picking") !== Boolean(panel)) {
    const bar = sheet.matches ? null : root.querySelector(":scope > .pj-main .pj-bar"), was = bar?.offsetHeight;
    if (was) root.style.setProperty("--bar-was", `${was}px`);
    root.classList.toggle("picking", Boolean(panel));
    if (panel) root.append(panel);
    if (bar && bar.offsetHeight !== was) bar.closest(".pj-main").scrollTop += bar.offsetHeight - was;
  } else if (panel) root.append(panel);
  if (panel && down) panel.scrollTop = down;
}

// The picked issues' properties, where an opened issue has its own: each
// once, what they agree on or that it is mixed, and changed for all of them.
// On a phone, a sheet at the bottom
function pickedPanel() {
  const ids = [...selected].filter(shownRow);
  if (!ids.length) return null;
  // a filter or a folded group hides some: a change here reaches those too
  const out = ids.length - new Set(shownRows.filter((id) => selected.has(id))).size;
  const head = el("div", { className: "head" }, el("strong", { text: ids.length === 1 ? "1 issue" : `${ids.length} issues` }), out ? el("span", { className: "out", text: `${out} out of view` }) : "",
    el("c-iconbutton", { icon: "x", label: "Pick none (Esc)", size: "small", onclick: () => { selected = new Set(); draw(); } }));
  const panel = (...inside) => el("aside", { className: "pj-picked", ariaLabel: "Picked issues" }, head, ...inside);
  if (place.scope === "deleted") return panel(act("Restore", () => restoreIssues(ids)));
  const m = meta(teamOf(ids));
  if (!m) return null;
  const line = (name) => {
    const p = SYMBOLS[name];
    return el("div", { className: "pj-prop sym", dataset: { name } },
      symbol(name, m, null, { of: common(ids, p.key, p.many), words: "always", onclick: () => pickSymbol(name, ids) }));
  };
  return panel(...["Status", "Priority", "Assignee", "Labels", m.scale.length ? "Estimate" : null, "Cycle", "Project", milestonesOf(ids).length ? "Milestone" : null, "Due date"]
    .filter((name) => name && settable(ids, name)).map(line),
  ...(oneTeam(ids) ? ex.customProps(m, ids.map(shownRow), prop) : []),
  el("div", { className: "foot" }, act("Delete", () => deleteIssues(ids), { ic: "trash", variant: "quiet", cls: "pj-delete" })));
}

// a right click on an issue: for all picked when it is one of them
function issueMenu(e) {
  const id = e.target.closest?.(".pj-row, .pj-card")?.dataset.id;
  if (!id) return null;
  const ids = selected.has(id) ? [...selected] : [id];
  if (place.scope === "deleted") return [{ label: "Restore", onpick: () => restoreIssues(ids) }];
  const one = ids.length === 1;
  return [...(one ? [{ label: "Open", icon: "issue", hint: "Enter", onpick: () => openIssue(id) }] : []),
    ...issueActions(ids).map(([label, onpick, hint]) => ({ label, icon: PROPERTY_ICON[label], onpick, hint })), "-",
    ...(one ? copies(id) : [{ label: "Copy as a list", icon: "list", hint: "Ctrl .", onpick: () => copyKeys(ids) }]),
    ...(one ? [{ label: "Remind me", icon: "clock", hint: "Shift H", onpick: () => remind(id) }, ...goes(id)] : []),
    { label: selected.has(id) ? "Do not pick" : "Pick", icon: "check", hint: "X", onpick: () => toggle(id, false) },
    { label: "Delete", icon: "trash", danger: true, onpick: () => deleteIssues(ids) }];
}

// what can be taken of one issue: another like it, its key, its branch's name
const copies = (id) => [{ label: "Make a copy", icon: "copy", onpick: () => copyIssue(id) }, { label: "Copy key", icon: "text", hint: "Ctrl .", onpick: () => copyKeys([id]) },
  { label: "Copy branch name", icon: "branch", hint: "Ctrl B", onpick: () => copyBranch(id) }];

// told of an issue again at a time of the person's own choosing
const atNine = (d) => { const [y, m, day] = d.split("-").map(Number); return Math.floor(new Date(y, m - 1, day, 9) / 1000); };
const timeWord = (at) => { const d = new Date(at * 1000); return `${nearDay(dayFrom(0, d))} ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`; };
const REMINDER = { hot: "Shift H", mark: () => icon("clock", 16), word: (m, at) => timeWord(at) };
async function remind(id) {
  const r = shownRow(id);
  if (!r) return;
  let has = issues.get(id)?.reminder;
  if (has === undefined) try { has = (await ask({ do: "issue", id })).reminder; } catch (e) { fail(e); return; }
  const now = Math.floor(Date.now() / 1000), days = new Date().getDay();
  const set = async (at) => {
    try { await ask({ do: "remind", id, at }); } catch (e) { fail(e); return; }
    const v = issues.get(id);
    if (v) { v.reminder = at; draw(); }
    toast(at ? `Reminder: ${timeWord(at)}` : "Reminder removed", "", at ? () => set(has ?? null) : undefined);
  };
  openList(() => root.querySelector(".pj-remind") ?? root.querySelector(".pj-issue-more") ?? root.querySelector(`.pj-row[data-id="${id}"], .pj-card[data-id="${id}"]`) ?? root, { label: "Remind me", value: has ?? undefined, items: [
    { value: now + 3600, label: "In an hour", icon: "clock" }, { value: atNine(dayFrom(1)), label: "Tomorrow morning", icon: "calendar" }, { value: atNine(dayFrom((8 - days) % 7 || 7)), label: "Next week", icon: "calendar" },
    { value: OTHER_DAY, label: "Another day", icon: "calendar" }, ...(has ? [{ value: null, label: "No reminder", icon: "minus" }] : [])],
    onpick: (at) => (at === OTHER_DAY ? askDay(null, (d) => d && set(atNine(d)), "Remind me") : set(at)) });
}

// the other teams an issue can go to: those the person may write in
const elsewhere = (id) => { const r = shownRow(id); return r && !r.deleted ? home.teams.filter((t) => t.id !== r.team && ["write", "manage", "owner"].includes(meta(t.id)?.rung)) : []; };
const goes = (id) => (elsewhere(id).length ? [{ label: "Move to team", icon: "team", hint: "Ctrl Shift M", onpick: () => toTeam(id) }] : []);
function toTeam(id) {
  const teams = id ? elsewhere(id) : [], r = shownRow(id);
  if (!teams.length) return;
  openList(() => root.querySelector(".pj-issue-more") ?? root.querySelector(`.pj-row[data-id="${id}"], .pj-card[data-id="${id}"]`) ?? root, { label: "Move to team", items: teams.map((t) => ({ value: t.id, label: t.name, icon: "team" })),
    onpick: async (team) => {
      const open = place.kind === "issue" && place.id === id;
      if (!open) paintGone([id]);
      selected = new Set();
      draw();
      try {
        const now = await ask({ do: "moveIssue", id, team }), half = draftOf(`say ${id}`);
        if (half) { draft(`say ${now.id}`, half); draft(`say ${id}`, null); }
        trail = trail.map((x) => (x === id ? now.id : x));
        const at = (from, to) => { if (place.kind === "issue" && place.id === from) moveTo({ ...place, id: to }); };
        at(id, now.id);
        toast(`${r.key} is now ${now.key}`, "", [["Open", () => { if (place.id !== now.id) openIssue(now.id); }], ["Undo", async () => { await undoLast(); at(now.id, id); }]]);
      } catch (e) { fail(e); }
      refresh();
    } });
}

// what an open issue's page has no symbol of its own for
function pageMenu(button, r) {
  import("../../kit/menu.js").then(({ menu }) => menu(button, [...copies(r.id), "-",
    { label: "Relation", icon: "link", hint: "M", onpick: () => addRelation(r) }, { label: "Parent issue", icon: "issue", hint: "Shift P", onpick: () => pickParent(r) }, { label: "Remind me", icon: "clock", hint: "Shift H", onpick: () => remind(r.id) }, ...goes(r.id), "-",
    { label: "Delete", icon: "trash", danger: true, onpick: () => deleteIssues([r.id]) }], { label: r.key, align: "end" }), fail);
}

function navItem(label, p, { count, ic, sub } = {}) {
  const here = besideInbox() ? place.from : place, all = here.kind === "list" && ["planned", "backlog"].includes(here.scope) ? { ...here, scope: "" } : here; // a part of a team's issues
  const on = p.kind === "mine" ? place.kind === "mine" : placeKey(p) === placeKey(all);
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
  const nav = el("nav", { className: "pj-nav", ariaLabel: "Projects" });
  // a guest sees the projects it was added to, and nothing else of a team
  if (home?.guest) {
    nav.append(el("div", { className: "pj-team", text: "Shared with me" }));
    for (const t of home.teams) for (const p of meta(t.id)?.projects ?? []) nav.append(navItem(p.name, { kind: "project", team: t.id, project: p.id }, { ic: "repo", sub: true }));
    return nav;
  }
  nav.append(
    el("c-button", { className: "pj-new", label: "New issue", icon: "plus", variant: "secondary", size: "tiny", full: true, title: "New issue (C)", onclick: () => createIssue() }),
    navItem("Inbox", { kind: "inbox" }, { ic: "inbox", count: home?.unread }),
    navItem("My issues", { kind: "mine" }, { ic: "person", count: home?.mine }),
    navItem("Roadmap", { kind: "roadmap" }, { ic: "calendar" }),
    navItem("Initiatives", { kind: "initiatives" }, { ic: "globe" }),
  );
  if (home?.favourites.length) {
    nav.append(el("div", { className: "pj-team", text: "Favourites" }),
      ...home.favourites.map((f) => navItem(f.name, favouritePlace(f), { ic: { issue: "issue", project: "repo", view: "filter" }[f.kind], sub: true })));
  }
  for (const t of home?.teams ?? []) {
    nav.append(el("div", { className: "pj-team", text: t.name, title: `${t.name} (${t.prefix})` }),
      navItem("Triage", { kind: "list", team: t.id, scope: "triage" }, { ic: "inbox", count: t.triage, sub: true }),
      navItem("Issues", { kind: "list", team: t.id, scope: "" }, { ic: "issue", sub: true }),
      ...(t.cycle ? [navItem(`Cycle ${t.cycle}`, { kind: "list", team: t.id, scope: "cycle" }, { ic: "play", sub: true })] : []),
      navItem("Projects", { kind: "projects", team: t.id }, { ic: "repo", sub: true }),
      navItem("Cycles", { kind: "cycles", team: t.id }, { ic: "cycle", sub: true }),
      ...ex.navItems(t, navItem),
      ...t.views.map((v) => navItem(v.name, { kind: "list", team: t.id, scope: "", view: v.id }, { ic: "filter", sub: true })));
  }
  nav.append(...asideRows({ ask, refresh, fail }));
  nav.append(el("div", { className: "pj-team-you", text: "You" }), navItem("Notifications", { kind: "notify" }, { ic: "bell", sub: true }));
  nav.append(el("button", { type: "button", className: "pj-nav-item quiet", onclick: () => newTeam() }, icon("plus", 16), el("span", { className: "label", text: "New team" })),
    el("button", { type: "button", className: `pj-nav-item quiet${place.kind === "settings" ? " on" : ""}`, ariaCurrent: place.kind === "settings" ? "page" : undefined, onclick: () => openSettings() }, icon("gear", 16), el("span", { className: "label", text: "Settings" })));
  return nav;
}

// Projects' own settings: those of the team at hand, and the way back to here
function openSettings() {
  if (place.kind !== "settings") moveTo({ kind: "settings", team: hereTeam(), from: place });
}

function firstTeam() {
  return el("div", { className: "pj-first pj-start" },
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
  const word = { triage: "Triage", cycle: `Cycle ${t?.cycle ?? ""}`, deleted: "Deleted issues", "": "Issues" }[place.scope ?? ""] ?? "Issues";
  return `${t?.name ?? ""} · ${word}`;
}

// a line of the display panel: what it is called, and its symbol
const shownBy = (label, value, options, on) => el("div", { className: "pj-select" }, el("span", { text: label }), choice(label, value, options, on));

const GROUPS = [["status", "Status", "status-started"], ["assignee", "Assignee", "person"], ["priority", "Priority", "priority-high"], ["label", "Label", "label"], ["project", "Project", "repo"], ["milestone", "Milestone", "milestone"], ["cycle", "Cycle", "cycle"], ["none", "None", "minus"]];
const ORDERS = [["manual", "Manual", "grip"], ["priority", "Priority", "priority-high"], ["updated", "Updated", "clock"], ["created", "Created", "plus"], ["due", "Due date", "calendar"], ["number", "Number", "list"], ["title", "Title", "text"]];

const filterTerms = (s) => filters.terms(s.filter, listAt().kind === "inbox" ? inbox.OWN : fieldsHere().map((f) => f.name));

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
// [text, words, mark], the mark an icon's name or what makes one. `one`: a value
// takes the last one's place
function filterFields() {
  if (listAt().kind === "inbox") return inbox.fields().filter((f) => f.values.length > 1);
  const ms = teamsHere();
  // the same name in two teams is one value: the text names, not ids
  const names = (key, mark) => [...new Map(ms.flatMap((m) => m[key] ?? []).map((x) => [x.name.toLowerCase(), [x.name, x.name, typeof mark === "function" ? () => mark(x) : mark]])).values()];
  const people = [["me", "Me", "person"], ...names("people", (p) => face(p.name))];
  const cycles = [...new Set(ms.flatMap((m) => m.cycles.map((c) => c.number)))].sort((a, b) => b - a);
  const scale = [...new Map(ms.flatMap((m) => m.scale).map((x) => [x.value, [String(x.value), x.word, "estimate"]])).values()];
  return [
    { key: "status", icon: "status-started", name: "Status", values: [["open", "Any open", "status-todo"], ["closed", "Any closed", "status-done"], ...names("statuses", (x) => markOfStatus(teamsHere()[0], x))] },
    { key: "assignee", icon: "person", name: "Assignee", values: [["none", "No assignee", "nobody"], ...people] },
    { key: "priority", icon: "priority-high", name: "Priority", values: [1, 2, 3, 4, 0].map((p) => [p ? PRIORITY[p].toLowerCase() : "none", PRIORITY[p], () => priorityMark(p)]) },
    { key: "label", icon: "label", name: "Label", values: [["none", "No label", "minus"], ...names("labels", (l) => dot(l.color))] },
    { key: "project", icon: "repo", name: "Project", values: [["none", "No project", "minus"], ...names("projects", (p) => icon(projectIcon(p), 16))] },
    { key: "milestone", icon: "milestone", name: "Milestone", values: [["none", "No milestone", "minus"], ...names("milestones", "milestone")] },
    { key: "cycle", icon: "cycle", name: "Cycle", values: [["none", "No cycle", "minus"], ["current", "This cycle", "play"], ["next", "Next cycle", "next"], ["previous", "Last cycle", "previous"], ...cycles.map((n) => [String(n), `Cycle ${n}`, "cycle"])] },
    { key: "estimate", icon: "estimate", name: "Estimate", values: scale.length ? [["none", "No estimate", "minus"], ...scale] : [] },
    { key: "due", icon: "calendar", name: "Due", one: true, values: [["overdue", "Overdue", "warn"], ["today", "Today", "calendar"], ["<=1w", "Within a week", "calendar"], ["<=1m", "Within a month", "calendar"], ["any", "Any date", "calendar"], ["none", "No date", "minus"]] },
    { key: "creator", icon: "pen", name: "Creator", values: people },
    { key: "is", icon: "issue", name: "Issue", values: [["blocked", "Blocked", "blocked"], ["sub", "Sub-issue", "branch"], ["archived", "Archived", "box"]] },
    ...fieldsHere().filter((f) => ["select", "multiSelect", "person", "checkbox"].includes(f.kind)).map((f) => ({ key: f.name, name: f.name, icon: f.kind === "person" ? "person" : f.kind === "checkbox" ? "check" : "label",
      values: f.kind === "person" ? [["none", "Nobody", "nobody"], ...people] : f.kind === "checkbox" ? [["yes", "Yes", "check"], ["no", "No", "x"]] : [["none", "None", "minus"], ...f.options.map((o) => [o.name, o.name])] })),
  ].filter((f) => f.values.length > 1);
}

// the symbol the lists of a filter open beside, or the values pressed: found
// again in the bar drawn anew behind them
const filterButton = () => root.querySelector(".pj-filter-by");
const filterButtonOf = (s) => el("c-iconbutton", { className: "pj-filter-by", icon: "filter", label: "Filter (F)", size: "small", variant: "edge", onclick: () => filterMenu(s) });
function filterMenu(s) {
  const fields = filterFields();
  openList(filterButton, { label: "Filter by", items: fields.map((f, i) => ({ value: i, label: f.name, icon: f.icon })), onpick: (i) => filterValues(s, fields[i]) });
}

// The values of one field, each turned on and off in its term: the one at
// `i` in the text, or a new one
function filterValues(s, f, i = -1) {
  const pressed = i >= 0;
  let list = filterTerms(s);
  if (i < 0) i = list.findIndex((t) => t.key === f.key && !t.not && !t.op);
  const said = (t) => t.values.map((v) => (t.op + v).toLowerCase());
  const current = list[i] ? f.values.map(([v]) => v).filter((v) => said(list[i]).includes(v.toLowerCase())) : [];
  const nth = i, beside = () => (pressed && root.querySelectorAll(".pj-by")[nth]?.querySelector(".v")) || filterButton();
  openList(beside, { label: f.name, items: f.values.map(([value, label, m]) => ({ value, label, ...(typeof m === "function" ? { mark: m } : { icon: m }) })), many: !f.one, value: f.one ? current[0] : current, onpick: (value, on = true) => {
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
  }), act("Clear", () => setFilter(s, []), { variant: "quiet", cls: "pj-chips-clear" }),
  place.team && place.kind === "list" && !place.scope && !viewNow() ? act("Save view", () => saveView(s)) : null);
}

// The parts of a list a press away: a team's issues all, those planned or under
// way, or the backlog, as the list is shown now where that part never was; my issues by
// what makes them mine
const PARTS = { mine: [["", "Assigned"], ["created", "Created"], ["subscribed", "Subscribed"]], list: [["", "All"], ["planned", "Active"], ["backlog", "Backlog"]] };
function which(s) {
  const parts = PARTS[place.kind], at = place.scope ?? "";
  if (!parts || place.view || !parts.some(([k]) => k === at)) return null;
  return seg("Which", parts, at, (scope) => {
    const to = { ...place, scope };
    if (to.kind === "list" && !shapes.has(placeKey(to)) && !home?.shapes?.[keptBy(to)]) shapes.set(placeKey(to), { ...s, hide: [...s.hide] });
    moveTo(to);
  }, "pj-which");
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
    backTo(), el("h1", { className: "pj-title", text: title(), title: title() }), which(s), filterButtonOf(s), find);
  if (list.length > words.length) bar.append(filterChips(s, list));
  if (!triage && place.kind !== "mine" && place.scope !== "deleted") {
    bar.append(seg("Layout", [["list", "List", "list"], ["board", "Board", "board"], ["calendar", "Calendar", "calendar"]], s.layout, (v) => { s.layout = v; draw(); refresh(); }, "pj-layout"));
  }
  bar.append(displayFor(s));
  const v = viewNow();
  if (v) {
    // shown otherwise than it is saved: a press saves it so, or puts it back
    const was = shapeOf(v), sorted = (h) => [...h].sort().join();
    if (Object.keys(was).some((k) => (k === "hide" ? sorted(was[k]) !== sorted(s[k]) : was[k] !== s[k]))) {
      bar.append(el("span", { className: "pj-view-changed", role: "group", ariaLabel: "This view is changed" },
        el("c-iconbutton", { className: "pj-view-save", icon: "check", label: "Save the view as it is now", size: "small", onclick: () => sendView(s, v.name, v.mine, v.id) }),
        el("c-iconbutton", { className: "pj-view-back", icon: "undo", label: "Back to the saved view", size: "small", onclick: () => { shapes.delete(placeKey()); draw(); refresh(); } })));
    }
    bar.append(starButton("view", v.id, place.team, v.name),
      el("c-iconbutton", { className: "pj-view-more", icon: "more", label: `More of ${v.name}`, size: "small", onclick: (e) => viewMenu(e.currentTarget, s, v) }));
  }
  return bar;
}

function viewMenu(button, s, v) {
  import("../../kit/menu.js").then(({ menu }) => menu(button, [{ label: "Rename", icon: "pen", onpick: () => renameView(v) },
    { label: "Save as a new view", icon: "plus", onpick: () => saveView(s) },
    ...(v.mine ? [{ label: "Share with the team", icon: "team", onpick: () => sendView(shapeOf(v), v.name, false, v.id) }] : []), "-",
    { label: "Delete view", icon: "trash", danger: true, onpick: () => dropView(v) }], { label: v.name, align: "end" }), fail);
}

// its name alone: what is shown otherwise than it is saved stays so, unsaved
function renameView(v) {
  const name = field("Name", { value: v.name, autofocus: true });
  const p = popup({ title: "Rename view", className: "small", body: name, foot: el("c-button", { label: "Rename", onclick: () => {
    const n = name.value.trim();
    if (!n) { name.focus(); return; }
    p.close();
    if (n !== v.name) sendView(shapeOf(v), n, v.mine, v.id);
  } }) });
}

// what a row can show, and may leave out
const SHOWN = [["priority", "Priority"], ["labels", "Labels"], ["project", "Project"], ["estimate", "Estimate"], ["cycle", "Cycle"], ["due", "Due date"], ["assignee", "Assignee"]];

// How a list is shown, behind one symbol: grouping, lanes, order, what its rows
// have, and the view it is saved as. The button is the same one in every bar
// drawn, as its panel stays open while the list behind it changes
let displayButton = null;
let shownFor = null; // the shape its panel changes
function displayFor(s) {
  shownFor = s;
  displayButton ??= el("c-iconbutton", { className: "pj-display", icon: "sliders", label: "Display (Shift V)", size: "small", variant: "edge", onclick: () => openDisplay() });
  return displayButton;
}
async function openDisplay() {
  const { popover } = await import("../../kit/popover.js");
  if (!displayButton.isConnected) return;
  const s = shownFor, calendar = s.layout === "calendar" && place.kind !== "mine", again = () => { draw(); refresh(); };
  const groups = [...GROUPS.slice(0, -1).filter((g) => place.kind !== "project" || g[0] !== "project"),
    ...(meta(place.team)?.fields ?? []).filter((f) => f.kind === "select").map((f) => [`field:${f.id}`, f.name, "label"]), GROUPS.at(-1)];
  const body = el("div", { className: "pj-display-body" }), own = listAt().kind === "inbox";
  if (own) body.append(...inbox.display(shownBy, again, () => shown?.close(false)));
  if (!calendar && !own) {
    body.append(shownBy("Group", s.group, groups, (v) => { s.group = v; again(); }));
    if (s.layout === "board" && place.kind !== "mine") body.append(shownBy("Lanes", s.lanes, [["", "None", "minus"], ...groups.filter((g) => g[0] !== "none")], (v) => { s.lanes = v; again(); }));
    body.append(shownBy("Order", s.order, ORDERS, (v) => { s.order = v; again(); }));
  }
  if (!own && (s.layout === "list" || place.kind === "mine")) body.append(el("div", { className: "pj-shown", role: "group", ariaLabel: "Shown in the list" }, ...SHOWN.filter(([k]) => k !== "project" || place.kind !== "project").map(([k, label]) =>
    el("button", { type: "button", ariaPressed: String(!s.hide.includes(k)), onclick: (e) => { // small and many, each on or off: not the kit's buttons
      const off = s.hide.includes(k);
      s.hide = off ? s.hide.filter((x) => x !== k) : [...s.hide, k];
      e.currentTarget.ariaPressed = String(off);
      draw();
    } }, icon(PROPERTY_ICON[label], 14), label))));
  if (place.team && place.kind === "list" && place.scope !== "deleted" && place.scope !== "triage") body.append(el("div", { className: "foot" }, ...viewButtons(s, () => shown?.close(false))));
  const shown = popover(displayButton, { label: "Display", className: "pj-display-panel", align: "end", body });
}

const teamHome = (id) => home?.teams.find((t) => t.id === id);
const viewNow = () => teamHome(place.team)?.views.find((v) => v.id === place.view);

// a list saved as a view; an open view saved again, shared or deleted
function viewButtons(s, close) {
  const v = viewNow();
  const b = (label, does, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick: () => { close(); does(); } });
  if (!v) return [b("Save view", () => saveView(s))];
  return [b("Save", () => sendView(s, v.name, v.mine, v.id)), v.mine ? b("Share with the team", () => sendView(s, v.name, false, v.id)) : null,
    b("Delete view", () => dropView(v), "quiet")].filter(Boolean);
}

function dropView(v) {
  const { team } = place;
  const t = teamHome(team);
  t.views = t.views.filter((x) => x.id !== v.id);
  const gone = ask({ do: "deleteView", team, id: v.id });
  moveTo({ kind: "list", team, scope: "" }, gone);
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

// the cycle whose issues a list shows
function cycleOf(p) {
  if (p.kind !== "list" || !p.scope?.startsWith("cycle") || !meta(p.team)) return null;
  return p.scope === "cycle" ? cycleNamed(meta(p.team), "current") : p.scope.slice(6);
}

// How a cycle goes, on a line above its issues: the ones beside it, its days,
// what is done, and who has how much, each a press from only theirs
function cycleHead(s) {
  const m = meta(place.team), id = cycleOf(place), all = [...m.cycles].sort((a, b) => a.number - b.number), at = all.findIndex((c) => c.id === id);
  const c = cycleAns.get(place.team)?.cycles.find((x) => x.id === id) ?? all[at];
  const box = el("div", { className: "pj-cycle-head", role: "group", ariaLabel: "How this cycle goes" });
  if (!c) return box;
  const to = (by, name, label) => el("c-iconbutton", { className: name, icon: "down", label, size: "small", disabled: !all[at + by], onclick: () => moveTo({ ...place, scope: `cycle:${all[at + by].id}` }) });
  const days = (a, b) => Math.round((new Date(`${b}T12:00`) - new Date(`${a}T12:00`)) / 864e5), today = cycleAns.get(place.team)?.today, n = (k) => `${k} ${k === 1 ? "day" : "days"}`;
  const left = !today ? "" : today > c.end ? "Ended" : today < c.start ? `Starts in ${n(days(today, c.start))}` : `${n(days(today, c.end) + 1)} left`;
  box.append(to(-1, "before", "The cycle before"), to(1, "after", "The cycle after"),
    el("span", { className: "dates" }, icon("calendar", 14), `${shortDate(c.start)} to ${shortDate(c.end)}`), el("span", { className: "left", text: left }));
  if (c.issues === undefined) return box;
  const list = filterTerms(s), only = list.findIndex((t) => t.key === "assignee");
  box.append(progress(c.done, c.issues), c.started ? sign("status-started", `${c.started} under way`, c.started) : "", c.carried ? sign("redo", `${c.carried} carried over`, c.carried) : "",
    el("span", { className: "who" }, ...(c.people ?? []).map(([who, done, has]) => {
      const name = who ? personName(m, who) : "No assignee", value = who ? name : "none", on = only >= 0 && !list[only].not && list[only].values.length === 1 && filters.has(list[only], value);
      return el("button", { type: "button", className: "pj-sym", ariaPressed: String(on), title: `${name}: ${done} of ${has} done`, ariaLabel: `${name}: ${done} of ${has} done`, // as every symbol of Projects (symbols.js)
        onclick: () => setFilter(s, on ? list.toSpliced(only, 1) : [...list.filter((t) => t.key !== "assignee"), filters.term({ key: "assignee", values: [value] })]) },
      who ? face(name) : icon("nobody", 16), el("span", { className: "n", text: `${done}/${has}` }));
    })));
  return box;
}

function drawList() {
  const s = shape();
  const ans = listNow();
  const triage = place.scope === "triage";
  const box = el("div", { className: "pj-listwrap" }, toolbar(s, triage));
  if (cycleOf(place)) box.append(cycleHead(s));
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

// what else is set on an issue, a symbol each: not what all in its group or on
// its page have
const GROUPED = { Status: "status", Priority: "priority", Assignee: "assignee", Project: "project", Milestone: "milestone", Cycle: "cycle" };
function rowSymbols(r, m, still) {
  return ["Labels", "Project", "Estimate", "Cycle", "Due date"].flatMap((name) => {
    const v = r[SYMBOLS[name].key];
    if (!SYMBOLS[name].word(m, v) || (GROUPED[name] && shape().group === GROUPED[name]) || (name === "Project" && place.kind === "project") || (name === "Cycle" && place.kind === "cycle")) return [];
    return [symbol(name, m, v, { still, words: "few", cls: `${name === "Due date" ? `due${isLate(r) ? " late" : ""}` : SYMBOLS[name].key}` })];
  });
}
// what a group or a column stands for, as its issues would show it
function groupMark(m, key, row = null) {
  const name = Object.keys(GROUPED).find((n) => GROUPED[n] === shape().group);
  if (m || !row) return m && name ? SYMBOLS[name].mark(m, name === "Priority" ? Number(key) : key || null) : null;
  // of several teams: as its first issue has it
  return ["Status", "Priority", "Assignee", "Project"].includes(name) ? SYMBOLS[name].mark(meta(row.team), row[SYMBOLS[name].key]) : null;
}
const isLate = (r) => r.due < dayFrom(0) && !["completed", "cancelled"].includes(statusOf(meta(r.team), r.status)?.kind);

// a symbol pressed in a row or on a card: its list, for all picked when the
// issue is one of them
function pressed(e, id) {
  const b = e.target.closest("button.pj-sym");
  if (!b) return false;
  pickSymbol(b.dataset.prop, selected.has(id) ? [...selected] : [id], id);
  return true;
}

// waits for an open issue that blocks it; which one is said on its page
const blockedMark = () => { const i = icon("blocked", 16); i.classList.add("pj-blocked"); return el("span", { className: "pj-blocked-mark", role: "img", ariaLabel: "Blocked", title: "Blocked by an open issue" }, i); };

// what is done with an issue in Triage, in its row and on its page
const TRIAGE = [["accept", "check", "Accept"], ["decline", "x", "Decline"], ["duplicate", "copy", "Duplicate"], ["snooze", "clock", "Snooze"]]; // the keys 1 to 4
const triageButtons = (r) => TRIAGE.map(([does, name, label], i) => el("c-iconbutton", { className: does, icon: name, label, keys: String(i + 1), size: "small", onclick: () => triageDo(r, does) }));

function rowEl(r, depth, triage) {
  const m = meta(r.team);
  const on = selected.has(r.id), still = Boolean(r.deleted || triage);
  const row = el("div", { className: `pj-row${on ? " picked" : ""}${r.clash ? " clash" : ""}`, role: "row", tabIndex: -1, dataset: { id: r.id }, ariaSelected: String(on), title: `${r.key} ${r.title}`,
    onclick: (e) => {
      if (pressed(e, r.id) || e.target.closest("button, c-button")) return;
      if (picks(e)) toggle(r.id, e.shiftKey); else openIssue(r.id);
    } },
  el("button", { type: "button", className: "pj-pick-box", tabIndex: -1, role: "checkbox", ariaChecked: String(on), ariaLabel: `Pick ${r.key}`, onclick: (e) => toggle(r.id, e.shiftKey) }, icon("check", 12)), // one in each of hundreds of rows: as little as can be
  symbol("Priority", m, r.priority, { words: "", still, cls: "prio" }),
  el("span", { className: "pj-cell key", text: r.key }),
  symbol("Status", m, r.status, { words: "", still, cls: "status" }),
  el("span", { className: "pj-cell title", style: depth ? `padding-left:${depth * 20}px` : undefined },
    depth ? el("span", { className: "pj-sub", text: "↳ " }) : null, el("span", { className: "t", text: r.title }),
    r.blocked ? blockedMark() : null, r.subs ? el("span", { className: "pj-subcount", text: `${r.subsDone}/${r.subs}` }) : null,
    r.carried ? sign("redo", "Carried over") : null,
    r.clash ? el("c-badge", { className: "pj-tag", tone: "amber", text: "Gets a new number" }) : null),
  el("span", { className: "pj-cell pj-syms" }, ...rowSymbols(r, m, still)),
  symbol("Assignee", m, r.assignee, { words: "", still, cls: "who" }));
  if (r.deleted) row.append(el("span", { className: "pj-cell acts" }, act("Restore", () => restoreIssues([r.id]))));
  if (triage) {
    row.append(el("span", { className: "pj-cell acts" },
      ...triageButtons(r)));
  }
  return row;
}

function drawRows(ans, triage) {
  const { group, hide } = shape();
  queueMicrotask(() => markCursor(false));
  const none = !ans.groups.some((g) => g.rows.length) && Boolean(shape().filter.trim()); // what an empty one offers
  return keptView("list", ans, `${group} ${hide} ${[...foldedHere()]} ${none}`, (had, used) => buildRows(ans, triage, had, used),
    place.kind === "mine" ? null : (v, ids) => renewRows(v, ids, triage)); // there a group wears its first issue's mark
}

// these issues' rows made anew where they stand, the hundreds of others not
// touched
function renewRows(v, ids, triage) {
  for (const old of v.node.querySelectorAll(".pj-row")) {
    const { id, g } = old.dataset;
    if (!ids.has(id)) continue;
    const depth = v.ans.groups.flatMap((x) => x.rows).find((x) => x[0] === id)?.[1] ?? 0;
    const row = rowFor(v.ans.rows[id], depth, triage, null, new Map());
    row.dataset.of = old.dataset.of;
    if (old.draggable) { row.draggable = true; row.dataset.g = g; }
    old.replaceWith(row);
    v.cards.delete(id); // made again at the next whole build
  }
}

// The groups of a list folded to their heads, by place and grouping: a press on
// the head, or T at one of its issues. Kept with how the list is shown; a saved
// view's until the app is locked
const foldedAt = new Map();
const foldsOf = (p) => { const here = `${placeKey(p)} `; return Object.fromEntries([...foldedAt].filter(([k, f]) => k.startsWith(here) && f.size).map(([k, f]) => [k.slice(here.length), [...f].sort()])); };
function foldedHere() {
  const k = `${placeKey()} ${shape().group}`;
  if (!foldedAt.has(k)) foldedAt.set(k, new Set());
  return foldedAt.get(k);
}
function fold(key) {
  const f = foldedHere(), at = shownRows[cursor];
  if (!f.delete(key)) f.add(key);
  draw();
  // the keyboard stays where it was, or at the head its issue went into
  cursor = Math.max(0, shownRows.indexOf(at));
  markCursor(false);
  [...root.querySelectorAll(".pj-list:not(.away) .pj-group")].find((h) => h.dataset.key === key)?.querySelector(".pj-fold")?.focus({ preventScroll: true });
}
// the group the keyboard is at: its head's, else its issue's
function foldHere() {
  const head = document.activeElement?.closest?.(".pj-group"), g = listNow()?.groups?.[head?.dataset.g ?? root.querySelector(".pj-list:not(.away) .pj-row.cursor")?.dataset.of];
  if (g && shape().group !== "none") fold(g.key);
}

// a list with none: its first issue is a press away, or, where a filter hides
// them, all of them are
function noIssues(m) {
  if (shape().filter.trim()) return el("c-empty", { quiet: true, title: "No issues match the filter", action: el("c-button", { label: "Clear filter", variant: "secondary", onclick: () => setFilter(shape(), []) }) });
  // somebody who just joined: the issues there are, a team's, are a press away
  const team = place.kind === "mine" && !place.scope && home?.teams[0];
  if (team) return el("c-empty", { quiet: true, title: "Nothing assigned to you", action: el("c-button", { label: `${team.name} issues`, variant: "secondary", onclick: () => moveTo({ kind: "list", team: team.id, scope: "" }) }) });
  const makes = ["list", "project"].includes(place.kind) && m && !["read", "comment"].includes(m.rung);
  return el("c-empty", { quiet: true, title: "No issues here", action: makes ? el("c-button", { label: "New issue", variant: "secondary", onclick: () => createIssue() }) : null });
}

function buildRows(ans, triage, had, used) {
  const list = el("div", { className: ["pj-list", ...(shape().hide ?? []).map((h) => `no-${h}`)].join(" "), role: "grid", ariaLabel: "Issues", ariaMultiselectable: "true" });
  const frag = document.createDocumentFragment();
  const m = meta(place.team);
  const drags = !triage && place.scope !== "deleted" && ["list", "project"].includes(place.kind);
  if (drags) dragRows(list, ans);
  list.style.setProperty("--key", Object.values(ans.rows).reduce((n, r) => Math.max(n, r.key?.length ?? 0), 4)); // the column of keys, as wide as they are
  for (const [gi, g] of ans.groups.entries()) {
    if (!g.rows.length && (g.key === "" || place.kind === "mine")) continue;
    // Triage has its own page: its empty column is not a group of the list
    if (!g.rows.length && !triage && m?.statuses.find((x) => x.id === g.key)?.kind === "triage") continue;
    const shut = shape().group !== "none" && foldedHere().has(g.key);
    if (shape().group !== "none") {
      frag.append(el("div", { className: `pj-group${g.over ? " over" : ""}`, role: "rowgroup", dataset: { g: gi, key: g.key }, onclick: (e) => { if (!e.target.closest(".pj-add")) fold(g.key); } },
        el("button", { type: "button", className: "pj-fold", ariaExpanded: String(!shut), ariaLabel: g.name || "Issues", title: `${shut ? "Unfold" : "Fold"} (T)` }, icon("down", 12)), // small, one to each group: not the kit's
        groupMark(m, g.key, ans.rows[g.rows[0]?.[0]]), el("span", { className: "name", text: g.name || "Issues" }), el("span", { className: "n", text: String(g.count) }),
        g.wip ? el("span", { className: "wip", text: `limit ${g.wip}` }) : null,
        place.team && place.scope !== "deleted" ? newIn(g) : null));
    }
    if (shut) continue;
    // fifty at a time: of a long list only what is near the view is laid out and painted
    const known = g.rows.filter(([id]) => ans.rows[id]);
    for (let i = 0; i < known.length; i += 50) {
      const part = known.slice(i, i + 50);
      shownRows.push(...part.map(([id]) => id));
      frag.append(el("div", { className: "rows-block", role: "presentation", style: `--rows:${part.length}` }, ...part.map(([id, depth]) => {
        const row = rowFor(ans.rows[id], depth, triage, had, used);
        row.dataset.of = gi;
        if (drags) { row.draggable = true; row.dataset.g = gi; }
        return row;
      })));
    }
  }
  if (!shownRows.length && !ans.groups.some((g) => g.rows.length && foldedHere().has(g.key))) frag.append(triage || place.scope === "deleted" ? el("div", { className: "pj-none", text: triage ? "Nothing to triage" : "No deleted issues" }) : noIssues(m));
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
  // the board of the same groups holds its own answer: gone to before the next
  // one, it has them where they were put
  const kept = lists.get(`${placeKey()} board`), board = kept?.board?.columns.every((c) => ans.groups.some((x) => x.key === c.key)) ? kept : null;
  if (board) movedCards(board.board, g.key, ids, g.rows, group === "label");
  for (const id of ids) {
    const { custom, ...own } = set;
    for (const r of new Set([ans.rows[id], board?.rows[id]])) if (r) Object.assign(r, own, "project" in own ? { milestone: null } : {});
  }
  whole = ++rev;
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

// at a group's heading or a column's: a new issue that belongs there
const newIn = (g) => el("button", { type: "button", className: "pj-add", ariaLabel: `New issue in ${g.name || "None"}`, title: "New issue", onclick: () => createIssue(groupDefaults(g)) }, icon("plus", 14));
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
    el("div", { className: "top" }, el("span", { className: "key" })), el("div", { className: "title" }), el("div", { className: "foot" }));
  const m = meta(r.team);
  const shown = [r.key, r.title, r.status, r.priority, r.labels, r.estimate, r.assignee, r.project, r.cycle, r.due, r.blocked, m?.version].join("\n");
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
  title.textContent = r.title;
  // what the column says already is not said again on each card
  if (shape().group !== "status") top.append(symbol("Status", m, r.status, { words: "", cls: "status" }));
  top.append(symbol("Assignee", m, r.assignee, { words: "", cls: "who" }));
  if (shape().group !== "priority") foot.append(symbol("Priority", m, r.priority, { words: "", cls: "prio" }));
  if (r.blocked) foot.append(blockedMark());
  foot.append(...rowSymbols(r, m, false));
  return card;
}

// The lists and boards last seen, each kept whole while nothing it shows has
// changed: going List then Board again puts the same page back, and draws
// nothing. `rev` counts what this page changed in the rows it holds
const VIEWS = 4;
const views = new Map(); // place and layout -> { ans, stamp, node, shown, picked, cards }
let rev = 0;
let whole = 0; // of those, the last that was not only the values of some issues
const changedAt = new Map(); // issue id -> the `rev` that last changed only its values
let held = null; // { spot, node }: a page of thousands of elements, put in its spot once, by draw(), when the rest is there

function keptView(kind, ans, looks, build, renew = null) {
  const k = `${placeKey()} ${kind}`;
  const stamp = [renew ? whole : rev, new Date().toDateString(), looks, ...[...metas.values()].map((m) => m.version)].join();
  const picked = [...selected].join();
  let v = views.get(k);
  if (v?.ans !== ans || v.stamp !== stamp) {
    shownRows = [];
    const cards = new Map(); // issue id -> { card, shown }: its card or row
    const node = build(v?.cards, cards);
    v = { ans, stamp, node, shown: shownRows, cards };
  } else {
    const ids = new Set([...changedAt].filter(([, at]) => at > v.rev).map(([id]) => id));
    if (renew && ids.size) renew(v, ids);
    if (v.picked !== picked) for (const r of v.node.querySelectorAll(".pj-card, .pj-row")) paintPicked(r);
  }
  v.rev = rev;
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

const drawBoard = (ans, s) => keptView("board", ans, s.group, (had, cards) => buildBoard(ans, s, had, cards));

function buildBoard(ans, s, had, used) {
  const b = ans.board;
  const wrap = el("div", { className: "pj-board", role: "region", ariaLabel: "Board",
    onclick: (e) => {
      const c = e.target.closest(".pj-card");
      if (!c || pressed(e, c.dataset.id)) return;
      if (picks(e)) toggle(c.dataset.id, e.shiftKey); else openIssue(c.dataset.id);
    },
    ondragstart: (e) => {
      const c = e.target.closest?.(".pj-card");
      if (!c) return;
      e.dataTransfer.setData("text/plain", c.dataset.id);
      e.dataTransfer.effectAllowed = "move";
      c.classList.add("dragging");
    },
    ondragend: (e) => e.target.closest?.(".pj-card")?.classList.remove("dragging") });
  const cols = b.columns, m = meta(place.team);
  // Triage has its own page: its empty column is not one of the board, as in the list
  const none = cols.findIndex((c, i) => s.group === "status" && m?.statuses.find((x) => x.id === c.key)?.kind === "triage" && b.lanes.every((l) => !l[2][i].length));
  const head = el("div", { className: "pj-cols" }, ...cols.filter((c, i) => i !== none).map((c) => el("div", { className: `pj-colhead${c.over ? " over" : ""}` },
    groupMark(m, c.key), el("span", { className: "name", text: c.name || "None" }), el("span", { className: "n", text: c.wip ? `${c.count} / ${c.wip}` : String(c.count) }), newIn(c))));
  wrap.append(head);
  for (const [, laneName, cells] of b.lanes) {
    const lane = el("div", { className: "pj-lane" });
    if (laneName) lane.append(el("div", { className: "pj-lanehead", text: laneName }));
    const row = el("div", { className: "pj-cols" });
    cells.forEach((ids, ci) => {
      if (ci === none) return;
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
    // the list of the same groups holds its own answer: gone to before the next
    // one, it has the card where it was put
    const list = lists.get(`${placeKey()} list`), to = list?.groups?.find((g) => g.key === col.key);
    if (to && field !== "label" && ans.board.columns.every((c) => list.groups.some((g) => g.key === c.key))) {
      moved(list.groups, to, [id], a);
      if (field === "status" && list.rows[id]) list.rows[id].status = col.key;
    }
    whole = ++rev;
    draw();
  }
  ask(a).then(() => refresh(), (err) => { fail(err); refresh(); });
}

// ---- picking and the keys ----

// a press that picks and does not open: with a key held, or, by touch, once
// one is picked (the first by its menu, held down)
const picks = (e) => e.shiftKey || e.metaKey || e.ctrlKey || (selected.size > 0 && matchMedia("(pointer: coarse)").matches);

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
  if (focus) { r.focus({ preventScroll: true }); inView(r); }
}

// scrolled only as far as it has to be, and clear of the picked issues' sheet
function inView(r) {
  const over = sheet.matches ? root.querySelector(":scope > .pj-picked") : null;
  r.style.scrollMarginBottom = over ? `${over.offsetHeight}px` : "";
  r.scrollIntoView({ block: "nearest" });
}

// the issues a key acts on: the picked ones, else the one under the cursor,
// else the open issue
function targets() {
  if (place.kind === "issue") return [place.id];
  if (selected.size) return [...selected];
  if (shownRows[cursor]) return [shownRows[cursor]];
  // a day's issue, or a name beside the Gantt chart
  const on = document.activeElement === document.body ? stopNow() : document.activeElement?.closest(STOPS);
  return on?.matches(".pj-day-issue, .pj-gt-name") && root.contains(on) ? [stopId(on)] : [];
}

// one property of what a key acts on; an issue whose row no list here has is read first
async function setByKey(name) {
  const ids = targets(), at = place;
  if (ids.length === 1 && !shownRow(ids[0])) {
    try { const v = await ask({ do: "issue", id: ids[0] }); issues.set(ids[0], v); metas.set(v.team.id, v.team); } catch (e) { fail(e); return; }
    if (place !== at || !root?.isConnected) return;
  }
  pickSymbol(name, ids);
}

const typing = (e) => {
  const t = e.target;
  return t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement || t?.isContentEditable;
};

function onKey(e) {
  // a key a popup took is not the page's too: Esc in one leaves the page
  if (!root?.isConnected || e.defaultPrevented) return;
  if (document.querySelector(".c-veil, .c-menu, .c-picker, .c-popover")) return;
  if (typing(e)) return;
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "z") { e.preventDefault(); undoLast(e.shiftKey); return; }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "a" && shownRows.length) { e.preventDefault(); selected = new Set(shownRows); draw(); return; }
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key === ".") { e.preventDefault(); copyKeys(); return; }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") { e.preventDefault(); copyBranch(); return; }
  if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "m") { e.preventDefault(); const ids = targets(); if (ids.length === 1) toTeam(ids[0]); return; }
  if (e.altKey && e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); stepRow(e.key === "ArrowUp" ? -1 : 1); return; }
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  // Caps Lock turns no key into another: with it on, Shift alone makes a capital
  const k = e.key.length === 1 && e.getModifierState?.("CapsLock") ? (e.shiftKey ? e.key.toUpperCase() : e.key.toLowerCase()) : e.key;
  // the inbox: the next one, opened beside it
  if (["ArrowDown", "ArrowUp"].includes(k) && !e.shiftKey && (place.kind === "inbox" || besideInbox()) && [...root.querySelectorAll(".pj-note-row")].some((n) => n.getClientRects().length)) { e.preventDefault(); onward(k === "ArrowDown" ? 1 : -1); return; }
  // projects, initiatives' projects, cycles, a calendar's and a chart's issues: up and down go from one to the next
  if (["ArrowDown", "ArrowUp", "j", "k"].includes(k) && !shownRows.length && stepAmong(k === "ArrowDown" || k === "j" ? 1 : -1)) { e.preventDefault(); return; }
  // the list's own keys: with no list they scroll, and Enter presses what it is on
  if (["ArrowDown", "ArrowUp", "Enter", "x", "X"].includes(k) && !shownRows.length) return;
  if (["ArrowLeft", "ArrowRight"].includes(k)) { if (stepAcross(k === "ArrowLeft" ? -1 : 1)) e.preventDefault(); return; }
  if (e.shiftKey && ["ArrowDown", "ArrowUp"].includes(k)) { e.preventDefault(); pickOn(k === "ArrowDown" ? 1 : -1); return; }
  if ([" ", "Enter"].includes(k) && e.target.closest?.("button, a, summary")) return;
  // with no list Space scrolls, as anywhere
  if (k === " ") { const at = shownRows[cursor]; if (place.kind !== "issue" && at && !at.startsWith("new-")) { e.preventDefault(); peek(); } return; }
  if (pendingG && Date.now() - pendingG < 1200) {
    pendingG = 0;
    const to = { i: { kind: "inbox" }, m: { kind: "mine" }, t: firstTeamPlace("triage"), r: { kind: "roadmap" } }[k.toLowerCase()];
    if (to) { e.preventDefault(); moveTo(to); }
    return;
  }
  const act = {
    c: () => createIssue(), j: () => onward(1), k: () => onward(-1), ArrowDown: () => step(1), ArrowUp: () => step(-1),
    x: () => { if (shownRows[cursor]) { toggle(shownRows[cursor], false); markCursor(); } }, X: () => shownRows[cursor] && toggle(shownRows[cursor], true),
    Enter: () => shownRows[cursor] && openIssue(shownRows[cursor]), Escape: () => back(),
    a: () => setByKey("Assignee"), i: () => toMe(targets()), s: () => setByKey("Status"),
    p: () => setByKey("Priority"), l: () => setByKey("Labels"), e: () => setByKey("Estimate"), D: () => setByKey("Due date"),
    m: () => addRelation(rowOf(targets()[0])), t: () => foldHere(), 1: () => triageKey(1), 2: () => triageKey(2), 3: () => triageKey(3), 4: () => triageKey(4), P: () => pickParent(rowOf(targets()[0])), H: () => { const ids = targets(); if (ids.length === 1) remind(ids[0]); },
    f: () => filterButton() && filterMenu(shape(listAt())), V: () => displayButton?.isConnected && openDisplay(), g: () => { pendingG = Date.now(); },
    ...(besideInbox() ? { u: () => inbox.does("unread"), h: () => inbox.does("snooze"), Backspace: () => inbox.does("archive") } : {}), "/": () => root.querySelector(".pj-filter")?.focus(), "?": () => keyList(),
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

// Shift with an arrow: the row at hand is picked and the next with it; back
// the way it came, the one left is picked no more
function pickOn(d) {
  const from = shownRows[cursor], to = shownRows[cursor + d];
  if (!selected.has(from)) { selected.add(from); anchor = from; }
  const at = shownRows.indexOf(anchor);
  if (to && selected.has(to) && at >= 0 && Math.abs(cursor + d - at) < Math.abs(cursor - at)) selected.delete(from);
  else if (to) selected.add(to);
  if (to) cursor += d;
  draw();
  markCursor();
}

// left or right on a board: the card as far down in the next column that has any
function stepAcross(d) {
  const card = root.querySelector(".pj-board:not(.away) .pj-card.cursor"), cell = card?.closest(".pj-cell-col");
  if (!cell) return false;
  const cards = (c) => [...c.querySelectorAll(".pj-card")], down = cards(cell).indexOf(card);
  let next = cell;
  do next = d < 0 ? next.previousElementSibling : next.nextElementSibling; while (next && !cards(next).length);
  if (!next) return true;
  cursor = shownRows.indexOf((cards(next)[down] ?? cards(next).at(-1)).dataset.id);
  markCursor();
  return true;
}

// the projects or cycles of a page without issues, the roadmap's names too, each a button of its own:
// Enter opens the one the keyboard is at
const STOPS = ".pj-project-row > .name, .pj-cycle, .pj-tl-name, .pj-day-issue";
const stopId = (e) => e?.closest("[data-id]")?.dataset.id;
let stopped = null; // the last one it was at: a menu closed or the page drawn again, it goes on from there
const stopNow = () => (stopped ? [...root.querySelectorAll(STOPS)].find((e) => stopId(e) === stopped) ?? null : null);
function stepAmong(d) {
  const all = [...root.querySelectorAll(`.pj-main :is(${STOPS})`)], row = document.activeElement?.closest(".pj-project-row"), on = row?.querySelector(".name") ?? document.activeElement, at = all.indexOf(all.includes(on) ? on : stopNow());
  if (!all.length) return false;
  const to = all[at < 0 ? 0 : Math.max(0, Math.min(all.length - 1, at + d))];
  to.focus({ preventScroll: true });
  stopped = stopId(to) ?? null;
  to.scrollIntoView({ block: "nearest" });
  return true;
}
// at the one it was at, when the page is drawn again or come back to
const stopAt = (id) => id && [...root.querySelectorAll(STOPS)].find((e) => stopId(e) === id)?.focus({ preventScroll: true });

// down or up: a row in a list, an issue on an issue's page
function onward(d) {
  if (place.kind === "inbox") { const [first] = inbox.issues(); if (first) openIssue(first); return; }
  if (place.kind !== "issue") { step(d); return; }
  const id = beside(d);
  if (id) moveTo({ ...place, id });
  if (besideInbox()) root.querySelector(".pj-note-row.on")?.scrollIntoView({ block: "nearest" });
}

function beside(d) {
  const list = trailNow(), at = list.indexOf(place.id);
  return at < 0 ? undefined : list[at + d];
}

function back() {
  if (selected.size) { selected = new Set(); draw(); return true; }
  const to = behind();
  if (to) moveTo(to);
  return Boolean(to);
}

// the page behind this one: every page that is not in the side column has one
function behind(p = place) {
  if (p.kind === "issue") return p.from ?? { kind: "mine" };
  if (p.kind === "project") return p.from ?? (home?.guest ? null : { kind: "projects", team: p.team });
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

// Space: the issue at hand looked at over the list, the ones beside it an
// arrow away, and the list still there behind it
function peek() {
  let id = null;
  const inside = el("div", { className: "pj-peek" });
  const show = async (to) => {
    id = to;
    const draw = () => {
      const v = issues.get(id), r = v?.issue ?? rowOf(id), m = v?.team ?? meta(r?.team);
      if (!r || !m) return;
      const set = Object.entries(SYMBOLS).filter(([name, p]) => p.word(m, r[p.key]) || name === "Status");
      p.el.querySelector("h2").textContent = p.el.ariaLabel = r.key;
      inside.replaceChildren(el("h3", { text: r.title }),
        el("div", { className: "pj-peek-props" }, ...set.map(([name, p]) => symbol(name, m, r[p.key], { still: true }))),
        !v ? el("div", { className: "pj-loading", ariaBusy: "true" }) : v.description?.trim() ? written(v.description, { open: openSite, people: m.people }) : "");
    };
    draw();
    // read before or not: another may have written since
    try { const v = await ask({ do: "issue", id: to }); if (!root?.isConnected) return; issues.set(to, v); metas.set(v.team.id, v.team); if (id === to && inside.isConnected) draw(); } catch (e) { if (inside.isConnected) { p.close(); fail(e); } }
  };
  const p = popup({ title: rowOf(shownRows[cursor])?.key ?? "", className: "pj-peeking", body: inside, foot: el("c-button", { label: "Open", onclick: () => { p.close(); openIssue(id); } }), onclose: () => { if (root?.isConnected) markCursor(); } });
  p.el.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
    if (e.key === " ") { e.preventDefault(); p.close(); }
    if (["ArrowDown", "ArrowUp"].includes(e.key)) {
      e.preventDefault();
      const next = Math.max(0, Math.min(shownRows.length - 1, cursor + (e.key === "ArrowDown" ? 1 : -1)));
      if (next === cursor || shownRows[next].startsWith("new-")) return;
      cursor = next; markCursor(false); show(shownRows[cursor]);
    }
  });
  show(shownRows[cursor]);
}

const KEYS = [
  ["C", "New issue"], ["↑ / ↓ or J / K", "Up / down, or the previous / next issue"], ["← / →", "The column beside, on a board"], ["Alt Shift ↑ / ↓", "Move the issue up / down"], ["X", "Pick"], ["Shift X", "Pick a range"], ["Shift ↑ / ↓", "Pick on from here"], ["Ctrl A", "Pick all"], ["1 2 3 4", "In triage: accept, decline, duplicate, snooze"], ["T", "Fold the group, or unfold it"], ["Enter", "Open"], ["Space", "Look at it from the list"], ["Esc", "Back"],
  ["S", "Status"], ["P", "Priority"], ["A", "Assign"], ["I", "Assign to me"], ["L", "Labels"], ["E", "Estimate"], ["Shift D", "Due date"], ["M", "Relation"], ["Shift P", "Parent issue"], ["Shift H", "Remind me"],
  ["Ctrl .", "Copy the key"], ["Ctrl B", "Copy branch name"], ["Ctrl Shift M", "Move to team"], ["Ctrl Z", "Undo"], ["Ctrl Shift Z", "Do again"], ["G then I", "Inbox"], ["G then M", "My issues"], ["G then T", "Triage"], ["G then R", "Roadmap"], ["Shift V", "Display"], ["U / H / Backspace", "In the inbox: unread / snooze / archive"], ["F", "Filter"], ["/", "Find in this list"], ["Ctrl K", "Find anything"], ["?", "These keys"],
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
  for (const id of ids) changedAt.set(id, rev);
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
  whole = ++rev;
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

// an issue just made, in the list it was made from until the app's answer
// has it with its number
function paintNew(r) {
  const s = shape();
  const ans = listNow();
  const here = place.kind === "project" ? r.project === place.project
    : place.kind === "list" && place.team === r.team && (!place.scope || (place.scope.startsWith("cycle:") && place.scope.slice(6) === r.cycle));
  if (!ans?.rows || !here || s.filter) return;
  ans.rows[r.id] = r;
  const key = s.group === "none" ? "" : String(r[s.group] ?? "");
  const g = ans.groups?.find((x) => x.key === key);
  if (g) { g.rows.push([r.id, 0]); g.count++; }
  const at = ans.board?.columns.findIndex((c) => c.key === key) ?? -1;
  if (at >= 0 && ans.board.lanes[0]) { ans.board.lanes[0][2][at].push(r.id); ans.board.columns[at].count++; }
  whole = ++rev;
  draw();
}

// many changed at once: said, with the way back. Gone at the next change,
// which would be the one its Undo takes back
let saidMany = null;
function sayMany(ids) {
  unsayMany();
  saidMany = ids.length > 1 ? toast(`${ids.length} issues changed`, "", () => undoLast()) : null;
}
function unsayMany() { saidMany?.then((close) => close?.()); saidMany = null; }

// given to the person, in each team as it names them
function toMe(ids) {
  const by = new Map();
  for (const id of ids) { const me = meIn(teamOf([id])); by.set(me, [...(by.get(me) ?? []), id]); }
  for (const [me, some] of by) setField(some, "assignee", me);
}

async function setField(ids, field, value) {
  if (!ids.length) return;
  unsayMany();
  // another project: the milestone was the last one's
  paint(ids, field === "project" ? { project: value, milestone: null } : { [field]: value });
  try {
    await ask({ do: "set", ids, field, value });
    sayMany(ids);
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
// `options`: what there is, a promise of it, or a function that finds it for
// what is typed
function picker(title, options, { multi = false, current = [], none = "", onpick }) {
  let all = Array.isArray(options) ? options : [];
  const input = el("input", { className: "pj-pick-find", placeholder: "Type to filter", ariaLabel: "Filter", autofocus: true });
  const list = el("div", { className: "pj-pick", role: "listbox", ariaMultiselectable: String(multi) });
  let at = 0;
  let shown = all;
  const chosen = new Set(current);
  const finds = typeof options === "function" ? options : null;
  let turn = 0, timer = 0;
  const fill = () => {
    const q = finds ? "" : input.value.toLowerCase();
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
  const find = async () => {
    const mine = ++turn;
    list.ariaBusy = "true";
    try {
      const got = await finds(input.value.trim());
      if (mine !== turn || !input.isConnected) return;
      all = got;
      at = 0;
      if (!all.length && none && !input.value.trim()) { p.close(); toast(none); return; }
      fill();
      if (!all.length) list.replaceChildren(el("div", { className: "pj-none", text: "Nothing found" }));
    } catch (e) { if (mine === turn && input.isConnected) { p.close(); fail(e); } }
    if (mine === turn) list.ariaBusy = "false";
  };
  input.addEventListener("input", () => { if (finds) { clearTimeout(timer); timer = setTimeout(find, 120); return; } at = 0; fill(); });
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { at = Math.min(shown.length - 1, at + 1); fill(); e.preventDefault(); }
    if (e.key === "ArrowUp") { at = Math.max(0, at - 1); fill(); e.preventDefault(); }
    if (e.key === "Enter" && shown[at]) { e.preventDefault(); choose(shown[at]); }
  });
  fill();
  const p = popup({ title, className: "pj-picker", body: el("div", {}, input, list) });
  if (finds) find();
  else if (!Array.isArray(options)) {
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

// Where a list for `what` opens: at its symbol in the issue's row or card, or
// in the properties, the picked issues' before any, or beside what the row
// shows. `row`: the issue whose symbol was pressed
function spot(ids, what, row) {
  const seen = (e) => (e?.getClientRects().length ? e : null);
  const own = (e) => seen([...(e?.querySelectorAll(`button.pj-sym[data-prop="${what}"]`) ?? [])].find(seen));
  // a list put away has the issue too (putAway)
  const line = [...root.querySelectorAll(`[data-id="${CSS.escape(row ?? ids[0])}"]`)].find((e) => seen(e) && !e.closest(".away"));
  return (!row && own(root.querySelector(":scope > .pj-picked")))
    || own(line) || seen(line?.querySelector(".pj-syms, .foot")) || line
    || own(root.querySelector(".pj-props")) || root.querySelector(".pj-title") || root;
}

// the kit's list, asked for as Projects opens
const openList = (anchor, opts) => import("../../kit/picker.js").then((m) => { if (root?.isConnected) m.picker(anchor(), { find: anchor, ...opts }); }, fail);

// one property of these issues, set from its list
function pickSymbol(name, ids, row) {
  const m = meta(teamOf(ids));
  if (!ids.length || !m) return;
  if (!settable(ids, name)) { toast(`${name} is each team's own: pick issues of one team to change it`); return; }
  if (name === "Estimate" && !m.scale.length) { toast("Estimates are off for this team"); return; }
  const p = SYMBOLS[name], { value: now, some } = common(ids, p.key, p.many);
  // people who are in the teams of all of them
  const teams = [...new Set(ids.map((id) => meta(shownRow(id)?.team)).filter(Boolean))];
  const of = name === "Assignee" && teams.length > 1 ? { ...m, people: m.people.filter((x) => teams.every((t) => t.people.some((y) => y.account === x.account))) } : m;
  const like = { ...shownRow(ids[0]), [p.key]: now };
  openList(() => spot(ids, name, row), { label: name, items: itemsOf(p, of, like), value: now, some, many: p.many, none: p.many ? "No labels" : undefined,
    onpick: (v, on) => {
      if (p.many) setLabel(ids, v, on);
      else if (v === OTHER_DAY) askDay(now ?? null, (d) => setField(ids, p.key, d));
      else setField(ids, p.key, v);
    } });
}

async function setLabel(ids, label, on) {
  unsayMany();
  paintRows(ids, (r) => { r.labels = on ? [...new Set([...(r.labels ?? []), label])] : (r.labels ?? []).filter((x) => x !== label); });
  try { await ask({ do: "label", ids, label, on }); sayMany(ids); } catch (e) { fail(e); }
  refresh();
}

// a day none of the near ones is
function askDay(now, then, title = "Due date") {
  const input = field("Date", { type: "date", value: now ?? "", autofocus: true });
  const set = () => { p.close(); then(input.value || null); };
  const p = popup({ title, className: "small", body: input, foot: el("c-button", { label: "Set", onclick: set }) });
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") set(); });
}

async function copied(text, said = text) {
  try { await navigator.clipboard.writeText(text); toast(`Copied ${said}`); } catch { fail("Could not copy"); }
}

async function copyBranch(id = targets()[0]) {
  if (!id) return;
  const v = issues.get(id) ?? await ask({ do: "issue", id }).catch(fail);
  if (v) copied(v.branch);
}

// one issue's key; of several, a list of them with their titles
function copyKeys(ids = targets()) {
  const rows = ids.map(shownRow).filter((r) => r?.key);
  if (rows.length === 1) copied(rows[0].key);
  else if (rows.length) copied(rows.map((r) => `- ${r.key} ${r.title}`).join("\n"), `${rows.length} issues`);
}

// New issue, filled in as this one is
async function copyIssue(id) {
  const v = issues.get(id) ?? await ask({ do: "issue", id }).catch(fail);
  if (!v || !root?.isConnected) return;
  metas.set(v.team.id, v.team);
  const { team, title, status, priority, assignee, labels, project, milestone, cycle, estimate, due, parent } = v.issue;
  const waits = v.team.statuses.find((s) => s.id === status)?.kind === "triage" || ["completed", "cancelled"].includes(statusOf(v.team, status)?.kind);
  createIssue({ team, title, description: v.description, status: waits ? null : status, priority, assignee, labels, project, milestone, cycle: v.issue.carried ? null : cycle, estimate, due, parent });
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
  if (place.kind === "list" && place.scope === "backlog") d.status = m.statuses.find((x) => x.kind === "backlog")?.id;
  if (!["list", "project"].includes(place.kind)) return d;
  const named = (list, v) => list.find((x) => x.name.toLowerCase() === v)?.id;
  for (const [, key, quoted, bare] of shape().filter.matchAll(/(?:^|\s)([a-z]+):(?:"([^"]*)"|([^\s",<>]+))(?=\s|$)/giu)) {
    const v = (quoted ?? bare).toLowerCase();
    const k = key.toLowerCase();
    if (k === "project") d.project ??= named(m.projects, v);
    if (k === "cycle") d.cycle ??= cycleNamed(m, v);
    if (["label", "labels", "l"].includes(k) && named(m.labels, v)) d.labels = [...(d.labels ?? []), named(m.labels, v)];
    if (["status", "state", "s"].includes(k)) d.status ??= named(m.statuses, v);
    if (["assignee", "assigned", "a"].includes(k)) d.assignee ??= v === "me" ? meIn(m.id) : m.people.find((p) => p.name.toLowerCase() === v)?.account;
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

// What New issue asks for beside an issue's own properties
const FORM = {
  Team: { key: "team", mark: () => icon("team", 16), word: (m) => m.name, items: () => home.teams.filter((t) => meta(t.id)).map((t) => ({ value: t.id, label: t.name, icon: "team" })) },
  Parent: { key: "parent", mark: () => icon("issue", 16), word: (m, v) => { const r = v && rowOf(v); return r ? `${r.key} ${r.title}` : v ? "An issue" : ""; },
    items: (m) => others({ team: m.id }).then((all) => [{ value: null, label: "No parent", icon: "minus" }, ...all]) },
  Template: { key: "template", mark: () => icon("copy", 16), word: (m, v) => m.issueTemplates?.find((t) => t.id === v)?.name ?? "",
    items: (m) => m.issueTemplates.map((t) => ({ value: t.id, label: t.name, icon: "copy" })) },
};
const NEW_ISSUE = ["Team", "Status", "Priority", "Assignee", "Labels", "Project", "Milestone", "Cycle", "Estimate", "Due date", "Parent", "Template"];
const IN_TEMPLATE = ["Status", "Priority", "Assignee", "Labels", "Project", "Milestone", "Estimate"];

// `given`: what it starts with beside the place's own. `tpl`: a template of
// the team's is made or changed in the same form, `tpl.save` given what it holds
function createIssue(given = {}, tpl = null) {
  // (an issue typed and not made yet, by the issue it was to be under)
  const here = tpl ? {} : fromHere(), half = `new ${given.parent ?? ""}`;
  // what was typed and not made is there again, as it was left
  const kept = tpl || given.title ? null : draftOf(half);
  const start = { ...(kept ?? (!given.team || given.team === here.team ? { ...here, ...given } : given)) };
  if (kept && !meta(start.team)) start.team = here.team; // the team it was begun in is gone
  if (!meta(start.team)) { newTeam(); return; }
  const d = { labels: [] };
  for (const k of ["team", "status", "priority", "assignee", "project", "milestone", "cycle", "estimate", "due", "parent", "template"]) d[k] = start[k] ?? null;
  d.labels = [...(start.labels ?? [])];
  const titleIn = el("input", { className: "pj-in-title", placeholder: "Issue title", ariaLabel: "Title", autofocus: !tpl, maxLength: 500, value: start.title ?? "" });
  const desc = longText({ cls: "pj-in-desc", value: start.description ?? "", hint: "Add a description, or press / for commands", label: "Description", open: openSite, fail, people: () => meta(d.team)?.people ?? [], team: () => d.team,
    onchange: () => { typed = true; keep(); } });
  const nameIn = tpl ? field("Template name", { value: tpl.name ?? "", autofocus: true }) : null;

  // what this team has too stays as it was, by itself or by its name
  const fit = (before) => {
    const m = meta(d.team);
    const same = (list, was) => m[list].find((x) => x.id === was) ?? m[list].find((x) => x.name === before?.[list].find((y) => y.id === was)?.name);
    const has = (list, id) => (m[list].some((x) => x.id === id) ? id : null);
    d.status = (same("statuses", d.status) ?? m.statuses.find((x) => x.kind === "unstarted") ?? m.statuses[0])?.id;
    d.assignee = m.people.some((p) => p.account === d.assignee && p.kind !== "guest") ? d.assignee : null;
    d.labels = [...new Set(d.labels.map((l) => same("labels", l)?.id).filter(Boolean))];
    d.project = has("projects", d.project) ?? m.milestones.find((x) => x.id === d.milestone)?.project ?? null;
    d.milestone = m.milestones.find((x) => x.id === d.milestone && x.project === d.project)?.id ?? null;
    d.cycle = has("cycles", d.cycle);
    d.estimate = m.scale.some((x) => x.value === d.estimate) ? d.estimate : null;
  };
  // what a template holds goes in; what it leaves open stays as it was
  const fromTemplate = (t) => {
    if (t.title) titleIn.value = t.title;
    if (t.description) { desc.value = t.description; }
    for (const k of ["status", "priority", "assignee", "estimate"]) d[k] = t[k] || d[k];
    if (t.project) { d.project = t.project; d.milestone = t.milestone ?? null; }
    d.labels = [...new Set([...d.labels, ...(t.labels ?? [])])];
  };
  const take = (name, v, on) => {
    const k = (FORM[name] ?? SYMBOLS[name]).key, before = meta(d.team);
    if (name === "Labels") d.labels = on ? [...d.labels, v] : d.labels.filter((x) => x !== v);
    else d[k] = v;
    if (name === "Team") { d.parent = d.template = null; fit(before); }
    if (name === "Project") d.milestone = null;
    if (name === "Template") fromTemplate(before.issueTemplates.find((t) => t.id === v));
    show();
    keep();
  };
  const names = tpl ? IN_TEMPLATE : NEW_ISSUE;
  const asked = new Map(names.map((name) => {
    const p = FORM[name] ?? SYMBOLS[name];
    const b = symbol(name, meta(d.team), d[p.key], { p, onclick: () => {
      const m = meta(d.team);
      openList(() => b, { label: name, items: FORM[name] ? p.items(m) : itemsOf(p, m, d), value: d[p.key], many: p.many, none: `No ${name.toLowerCase()}`,
        onpick: (v, on) => (v === OTHER_DAY ? askDay(d.due, (day) => take(name, day)) : take(name, v, on)) });
    } });
    return [name, b];
  }));
  // a property there is nothing to pick for is not asked
  const some = { Team: () => home.teams.filter((t) => meta(t.id)).length > 1, Labels: (m) => m.labels.length, Project: (m) => m.projects.length, Milestone: (m) => m.milestones.some((x) => x.project === d.project),
    Cycle: (m) => m.cycles.length, Estimate: (m) => m.scale.length, Template: (m) => m.issueTemplates?.length };
  const show = () => {
    const m = meta(d.team);
    for (const [name, b] of asked) {
      const p = FORM[name] ?? SYMBOLS[name];
      dress(b, name, m, d[p.key], { p });
      b.hidden = some[name] ? !some[name](m) : false;
    }
  };
  // kept as it is typed: closing the window, or a slip of the mouse, loses
  // none. What a template filled in and nobody touched is not typed
  let typed = Boolean(kept);
  const keep = () => {
    if (tpl || !typed) return;
    draft(half, titleIn.value.trim() || desc.value.trim() ? { ...d, labels: [...d.labels], title: titleIn.value, description: desc.value } : null);
  };
  fit();
  show();
  const make = async (again) => {
    const title = titleIn.value.trim(), description = desc.value;
    if (tpl) {
      const name = nameIn.value.trim();
      if (!name) { nameIn.focus(); return; }
      p.close();
      const { status, priority, assignee, project, milestone, estimate, labels } = d;
      tpl.save(name, { title, description, status, priority: priority ?? 0, assignee, project, milestone, estimate, labels });
      return;
    }
    if (!title) { titleIn.focus(); return; }
    const { template, ...set } = d;
    const a = { do: "create", title, description, ...Object.fromEntries(Object.entries(set).map(([k, v]) => [k, v ?? undefined])), priority: d.priority ?? 0, labels: [...d.labels] };
    // in the list at once and the popup away, saved behind; refused: what
    // they wrote is in a popup again
    const on = sendDraft(half, { ...d, labels: [...d.labels], title, description });
    if (again) { titleIn.value = ""; desc.value = ""; titleIn.focus(); } else p.close();
    paintNew({ ...set, id: `new-${++made}`, key: "", title, priority: a.priority, labels: a.labels });
    try {
      const { id, key } = await ask(a);
      on.sent();
      const said = toast(`${key} made`, "", [["Open", () => { said.then((close) => close?.()); p.close(); openIssue(id); }]]);
    } catch (e) {
      on.back();
      fail(e);
      p.close();
      createIssue(a);
    }
    refresh();
  };
  const p = popup({ title: tpl ? (tpl.remove ? "Template" : "New template") : given.parent ? "New sub-issue" : "New issue", className: "pj-create",
    body: el("div", { className: "pj-create-body", onkeydown: (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); make(false); } } },
      nameIn, titleIn, desc.el, el("div", { className: "pj-create-syms", role: "group", ariaLabel: "Properties" }, ...asked.values())),
    foot: (tpl ? [tpl.remove ? el("c-button", { label: "Delete", variant: "danger", onclick: () => { p.close(); tpl.remove(); } }) : null, el("c-button", { label: "Save", onclick: () => make(false) })]
      : [kept ? el("c-button", { className: "pj-discard", label: "Discard", variant: "quiet", onclick: () => { draft(half, null); p.close(); } }) : null, el("c-button", { label: "Create and another", variant: "secondary", onclick: () => make(true) }), el("c-button", { label: "Create", onclick: () => make(false) })]).filter(Boolean) });
  titleIn.addEventListener("input", () => { typed = true; keep(); });
  titleIn.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) { e.preventDefault(); make(false); } });
}

async function shareTeam(team, space) {
  const { id } = await ask({ do: "moveTeam", team, space });
  await loadHome();
  moveTo({ kind: "settings", team: id });
}

function newTeam(was = {}) {
  const name = field("Name", { value: was.name ?? "", autofocus: true });
  const prefix = field("Prefix", { value: was.prefix ?? "", placeholder: "ENG", mono: true });
  // asked only where there is a family or an organisation to share it with
  const others = spaceList().filter((s) => !s.id || s.sections.includes("files"));
  const at = was.space ?? currentSpace()?.id ?? "";
  const where = others.length > 1 ? el("c-select", { label: "Who sees it", options: others.map((s) => ({ value: s.id ?? "", label: s.id ? `Everyone in ${s.title}` : "Only you" })), value: others.some((s) => (s.id ?? "") === at) ? at : "" }) : null;
  let typed = Boolean(was.prefix);
  name.addEventListener("input", () => { if (!typed) prefix.value = name.value.replace(/[^a-z0-9]/giu, "").slice(0, 3).toUpperCase(); });
  prefix.addEventListener("input", () => { typed = true; });
  const make = async () => {
    const team = { name: name.value.trim(), prefix: prefix.value.trim(), ...(where?.value ? { space: where.value } : {}) };
    if (!team.name) { name.focus(); return; }
    p.close();
    try {
      const r = await ask({ do: "newTeam", ...team });
      await loadHome();
      moveTo({ kind: "list", team: r.id, scope: "" });
    } catch (e) { fail(e); newTeam(team); }
  };
  const p = popup({ title: "New team", className: "small", body: el("div", { className: "pj-form" }, name, prefix, where),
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
  .then((ans) => Object.values(ans.rows).filter((x) => x.id !== r.id).map((x) => ({ value: x.id, label: `${x.key} ${x.title}`, mark: statusMark(x.kind), row: x })));

// 1 to 4: at the issue the keyboard is at, or the open one, where its buttons are
function triageKey(n) {
  if (place.kind === "issue") root.querySelector(`.pj-gone .${TRIAGE[n - 1][0]} button`)?.click();
  else if (place.scope === "triage" && shownRows[cursor]) triageDo(rowOf(shownRows[cursor]), TRIAGE[n - 1][0]);
}

function triageDo(r, action) {
  if (action === "accept") {
    const m = meta(r.team);
    picker("Accept to", m.statuses.filter((s) => s.kind !== "triage").map((s) => ({ value: s.id, label: s.name, mark: markOfStatus(m, s) })), {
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
    whole = ++rev;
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
  // an issue in two groups is read once
  if (place.kind !== "issue") trail = [...new Set(shownRows)].filter((x) => !x.startsWith("new-"));
  moveTo({ kind: "issue", id, from });
}

// one property in the issue's side column: its name, and its value as a
// button that opens the picker
function prop(label, value, onclick, key) {
  return el("div", { className: "pj-prop", dataset: { name: label } }, el("span", { className: "k", text: label }),
    el("button", { type: "button", className: "v", onclick, title: key ? `${label} (${key})` : label }, value));
}

// Sub-issues written where they stand under their parent: Enter makes one and
// the next is begun, pasted lines make one each, Esc or leaving it empty ends
// it. What is written stays while the page is drawn again
let adding = null; // { id, text, at }: the issue they go under, the title begun and the caret in it, null while it is elsewhere
const lines = (text) => text.split(/\r?\n/u).map((l) => l.replace(/^\s*(?:[-*+]|\d+[.)])?\s*(?:\[[ xX]\]\s*)?/u, "").replace(/\s+/gu, " ").trim().slice(0, 500)).filter(Boolean).slice(0, 50);
function writeSub(v) {
  const r = v.issue, m = v.team, here = adding;
  const end = () => { if (adding === here) { adding = null; draw(); } };
  // hand-made: a line of the list, as an issue's title is written in New issue
  const input = el("input", { className: "pj-sub-in", ariaLabel: "New sub-issue", placeholder: "Sub-issue title", value: here.text, maxLength: 500,
    oninput: () => { here.text = input.value; },
    onpaste: (e) => {
      const many = lines(e.clipboardData.getData("text/plain"));
      if (many.length > 1) { e.preventDefault(); make(many); }
    },
    // a moment later: drawn again, the one that is there now has the focus
    onblur: () => setTimeout(() => { if (!input.isConnected || row.contains(document.activeElement)) return; here.at = null; if (!input.value.trim()) end(); }, 0),
    onfocus: () => { here.at = input.selectionStart; },
    onkeydown: (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape") { e.preventDefault(); end(); root.querySelector(".pj-kids .pj-addline button")?.focus(); }
      if (e.key === "Enter") { e.preventDefault(); const [title] = lines(input.value); if (title) make([title]); }
    } });
  const make = async (titles) => {
    here.text = ""; here.at = 0;
    const status = m.statuses.find((s) => s.kind === "unstarted") ?? m.statuses[0], set = { team: m.id, parent: r.id, project: r.project ?? undefined, status: status?.id };
    for (const title of titles) v.subs.push({ ...set, id: `new-${++made}`, key: "", title, priority: 0, labels: [], kind: status?.kind });
    draw();
    let done = 0;
    try {
      for (const title of titles) { await ask({ do: "create", title, priority: 0, labels: [], ...set }); done++; }
      if (titles.length > 1) toast(`${titles.length} sub-issues made`);
    } catch (e) { fail(e); if (adding === here && !here.text) here.text = titles.slice(done).join(", "); } // what was not made is still to be read
    // its number and what is left are shown without taking the next title from under the hand
    if (adding !== here || here.at === null) { refresh(); return; }
    try { issues.set(r.id, await ask({ do: "issue", id: r.id })); } catch (e) { fail(e); }
    if (place.kind === "issue" && place.id === r.id && root?.isConnected) draw();
  };
  const row = el("div", { className: "pj-sub-new" }, icon("plus", 14), input,
    el("c-iconbutton", { className: "pj-sub-more", icon: "sliders", label: "With its properties", size: "small", onclick: () => { adding = null; draw(); createIssue({ team: m.id, parent: r.id, project: r.project, ...(here.text.trim() ? { title: here.text.trim() } : {}) }); } }));
  const old = root?.querySelector(".pj-sub-in"), at = old && old === document.activeElement ? old.selectionStart : here.at;
  if (at !== null) queueMicrotask(() => { if (input.isConnected) { input.focus({ preventScroll: true }); input.setSelectionRange(Math.min(at, input.value.length), Math.min(at, input.value.length)); } });
  return row;
}

function drawIssue() {
  const v = issues.get(place.id);
  const wrap = el("article", { className: "pj-issue" });
  if (!v) { wrap.append(el("div", { className: "pj-issue-head" }, backTo()), el("div", { className: "pj-loading", ariaBusy: "true" })); return wrap; }
  const r = v.issue;
  const m = v.team;
  metas.set(m.id, m);
  const ids = [r.id];
  // a property: its symbol and what it is, or its name while it is not set
  const line = (name, more) => el("div", { className: "pj-prop sym", dataset: { name } },
    symbol(name, m, r[SYMBOLS[name].key], { words: "always", onclick: () => pickSymbol(name, ids) }), more ?? null);
  const titleIn = growing(el("textarea", { className: "pj-issue-title", value: r.title, ariaLabel: "Title", maxLength: 500, rows: 1,
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); e.target.blur(); } if (e.key === "Escape") { e.target.value = r.title; e.target.blur(); } },
    onblur: (e) => { const t = e.target.value.replace(/\s+/gu, " ").trim(); if (t && t !== r.title) setField(ids, "title", t); } }));
  const desc = description({ text: v.description, open: openSite, fail, people: () => m.people, team: () => m.id, save: (text) => { v.description = text; return ask({ do: "set", ids, field: "description", value: text }).catch(fail); } });
  const bar = el("aside", { className: "pj-props", ariaLabel: "Properties" },
    line("Status"), line("Priority"), line("Assignee"), line("Labels"), m.scale.length ? line("Estimate") : null,
    line("Cycle", r.carried ? sign("redo", "Carried over") : null),
    line("Project"), milestonesOf(ids).length ? line("Milestone") : null, line("Due date"),
    v.reminder ? el("div", { className: "pj-prop sym", dataset: { name: "Reminder" } }, symbol("Reminder", m, v.reminder, { p: REMINDER, words: "always", cls: "pj-remind", onclick: () => remind(r.id) })) : null,
    ...ex.issueProps(v, prop, ids),
    el("div", { className: "pj-prop" }, el("span", { className: "k", text: "Created" }), el("span", { className: "plain", text: v.came ? `${v.came.name}, ${when(v.came.at)}` : `${v.creatorName}, ${when(r.created)}` })),
    // (where the person cannot follow it)
    v.went ? el("div", { className: "pj-prop" }, el("span", { className: "k", text: "Moved" }), el("span", { className: "plain", text: "To a team you are not in" })) : null);
  const list = trailNow(), at = list.indexOf(place.id);
  const to = (d, label, key) => el("c-iconbutton", { icon: "down", className: d < 0 ? "before" : "", label: `${label} (${key})`, size: "small", disabled: !beside(d), onclick: () => onward(d) });
  const head = el("div", { className: "pj-issue-head" },
    backTo(),
    at >= 0 && list.length > 1 ? el("span", { className: "pj-walk", role: "group", ariaLabel: "Issues of the list" }, to(-1, "Previous issue", "K"), to(1, "Next issue", "J"), el("span", { className: "n", text: `${at + 1} of ${list.length}` })) : null,
    el("span", { className: "pj-crumb" }, el("span", { className: "of", text: `${m.name} › ` }), el("span", { className: "key", text: r.key })),
    v.parentIssue ? act(`Sub-issue of ${v.parentIssue.key} ${v.parentIssue.title}`, () => openIssue(v.parentIssue.id), { cls: "pj-parent" }) : null,
    starButton("issue", r.id, m.id, `${r.key} ${r.title}`),
    el("c-iconbutton", { className: "pj-branch", icon: "branch", label: `Copy branch name ${v.branch} (Ctrl B)`, size: "small", onclick: () => copyBranch() }),
    ...links.issueButtons(r.id),
    r.deleted ? null : el("c-iconbutton", { className: "pj-issue-more", icon: "more", label: "More", size: "small", onclick: (e) => pageMenu(e.currentTarget, r) }));
  const notes = [];
  if (r.deleted) notes.push(el("div", { className: "pj-gone" }, el("c-notice", { text: "This issue is deleted" }), act("Restore", () => restoreIssues(ids))));
  if (r.triage) notes.push(el("div", { className: "pj-gone" }, el("c-notice", { text: "In triage: someone with Write accepts it before it is planned." }), ...(["write", "manage", "owner"].includes(m.rung) ? triageButtons(r) : [])));
  if (r.clash) notes.push(el("c-notice", { text: `Another issue made at the same time is ${r.key} too. This one gets a new number once the device it was made on syncs; ${r.key} will still find it.` }));
  if (r.was?.length) notes.push(el("p", { className: "pj-was", text: `Was ${r.was.join(", ")}. The old number still finds it.` }));
  if (v.declineReason) notes.push(el("c-notice", { text: `Declined: ${v.declineReason}` }));
  notes.push(...ex.issueNotes(v));
  const subs = el("section", { className: "pj-subs pj-kids", style: `--key:${Math.max(4, ...v.subs.map((s) => s.key?.length ?? 0))}` }, el("h3", { text: `Sub-issues${v.subs.length ? ` · ${v.subs.filter((s) => s.kind === "completed").length}/${v.subs.length}` : ""}` }),
    ...v.subs.map((s) => rowEl(s, 0, false)),
    adding?.id === r.id ? writeSub(v) : addLine("Add sub-issue", () => { adding = { id: r.id, text: "", at: 0 }; draw(); }));
  const rels = el("section", { className: "pj-rels" }, el("h3", { text: "Relations" }),
    ...v.relations.map((x) => el("div", { className: "pj-rel" },
      el("span", { className: "kind", text: relWord(x) }),
      el("button", { type: "button", className: "pj-link", title: `${x.key ?? ""} ${x.title ?? ""}`, onclick: () => openIssue(x.other) }, x.status ? markOfStatus(m, statusOf(m, x.status)) : null, el("span", { className: "key", text: x.key ?? "" }), el("span", { className: "t", text: x.title ?? "" })),
      el("button", { type: "button", className: "pj-x", ariaLabel: "Remove relation", onclick: () => {
        v.relations = v.relations.filter((y) => y !== x);
        draw();
        behindPage(ask({ do: "unrelate", issue: r.id, id: x.id }));
      } }, icon("x", 12)))),
    addLine("Add relation", () => addRelation(r, v)));
  wrap.append(head, el("div", { className: "pj-issue-cols" },
    el("div", { className: "pj-issue-main" }, titleIn, ...notes, desc, links.issueSection(r.id, m.id), subs, rels, ex.issueTime(v), drawThread(v)), bar));
  return wrap;
}

function relWord(x) {
  const w = { blocks: ["Blocks", "Blocked by"], relates: ["Related to", "Related to"], duplicates: ["Duplicates", "Duplicated by"], follows: ["Follows", "Followed by"] }[x.kind];
  return x.outgoing ? w[0] : w[1];
}

// an issue that exists becomes the parent of this one, or none is
function pickParent(r, v = issues.get(r?.id)) {
  if (!r || r.deleted) return;
  const under = new Set(v?.subs.map((x) => x.id));
  const list = others(r).then((all) => [...(r.parent ? [{ value: null, label: "No parent" }] : []), ...all.filter((o) => !under.has(o.value) && o.value !== r.parent)]);
  picker(`${r.key} is a sub-issue of`, list, { none: "No other open issue in this team", onpick: async (to) => {
    const p = (await list).find((o) => o.value === to)?.row;
    if (v) v.parentIssue = p ? { id: p.id, key: p.key, title: p.title } : null;
    setField([r.id], "parent", to);
  } });
}

const RELATIONS = [["blocks", "Blocks", "warn"], ["blockedBy", "Blocked by", "blocked"], ["relates", "Related to", "link"], ["duplicates", "Duplicates", "copy"], ["follows", "Follows", "arrow"], ["parent", "Sub-issue of", "branch"]];
function addRelation(r, v = issues.get(r?.id)) {
  if (!r || r.deleted) return;
  openList(() => root.querySelector(".pj-rels .pj-addline") ?? root.querySelector(`.pj-row[data-id="${r.id}"], .pj-card[data-id="${r.id}"]`) ?? root, { label: "Relation", items: RELATIONS.map(([value, label, ic], i) => ({ value, label, icon: ic, key: String(i + 1) })),
    onpick: (what) => {
      if (what === "parent") { pickParent(r, v); return; }
      const list = others(r), back = what === "blockedBy", kind = back ? "blocks" : what;
      picker(`${r.key}: ${RELATIONS.find((x) => x[0] === what)[1]}`, list, { none: "No other open issue in this team",
        onpick: async (to) => {
          const { key, title: name, status } = (await list).find((o) => o.value === to).row;
          v?.relations.push({ id: "new", kind, outgoing: !back, other: to, key, title: name, status });
          draw();
          behindPage(ask({ do: "relate", from: back ? to : r.id, to: back ? r.id : to, kind }));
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

// what changed, as the property itself looks; anything else by its symbol
const FIELD_ICON = { estimate: "estimate", cycle: "cycle", due: "calendar", milestone: "milestone", parent: "issue", accepted: "check", declineReason: "x", snoozed: "clock", archived: "box" };
function activityMark(a, m) {
  if (a.field.startsWith("label:")) return dot(m.labels.find((x) => x.id === a.field.slice(6))?.color ?? "var(--ink-off)");
  if (a.field === "status" || a.field === "priority" || (a.field === "assignee" && a.to)) return SYMBOLS[a.field[0].toUpperCase() + a.field.slice(1)].mark(m, a.to);
  if (a.field === "assignee") return icon("nobody", 16);
  if (a.field === "project") return SYMBOLS.Project.mark(m, a.to);
  if (a.field === "deleted") return icon(a.to ? "trash" : "undo", 16);
  return icon(FIELD_ICON[a.field] ?? "pen", 16);
}

// what in Git moved an issue: a pull request by name and with the way to it,
// for those who read its repository
function movedBy(g) {
  if (!g.pull) return g.on === "branch" ? "a pushed branch" : "a linked pull request";
  const [owner, ...name] = g.repoName.split("/");
  return link(gitTo.pull(owner, name.join("/"), g.pull), { title: g.title ?? "", ongo: (e) => { e.stopPropagation(); go("git", { to: e.detail }); } }, `${g.repoName}#${g.pull}`);
}

// a comment's text in a field where it stood; it stays there when it could not be
// saved; `where`: the issue, or the update it answers
function editComment(where, m, c, item) {
  const box = longText({ cls: "pj-comment-in", label: "Edit comment", hint: "Press / for commands", value: c.text, open: openSite, fail, people: () => m.people, team: () => m.id });
  const save = async () => {
    const text = box.value.trim();
    if (!text) return;
    const was = c.text;
    Object.assign(c, { text, edited: true });
    draw();
    try { await ask({ do: "editComment", ...where, id: c.id, text }); } catch (e) {
      // refused: what they wrote is in the field again
      fail(e);
      c.text = was;
      draw();
      const again = root?.querySelector(`.pj-comment[data-id="${c.id}"]`);
      if (again) editComment(where, m, { ...c, text }, again);
      return;
    }
    refresh();
  };
  box.el.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); }
    if (e.key === "Escape") { e.stopPropagation(); draw(); }
  });
  item.querySelector(".pj-written").replaceWith(el("div", { className: "pj-comment-box" }, box.el,
    el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => draw() }), el("c-button", { label: "Save", size: "small", onclick: save })));
  box.focus();
}

// a comment not sent yet is kept as "say <issue>", an answer as "say <issue> <comment>"
const unfolded = new Set(); // settled threads that are being read
const answering = new Set(); // comments and updates an answer is being written to

// one more emoji on a comment, or taken back; shown at once. `of`: what it is
// said on, `{ issue }` or `{ update }`
function react(v, c, emoji, of = { issue: v.issue.id }) {
  c.reactions ??= [];
  const has = c.reactions.find((r) => r.emoji === emoji), on = !has?.mine, me = personName(v.team, meIn(v.team.id));
  const was = c.reactions;
  c.reactions = has ? was.map((r) => (r === has ? { emoji, mine: on, names: on ? [...r.names, me] : r.names.filter((n) => n !== me) } : r)).filter((r) => r.names.length)
    : [...was, { emoji, mine: true, names: [me] }];
  draw();
  ask({ do: "react", ...of, id: c.id, emoji, on }).then(refresh, (e) => { c.reactions = was; draw(); fail(e); });
}

// how a text begins, in one line without its marks
const firstWords = (text) => text.replace(/!?\[([^\]]*)\]\([^)]*\)/gu, "$1").replace(/[*_`#>~]/gu, "").split("\n").map((l) => l.trim()).find(Boolean)?.slice(0, 200) ?? "";

// a thread is settled and folds to a line, or is open again; shown at once
function settleThread(v, c) {
  const was = c.resolved, on = !was;
  c.resolved = on ? personName(v.team, meIn(v.team.id)) : null;
  unfolded.delete(c.id);
  if (on) answering.delete(c.id);
  draw();
  ask({ do: "resolve", issue: v.issue.id, id: c.id, on }).then(refresh, (e) => { c.resolved = was; draw(); fail(e); });
}

// used last, for the picker: this window's only
const EMOJI = ["👍", "❤️", "🎉", "😄", "👀", "🚀", "✅", "🙏"];
let gave = EMOJI;
async function chooseReaction(v, c, of) {
  const { pickEmoji } = await import("../../shared/emoji/picker.js");
  // (drawn anew since, or gone)
  const find = () => root?.querySelector(`:is(.pj-comment, .pj-update)[data-id="${c.id}"] > .who .pj-react`);
  if (find()) await pickEmoji({ anchor: find(), find, used: () => gave, what: "Reaction", choose: (e) => { if (!e) return; gave = [e, ...gave.filter((x) => x !== e)].slice(0, 18); react(v, c, e, of); } });
}
const reactions = (v, c, of) => (c.reactions?.length ? el("div", { className: "pj-reacts", role: "group", ariaLabel: "Reactions" }, ...c.reactions.map((r) =>
  // (an emoji and a count, pressed or not: no control of the kit is one)
  el("button", { type: "button", ariaPressed: String(r.mine), title: r.names.join(", "), ariaLabel: `${r.emoji} ${r.names.join(", ")}`, onclick: () => react(v, c, r.emoji, of) }, el("span", { text: r.emoji }), el("span", { text: String(r.names.length) })))) : null);
// an update not posted yet is kept as "update <project>", a change of one not saved as "update <update>"

function drawThread(v) {
  const m = v.team;
  const items = [
    ...(v.came ? [{ at: v.issue.created, el: el("li", { className: "pj-act-line" }, el("span", { className: "mark", ariaHidden: "true" }, icon("arrow", 14)), el("span", {}, el("strong", { text: v.creatorName }), ` moved it here from ${v.came.key} `, el("time", { text: when(v.issue.created) }))) }] : []),
    ...v.activity.map((a) => ({ at: a.at, el: el("li", { className: "pj-act-line" }, el("span", { className: "mark", ariaHidden: "true" }, activityMark(a, m)), el("span", {}, el("strong", { text: a.name }), ` ${activityWords(a, m)}`, a.git ? movedBy(a.git) : null, " ", el("time", { text: when(a.at) }))) })),
    ...v.comments.filter((c) => !c.to).map((c) => ({ at: c.at, el: one(c, v.comments.filter((a) => a.to === c.id)) })),
  ].sort((a, b) => a.at - b.at);
  return el("section", { className: "pj-thread" }, el("h3", { text: "Activity" }), el("ol", {}, ...items.map((i) => i.el)), writeComment(v));

  function one(c, answers = null) {
    const saved = c.id !== "new" && !c.deleted, done = Boolean(answers && c.resolved && !c.deleted);
    if (done && !news?.shown && [c, ...answers].some((a) => isNew(v.issue.id, a))) unfolded.add(c.id);
    const shut = done && !unfolded.has(c.id);
    const fold = () => { if (shut) unfolded.add(c.id); else unfolded.delete(c.id); draw(); };
    return el("li", { className: `pj-comment${done ? " done" : ""}${isNew(v.issue.id, c) ? " new" : ""}`, dataset: { id: c.id } },
      // (written by another in the team it came from: on the word of who moved it)
      el("div", { className: "who" }, face(c.copied ?? c.name), el("strong", { text: c.copied ?? c.name }), c.copied ? el("span", { className: "copied", text: `copied by ${c.name}` }) : null, el("time", { text: when(c.at) }), c.edited ? el("span", { className: "edited", text: "edited" }) : null,
        shut ? el("span", { className: "first", text: firstWords(c.text) }) : null,
        el("span", { className: "acts" }, done ? el("c-iconbutton", { className: `pj-unfold${shut ? "" : " open"}`, icon: "down", label: shut ? "Show thread" : "Hide thread", size: "small", onclick: fold }) : null,
        saved && answers ? el("c-iconbutton", { className: "pj-settle", icon: "check", pressed: done, label: done ? "Resolved: open again" : "Resolve thread", size: "small", onclick: () => settleThread(v, c) }) : null,
        saved && !shut ? el("c-iconbutton", { className: "pj-react", icon: "smile", label: "React", size: "small", onclick: () => chooseReaction(v, c).catch(fail) }) : null,
        saved && answers && !shut ? el("c-iconbutton", { className: "pj-answer", icon: "reply", label: "Reply", size: "small", onclick: () => { answering.add(c.id); draw(); root.querySelector(`.pj-comment[data-id="${c.id}"] .pj-comment-box .etext`)?.text.me.focus(); } }) : null,
        c.mine && !c.deleted && !c.copied && !shut ? el("c-iconbutton", { className: "pj-edit", icon: "pen", label: "Edit", size: "small", onclick: (e) => editComment({ issue: v.issue.id }, m, c, e.target.closest(".pj-comment")) }) : null,
        c.mine && !c.deleted && !shut ? el("c-iconbutton", { className: "pj-drop-it", icon: "trash", label: "Delete comment", size: "small", onclick: () => { c.deleted = true; draw(); behindPage(ask({ do: "deleteComment", issue: v.issue.id, id: c.id })); } }) : null)),
      done ? el("p", { className: "settled" }, icon("status-done", 14), el("span", { text: `Resolved by ${c.resolved}${shut && answers.length ? ` · ${answers.length} ${answers.length === 1 ? "reply" : "replies"}` : ""}` })) : null,
      ...(shut ? [] : [c.deleted ? el("p", { className: "gone", text: "Comment deleted" }) : written(c.text, { open: openSite, people: m.people }),
      c.deleted ? null : reactions(v, c),
      answers?.length ? el("ol", { className: "pj-answers" }, ...answers.map((a) => one(a))) : null,
      answers && answering.has(c.id) ? writeComment(v, c.id) : null]));
  }
}

// a comment not sent yet, or with `to` an answer to one
function writeComment(v, to = null) {
  const m = v.team;
  return writeSaid(m, to ? `say ${v.issue.id} ${to}` : `say ${v.issue.id}`, to, (t) => {
    const first = to && v.comments.find((c) => c.id === to);
    if (first) first.resolved = null; // answered, it is open again
    v.comments.push({ id: "new", text: t, by: meIn(m.id), name: personName(m, meIn(m.id)), at: Math.floor(Date.now() / 1000), mine: true, to, reactions: [] });
    return { do: "comment", id: v.issue.id, text: t, ...(to ? { to } : {}) };
  });
}

// the field for it: `half` is what its words are kept under until they are
// sent, `put` shows them as sent and says what to ask
function writeSaid(m, half, to, put) {
  const shut = () => { answering.delete(to); draft(half, null); draw(); };
  // half a comment stays while the page is drawn again around it
  const box = longText({ cls: "pj-comment-in", hint: `${to ? "Leave a reply" : "Leave a comment"}, or press / for commands`, label: to ? "Reply" : "Comment", value: draftOf(half) ?? "", open: openSite, fail, people: () => m.people, team: () => m.id,
    onchange: (text) => draft(half, text.trim() ? text : null) });
  const send = async () => {
    const t = box.value.trim();
    if (!t) return;
    const say = put(t);
    const on = sendDraft(half, t);
    answering.delete(to);
    draw();
    try { await ask(say); on.sent(); } catch (e) {
      // refused: what they wrote is in the field again
      fail(e);
      on.back();
      if (to) answering.add(to);
    }
    refresh();
  };
  box.el.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); send(); }
    if (to && e.key === "Escape" && !box.value.trim()) { e.stopPropagation(); shut(); } });
  return el("div", { className: "pj-comment-box framed" }, box.el, el("div", { className: "foot" },
    to ? el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: shut }) : null, el("c-button", { label: to ? "Reply" : "Comment", size: "small", onclick: send })));
}

// ---- projects, the roadmap, cycles ----

function progress(done, n) {
  const pct = n ? Math.round(done / n * 100) : 0;
  return el("span", { className: "pj-progress", title: `${done} of ${n} done` }, el("span", { className: "bar" }, el("span", { className: "fill", style: `width:${pct}%` })), el("span", { className: "n", text: `${pct}%` }));
}

const STATE_TONE = { started: "amber", completed: "green" };

const healthBadge = (h) => el("span", { className: "pj-health" }, healthMark(h), el("span", { text: HEALTH_WORD[h] }));

// a project as the lists of them show it; `from`: where Back leads
// a project among others: its properties are symbols, each opening its list,
// and the rest of the row opens the project
const HEALTH = { mark: (m, h) => healthMark(h), word: (m, h) => HEALTH_WORD[h] ?? "" };
function projectRow(p, from) {
  const m = meta(p.team), open = () => { if (p.id !== "new") moveTo({ kind: "project", team: p.team, project: p.id, from }); };
  const sym = (name, words) => (m ? symbol(name, m, p[PROJECT_SYMBOLS[name].key], { p: { ...PROJECT_SYMBOLS[name], short: null }, words, still: p.id === "new",
    onclick: () => pickForProject(name, p, m, () => root.querySelector(`.pj-project-row[data-id="${p.id}"] [data-prop="${name}"]`)) }) : el("span"));
  return el("div", { className: "pj-project-row", dataset: { id: p.id }, onclick: (e) => { if (!e.target.closest(".pj-sym")) open(); } },
    sym("State", ""), el("button", { type: "button", className: "name" }, icon(projectIcon(p), 16), el("span", { text: p.name })), // hundreds in a list: not the kit's
    p.health ? symbol("Health", m, p.health, { p: HEALTH, still: true }) : el("span"),
    progress(p.done, p.issues), sym("Target", "set"), sym("Lead", ""));
}

function drawProjects() {
  const m = meta(place.team);
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: `${teamHome(place.team)?.name ?? ""} · Projects` }),
    el("c-button", { className: "pj-make alone", label: "New project", icon: "plus", size: "tiny", onclick: () => newProject() })));
  if (!m) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const rows = (roadmapAns?.projects ?? []).filter((p) => p.team === place.team);
  const known = m?.projects ?? [];
  const list = el("div", { className: "pj-projects" });
  // by how far they are, the ones under way first; a group folds to its head
  const at = `${placeKey()} state`, shut = foldedAt.get(at) ?? foldedAt.set(at, new Set()).get(at);
  for (const state of ["started", "planned", "paused", "completed", "cancelled"]) {
    const of = known.filter((p) => (p.state ?? "planned") === state);
    if (!of.length) continue;
    const flip = () => { if (!shut.delete(state)) shut.add(state); draw(); root.querySelector(`.pj-group[data-key="${state}"] .pj-fold`)?.focus({ preventScroll: true }); };
    list.append(el("div", { className: "pj-group", dataset: { key: state }, onclick: flip },
      el("button", { type: "button", className: "pj-fold", ariaExpanded: String(!shut.has(state)), ariaLabel: STATE_WORD[state], title: shut.has(state) ? "Unfold" : "Fold" }, icon("down", 12)), // as a list's groups
      PROJECT_SYMBOLS.State.mark(m, state), el("span", { className: "name", text: STATE_WORD[state] }), el("span", { className: "n", text: String(of.length) })));
    if (!shut.has(state)) for (const p of of) list.append(projectRow({ ...(rows.find((x) => x.id === p.id) ?? { ...p, issues: 0, done: 0 }), ...p, team: place.team }));
  }
  if (!known.length) list.append(el("c-empty", { quiet: true, title: "No projects yet", action: el("c-button", { label: "New project", variant: "secondary", onclick: () => newProject() }) }));
  if (!roadmapAns) ask({ do: "roadmap" }).then((a) => { roadmapAns = a; if (place.kind === "projects") draw(); }, fail);
  box.append(list);
  return box;
}

function newProject(was = {}) {
  const team = was.team ?? place.team;
  const d = { lead: meIn(team), start: null, target: null, template: null, ...was, members: [] };
  const saved = meta(team)?.projectTemplates ?? [];
  const name = el("input", { className: "pj-in-title", placeholder: "Project name", ariaLabel: "Name", autofocus: true, maxLength: 200, value: was.name ?? "", onkeydown: (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); make(); } } });
  const syms = ["Lead", "Start", "Target"].map((prop) => {
    const x = PROJECT_SYMBOLS[prop], take = (v) => { d[x.key] = v; dress(b, prop, meta(team), v, { p: x, words: "always" }); };
    const b = symbol(prop, meta(team), d[x.key], { p: x, words: "always", onclick: () => openList(() => b, { label: prop, items: itemsOf(x, meta(team), d), value: d[x.key],
      onpick: (v) => (v === OTHER_DAY ? askDay(d[x.key], take, prop) : take(v)) }) });
    return b;
  });
  if (saved.length) {
    const x = { ...FORM.Template, word: (m, v) => saved.find((t) => t.id === v)?.name ?? "" };
    const b = symbol("Template", meta(team), d.template, { p: x, words: "always", onclick: () => openList(() => b, { label: "Template", value: d.template,
      items: [{ value: null, label: "No template", icon: "minus" }, ...saved.map((t) => ({ value: t.id, label: t.name, icon: projectIcon(t) }))],
      onpick: (v) => { d.template = v; dress(b, "Template", meta(team), v, { p: x, words: "always" }); } }) });
    syms.push(b);
  }
  const p = popup({ title: "New project", className: "small", body: el("div", { className: "pj-create-body" }, name, el("div", { className: "pj-create-syms", role: "group", ariaLabel: "Properties" }, ...syms)),
    foot: el("c-button", { label: "Create project", onclick: () => make() }) });
  async function make() {
      const made_ = { team, name: name.value.trim(), lead: d.lead, start: d.start ?? "", target: d.target ?? "", ...(d.template ? { template: d.template } : {}) };
      if (!made_.name) { name.focus(); return; }
      p.close();
      const m = meta(team);
      m?.projects.push({ id: "new", state: "planned", ...made_ });
      draw();
      try {
        const r = await ask({ do: "newProject", ...made_, lead: d.lead ?? undefined });
        roadmapAns = null;
        moveTo({ kind: "project", team, project: r.id });
      } catch (e) {
        if (m) m.projects = m.projects.filter((x) => x.id !== "new");
        draw();
        fail(e);
        newProject(made_);
      }
  }
}

// A project's page, read from the top like a document: its icon and name, what
// it is in a line, its properties, what is kept with it, its text, milestones,
// updates and issues
function drawProject() {
  const v = projectAns.get(place.project);
  const box = el("div", { className: "pj-project" });
  if (!v) { box.append(el("div", { className: "pj-bar" }, backTo()), el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const p = v.project, m = v.team;
  metas.set(m.id, m);
  const more = el("c-iconbutton", { className: "pj-project-more", icon: "more", label: "More", size: "small", onclick: () => {
    import("../../kit/menu.js").then(({ menu }) => menu(more, [...(place.kind === "project" && !["read", "comment"].includes(m.rung) ? [{ label: "Save as template", onpick: () => settings.projectTemplate(m, { project: p }).then((name) => { toast(`${name} saved as a template`); refresh(); }) }] : []), { label: "Delete project", danger: true, onpick: () => deleteProject(p, m.id) }], { label: "Project" }), fail);
  } });
  const bar = el("div", { className: "pj-bar" }, backTo(), el("span", { className: "pj-crumb", text: m.name }), starButton("project", p.id, m.id, p.name), links.projectFollow(p.id),
    more,
    el("c-iconbutton", { className: "pj-make", label: "New issue in this project", icon: "plus", variant: "edge", size: "small", onclick: () => createIssue({ team: m.id, project: p.id }) }));
  const syms = Object.entries(PROJECT_SYMBOLS).map(([name, x]) => symbol(name, m, p[x.key], { p: x, words: "always", onclick: () => pickForProject(name, p, m, () => root.querySelector(`.pj-doc-syms [data-prop="${name}"]`)) }));
  // how it goes, as its last update says: said anew by writing the next
  const last = v.updates[0], goes = last ? symbol("Health", m, last.health, { p: HEALTH, words: "always", onclick: () => root.querySelector(".pj-update-new .txt")?.focus() }) : null;
  if (goes) { goes.ariaHasPopup = null; goes.title = `${goes.title}, ${when(last.at)}`; }
  const head = el("header", { className: "pj-doc-head" },
    el("c-iconbutton", { className: "pj-project-icon", icon: projectIcon(p), label: "Icon", size: "large", variant: "edge", onclick: () => pickProjectIcon(p) }),
    inPlace("h1", { cls: "pj-title", text: p.name, label: "Name", needed: true, save: (t) => setProject("name", t) }),
    inPlace("p", { cls: "pj-summary", text: p.summary ?? "", label: "Summary", hint: "Add a short summary", save: (t) => setProject("summary", t) }),
    el("div", { className: "pj-doc-syms", role: "group", ariaLabel: "Properties" }, ...syms, guestsButton(p, m, { ask, fail, draw: () => { if (place.kind === "project") draw(); } }), goes, progress(p.done, p.issues)));
  const desc = description({ text: p.description, cls: "pj-project-desc", open: openSite, fail, team: () => m.id, save: (text) => {
    p.description = text;
    return ask({ do: "setProject", id: p.id, field: "description", value: text }).then(refresh, fail);
  } });
  const miles = el("section", { className: "pj-miles" }, el("h2", { text: "Milestones" }),
    ...v.milestones.map((x) => el("button", { type: "button", className: "pj-mile", title: "Change milestone", onclick: () => { if (x.id !== "new") addMilestone(v, x); } },
      icon("milestone", 16), el("span", { className: "name", text: x.name }), el("span", { className: "date", text: x.date ? shortDate(x.date) : "" }), progress(x.done, x.issues))),
    addLine("Add milestone", () => addMilestone(v)));
  const ups = el("section", { className: "pj-updates" }, el("h2", { text: "Updates" }), writeUpdate(v),
    ...v.updates.map((u) => oneUpdate(v, u)));
  const s = shape(), ans = listNow();
  const issuesBox = el("section", { className: "pj-project-issues" }, el("div", { className: "pj-project-issues-head" }, el("h2", { text: "Issues" }), displayFor(s)),
    ans ? drawRows(ans, false) : el("div", { className: "pj-loading" }));
  if (!ans) loadList().then(() => { if (place.kind === "project") draw(); }, fail);
  box.append(bar, el("div", { className: "pj-doc" },
    el("div", { className: "pj-doc-cols" }, el("div", { className: "pj-doc-main" }, head, links.projectSection(p.id, m.id), desc, ups), miles), issuesBox));
  return box;
}

// one of a project's properties, set from its list
function pickForProject(name, p, m, at) {
  const x = PROJECT_SYMBOLS[name];
  openList(() => at() ?? root, { label: name, items: itemsOf(x, m, p), value: p[x.key] ?? (x.many ? [] : null), many: x.many,
    onpick: (to, on) => {
      if (x.many) setProject(`member:${to}`, on, p.id);
      else if (to === OTHER_DAY) askDay(p[x.key], (d) => setProject(x.key, d, p.id), name);
      else setProject(x.key, to, p.id);
    } });
}

// an update as it stands, with its answers under it
function oneUpdate(v, u) {
  const m = v.team, saved = u.id !== "new", small = (cls, name, label, onclick) => el("c-iconbutton", { className: cls, icon: name, label, size: "small", onclick });
  const drop = (from, x, a) => { from.splice(from.indexOf(x), 1); draw(); behindPage(ask({ ...a, id: x.id })); };
  const who = (x, ...acts) => el("div", { className: "who" }, x.health ? healthBadge(x.health) : null, face(x.name), el("strong", { text: x.name }), el("time", { text: when(x.at) }), x.edited ? el("span", { className: "edited", text: "edited" }) : null,
    el("span", { className: "gap" }), ...acts);
  const of = { update: u.id }, says = !["read"].includes(m.rung), smile = (x) => (says && x.id !== "new" ? small("pj-react", "smile", "Add a reaction", () => chooseReaction(v, x, of).catch(fail)) : null);
  const answer = (c) => el("li", { className: "pj-comment", dataset: { id: c.id } },
    who(c, smile(c), ...(c.mine && c.id !== "new" ? [small("pj-edit", "pen", "Edit", (e) => editComment({ update: u.id }, m, c, e.target.closest(".pj-comment"))), small("pj-drop-it", "trash", "Delete comment", () => drop(u.answers, c, { do: "deleteComment", update: u.id }))] : [])),
    written(c.text, { open: openSite, people: m.people }), reactions(v, c, of));
  return el("article", { className: "pj-update", dataset: { id: u.id } },
    who(u, smile(u), ...(saved ? [small("pj-answer", "reply", "Reply", () => { answering.add(u.id); draw(); root.querySelector(`.pj-update[data-id="${u.id}"] > .pj-comment-box .etext`)?.text.me.focus(); }),
      u.mine ? small("pj-edit", "pen", "Edit", () => { draft(`update ${u.id}`, { health: u.health, text: u.text }); draw(); root.querySelector(`.pj-update[data-id="${u.id}"] .pj-update-new .etext`)?.text.me.focus(); }) : null,
      u.mine || ["manage", "owner"].includes(m.rung) ? small("pj-drop-it", "trash", "Delete update", () => drop(v.updates, u, { do: "deleteUpdate" })) : null] : [])),
    u.mine && draftOf(`update ${u.id}`) ? writeUpdate(v, u) : written(u.text, { open: openSite, people: m.people }),
    reactions(v, u, of),
    u.answers?.length ? el("ol", { className: "pj-answers" }, ...u.answers.map(answer)) : null,
    answering.has(u.id) ? writeSaid(m, `say ${u.id}`, u.id, (t) => {
      (u.answers ??= []).push({ id: "new", text: t, name: personName(m, meIn(m.id)), at: Math.floor(Date.now() / 1000), mine: true });
      return { do: "answerUpdate", id: u.id, text: t };
    }) : null);
}

// an update written on the page itself, or with `u` that one changed where it
// stands: what is not posted yet stays while the page is drawn again, and comes
// back when it could not be saved
function writeUpdate(v, u = null) {
  const id = u?.id ?? v.project.id, key = `update ${id}`, half = draftOf(key) ?? { health: v.updates[0]?.health ?? "onTrack", text: "" };
  const keep = (x) => { Object.assign(half, x); draft(key, half); }, shut = () => { draft(key, null); draw(); };
  const here = u ? `.pj-update[data-id="${id}"] .pj-update-new` : ".pj-updates > .pj-update-new";
  const text = longText({ cls: "pj-comment-in", hint: "Write an update, or press / for commands", label: u ? "Edit update" : "Update", value: half.text, open: openSite, fail, team: () => v.team.id, onchange: (words) => keep({ text: words }) });
  const health = symbol("Health", v.team, half.health, { p: HEALTH, onclick: () => openList(() => (health.isConnected ? health : root.querySelector(`${here} [data-prop=Health]`)), { label: "Health", value: half.health,
    items: Object.entries(HEALTH_WORD).map(([value, label], n) => ({ value, label, key: String(n + 1), mark: () => healthMark(value) })), onpick: (h) => { keep({ health: h }); draw(); } }) });
  const post = async () => {
    const said = { health: half.health, text: text.value.trim() };
    if (!said.text) { text.focus(); return; }
    const was = u ? { ...u } : null;
    const on = sendDraft(key, said);
    if (u) Object.assign(u, said, { edited: true });
    else v.updates.unshift({ id: "new", ...said, mine: true, name: personName(v.team, meIn(v.team.id)), at: Math.floor(Date.now() / 1000) });
    draw();
    try { await ask(u ? { do: "editUpdate", id, ...said } : { do: "postUpdate", project: id, ...said }); on.sent(); } catch (e) {
      fail(e);
      if (u) Object.assign(u, was);
      on.back();
    }
    refresh();
  };
  text.el.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); post(); } if (u && e.key === "Escape") { e.stopPropagation(); shut(); } });
  return el("div", { className: "pj-update-new" }, text.el, el("div", { className: "foot" }, health, el("span", { className: "gap" }),
    u ? el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: shut }) : null, el("c-button", { label: u ? "Save" : "Post", size: "small", onclick: post })));
}

function pickProjectIcon(p) {
  const at = projectIcon(p);
  const pp = popup({ title: "Icon", className: "small", body: el("div", { className: "pj-icons" }, ...PROJECT_ICONS.map((n) =>
    el("c-iconbutton", { icon: n, label: n, size: "large", variant: "edge", pressed: n === at, onclick: () => { pp.close(); setProject("icon", n); } }))) });
}

async function setProject(field_, value, id = place.project) {
  const who = field_.startsWith("member:") ? field_.slice(7) : null;
  // wherever it is shown
  for (const p of [projectAns.get(id)?.project, roadmapAns?.projects.find((x) => x.id === id), ...[...metas.values()].map((m) => m.projects.find((x) => x.id === id))].filter(Boolean)) {
    if (who === null) p[field_] = value;
    else if (p.members) p.members = value ? [...new Set([...p.members, who])] : p.members.filter((y) => y !== who);
  }
  draw();
  try { await ask({ do: "setProject", id, field: field_, value }); } catch (e) { fail(e); }
  if (!["initiatives", "projects"].includes(place.kind)) roadmapAns = null;
  refresh();
}

// its issues stay, in no project; undone, it has them again
function deleteProject(p, team) {
  const m = metas.get(team);
  if (m) m.projects = m.projects.filter((x) => x.id !== p.id);
  const gone = ask({ do: "setProject", id: p.id, field: "deleted" });
  roadmapAns = null;
  moveTo(place.from ?? { kind: "projects", team }, gone);
  gone.then(() => toast(`${p.name} deleted`, "", () => undoLast()), () => {}); // behindPage says what went wrong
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

function drawRoadmap() {
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: "Roadmap" })));
  if (!roadmapAns) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  const items = roadmapAns.projects.map((p) => ({ id: p.id, group: p.teamName, label: p.name, start: p.start, end: p.target, done: p.issues ? p.done / p.issues : 0,
    tone: p.health ?? p.state, mark: () => [icon(projectIcon(p), 16), el("span", { className: "t", text: p.name }), p.health ? healthMark(p.health) : null], open: () => moveTo({ kind: "project", team: p.team, project: p.id, from: { kind: "roadmap" } }),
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

// a cycle that has been, is under way or is to come
function cycleMark(c) {
  const i = statusMark(c.past ? "completed" : c.current ? "started" : "unstarted");
  return el("span", { className: "mark", role: "img", ariaLabel: c.past ? "Ended" : c.current ? "Current" : "Upcoming", title: c.past ? "Ended" : c.current ? "Current" : "Upcoming" }, i);
}

function drawCycles() {
  const m = meta(place.team);
  const v = cycleAns.get(place.team);
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: `${teamHome(place.team)?.name ?? ""} · Cycles` })));
  if (m && !m.cycleWeeks) {
    let first = m.cycleStart ?? thisMonday();
    const weeks = choice("Cycle length", 2, CYCLE_LENGTHS.slice(1)), start = dayChoice("First cycle starts", first, askDay, (d) => { first = d; }, { word: "Starts " });
    box.append(el("div", { className: "pj-first" }, el("h2", { text: "Cycles are off" }), el("div", { className: "pj-create-syms", role: "group", ariaLabel: "Cycles" }, weeks, start),
      el("c-button", { label: "Turn on cycles", onclick: async () => {
        const { team } = place;
        m.cycleWeeks = Number(weeks.value);
        draw();
        try {
          await ask({ do: "setTeam", team, field: "cycleStart", value: first });
          await ask({ do: "setTeam", team, field: "cycleWeeks", value: Number(weeks.value) });
        } catch (e) { fail(e); m.cycleWeeks = 0; draw(); }
        refresh();
      } })));
    return box;
  }
  if (!v) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  box.append(el("div", { className: "pj-cycles" }, ...v.cycles.map((c) => el("button", { type: "button", className: `pj-cycle${c.current ? " now" : ""}${c.past ? " past" : ""}`, dataset: { id: c.id },
    onclick: () => moveTo({ kind: "list", team: place.team, scope: `cycle:${c.id}` }) },
  cycleMark(c), el("span", { className: "name" }, el("span", { text: `Cycle ${c.number}` }), c.carried ? sign("redo", `${c.carried} carried over`, c.carried) : null),
  el("span", { className: "dates" }, icon("calendar", 14), el("span", { text: `${shortDate(c.start)} to ${shortDate(c.end)}` })), progress(c.done, c.issues)))));
  return box;
}

// ---- search and the command menu ----

// issues and projects opened since the app was unlocked, the latest first
let recent = [];
function visited(p) {
  if (!["issue", "project"].includes(p.kind)) return;
  recent = [{ kind: p.kind, id: p.id, team: p.team, project: p.project }, ...recent.filter((x) => x.id !== p.id || x.project !== p.project)].slice(0, 9);
}

const foundIssue = (r) => ({ label: `${r.key} ${r.title}`, mark: () => markOfStatus(meta(r.team), statusOf(meta(r.team), r.status)), run: () => openIssue(r.id) });
const foundProject = (p, t) => ({ label: p.name, sub: t.name, mark: () => icon(projectIcon(p), 16), run: () => moveTo({ kind: "project", team: t.id, project: p.id, from: place.kind === "issue" ? place.from : place }) });

function openSearch(text) {
  if (!document.querySelector(".c-veil")) find(text ?? "", true);
}

// Ctrl K: Find, in place of a menu that is open; pressed again, gone. A popup
// being filled in stays
function commandMenu() {
  const over = document.querySelector(".c-veil");
  if (over) { if (over.querySelector(".pj-find")) over.querySelector(".c-popup-x").click(); return; }
  if (!document.querySelector(".c-menu, .c-picker, .c-popover")) { find("", false); return; }
  import("../../kit/layer.js").then((m) => { m.closeAll(); if (root?.isConnected) find("", false); }, fail);
}

const PROPERTY_ICON = { Status: "status-started", Priority: "priority-high", Assignee: "person", Labels: "label", Estimate: "estimate", "Due date": "calendar", Cycle: "cycle", Project: "repo", Milestone: "milestone" };
// all that can be done and gone to from here, with the key of what has one
function find(text, first) {
  const ids = targets(), teams = home?.teams ?? [], open = place.kind === "project" ? projectAns.get(place.project) : null;
  const c = (label, run, hint, ic = "arrow") => ({ label, run, hint, mark: () => icon(ic, 16) });
  const to = (label, p, hint, ic) => c(`Go to ${label}`, () => moveTo(p), hint, ic);
  const these = ids.length ? [...issueActions(ids).map(([label, run, hint]) => c(`Set ${label.toLowerCase()}`, run, hint, PROPERTY_ICON[label])), c("Assign to me", () => toMe(ids), "I", "person"),
    ...(ids.length === 1 ? [c("Make a copy", () => copyIssue(ids[0]), undefined, "copy")] : []), c(ids.length > 1 ? "Copy as a list" : "Copy key", () => copyKeys(ids), "Ctrl .", "text"), c("Copy branch name", () => copyBranch(), "Ctrl B", "branch"), ...(home?.links?.git ? [c("Link pull request", () => links.linkPull(ids[0]), undefined, "pull")] : []),
    c("Add relation", () => addRelation(rowOf(ids[0])), "M", "link"), c("Set parent issue", () => pickParent(rowOf(ids[0])), "Shift P", "issue"), ...(ids.length === 1 ? [c("Remind me", () => remind(ids[0]), "Shift H", "clock")] : []), ...(ids.length === 1 && elsewhere(ids[0]).length ? [c("Move to team", () => toTeam(ids[0]), "Ctrl Shift M", "team")] : []), c("Start timer", () => ex.startTimer(ids[0], refresh), undefined, "clock"),
    c("Subscribe or unsubscribe", () => (place.kind === "issue" ? links.toggleSubscribe(ids[0]) : openIssue(ids[0])), undefined, "bell"), c("Delete", () => deleteIssues(ids), undefined, "trash")] : [];
  finder({ text, first,
    issues: async (typed) => (await ask({ do: "search", text: typed })).rows.map((r) => ({ ...foundIssue(r), exact: r.key?.toLowerCase() === typed.toLowerCase() })),
    groups: [
      { name: "Inbox", items: besideInbox() ? [c("Read or unread", () => inbox.does("unread"), "U", "mail"), c("Snooze", () => inbox.does("snooze"), "H", "clock"), c("Archive", () => inbox.does("archive"), "Backspace", "box")] : [] },
      { name: ids.length > 1 ? `${ids.length} issues` : shownRow(ids[0])?.key ?? "Issue", items: these },
      { name: "Recent", items: recent.filter((x) => (x.id ?? x.project) !== (place.id ?? place.project)).map((x) => {
        const r = x.kind === "issue" && rowOf(x.id), p = x.project && meta(x.team)?.projects.find((y) => y.id === x.project);
        return r && !r.deleted ? foundIssue(r) : p ? foundProject(p, meta(x.team)) : null;
      }).filter(Boolean) },
      { name: "Projects", typed: true, items: teams.flatMap((t) => (meta(t.id)?.projects ?? []).map((p) => foundProject(p, meta(t.id)))) },
      { name: "Views", typed: true, items: teams.flatMap((t) => t.views.map((v) => ({ label: v.name, sub: t.name, mark: () => icon("filter", 16), run: () => moveTo({ kind: "list", team: t.id, scope: "", view: v.id }) }))) },
      { name: "Do", items: [...(open ? [c("Delete project", () => deleteProject(open.project, open.team.id), undefined, "trash")] : []), c("New issue", () => createIssue(), "C", "plus"),
        ...(filterButton() ? [c("Filter", () => filterMenu(shape(listAt())), "F", "filter")] : []), ...(displayButton?.isConnected ? [c("Display", () => openDisplay(), "Shift V", "sliders")] : []), c("Undo", () => undoLast(), "Ctrl Z", "undo"), c("Do again", () => undoLast(true), "Ctrl Shift Z", "redo"),
        c("New team", () => newTeam(), undefined, "plus"), ...(place.team ? [c("New project", () => newProject(), undefined, "plus")] : []), ...teams.map((t) => c(`Import into ${t.name}`, () => moveTo({ kind: "import", team: t.id }), undefined, "upload")), c("Keys", keyList, "?", "key")] },
      { name: "Go to", items: [to("Inbox", { kind: "inbox" }, "G then I", "inbox"), to("My issues", { kind: "mine" }, "G then M", "person"), to("Roadmap", { kind: "roadmap" }, "G then R", "calendar"), to("Initiatives", { kind: "initiatives" }, undefined, "globe"),
        ...teams.flatMap((t) => [["triage", "inbox", "list", "triage"], ["issues", "issue", "list", ""], ["projects", "repo", "projects"], ["cycles", "cycle", "cycles"], ["Gantt", "gantt", "gantt"], ["time and money", "clock", "time"], ["reports", "chart", "reports"], ["deleted issues", "trash", "list", "deleted"]]
          .map(([name, ic, kind, scope]) => to(`${t.name} ${name}`, { kind, team: t.id, ...(scope === undefined ? {} : { scope }) }, undefined, ic))),
        c("Settings", () => openSettings(), undefined, "gear"), c("Notification settings", () => moveTo({ kind: "notify" }), undefined, "bell")] },
    ] });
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

export { shortDate };
