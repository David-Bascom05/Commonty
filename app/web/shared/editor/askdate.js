// Asks for a day, a time if it has one, and when to remind of it, beside
// `anchor`. done(value), "" to take the date off its words
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import { popover } from "../../kit/popover.js";
import "../../kit/select.js";
import { choices, inDays, read, write } from "./dates.js";

export function askDate(anchor, { now = "", done }) {
  const had = read(now), was = had ?? { day: inDays(0), time: "", before: 0 };
  const day = el("c-field", { label: "Day", type: "date", value: was.day, required: true });
  const time = el("c-field", { label: "Time", type: "time", value: was.time });
  const remind = el("c-select", { label: "Remind me" });
  const offer = (before) => {
    remind.options = choices({ time: time.value, before });
    remind.value = before === null ? "" : String(before);
  };
  offer(was.before);
  const chosen = () => (remind.value === "" ? null : Number(remind.value));
  time.addEventListener("input", () => offer(chosen()));
  const set = (to) => { p.close(); done(to); };
  const p = popover(anchor, { label: "Date", className: "editor-date", body: el("form", { onsubmit: (e) => {
    e.preventDefault();
    if (read(day.value)) set(write({ day: day.value, time: time.value.slice(0, 5), before: chosen() }));
  } }, day, time, remind, el("div", { className: "go" },
    had ? el("c-button", { label: "Remove", variant: "quiet", onclick: () => set("") }) : null,
    el("c-button", { label: "Set date", size: "tiny", type: "submit" }))) });
}
