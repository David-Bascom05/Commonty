// A run as one page (docs/design/ci.md, The run page): its jobs as a graph,
// and the picked job's log, step by step, opened where it failed. What it
// shows comes from core/git/remote/src/runpage.rs. A log is text a job wrote:
// it is only ever set as text
"use strict";

import { el, icon, link } from "../../kit/dom.js";
import "../../kit/badge.js";
import "../../kit/button.js";
import { says } from "../../kit/failure.js";
import { summaryOf } from "./ci.js";

// each state's word, tone and icon
const STATE = {
  success: ["Passed", "green", "ok"], failure: ["Failed", "red", "x"], invalid: ["Could not start", "red", "x"], failing: ["Failing", "red", "x"],
  running: ["Running", "blue", "cycle"], queued: ["Queued", "amber", "clock"], waiting: ["Waiting", "grey", "clock"],
  stopping: ["Stopping", "grey", "blocked"], cancelled: ["Cancelled", "grey", "blocked"], stopped: ["Stopped", "grey", "blocked"],
  skipped: ["Skipped", "grey", "minus"], notRun: ["Did not run", "grey", "minus"], unknown: ["Unknown", "grey", "info"],
};
const state = (s) => STATE[s] ?? STATE.unknown;
const badge = (s) => el("c-badge", { text: state(s)[0], tone: state(s)[1] });
const mark = (s) => el("span", { className: `run-mark ${state(s)[1]}${s === "running" ? " going" : ""}`, role: "img", ariaLabel: state(s)[0] }, icon(state(s)[2], 14));

// how long, as people say it: "8 s", "3 min 20 s", "1 h 5 min"
export function took(seconds) {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ""}`;
  return `${Math.floor(s / 3600)} h${Math.floor((s % 3600) / 60) ? ` ${Math.floor((s % 3600) / 60)} min` : ""}`;
}

const now = () => Date.now() / 1000;
const span = (leg) => {
  const r = leg.record;
  if (r) return r.finished > r.started ? took(r.finished - r.started) : "";
  return leg.state === "running" && leg.sent ? took(now() - leg.sent) : "";
};

// The run list: one row a workflow and commit, newest first, from the jobs'
// records and the cards of what goes on
export function grouped(runs) {
  const all = new Map();
  for (const r of runs) {
    const key = `${r.commit}\n${r.workflow}`;
    const g = all.get(key) ?? { commit: r.commit, workflow: r.workflow, card: null, jobs: new Map(), started: 0, finished: 0 };
    all.set(key, g);
    g.by ??= r.by;
    g.message ??= r.message;
    if (r.live) { g.card ??= r; continue; }
    const had = g.jobs.get(r.job);
    if (!had || had.started < r.started) g.jobs.set(r.job, r);
  }
  return [...all.values()].map((g) => {
    const jobs = [...g.jobs.values()], is = (...s) => jobs.some((r) => s.includes(r.conclusion));
    const card = g.card?.conclusion;
    const ended = is("failure") ? "failure" : is("cancelled", "stopped") ? "cancelled" : is("unknown") ? "unknown" : "success";
    return { commit: g.commit, workflow: g.workflow, by: g.by ?? null, message: g.message ?? "", why: g.card?.why ?? "", jobs: jobs.length,
      state: !card ? ended : card === "invalid" ? "invalid" : card.startsWith("failed") ? "failing" : "running",
      started: Math.max(0, ...jobs.map((r) => r.started)) };
  }).sort((a, b) => Number(Boolean(b.state === "running" || b.state === "failing" || b.state === "invalid")) - Number(Boolean(a.state === "running" || a.state === "failing" || a.state === "invalid")) || b.started - a.started);
}

// The list's filter: a workflow, and how the run stands
const STANDS = { going: ["Running", ["running", "failing"]], failed: ["Failed", ["failure", "failed", "failing", "invalid"]], passed: ["Passed", ["success"]], stopped: ["Stopped", ["cancelled", "stopped"]] };
// what a row's state is, of one's own runs or of another's jobs
const stateOf = (r) => r.state ?? (!r.live ? r.conclusion : r.conclusion === "invalid" ? "invalid" : r.conclusion.startsWith("failed") ? "failing" : "running");
export const matching = (runs, want) => runs.filter((r) => (!want.workflow || r.workflow === want.workflow) && (!want.state || STANDS[want.state][1].includes(stateOf(r))));

// kept while the app runs, so the way back from a run finds the list as it was
const wanted = new Map();
export function runFilter(p, changed) {
  const at = `${p.owner}/${p.repo}`;
  const want = wanted.get(at) ?? { workflow: "", state: "" };
  wanted.set(at, want);
  const choice = (key, label, options) => el("c-select", { label, bare: true, size: "small", value: want[key], options, onchange: (e) => { if (typeof e.detail !== "string") return; want[key] = e.detail; changed(); } });
  const state = choice("state", "State", [{ value: "", label: "All states" }, ...Object.entries(STANDS).map(([value, [label]]) => ({ value, label }))]);
  const box = el("div", { className: "run-filter", hidden: true });
  let files = null;
  const draw = (runs) => {
    const now = [...new Set(runs.map((r) => r.workflow))].sort();
    if (want.workflow && !now.includes(want.workflow)) want.workflow = "";
    box.hidden = !runs.length;
    if (JSON.stringify(now) === files) return;
    files = JSON.stringify(now);
    const names = now.map(fileName);
    box.replaceChildren(choice("workflow", "Workflow", [{ value: "", label: "All workflows" }, ...now.map((w, i) => ({ value: w, label: names.indexOf(names[i]) === names.lastIndexOf(names[i]) ? names[i] : w }))]), state);
  };
  return { box, draw, want };
}

const fileName = (workflow) => String(workflow ?? "").split("/").pop();

// What started a run, in GitHub's words for its event; the branch and who are
// told beside it
const EVENTS = { push: "Push", pull_request: "Pull request", pull_request_target: "Pull request", merge_group: "Merge queue", workflow_dispatch: "Started", schedule: "On schedule", workflow_run: "After another workflow", release: "Release" };
export const startedBy = (by) => {
  if (!by?.event) return "";
  const what = EVENTS[by.event] ?? by.event.replaceAll("_", " ");
  const which = by.pull ? `${what} #${by.pull}` : what;
  return by.actor && by.event !== "schedule" ? `${which} by ${by.actor}` : which;
};
const startNodes = (by) => [startedBy(by) ? el("span", { className: "started", text: startedBy(by) }) : null, by?.branch ? el("span", { className: "branch mono", text: by.branch, title: by.branch }) : null];

export function runRow(p, g, { to, short, ago }) {
  const commit = link(to.commit(p.owner, p.repo, g.commit), { className: "id", text: short(g.commit) });
  const name = g.state === "invalid" ? el("b", { text: fileName(g.workflow) }) : link(to.run(p.owner, p.repo, g.commit, g.workflow), { className: "run-name", text: fileName(g.workflow) });
  return el("div", { className: "rrow" }, el("div", { className: "what" },
    el("span", { className: "head" }, badge(g.state), name, g.message ? el("span", { className: "said", text: g.message, title: g.message }) : null),
    el("span", { className: "by" }, commit, ...startNodes(g.by), g.started ? el("span", { text: ago(g.started) }) : null,
      g.jobs ? el("span", { text: g.jobs === 1 ? "1 job" : `${g.jobs} jobs` }) : null, g.why ? el("span", { className: "why", text: g.why }) : null)));
}

// ---- the graph

const WIDE = 236, GAP = 60, LINE = 34, PAD = 8, BETWEEN = 16, MOST_LINES = 8, LANE = 10;
const lines = (job) => Math.min(Math.max(job.legs.length, 1), MOST_LINES) + (job.legs.length > 1 ? 1 : 0);

// Where each job's box is: a column for how many jobs lie before it at most,
// in it by where the jobs it needs are. A line that another way already shows
// (a needs b, b needs c, a needs c) is left out; one that passes a column has
// a lane of its own there, so it runs behind no box
export function layout(jobs) {
  const by = new Map(jobs.map((j) => [j.id, j]));
  const needs = (j) => (j.needs ?? []).filter((n) => by.has(n));
  const before = new Map();
  const all = (id) => {
    if (before.has(id)) return before.get(id);
    const found = new Set();
    before.set(id, found);
    for (const n of needs(by.get(id))) { found.add(n); for (const m of all(n)) found.add(m); }
    return found;
  };
  const depth = new Map();
  const deep = (id) => {
    if (!depth.has(id)) { depth.set(id, 0); depth.set(id, Math.max(0, ...needs(by.get(id)).map((n) => deep(n) + 1))); }
    return depth.get(id);
  };
  const edges = [];
  for (const j of jobs) {
    const direct = needs(j);
    for (const n of new Set(direct)) if (!direct.some((m) => m !== n && all(m).has(n))) edges.push({ from: n, to: j.id, lanes: [] });
  }
  // what stands in each column: jobs, and the lanes of the lines passing it
  const columns = [];
  for (const j of jobs) (columns[deep(j.id)] ??= []).push({ job: j, h: lines(j) * LINE + PAD * 2, from: [] });
  const item = new Map(columns.flat().map((i) => [i.job.id, i]));
  for (const e of edges) {
    let before = item.get(e.from);
    for (let x = deep(e.from) + 1; x < deep(e.to); x++) {
      const lane = { h: LANE, from: [before] };
      columns[x].push(lane);
      e.lanes.push(lane);
      before = lane;
    }
    item.get(e.to).from.push(before);
  }
  const boxes = new Map();
  let height = 0;
  columns.forEach((column, x) => {
    // beside what it comes from
    const middle = (i) => { const at = i.from.filter((f) => f.y !== undefined); return at.length ? at.reduce((sum, f) => sum + f.y + f.h / 2, 0) / at.length : 0; };
    let y = 0;
    for (const [i] of column.map((i, n) => [i, middle(i), n]).sort((a, b) => a[1] - b[1] || a[2] - b[2])) {
      Object.assign(i, { x: x * (WIDE + GAP), y, w: WIDE });
      if (i.job) boxes.set(i.job.id, { x: i.x, y, w: WIDE, h: i.h });
      y += i.h + BETWEEN;
    }
    height = Math.max(height, y - BETWEEN);
  });
  return { boxes, edges: edges.map((e) => ({ from: e.from, to: e.to, lanes: e.lanes.map((l) => ({ x: l.x, y: l.y + l.h / 2, w: l.w })) })),
    width: Math.max(0, columns.length * (WIDE + GAP) - GAP), height };
}

// the lines between the boxes. The page writes no attributes by hand
// (app/core's audit.rs): a curve is a line through points of its own list
const NS = "http://www.w3.org/2000/svg";
function drawn(at) {
  const canvas = document.createElementNS(NS, "svg");
  canvas.style.cssText = `width: ${at.width}px; height: ${at.height}px`;
  canvas.ariaHidden = "true";
  for (const { from, to, lanes } of at.edges) {
    const line = document.createElementNS(NS, "polyline");
    const add = (x, y) => line.points.appendItem(Object.assign(canvas.createSVGPoint(), { x, y }));
    const a = at.boxes.get(from), b = at.boxes.get(to);
    let x = a.x + a.w, y = a.y + a.h / 2;
    add(x, y);
    for (const next of [...lanes, { x: b.x, y: b.y + b.h / 2, w: 0 }]) {
      for (let i = 1; i <= 16; i++) { const t = i / 16; add(x + (next.x - x) * t, y + (next.y - y) * t * t * (3 - 2 * t)); }
      x = next.x + next.w;
      y = next.y;
      if (next.w) add(x, y);
    }
    canvas.append(line);
  }
  return canvas;
}

// a job that has no leg yet, or never had one, stands for itself
const legsOf = (job) => (job.legs.length ? job.legs : [{ name: job.id, state: job.state, why: job.why, record: null, earlier: [] }]);

function graph(jobs, picked, pick) {
  const at = layout(jobs);
  const plane = el("div", { className: "plane" });
  plane.style.width = `${at.width}px`;
  plane.style.height = `${at.height}px`;
  plane.append(drawn(at));
  for (const job of jobs) {
    const box = at.boxes.get(job.id);
    const many = job.legs.length > 1;
    const over = job.legs.filter((l) => !["running", "queued", "waiting"].includes(l.state)).length;
    const node = el("div", { className: "node", role: "group", ariaLabel: job.needs?.length ? `${job.id}, after ${job.needs.join(", ")}` : job.id },
      many ? el("div", { className: "of" }, el("b", { text: job.id, title: job.id }), el("span", { text: `${over} of ${job.legs.length}` })) : null,
      el("div", { className: "legs" }, ...legsOf(job).map((leg) => el("button", { // a row of the graph: mark, name and time in one press
         type: "button", className: "leg", ariaPressed: String(leg.name === picked), title: leg.name, onclick: () => pick(leg.name) },
        mark(leg.state), el("span", { className: "name", text: leg.name }), el("span", { className: "took", text: span(leg) })))));
    Object.assign(node.style, { marginLeft: `${box.x}px`, marginTop: `${box.y}px`, width: `${box.w}px`, height: `${box.h}px` });
    plane.append(node);
  }
  return el("div", { className: "card run-graph" }, plane);
}

// ---- a log

const CHUNK = 400;

// every place `query` is in the steps, whatever its case
export function matches(steps, query, most = 1000) {
  const q = query.toLowerCase(), out = [];
  if (!q) return out;
  for (const [i, s] of steps.entries()) {
    const text = s.text.toLowerCase();
    // a letter whose small form is longer moves every place after it
    const whole = text.length === s.text.length ? text : s.text;
    for (let at = whole.indexOf(q); at >= 0; at = whole.indexOf(q, at + q.length)) {
      out.push({ step: i, at });
      if (out.length >= most) return out;
    }
  }
  return out;
}

const LEVELS = { error: ["Error", "red", "x"], warning: ["Warning", "amber", "warn"], notice: ["Notice", "grey", "info"] };
const ORDER = Object.keys(LEVELS);
const MOST_SAID = 50; // as many as GitHub lists of a job
const decoded = (s) => s.replaceAll("%0D", "").replaceAll("%0A", "\n").replaceAll("%3A", ":").replaceAll("%2C", ",").replaceAll("%25", "%");

// What a job's steps told of errors and warnings (GitHub's
// `::error file=a.js,line=3::message`), errors first, and the steps with those
// lines as a person reads them. `at` and `length`: the place in the step's text
export function told(steps) {
  const all = [];
  const read = steps.map((s, step) => {
    if (!/^\s*::(error|warning|notice)\b/m.test(s.text)) return s;
    let at = 0;
    const text = s.text.split("\n").map((line) => {
      const [, level, properties = "", said] = /^\s*::(error|warning|notice)(?: (.*?))?::(.*)$/.exec(line) ?? [];
      if (level) {
        const of = Object.fromEntries(properties.split(",").map((p) => p.trim().split(/=(.*)/s)).filter((p) => p.length > 1).map(([k, v]) => [k, decoded(v)]));
        const message = decoded(said).trimEnd();
        line = `${LEVELS[level][0]}: ${message}`;
        all.push({ level, message, name: s.name, title: of.title ?? "", file: of.file ?? "", line: /^[1-9]\d*$/.test(of.line ?? "") ? of.line : "", step, at, length: line.split("\n")[0].length });
      }
      at += line.length + 1;
      return line;
    }).join("\n");
    return { ...s, text };
  });
  return { steps: read, all: sorted(all) };
}
const sorted = (all) => all.sort((a, b) => ORDER.indexOf(a.level) - ORDER.indexOf(b.level));

// a file of the repository, as a job names it; none for a path outside it
export const inside = (file) => {
  const path = file.replace(/^(\.\/)+/, "");
  return path && !/^[\\/]|^[a-z]:|\\/i.test(path) && !path.split("/").some((part) => ["", ".", ".."].includes(part)) ? path : "";
};

// `all` as a list; `show`: to an entry's place in its log
function toldList(all, fileOf, show) {
  const row = (a) => {
    const [word, tone, name] = LEVELS[a.level], path = inside(a.file), where = `${path || a.file}${a.line ? `:${a.line}` : ""}`;
    return el("li", {}, el("span", { className: `run-mark ${tone}`, role: "img", ariaLabel: word }, icon(name, 14)),
      el("div", { className: "words" }, a.title ? el("b", { text: a.title }) : null, el("p", { text: a.message || word }),
        a.file ? path ? link(fileOf(path, a.line), { className: "mono", text: where }) : el("span", { className: "mono", text: where }) : null, a.job ? el("span", { className: "of-job", text: a.job }) : null),
      el("c-button", { variant: "quiet", size: "tiny", label: "Show in log", title: a.name, onclick: () => show(a) }));
  };
  return [el("ul", { className: "log-told", ariaLabel: "Errors and warnings" }, ...all.slice(0, MOST_SAID).map(row)),
    all.length > MOST_SAID ? el("p", { className: "note", text: `${all.length - MOST_SAID} more are in the ${all[0].job ? "jobs' logs" : "log"}.` }) : null].filter(Boolean);
}

// a step's text in pieces, so only what is near the window is laid out; `hits`
// are the places found in it, `current` the one stood at. A press on a line's
// number is `went`'s: its number, its place and its length
function lined(text, hits, length, current, went) {
  const body = el("div", { className: "log-lines mono" });
  const all = text.replace(/\n$/, "").split("\n");
  let offset = 0, next = 0;
  for (let from = 0; from < all.length; from += CHUNK) {
    const part = all.slice(from, from + CHUNK), whole = part.join("\n");
    const code = el("pre");
    let at = 0;
    while (next < hits.length && hits[next].at < offset + whole.length) {
      const start = hits[next].at - offset, end = start + (hits[next].length ?? length);
      code.append(whole.slice(at, start), el("mark", { className: hits[next] === current ? "current" : "", text: whole.slice(start, end) }));
      at = end;
      next++;
    }
    code.append(whole.slice(at));
    const start = offset;
    const numbers = el("pre", { className: "n", ariaHidden: "true", title: "Mark this line", text: part.map((_, i) => from + i + 1).join("\n"), onclick: (e) => {
      const r = numbers.getBoundingClientRect(), i = Math.max(0, Math.min(part.length - 1, Math.floor((e.clientY - r.top) / (r.height / part.length))));
      went(from + i + 1, start + part.slice(0, i).reduce((n, l) => n + l.length + 1, 0), part[i].length);
    } });
    const piece = el("div", { className: "piece" }, numbers, code);
    piece.style.containIntrinsicSize = `auto ${part.length * 21}px`;
    // WebKit does not scroll to a place in a piece it has not laid out
    if (code.querySelector(".current")) piece.style.contentVisibility = "visible";
    body.append(piece);
    offset += whole.length + 1;
  }
  return body;
}

// The steps of a log with a search over them. `kept`: what is open and looked
// for, kept through a page drawn again. `linked`: a button that copies the
// address of a step's line, for the one marked
export function logView(steps, kept, linked) {
  const failed = steps.findIndex((s) => s.conclusion === "failure");
  if (!kept.open) kept.open = new Set(failed >= 0 ? [failed] : steps.length === 1 ? [0] : []);
  const list = el("div", { className: "log-steps" });
  const count = el("span", { className: "count", role: "status" });
  let hits = [], at = 0;
  const rows = steps.map((s, i) => {
    const body = el("div", { className: "log-body" });
    const head = el("button", { // a step's whole row opens it
       type: "button", className: "log-step", onclick: () => { if (kept.open.has(i)) kept.open.delete(i); else kept.open.add(i); draw(i); } },
      icon("down", 14), s.conclusion ? mark(s.conclusion) : icon("info", 14), el("span", { className: "name", text: s.name || "Runner" }), el("span", { className: "took", text: s.ms >= 1000 ? took(s.ms / 1000) : "" }));
    list.append(el("div", { className: "log-part" }, head, body));
    return { head, body };
  });
  const draw = (i) => {
    const { head, body } = rows[i], open = kept.open.has(i), s = steps[i];
    head.ariaExpanded = String(open);
    body.hidden = !open;
    body.replaceChildren(...(open ? [s.cut ? el("p", { className: "note", text: "The start is left out. The whole log can be saved." }) : null,
      s.text.trim() ? lined(s.text, hits.filter((h) => h.step === i), kept.query.length, hits[at], (row, from, length) => place({ step: i, at: from, length, row })) : el("p", { className: "note", text: "No output" })].filter(Boolean) : []));
  };
  const show = (was) => {
    tools.classList.toggle("searching", Boolean(kept.query));
    const now = hits[at];
    copy.replaceChildren(...(now && linked ? [linked(now.step + 1, now.row ?? steps[now.step].text.slice(0, now.at).split("\n").length)] : []));
    count.textContent = !kept.query ? "" : hits.length ? `${at + 1} of ${hits.length}${hits.length === 1000 ? "+" : ""}` : "None";
    const hit = hits[at];
    if (!hit) return;
    kept.open.add(hit.step);
    for (const i of new Set([was, hit.step])) if (i !== undefined) draw(i);
    list.querySelector("mark.current")?.scrollIntoView({ block: "center" });
  };
  const look = () => { hits = matches(steps, kept.query); at = 0; rows.forEach((_, i) => draw(i)); show(); };
  const go = (by) => { if (!hits.length) return; const was = hits[at].step; at = (at + by + hits.length) % hits.length; show(was); };
  kept.query ??= "";
  const search = el("c-search", { label: "Search the log", size: "small", wait: 150, value: kept.query,
    oninput: (e) => { if (typeof e.detail !== "string") return; kept.query = e.detail; look(); } });
  search.addEventListener("enter", (e) => { if (e.detail !== kept.query) { kept.query = e.detail; look(); } else go(1); });
  const copy = el("span", { className: "log-copy" });
  const tools = el("div", { className: "log-find" }, search, count, copy,
    el("c-iconbutton", { className: "before", icon: "down", label: "Previous match", size: "small", onclick: () => go(-1) }), el("c-iconbutton", { icon: "down", label: "Next match", size: "small", onclick: () => go(1) }));
  look();
  // one place by itself, not one searched for
  const place = (found) => {
    kept.query = search.value = "";
    hits = [found];
    at = 0;
    rows.forEach((_, i) => draw(i));
    show();
  };
  // a step's line by its number, as an address has it
  const toLine = (step, line) => {
    const all = steps[step - 1]?.text.split("\n") ?? [];
    if (line <= all.length) place({ step: step - 1, at: all.slice(0, line - 1).reduce((n, l) => n + l.length + 1, 0), length: all[line - 1].length, row: line });
  };
  return { tools, list, place, toLine, toFailed: () => failed >= 0 && rows[failed].head.scrollIntoView({ block: "nearest" }) };
}

// ---- the page

// what was open on the run last looked at, and logs read: a log never changes
const opened = (at) => ({ at, page: null, kept: new Map(), told: new Map() });
let last = opened("");
const logs = new Map();
const MOST_LOGS = 6;
const MOST_READ = 30; // jobs whose logs are read for the run's list of errors

async function readLog(host, p, run) {
  const key = `${p.owner}/${p.repo}/${run}`;
  if (!logs.has(key)) {
    logs.set(key, host.data.runSteps(p.repo, run));
    if (logs.size > MOST_LOGS) logs.delete(logs.keys().next().value);
  }
  try { return await logs.get(key); }
  catch (e) { logs.delete(key); throw e; }
}
export const forgetLogs = () => { logs.clear(); last = opened(""); };

const WHY = { queued: "Waiting for a box", running: "Its log is here once it ends", skipped: "Skipped: its condition was not met, or a job it needs did not pass", notRun: "It did not run",
  cancelled: "Stopped before it started", stopped: "Stopped before it started: another job failed", success: "It had already passed on this commit" };

export function runPage(p, host, main, { to, short, ago, size, wrong, loading, askDelete, approvals, copyLink }) {
  const address = `${p.owner}/${p.repo}/${p.id}/${p.workflow}`;
  if (last.at !== address) last = opened(address);
  const mine = last;
  let picked = p.job || "", timer = 0, first = true;
  // an address that names an attempt opens at it
  if (p.job && p.attempt && !mine.kept.has(p.job)) mine.kept.set(p.job, { run: p.attempt });
  const head = el("div", { className: "run-head" }), drawing = el("div"), errors = el("section", { className: "card run-errors", hidden: true }), job = el("section", { className: "card run-job" });
  main.append(head, approvals(p, host), drawing, errors, job);
  if (!mine.page) drawing.append(loading());

  const act = (label, variant, what, done) => {
    const b = el("c-button", { label, variant, size: "small", onclick: async () => {
      b.busy = true;
      try { host.toast(done(await what())); await look(); }
      catch (e) { host.fail(e); }
      finally { b.busy = false; }
    } });
    return b;
  };
  const queued = (r) => (r.queued ? `Queued ${r.queued} ${r.queued === 1 ? "job" : "jobs"}` : "It starts again with the next look at its pull request");
  const again = (all) => () => host.data.runAgain(p.repo, p.id, p.workflow, all);

  const drawHead = (page) => {
    const legs = page.jobs.flatMap((j) => j.legs), records = legs.map((l) => l.record).filter(Boolean);
    const from = Math.min(...records.map((r) => r.started), page.going ? page.began : Infinity), until = page.going ? now() : Math.max(...records.map((r) => r.finished));
    const failed = legs.some((l) => ["failure", "cancelled", "stopped"].includes(l.state));
    head.replaceChildren(
      el("div", { className: "tools" }, badge(page.state), el("h1", { text: page.name }), el("span", { className: "grow" }),
        ...(host.readOnly ? [] : page.going
          ? (page.state === "stopping" ? [] : [act("Stop", "danger", () => host.data.runStop(p.repo, p.id, p.workflow), () => "Stopping")])
          : !page.again ? [] : [failed ? act("Run failed jobs again", "primary", again(false), queued) : null, act("Run all again", "secondary", again(true), queued)].filter(Boolean))),
      page.message ? el("div", { className: "run-said", text: page.message }) : null,
      el("div", { className: "run-by" }, ...startNodes(page.by), link(to.commit(p.owner, p.repo, p.id), { className: "id mono", text: short(p.id) }),
        link(to.blob(p.owner, p.repo, p.id, p.workflow), { className: "mono", text: p.workflow }),
        Number.isFinite(from) ? el("span", { text: ago(from) }) : null, Number.isFinite(from) && until > from ? el("span", { text: took(until - from) }) : null));
  };

  // What the jobs told of errors, in one list over the job shown: the failed
  // ones' logs are read first, one after the other, and what each told is kept;
  // the logs themselves only while no log looked at gives way to them
  const pathOf = (path, line) => to.blob(p.owner, p.repo, p.id, path, line);
  const reported = (page) => page.jobs.flatMap(legsOf).filter((l) => l.record?.outputs?.some((o) => o.name === "log"));
  let goal = null, viewed = null, listed = "";
  const toPlace = (a) => {
    if (viewed?.run === a.run && job.contains(viewed.view.list)) { viewed.view.place(a); return; }
    goal = a;
    picked = mine.picked = a.job;
    if (mine.kept.has(a.job)) delete mine.kept.get(a.job).run; // the list is of the newest attempts
    draw(mine.page);
  };
  const drawErrors = () => {
    const legs = reported(mine.page);
    const all = sorted(legs.flatMap((l) => (mine.told.get(l.record.run) ?? []).map((a) => ({ ...a, job: l.name, run: l.record.run }))));
    const left = legs.length > MOST_READ ? legs.filter((l) => !mine.told.has(l.record.run)).length : 0;
    const now = JSON.stringify([all, left]);
    if (now === listed) return;
    listed = now;
    errors.hidden = !all.length;
    errors.replaceChildren(...(all.length ? [el("h2", { text: "Errors and warnings" }), ...toldList(all, pathOf, toPlace),
      left ? el("p", { className: "note", text: left === 1 ? "One more job is not looked through here." : `${left} more jobs are not looked through here.` }) : null].filter(Boolean) : []));
  };
  let reading = false;
  const readErrors = async () => {
    drawErrors();
    if (reading) return;
    reading = true;
    const tried = new Set();
    for (;;) {
      if (mine !== last || !main.isConnected) break;
      const legs = reported(mine.page);
      const next = [...legs.filter((l) => l.state === "failure"), ...legs.filter((l) => l.state !== "failure")].slice(0, MOST_READ)
        .map((l) => l.record.run).find((run) => !mine.told.has(run) && !tried.has(run));
      if (!next) break;
      tried.add(next);
      // one that could not be read is asked for again with the page's next look
      try { mine.told.set(next, told(await (logs.size < MOST_LOGS || logs.has(`${p.owner}/${p.repo}/${next}`) ? readLog(host, p, next) : host.data.runSteps(p.repo, next))).all); } catch { continue; }
      if (main.isConnected) drawErrors();
    }
    reading = false;
  };

  const drawJob = async (page) => {
    const of = page.jobs.find((j) => legsOf(j).some((l) => l.name === picked));
    const leg = of && legsOf(of).find((l) => l.name === picked);
    if (!leg) { job.hidden = true; return; }
    job.hidden = false;
    const kept = mine.kept.get(picked) ?? {};
    mine.kept.set(picked, kept);
    const attempts = [...(leg.record ? [leg.record] : []), ...leg.earlier];
    // a new attempt is shown by itself, an earlier one only while picked
    const own = leg.record?.run ?? "";
    const shown = attempts.find((r) => r.run === kept.run) ?? leg.record;
    // the same job in the same state is left as it is: someone reads it
    const key = JSON.stringify([picked, leg.state, own, shown?.run, attempts.length, host.readOnly, page.again]);
    if (job.dataset.key === key) { const t = job.querySelector(".job-took"); if (t && !shown) t.textContent = span(leg); return; }
    job.dataset.key = key;
    const says_ = shown ? shown.conclusion : leg.state;
    const save = (o) => async (e) => {
      const b = e.currentTarget;
      b.disabled = true;
      try { host.toast(`Saved to ${(await host.data.saveRun(p.repo, shown.run, o.name)).path}`); } catch (err) { host.fail(err); } finally { b.disabled = false; }
    };
    const top = el("div", { className: "tools" }, badge(says_), el("h2", { text: leg.name }),
      el("span", { className: "job-took", text: shown ? span({ record: shown }) : span(leg) }), el("span", { className: "grow" }));
    if (attempts.length + (leg.record ? 0 : 1) > 1) {
      const pick = el("c-select", { label: "Attempt", bare: true, size: "small", value: shown?.run ?? "",
        options: [...(leg.record ? [] : [{ value: "", label: "Now" }]), ...attempts.map((r, i) => ({ value: r.run, label: `Attempt ${attempts.length - i}, ${ago(r.started)}` }))],
        onchange: (e) => { if (typeof e.detail !== "string") return; kept.run = e.detail; kept.open = null; drawJob(mine.page); } });
      top.append(pick);
    }
    if (page.again && !host.readOnly) top.append(act("Run this job again", "secondary", () => host.data.runAgain(p.repo, p.id, p.workflow, false, leg.name), queued));
    if (shown && !host.readOnly) top.append(askDelete("Delete", "this job's results", async () => {
      try { await host.data.deleteRun(p.repo, shown.run); host.toast("Deleted"); delete kept.run; await look(); } catch (e) { host.fail(e); }
    }));
    job.replaceChildren(top);
    if (!shown) {
      job.append(el("p", { className: "note", text: leg.why || (leg.state === "waiting" && of.legs.length ? "Waiting for a place beside the others" : leg.state === "waiting" ? `Waiting for ${of.needs.join(", ")}` : WHY[leg.state] ?? "Nothing to show") }));
      return;
    }
    const files = shown.outputs ?? [];
    if (files.length) job.append(el("div", { className: "outs" }, ...files.map((o) => el("c-button", { variant: "secondary", size: "tiny", icon: "download", label: `${o.name === "log" ? "Whole log" : o.name} · ${size(o.size)}`, onclick: save(o) }))),
      ...summaryOf(p, host, shown));
    if (!files.some((o) => o.name === "log")) { job.append(el("p", { className: "note", text: WHY[shown.conclusion] ?? "It left no log" })); return; }
    const place = el("div", {}, loading());
    job.append(place);
    try {
      const { steps, all } = told(await readLog(host, p, shown.run));
      mine.told.set(shown.run, all);
      drawErrors();
      if (job.dataset.key !== key || !place.isConnected) return;
      const view = logView(steps, kept, (step, line) => copyLink(to.run(p.owner, p.repo, p.id, p.workflow, picked, shown.run, `${step}.${line}`), `Copy the link to line ${line}`));
      // the newest attempt's are in the run's list
      place.replaceChildren(...(all.length && shown !== leg.record ? toldList(all, pathOf, view.place) : []), view.tools, view.list);
      viewed = { run: shown.run, view };
      if (goal?.run === shown.run) view.place(goal);
      else if (first && p.line && shown.run === (p.attempt || shown.run)) view.toLine(...p.line);
      else if (first && p.job) view.toFailed();
      first = false;
      goal = null;
    } catch (e) { if (place.isConnected) { delete job.dataset.key; place.replaceChildren(says(el("p", { className: "note" }), e)); } }
  };

  // who looks sees first what failed, else what runs
  const choose = (page) => {
    const legs = page.jobs.flatMap(legsOf);
    if (legs.some((l) => l.name === picked)) return;
    picked = (legs.find((l) => l.state === "failure" || l.state === "invalid") ?? legs.find((l) => l.state === "running") ?? legs.find((l) => l.record) ?? legs[0])?.name ?? "";
  };
  let drawn = ""; // what this very page shows
  const draw = (page) => {
    drawn = JSON.stringify(page);
    choose(page);
    drawHead(page);
    const before = drawing.querySelector(".run-graph"), left = before?.scrollLeft ?? 0;
    const focused = before?.contains(document.activeElement) ? document.activeElement.title : null;
    const next = graph(page.jobs, picked, (name) => { picked = name; mine.picked = name; draw(mine.page); });
    drawing.replaceChildren(next);
    next.scrollLeft = left;
    if (focused) [...next.querySelectorAll(".leg")].find((b) => b.title === focused)?.focus({ preventScroll: true });
    drawJob(page);
    readErrors();
  };
  const look = async () => {
    clearTimeout(timer);
    try {
      // the page may be drawn again meanwhile, and both ask: the answer to
      // the newest question stands, whichever of them asked it
      const nth = mine.asked = (mine.asked ?? 0) + 1;
      const page = await host.data.runPage(p.repo, p.id, p.workflow);
      if (mine !== last) return;
      if (nth > (mine.answered ?? 0)) { mine.answered = nth; mine.page = page; }
      if (mine.page.going || drawn !== JSON.stringify(mine.page)) draw(mine.page);
    } catch (e) { if (!mine.page) drawing.replaceChildren(wrong(e)); else if (!mine.page.going) host.fail(e); }
    // asked again while it goes on and its page is open
    clearTimeout(timer);
    if (mine.page?.going) timer = setTimeout(() => { if (main.isConnected) look(); }, 3000);
  };
  if (mine.picked) picked = mine.picked;
  if (mine.page) draw(mine.page);
  look();
}
