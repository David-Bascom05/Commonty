// Import (docs/design/projects.md, Import): pick the tracker, drop its
// export file (or, for GitHub and GitLab, paste a token that stays in the
// app and is forgotten after), see what was found and map their statuses,
// people, labels, projects, cycles, fields and a CSV's columns to ours,
// then write it all in one batch. The file is read by the app, on this
// device; nothing goes through a box
"use strict";

import { el } from "../../kit/dom.js";
import { fail, toast } from "../../app.js";
import { ask, x, bar } from "./extras.js";
import { choice, field } from "./parts.js";
import { dot, face, markOfStatus, projectIcon } from "./symbols.js";

const SOURCES = [["linear", "Linear", "its CSV or JSON export"], ["github", "GitHub", "issues JSON, or a token"], ["gitlab", "GitLab", "issues JSON, or a token"],
  ["jira", "Jira", "its CSV export"], ["trello", "Trello", "the board's JSON"], ["asana", "Asana", "its JSON export"], ["csv", "CSV", "any file, columns mapped by hand"]];
const state = new Map(); // team -> { source, found, map }
// a lock: what was found to import goes
export function forget() { state.clear(); }

export async function load(p) {
  return { ready: true, team: p.team };
}

function st(team) {
  if (!state.has(team)) state.set(team, { source: "linear", found: null, map: null });
  return state.get(team);
}

export function draw(p) {
  const m = x.meta(p.team);
  const s = st(p.team);
  const box = el("div", { className: "pj-listwrap pj-import" }, bar(`${m?.name ?? ""} · Import`));
  const sources = el("c-choice", { ariaLabel: "From", cols: 3, options: SOURCES.map(([value, label, line]) => ({ value, label, line })), value: s.source,
    onchange: (e) => { s.source = e.detail; s.found = null; x.redraw(p); } });
  const file = el("input", { type: "file", className: "pj-file", ariaLabel: "Export file", accept: ".csv,.json,.txt" });
  file.addEventListener("change", () => readFile(p, file.files?.[0]));
  const drop = el("div", { className: "pj-drop",
    ondragover: (e) => { e.preventDefault(); e.currentTarget.classList.add("on"); },
    ondragleave: (e) => e.currentTarget.classList.remove("on"),
    ondrop: (e) => { e.preventDefault(); e.currentTarget.classList.remove("on"); readFile(p, e.dataTransfer.files?.[0]); } },
  el("span", { text: `Drop ${SOURCES.find((x2) => x2[0] === s.source)[1]}'s export here, or ` }),
  el("label", { className: "pj-act" }, "Choose file", file));
  const from = el("div", { className: "pj-tile" }, el("h3", { text: "From" }), sources, drop);
  if (s.source === "github" || s.source === "gitlab") {
    const repo = field("Repository", { value: s.repo ?? "", placeholder: s.source === "github" ? "owner/repository" : "group/project" });
    const token = field("Token", { type: "password" });
    from.append(el("div", { className: "pj-form row pj-api" }, repo, token, el("c-button", { label: "Read", size: "small", variant: "secondary", onclick: async () => {
      const t = token.value;
      token.value = "";
      s.repo = repo.value;
      read(p, ask({ do: "importApi", team: p.team, format: s.source, repo: repo.value, token: t }));
    } })), el("p", { className: "pj-quiet", text: "The token stays in the app on this device and is forgotten when the import is read." }));
  }
  box.append(el("div", { className: "pj-grid" }, from, s.found && !s.busy ? mapping(p, s) : el("div", { className: "pj-tile" }, el("h3", { text: "Found" }), s.busy ? el("c-notice", { text: s.busy }) : el("p", { className: "pj-quiet", text: "Nothing read yet" }))));
  return box;
}

// what is being done is said at once; the person may go elsewhere meanwhile
async function read(p, found, name = "", words = "Reading the issues") {
  const s = st(p.team);
  s.busy = words;
  x.redraw(p);
  try { const got = await found; s.busy = ""; show(p, got, name); } catch (e) { s.busy = ""; fail(e); x.redraw(p); }
}

async function readFile(p, f) {
  if (!f) return;
  if (f.size > 32 * 1024 * 1024) { fail("A file is at most 32 MB"); return; }
  const bytes = new Uint8Array(await f.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  read(p, ask({ do: "importRead", team: p.team, format: st(p.team).source, data: btoa(bin) }), f.name);
}

function show(p, found, name = "") {
  const s = st(p.team);
  s.found = { ...found, file: name };
  s.map = structuredClone(found.mapping);
  x.redraw(p);
}

function mapping(p, s) {
  const m = x.meta(p.team);
  const f = s.found;
  const map = s.map;
  const sel = (label, value, options, onchange) => choice(label, value, options, onchange);
  const part = (title, names, opts, obj) => names.length ? [el("div", { className: "pj-map-head", text: title }),
    ...names.flatMap((n) => [el("span", { className: "theirs", text: n, title: n }), el("span", { className: "arrow", ariaHidden: "true", text: "→" }), sel(`${title}: ${n}`, obj[n] ?? "", opts, (v) => { obj[n] = v; })])] : [];
  const people = [["", "Keep the name as text", "text"], ...m.people.filter((q) => q.kind !== "guest").map((q) => [q.account, q.name, () => face(q.name)])];
  const statuses = [["", "The team's first Todo status", "status-todo"], ...m.statuses.map((q) => [q.id, q.name, () => markOfStatus(m, q)])];
  const labels = [["new", "Make it", "plus"], ["", "Leave it out", "minus"], ...m.labels.map((l) => [l.id, l.name, () => dot(l.color)])];
  const projects = [["new", "Make it", "plus"], ["", "Leave it out", "minus"], ...m.projects.map((q) => [q.id, q.name, projectIcon(q)])];
  const cycles = [["", "No cycle", "minus"], ...m.cycles.map((c) => [c.id, `Cycle ${c.number}`, "cycle"])];
  const fields = [["", "Keep it in the description", "text"], ...(m.fields ?? []).map((q) => [q.id, q.name, "label"])];
  const targets = f.targets.map((t) => [t, t ? t[0].toUpperCase() + t.slice(1) : "Leave out"]);
  const go = async () => {
    s.busy = `Importing ${f.issues} issue${f.issues === 1 ? "" : "s"}`;
    x.redraw(p);
    try {
      const r = await ask({ do: "importApply", team: p.team, pending: f.pending, mapping: map });
      s.busy = "";
      s.found = null;
      toast(`${r.made} issue${r.made === 1 ? "" : "s"} imported`);
      if (!x.at(p)) return;
      x.moveTo({ kind: "list", team: p.team, scope: "" });
    } catch (e) { s.busy = ""; fail(e); x.redraw(p); }
  };
  return el("div", { className: "pj-tile" }, el("h3", {}, `Found${f.file ? ` in ${f.file}` : ""}`, el("span", { className: "pj-found", text: `${f.issues} issue${f.issues === 1 ? "" : "s"}${f.left ? `, ${f.left} without a title left out` : ""}` })),
    f.more ? el("c-notice", { tone: "warn", text: `An import holds ${f.issues.toLocaleString()} issues: the newest are here, the older ones are not` }) : null,
    f.sample.length ? el("ul", { className: "pj-sample" }, ...f.sample.slice(0, 5).map((q) => el("li", { text: `${q.key ? `${q.key} ` : ""}${q.title}` }))) : null,
    el("div", { className: "pj-map" },
      ...(f.format === "csv" ? part("Columns", f.columns, targets, map.columns) : []),
      ...part("Statuses", f.statuses, statuses, map.statuses), ...part("People", f.people, people, map.people),
      ...part("Labels", f.labels, labels, map.labels), ...part("Projects", f.projects, projects, map.projects),
      ...part("Cycles", f.cycles, cycles, map.cycles), ...part("Fields", f.fields, fields, map.fields)),
    el("div", { className: "pj-tile-foot" }, el("c-button", { label: f.format === "csv" ? "Import" : `Import ${f.issues} issue${f.issues === 1 ? "" : "s"}`, onclick: go })));
}
