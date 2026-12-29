// Mail put off until a time: the times offered, and one the person picks
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail, isToday, when } from "../../app.js";

const DAY = 86400000;
const secs = (d) => Math.floor(d / 1000);
// `days` from today at an hour of the person's own clock
const at = (days, hour) => { const d = new Date(); return new Date(d.getFullYear(), d.getMonth(), d.getDate() + days, hour); };

// a time to come as it is said: "6:00 PM", "Tomorrow, 8:00 AM"
export function until(s) {
  const d = new Date(s * 1000), time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (isToday(s)) return time;
  const days = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()) - at(0, 0)) / DAY);
  if (days === 1) return `Tomorrow, ${time}`;
  return `${days < 7 ? d.toLocaleDateString(undefined, { weekday: "short" }) : when(s)}, ${time}`;
}

// the same inside a sentence
export const within = (s) => until(s).replace("Tomorrow", "tomorrow");

function ask(title, yes, then) {
  const first = at(1, 8), two = (n) => String(n).padStart(2, "0");
  const day = el("c-field", { label: "Day", type: "date", required: true, value: `${first.getFullYear()}-${two(first.getMonth() + 1)}-${two(first.getDate())}` });
  const time = el("c-field", { label: "Time", type: "time", required: true, value: "08:00" });
  const go = el("c-button", { label: yes, onclick: () => form.requestSubmit() });
  const form = el("form", { className: "pick-time", onsubmit: (e) => {
    e.preventDefault();
    const d = new Date(`${day.value}T${time.value}`);
    if (!(d > Date.now())) { day.error = "That time has passed"; return; }
    p.close();
    then(secs(d));
  } }, day, time);
  const p = popup({ title, className: "small", body: form, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), go] });
  day.focus();
}

// the menu's times. `title` and `yes`: what the one picked by hand is asked with
export function times(then, title, yes) {
  const now = new Date(), today = now.getDay();
  const all = [
    now.getHours() < 17 && ["Later today", at(0, 18)],
    ["Tomorrow", at(1, 8)],
    today > 0 && today < 5 && ["This weekend", at(6 - today, 8)],
    today !== 0 && ["Next week", at(8 - today, 8)],
  ].filter(Boolean);
  return [...all.map(([label, d]) => ({ label, hint: `${label === "Later today" ? "" : `${d.toLocaleDateString(undefined, { weekday: "short" })}, `}${d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}`, onpick: () => Promise.resolve(then(secs(d))).catch(fail) })),
    "-", { label: "Pick a time", icon: "calendar", onpick: () => ask(title, yes, then) }];
}
