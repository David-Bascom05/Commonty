// Projects' calendar (docs/design/projects.md, Screens, Views): a list's
// issues on the day each is due, a month at a time, Monday first. An issue
// dragged to another day is due then
"use strict";

import { statusMark } from "./symbols.js";
import { el, icon } from "../../kit/dom.js";
import { act } from "./parts.js";

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAY = 86400000;
// what a day shows before "more"
const MOST = 4;

const iso = (t) => new Date(t).toISOString().slice(0, 10);
const now = new Date();
const today = iso(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()));
let month = today.slice(0, 7);
const opened = new Set(); // days showing all they have
export function forgetCalendar() { opened.clear(); month = today.slice(0, 7); }

/** The days a month's page shows, whole weeks from Monday */
export function daysOf(m) {
  const [y, mo] = m.split("-").map(Number);
  const first = Date.UTC(y, mo - 1, 1);
  const last = Date.UTC(y, mo, 0);
  const from = first - ((new Date(first).getUTCDay() + 6) % 7) * DAY;
  const out = [];
  for (let t = from; t <= last || out.length % 7; t += DAY) out.push(iso(t));
  return out;
}

export function drawCalendar(rows, { openIssue, setDue, draw, create, kindOf }) {
  const by = new Map();
  let none = 0;
  for (const r of rows) {
    if (!r.due) { none += 1; continue; }
    if (!by.has(r.due)) by.set(r.due, []);
    by.get(r.due).push(r);
  }
  const [y, mo] = month.split("-").map(Number);
  const move = (by_) => { month = iso(Date.UTC(y, mo - 1 + by_, 1)).slice(0, 7); draw(); };
  const chip = (r) => el("button", { type: "button", className: `pj-day-issue k-${kindOf(r)}`, draggable: true, title: `${r.key} ${r.title}`, dataset: { id: r.id },
    onclick: () => openIssue(r.id),
    ondragstart: (e) => { e.dataTransfer.setData("text/plain", r.id); e.dataTransfer.effectAllowed = "move"; } },
  statusMark(kindOf(r)), el("span", { className: "t", text: r.title }));
  const cell = (d) => {
    const all = by.get(d) ?? [];
    const few = opened.has(d) || all.length <= MOST ? all : all.slice(0, MOST - 1);
    return el("div", { className: `pj-day-cell${d.startsWith(month) ? "" : " out"}${d === today ? " today" : ""}`, role: "gridcell", ariaLabel: d, dataset: { day: d },
      ondragover: (e) => { e.preventDefault(); e.dataTransfer.dropEffect = "move"; },
      ondrop: (e) => { e.preventDefault(); const id = e.dataTransfer.getData("text/plain"); if (id) setDue(id, d); } },
    el("div", { className: "head" }, el("span", { className: "n", text: String(Number(d.slice(8))) }),
      el("button", { type: "button", className: "pj-add", ariaLabel: `New issue due ${d}`, onclick: () => create(d) }, icon("plus", 12))),
    ...few.map(chip),
    few.length < all.length ? el("button", { type: "button", className: "pj-day-more", text: `${all.length - few.length} more`, onclick: () => { opened.add(d); draw(); } }) : null);
  };
  return el("div", { className: "pj-cal" },
    el("div", { className: "pj-cal-bar" },
      el("h2", { text: `${MONTHS[mo - 1]} ${y}` }),
      el("c-iconbutton", { className: "before", icon: "down", label: "Earlier", size: "small", onclick: () => move(-1) }),
      el("c-iconbutton", { className: "after", icon: "down", label: "Later", size: "small", onclick: () => move(1) }),
      act("Today", () => { month = today.slice(0, 7); draw(); }),
      none ? el("span", { className: "pj-hint", text: `${none} with no due date` }) : null),
    el("div", { className: "pj-cal-grid", role: "grid", style: `--weeks:${daysOf(month).length / 7}`, ariaLabel: `${MONTHS[mo - 1]} ${y}` },
      ...DAYS.map((d) => el("div", { className: "pj-cal-day", role: "columnheader", text: d })), ...daysOf(month).map(cell)));
}
