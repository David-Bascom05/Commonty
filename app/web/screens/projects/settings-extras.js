// Settings, Projects: what the extras add to a team's settings (docs/
// design/projects.md, Data model; Scheduling; Workload; Import): custom
// fields, the working week and holidays the schedule counts, the workload
// view, and the team's export. Drawn by settings/projects.js
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, toast } from "../../app.js";

const ask = (action) => invoke("projects", { action });
const KINDS = [["text", "Text"], ["number", "Number"], ["select", "Select"], ["multiSelect", "Multi-select"], ["date", "Date"], ["person", "Person"], ["checkbox", "Checkbox"], ["url", "Link"]];
const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

// `section` and `row` are the settings page's own; `after` reloads it
export function extraSections(m, manage, section, row, after) {
  const run = async (a) => {
    try { await ask(a); } catch (e) { fail(e); }
    after();
  };
  const name = el("input", { placeholder: "Field name", ariaLabel: "Field name", maxLength: 100, disabled: !manage });
  const kind = el("select", { ariaLabel: "Kind", disabled: !manage }, ...KINDS.map(([v, t]) => el("option", { value: v, text: t })));
  const opts = el("input", { placeholder: "Options, comma between", ariaLabel: "Options", disabled: !manage });
  const add = el("div", { className: "pj-set-add" }, name, kind, opts, el("c-button", { label: "Add field", size: "small", variant: "secondary", disabled: !manage,
    onclick: () => name.value.trim() && run({ do: "addField", team: m.id, name: name.value, kind: kind.value, options: opts.value.split(",").map((s) => s.trim()).filter(Boolean) }) }));
  const week = m.calendar?.week ?? 31;
  const holidays = m.calendar?.holidays ?? [];
  const hol = el("input", { type: "date", ariaLabel: "Holiday", disabled: !manage });
  return [
    section("Custom fields",
      ...(m.fields ?? []).map((f) => el("c-row", { icon: "label", title: f.name, meta: [KINDS.find((k) => k[0] === f.kind)?.[1] ?? f.kind, f.options.map((o) => o.name).join(", ")].filter(Boolean).join(" · "),
        action: manage ? "Remove" : "", danger: true, confirm: `Remove ${f.name} from every issue?`, onaction: () => run({ do: "editField", team: m.id, id: f.id, deleted: true }) })),
      add),
    section("Working days",
      row("Days worked", el("div", { className: "pj-days", role: "group", ariaLabel: "Days worked" }, ...DAYS.map((d, i) => el("button", { type: "button", className: "pj-day", text: d, disabled: !manage, ariaPressed: String(Boolean(week & (1 << i))),
        onclick: () => run({ do: "setCalendar", team: m.id, week: week ^ (1 << i) }) })))),
      row("Holidays", el("div", { className: "pj-holidays" }, ...holidays.map((h) => el("span", { className: "pj-label" }, h,
        manage ? el("button", { type: "button", className: "pj-x", ariaLabel: `Remove ${h}`, onclick: () => run({ do: "setCalendar", team: m.id, holidays: holidays.filter((x) => x !== h) }) }, icon("x", 10)) : null)),
      hol, el("c-button", { label: "Add", size: "small", variant: "secondary", disabled: !manage, onclick: () => hol.value && run({ do: "setCalendar", team: m.id, holidays: [...holidays, hol.value] }) })))),
    section("Workload",
      row("Show each person's load against their hours", toggle("Workload", m.workload, (on) => run({ do: "setCalendar", team: m.id, workload: on })))),
    section("Export",
      row("The team as CSV and Markdown, in a zip", el("c-button", { label: "Export", size: "small", variant: "secondary", onclick: async () => {
        try { const r = await ask({ do: "save", action: { do: "exportTeam", team: m.id } }); if (r.saved) toast(`Saved ${r.name}`); } catch (e) { fail(e); }
      } }))),
  ];
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}
