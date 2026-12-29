// A server's planned stops (docs/design/games.md, Schedule): restarts at a
// time of day, downtime, and when players are told. The server's box carries
// them out by the owner's clock, which this writes for it: a box has no table
// of the world's time zones
"use strict";

import { el } from "../../kit/dom.js";
import { fail, invoke, toast } from "../../app.js";
import { DAYS, clock, daysOf, hhmm, minutes, moment, withRestart } from "./plan.js";

const WARN = [
  ["60,30,10,1", "An hour, 30, 10 and 1 minutes before"],
  ["30,10,1", "30, 10 and 1 minutes before"],
  ["10,1", "10 and 1 minutes before"],
  ["1", "1 minute before"],
  ["", "Not at all"],
];

// the coming days to pick one of, midnight on this device's clock
const coming = () => Array.from({ length: 60 }, (_, n) => {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() + n);
  return { value: String(d.getTime() / 1000), label: n === 0 ? "Today" : n === 1 ? "Tomorrow" : d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }) };
});
function onDay(day, at) {
  const d = new Date(Number(day) * 1000);
  d.setHours(Math.floor(at / 60), at % 60);
  return d.getTime() / 1000;
}

export function scheduleSection(s, again) {
  const root = el("div", { className: "schedule" });
  if (!s.plan) return el("div", { dataset: { waits: "plan" } }, el("p", { className: "spec", text: "The server's schedule shows here once its box answers." }));
  let plan = s.plan;
  const save = async (next) => {
    try {
      const r = await invoke("games", { action: { do: "schedule", id: s.id, plan: { ...next, zone: clock(Date.now() / 1000) } } });
      plan = r.plan;
      draw();
      again();
      return true;
    } catch (e) { fail(e); return false; }
  };
  const small = (label, onclick) => el("c-button", { label, size: "tiny", variant: "secondary", onclick });
  const row = (words, kind, remove) => el("li", {}, el("span", { text: words }), el("span", { className: "kind", text: kind }), small("Remove", remove));
  const list = (rows) => (rows.length ? el("ul", { className: "plist" }, ...rows) : null);
  const time = (label, value = "") => el("c-field", { bare: true, label, placeholder: "05:00", value, maxlength: 5, className: "mins" });
  const day = (label, options) => el("c-select", { bare: true, size: "small", label, options });
  const read = (field) => {
    const at = minutes(field.value);
    if (at === null) { toast("A time is written 05:00"); field.focus(); }
    return at;
  };
  const draw = () => {
    const which = day("Day", [{ value: "", label: "Every day" }, ...DAYS.map((d, i) => ({ value: String(i), label: d }))]);
    const at = time("Time");
    const days = coming();
    const [fromDay, untilDay] = [day("From day", days), day("Until day", days)];
    const [from, until] = [time("From"), time("Until")];
    const why = el("c-field", { bare: true, label: "Reason", placeholder: "Reason", maxlength: 100, className: "why" });
    fromDay.addEventListener("change", () => { if (Number(untilDay.value) < Number(fromDay.value)) untilDay.value = fromDay.value; });
    const steps = plan.warn.join(",");
    const warn = el("c-select", { size: "small", label: "Players are told", value: steps,
      options: [...WARN, ...(WARN.some(([v]) => v === steps) ? [] : [[steps, `${plan.warn.join(", ")} minutes before`]])].map(([value, label]) => ({ value, label })) });
    warn.addEventListener("change", () => save({ ...plan, warn: warn.value ? warn.value.split(",").map(Number) : [] }));
    root.replaceChildren(...[
      s.planned?.failed ? el("p", { className: "spec", text: `The last planned stop failed: ${s.planned.failed}` }) : null,
      el("h3", { text: "Restarts" }),
      list(plan.restarts.map((r) => row(daysOf(r.days), hhmm(r.at), () => save({ ...plan, restarts: plan.restarts.filter((x) => x !== r) })))),
      el("div", { className: "row restarts" }, which, at, small("Add restart", () => {
        const t = read(at);
        if (t !== null) save({ ...plan, restarts: withRestart(plan.restarts, which.value === "" ? null : Number(which.value), t) });
      })),
      el("h3", { text: "Downtime" }),
      list(plan.down.map((d) => row(`${moment(d.from)} until ${moment(d.until)}`, d.why, () => save({ ...plan, down: plan.down.filter((x) => x !== d) })))),
      el("div", { className: "row down" }, el("span", { text: "From" }), fromDay, from, el("span", { text: "until" }), untilDay, until, why, small("Add downtime", () => {
        const [a, b] = [read(from), read(until)];
        if (a === null || b === null) return;
        const d = { from: Math.max(onDay(fromDay.value, a), Math.ceil(Date.now() / 1000)), until: onDay(untilDay.value, b), why: why.value.trim() };
        if (d.until <= d.from) { toast("Downtime ends after it begins"); return; }
        if (d.until * 1000 <= Date.now()) { toast("That time is over"); return; }
        save({ ...plan, down: [...plan.down, d].sort((x, y) => x.from - y.from) });
      })),
      el("h3", { text: "Warning" }),
      warn,
      el("p", { className: "spec", text: s.can.say ? "In the game, and on this page all the time before. The world is saved and backed up before each stop."
        : "On this page: this game takes no messages from its server. The world is saved and backed up before each stop." }),
    ].filter(Boolean));
  };
  draw();
  return root;
}
