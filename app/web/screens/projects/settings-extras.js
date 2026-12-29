// Projects' settings: what the extras add to a team's settings (docs/
// design/projects.md, Data model; Scheduling; Workload; Import): custom
// fields, the working week and holidays the schedule counts, the workload
// view, and the team's export. Drawn by settings.js
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, toast } from "../../app.js";

import { popup } from "../../kit/popup.js";
import { addLine, choice, field, item } from "./parts.js";
import { shortDate } from "./symbols.js";

const ask = (action) => invoke("projects", { action });
const KINDS = [["text", "Text", "text"], ["number", "Number", "estimate"], ["select", "Select", "list"], ["multiSelect", "Multi-select", "label"], ["date", "Date", "calendar"], ["person", "Person", "person"], ["checkbox", "Checkbox", "check"], ["url", "Link", "link"]];
const WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const NTH = [[1, "first"], [2, "second"], [3, "third"], [4, "fourth"], [5, "last"]];
const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/** How often a recurring issue comes, in words */
export function repeatWords(r) {
  if (r.every === "weeks") return `Every ${r.weeks === 1 ? "" : `${r.weeks} weeks on `}${WEEKDAYS[r.weekday]}`;
  if (r.every === "monthWeekday") return `Every ${NTH.find((n) => n[0] === r.nth)?.[1]} ${WEEKDAYS[r.weekday]} of the month`;
  return `Day ${r.day} of every month`;
}

function newRecurring(m, run) {
  const title = field("Issue title", { className: "pj-rec", autofocus: true });
  const every = choice("Repeats", "1", [["1", "Every week", "repeat"], ["2", "Every 2 weeks", "repeat"], ["4", "Every 4 weeks", "repeat"], ["nth", "Every month, on a weekday", "calendar"], ["day", "Every month, on a day", "calendar"]], () => fit());
  const nth = choice("Which", 1, NTH);
  const weekday = choice("Weekday", 0, WEEKDAYS.map((d, i) => [i, d]));
  const day = field("Day of the month", { type: "number", value: "1" });
  const fit = () => { nth.hidden = every.value !== "nth"; weekday.hidden = every.value === "day"; day.hidden = every.value !== "day"; };
  fit();
  const add = () => {
    if (!title.value.trim()) { title.focus(); return; }
    const w = Number(weekday.value);
    const repeat = every.value === "nth" ? { every: "monthWeekday", nth: Number(nth.value), weekday: w }
      : every.value === "day" ? { every: "monthDay", day: Math.min(31, Math.max(1, Number(day.value) || 1)) } : { every: "weeks", weeks: Number(every.value), weekday: w };
    const n = new Date();
    const from = [n.getFullYear(), String(n.getMonth() + 1).padStart(2, "0"), String(n.getDate()).padStart(2, "0")].join("-");
    const template = { id: "", title: title.value.trim(), repeat, from, status: null, assignee: null, labels: [], stopped: false };
    p.close();
    run({ do: "template", team: m.id, template }, () => { m.templates = [...(m.templates ?? []), template]; });
  };
  const p = popup({ title: "New recurring issue", className: "small", body: el("div", { className: "pj-form" }, title, every, nth, weekday, day), foot: el("c-button", { label: "Add", onclick: add }) });
}

// Recurring issues (Rules on a timer): each comes on its day by itself, made
// by whichever device notices. Whoever writes in the team adds one; its
// author or a manager stops it
function recurring(m, manage, section, run) {
  const writes = manage || m.rung === "write";
  return section("Recurring issues",
    ...(m.templates ?? []).filter((t) => !t.stopped).map((t) => item({ mark: "repeat", title: t.title, meta: repeatWords(t.repeat), act: writes ? "trash" : null, label: `Stop ${t.title}`,
      sure: ["The issues made so far stay.", "Stop"], run: () => run({ do: "template", team: m.id, id: t.id, template: { ...t, stopped: true } }, () => { t.stopped = true; }) })),
    writes ? addLine("New recurring issue", () => newRecurring(m, run)) : null);
}

// `section` and `row` are the settings page's own; `draw` draws it from what is
// held, `after` asks for it again. `paint` puts the change in what is held
export function extraSections(m, manage, section, row, draw, after, askDay) {
  const run = async (a, paint) => {
    paint();
    draw();
    try { await ask(a); } catch (e) { fail(e); }
    after();
  };
  const newField = () => {
    const name = field("Field name", { autofocus: true }), opts = field("Options, comma between"), kind = choice("Kind", "text", KINDS, () => fit());
    const fit = () => { opts.hidden = !["select", "multiSelect"].includes(kind.value); };
    fit();
    const add = () => {
      if (!name.value.trim()) { name.focus(); return; }
      const f = { name: name.value.trim(), kind: kind.value, options: opts.hidden ? [] : opts.value.split(",").map((s) => s.trim()).filter(Boolean) };
      p.close();
      run({ do: "addField", team: m.id, ...f }, () => { m.fields = [...(m.fields ?? []), { ...f, id: "new", options: f.options.map((n) => ({ id: n, name: n })) }]; });
    };
    const p = popup({ title: "New field", className: "small", body: el("div", { className: "pj-form" }, name, kind, opts), foot: el("c-button", { label: "Add", onclick: add }) });
  };
  const setCalendar = (change) => run({ do: "setCalendar", team: m.id, ...change }, () => { m.calendar = { ...m.calendar, ...change }; });
  const week = m.calendar?.week ?? 31;
  const holidays = m.calendar?.holidays ?? [];
  return [
    recurring(m, manage, section, run),
    section("Custom fields",
      ...(m.fields ?? []).map((f) => item({ mark: KINDS.find((k) => k[0] === f.kind)?.[2] ?? "label", title: f.name, meta: [KINDS.find((k) => k[0] === f.kind)?.[1] ?? f.kind, f.options.map((o) => o.name).join(", ")].filter(Boolean).join(" · "),
        act: manage ? "trash" : null, label: `Remove ${f.name}`, sure: ["It is taken from every issue.", "Remove"], run: () => run({ do: "editField", team: m.id, id: f.id, deleted: true }, () => { m.fields = m.fields.filter((y) => y !== f); }) })),
      manage ? addLine("New field", newField) : null),
    section("Working days",
      row("Days worked", el("div", { className: "pj-days", role: "group", ariaLabel: "Days worked" }, ...DAYS.map((d, i) => el("span", { className: "pj-day" }, el("span", { text: d }),
        toggle(WEEKDAYS[i], Boolean(week & (1 << i)), () => (manage ? setCalendar({ week: week ^ (1 << i) }) : draw())))))),
      row("Holidays", el("div", { className: "pj-holidays" }, ...holidays.map((h) => el("span", { className: "pj-label" }, shortDate(h),
        manage ? el("button", { type: "button", className: "pj-x", ariaLabel: `Remove ${shortDate(h)}`, onclick: () => setCalendar({ holidays: holidays.filter((x) => x !== h) }) }, icon("x", 10)) : null)),
      manage ? addLine("Holiday", () => askDay(null, (d) => d && !holidays.includes(d) && setCalendar({ holidays: [...holidays, d] }), "Holiday")) : null))),
    section("Workload",
      row("Show each person's load against their hours", toggle("Workload", m.workload, (on) => run({ do: "setCalendar", team: m.id, workload: on }, () => { m.workload = on; })))),
    section("Export",
      row("The team as CSV and Markdown, in a zip", el("c-iconbutton", { icon: "download", label: "Export the team", size: "small", onclick: async () => {
        try { const r = await ask({ do: "save", action: { do: "exportTeam", team: m.id } }); if (r.saved) toast(`Saved ${r.name}`); } catch (e) { fail(e); }
      } }))),
  ];
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}
