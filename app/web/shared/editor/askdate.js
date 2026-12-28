// Asks for a day, a time if it has one, and when to remind of it, beside
// `anchor`. done(value), "" to take the date off its words. `ends`: it may have an
// end, `until`, which `done` is given too
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/notice.js";
import { place } from "../../kit/layer.js";
import { popover } from "../../kit/popover.js";
import "../../kit/select.js";
import { choices, due, inDays, read, sayTime, timeIn, write } from "./dates.js";

export function askDate(anchor, { now = "", until = "", ends = false, done }) {
  const had = read(now), was = had ?? { day: inDays(ends ? 0 : 1), time: "", before: ends ? null : 0 }, end = read(until);
  const day = el("c-field", { label: "Day", type: "date", value: was.day, required: true });
  // written as people write it; a phone has its own way to pick one
  const picks = matchMedia("(pointer: coarse)").matches;
  const hours = (label, now) => el("c-field", { label, ...(picks ? { type: "time", value: now } : { value: now && sayTime(now), placeholder: sayTime("15:30") }) });
  const time = hours("Time", was.time), last = el("c-field", { label: "Until", type: "date", value: end?.day ?? "", hidden: !ends }), lastTime = hours("Until the time", end?.time ?? "");
  // "" without one, null where it is none
  const hourIn = (f) => { const t = f.value.trim(); return !t ? "" : picks ? t.slice(0, 5) : timeIn(t); }, hour = () => hourIn(time);
  // the end: "" without one; null: said why it is none
  const ending = () => {
    if (!ends || (!last.value && !(hour() && lastTime.value.trim()))) return "";
    const to = hour() ? hourIn(lastTime) : "";
    if (to === null) { lastTime.error = `Type a time, as ${sayTime("15:30")}`; return null; }
    const v = write({ day: last.value || day.value, time: hour() ? to || hour() : "", before: null });
    if (v < write({ day: day.value, time: hour(), before: null })) { last.error = "This is before it begins"; return null; }
    return v;
  };
  const remind = el("c-select", { label: "Remind me" });
  const offer = (before) => {
    remind.options = choices({ time: hour(), before });
    remind.value = before === null ? "" : String(before);
  };
  offer(was.before);
  const chosen = () => (remind.value === "" ? null : Number(remind.value));
  const value = () => write({ day: day.value, time: hour() ?? "", before: chosen() });
  // one that will never come is said here, not found out later
  const late = el("c-notice", { tone: "warn", text: "That time has passed: there will be no reminder", hidden: true });
  const look = () => { lastTime.hidden = !ends || !hour(); day.error = last.error = lastTime.error = null; const at = due(value()); late.hidden = at === null || at > Date.now(); place(p.el, anchor); };
  time.addEventListener("input", () => { time.error = null; offer(chosen()); look(); });
  // (as it was understood)
  time.addEventListener("change", () => { if (!picks && hour()) time.value = sayTime(hour()); });
  lastTime.addEventListener("change", () => { if (!picks && hourIn(lastTime)) lastTime.value = sayTime(hourIn(lastTime)); });
  for (const f of [day, last, lastTime]) f.addEventListener("input", look);
  remind.addEventListener("change", look);
  const set = (to, until = "") => { p.close(); done(to, until); };
  const p = popover(anchor, { label: "Date", className: "editor-date", body: el("form", { noValidate: true, onsubmit: (e) => { // (WebKit refuses a day that was taken out again, and does not say so)
    e.preventDefault();
    for (const f of [day, last]) f.error = f.input.validity.badInput || (f === day && !read(f.value)) ? "Choose a whole day" : null;
    if (day.error || last.error) { place(p.el, anchor); (day.error ? day : last).focus(); return; }
    if (hour() === null) { time.error = `Type a time, as ${sayTime("15:30")}`; place(p.el, anchor); time.focus(); return; }
    const until = ending();
    if (until === null) { place(p.el, anchor); return; }
    set(value(), until);
  } }, day, time, last, lastTime, remind, late, el("div", { className: "go" },
    had ? el("c-button", { label: "Remove", variant: "quiet", onclick: () => set("") }) : null,
    el("c-button", { label: "Set date", size: "tiny", type: "submit" }))) });
  look();
}
