// Initiatives (docs/design/projects.md, Screens): a goal and the projects,
// of any team, that lead to it. Keeps nothing: drawn from the answer given
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { addLine } from "./parts.js";
import { longText, written } from "./written.js";
import { OTHER_DAY, PROJECT_SYMBOLS, dress, itemsOf, symbol } from "./symbols.js";

const writes = (rung) => ["write", "manage", "owner"].includes(rung);

// `kit`: what projects.js shares, with its project rows and teams
export function page(ans, kit) {
  const box = el("div", { className: "pj-listwrap" }, el("div", { className: "pj-bar" }, el("h1", { className: "pj-title", text: "Initiatives" }),
    el("c-button", { className: "pj-make alone", label: "New initiative", icon: "plus", size: "tiny", onclick: () => edit(ans, kit) })));
  if (!ans) { box.append(el("div", { className: "pj-loading", ariaBusy: "true" })); return box; }
  if (!ans.initiatives.length) box.append(el("div", { className: "pj-none", text: "No initiatives yet" }));
  for (const x of ans.initiatives) {
    const mine = ans.projects.filter((p) => p.initiative === x.id);
    const sum = (k) => mine.reduce((n, p) => n + p[k], 0);
    box.append(el("section", { className: "pj-initiative" },
      el("div", { className: "head" }, icon("globe", 18), el("h2", { text: x.name }), x.target ? el("span", { className: "date", text: kit.shortDate(x.target) }) : null, kit.progress(sum("done"), sum("issues")),
        x.id !== "new" && writes(x.rung) ? el("c-iconbutton", { icon: "pen", label: "Change", size: "small", onclick: () => edit(ans, kit, x) }) : null),
      x.description ? written(x.description, { open: kit.openSite }) : null,
      ...mine.map((p) => kit.projectRow(p)),
      x.id === "new" ? null : addLine("Projects", () => pick(ans, kit, x, mine))));
  }
  return box;
}

function pick(ans, kit, x, mine) {
  const name = (p) => (kit.teams().length > 1 ? `${p.name} · ${p.teamName}` : p.name);
  kit.picker("Projects", ans.projects.map((p) => ({ value: p.id, label: name(p) })), { multi: true, current: mine.map((p) => p.id), onpick: (id, on) => {
    ans.projects.find((p) => p.id === id).initiative = on ? x.id : null;
    kit.draw();
    kit.behind(kit.ask({ do: "setProject", id, field: "initiative", value: on ? x.id : "" }));
  } });
}

// `was`: one to change, or what was typed when a new one could not be saved
function edit(ans, kit, was = {}) {
  if (!ans) return;
  const teams = kit.teams().filter((t) => writes(t.rung));
  if (!teams.length) { kit.toast("Your role does not allow this"); return; }
  const name = el("input", { className: "pj-in-title", placeholder: "Initiative name", ariaLabel: "Name", autofocus: true, maxLength: 200, value: was.name ?? "" }); // a title at its own size, as an issue's: no kit part
  const d = { target: was.target || null, team: was.team ?? teams[0].id };
  const what = longText({ cls: "pj-what", label: "Description", hint: "Add a description, or press / for commands", value: was.description ?? "", open: kit.openSite, fail: kit.fail });
  // whose people see it; it can hold every team's projects
  const TEAM = { key: "team", mark: () => icon("team", 16), word: (m, v) => teams.find((t) => t.id === v)?.name ?? "", items: () => teams.map((t) => ({ value: t.id, label: t.name, icon: "team" })) };
  const sym = (label, p) => {
    const take = (v) => { d[p.key] = v; dress(b, label, null, v, { p, words: "always" }); };
    const b = symbol(label, null, d[p.key], { p, words: "always", onclick: () => kit.openList(() => b, { label, items: itemsOf(p, null, d), value: d[p.key], onpick: (v) => (v === OTHER_DAY ? kit.askDay(d[p.key], take, label) : take(v)) }) });
    return b;
  };
  const send = (x) => {
    p.close();
    const kept = ans.initiatives;
    const others = kept.filter((y) => y !== was);
    ans.initiatives = x.deleted ? others : [...others, { id: "new", rung: "write", ...was, ...x }].sort((a, b) => a.name.localeCompare(b.name));
    kit.draw();
    kit.ask({ do: "initiative", id: was.id, ...x }).then(() => { if (x.deleted) kit.toast(`${was.name} deleted`, "", kit.undo); },
      (e) => { ans.initiatives = kept; kit.draw(); kit.fail(e); if (!x.deleted) edit(ans, kit, was.id ? was : x); }).then(kit.refresh);
  };
  const p = popup({ title: was.id ? "Initiative" : "New initiative", className: "small", body: el("div", { className: "pj-create-body" }, name, what.el, el("div", { className: "pj-create-syms", role: "group", ariaLabel: "Properties" }, sym("Target", PROJECT_SYMBOLS.Target), was.id || teams.length < 2 ? null : sym("Team", TEAM))),
    foot: [was.id ? el("c-button", { label: "Delete", variant: "danger", onclick: () => send({ team: was.team, deleted: true }) }) : null,
      el("c-button", { label: was.id ? "Save" : "Create", onclick: () => {
        if (!name.value.trim()) { name.focus(); return; }
        send({ team: was.id ? was.team : d.team, name: name.value.trim(), description: what.value.trim(), target: d.target ?? "" });
      } })].filter(Boolean) });
}
