// Asks for a day, a time if it has one, and when to remind of it, beside
// `anchor`. done(value), "" to take the date off its words
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/notice.js";
import { place } from "../../kit/layer.js";
import { popover } from "../../kit/popover.js";
import "../../kit/select.js";
import { choices, due, inDays, read, sayTime, timeIn, write } from "./dates.js";

export function askDate(anchor, { now = "", done }) {
  const had = read(now), was = had ?? { day: inDays(1), time: "", before: 0 };
  const day = el("c-field", { label: "Day", type: "date", value: was.day, required: true });
  // written as people write it; a phone has its own way to pick one
  const picks = matchMedia("(pointer: coarse)").matches;
  const time = el("c-field", { label: "Time", ...(picks ? { type: "time", value: was.time } : { value: was.time && sayTime(was.time), placeholder: sayTime("15:30") }) });
  // "" without one, null where it is none
  const hour = () => { const t = time.value.trim(); return !t ? "" : picks ? t.slice(0, 5) : timeIn(t); };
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
  const look = () => { const at = due(value()); late.hidden = at === null || at > Date.now(); place(p.el, anchor); };
  time.addEventListener("input", () => { time.error = null; offer(chosen()); look(); });
  // (as it was understood)
  time.addEventListener("change", () => { if (!picks && hour()) time.value = sayTime(hour()); });
  day.addEventListener("input", look);
  remind.addEventListener("change", look);
  const set = (to) => { p.close(); done(to); };
  const p = popover(anchor, { label: "Date", className: "editor-date", body: el("form", { onsubmit: (e) => {
    e.preventDefault();
    if (hour() === null) { time.error = `Type a time, as ${sayTime("15:30")}`; place(p.el, anchor); time.focus(); return; }
    if (read(day.value)) set(value());
  } }, day, time, remind, late, el("div", { className: "go" },
    had ? el("c-button", { label: "Remove", variant: "quiet", onclick: () => set("") }) : null,
    el("c-button", { label: "Set date", size: "tiny", type: "submit" }))) });
}
