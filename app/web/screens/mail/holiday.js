// The holiday notice: its row and window in Mail's settings, and the line above
// the inbox while it is on. The mail service answers with it, so it is offered
// once that service has said it can.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail, invoke, toast, when } from "../../app.js";

const ask = (action) => invoke("mail", { action });
const two = (n) => String(n).padStart(2, "0");
const day = (d) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
const secs = (d) => Math.floor(d / 1000);
// midnight of a day as the field has it, `more` days on, by the person's clock
const midnight = (value, more = 0) => { const [y, m, d] = value.split("-").map(Number); return new Date(y, m - 1, d + more); };
const last = (h) => when(h.until - 1);

const state = (h) => (h.from * 1000 > Date.now() ? `From ${when(h.from)} to ${last(h)}` : `On until ${last(h)}`);

function holidayPopup(h, done) {
  const today = new Date(), again = h.on;
  const first = el("c-field", { label: "First day", type: "date", required: true, value: day(again ? new Date(h.from * 1000) : today) });
  const end = el("c-field", { label: "Last day", type: "date", required: true, value: day(again ? new Date((h.until - 1) * 1000) : new Date(today.getFullYear(), today.getMonth(), today.getDate() + 7)) });
  const words = el("c-field", { label: "Message", lines: 5, maxlength: 2000, required: true, value: h.text, placeholder: "I am away until Monday and will answer then." });
  const outside = el("c-check", { label: "Also answer people outside Commonty", checked: h.outside, hidden: !h.outsideAble });
  const save = el("c-button", { label: again ? "Save" : "Turn on", onclick: () => form.requestSubmit() });
  const form = el("form", { className: "holiday-form", noValidate: true, onsubmit: async (e) => {
    e.preventDefault();
    if (!first.value || !end.value) return (first.value ? end : first).focus();
    const from = secs(midnight(first.value)), until = secs(midnight(end.value, 1));
    end.error = until <= from ? "Before the first day" : until * 1000 <= Date.now() ? "That day has passed" : until - from > 366 * 86400 ? "At most a year" : "";
    if (end.error) return end.focus();
    if (!words.value.trim()) return words.focus();
    save.busy = true;
    try { await ask({ do: "holidaySave", text: words.value, from, until, outside: !outside.hidden && outside.checked }); p.close(); done(); }
    catch (why) { fail(why); } finally { save.busy = false; }
  } }, el("div", { className: "days" }, first, end), words, outside);
  const p = popup({ title: "Holiday notice", className: "small", body: form, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), save] });
  words.focus();
}

const off = async (then) => {
  try { await ask({ do: "holidayEnd" }); toast("Holiday notice off"); then(); } catch (e) { fail(e); }
};

// in Mail's settings: what this device knows at once, and the service asked behind it
export function holidaySection(section) {
  const part = section("Holiday notice"), rows = part.lastChild;
  part.hidden = true;
  const draw = (h) => {
    // nothing is known of such notices: none is offered
    if (!h) { part.hidden = true; return; }
    part.hidden = !(h.able || (h.able === null && h.on));
    const row = el("c-row", { icon: "calendar", title: h.on ? state(h) : "Off", meta: h.on ? h.text.split("\n").map((l) => l.trim()).filter(Boolean).join(", ") : "Whoever writes to you is told that you are away",
      action: h.on ? "Edit" : "Write", onaction: () => holidayPopup(h, look) });
    if (h.on) { row.action2 = "Turn off"; row.onaction2 = () => off(look); }
    rows.replaceChildren(row);
  };
  const look = async () => {
    try { draw(await ask({ do: "holiday" })); } catch (e) { rows.replaceChildren(el("c-notice", { tone: "warn", failure: e })); part.hidden = false; return; }
    // no connection: what is here stands, and the service hears of it later
    try { draw(await ask({ do: "holiday", ask: true })); } catch (e) { console.error("mail: the holiday notice, no answer", e); }
  };
  look();
  return part;
}

// above the inbox, while people are answered with it
export async function holidayLine(line) {
  let h;
  try { h = await ask({ do: "holiday" }); } catch (e) { console.error("mail: the holiday notice is not read", e); return; }
  const on = h?.on && h.from * 1000 <= Date.now();
  line.hidden = !on;
  line.replaceChildren(...(on ? [el("span", { text: `Holiday notice on until ${last(h)}` }), el("c-button", { label: "Turn off", size: "tiny", variant: "secondary", onclick: () => off(() => holidayLine(line)) })] : []));
}
