// The TV's PIN, pressed on a pad by a remote's arrows, or typed on a remote
// that has digits. The app checks it and counts the tries; this only asks.
"use strict";

import { el } from "../../kit/dom.js";
import { PIN_LENGTH } from "../../kit/pin.js";
import { focused } from "./remote.js";

const minutes = (s) => (s > 60 ? `${Math.ceil(s / 60)} minutes` : `${s} seconds`);

// `wait`: seconds until a try; `unlock(pin)`: whether it was right
export function lockScreen(wait, unlock) {
  let pin = "", busy = false;
  const dots = el("div", { className: "tv-dots", role: "img" });
  const said = el("p", { className: "tv-said", role: "status" });
  const press = (label, fn, more = {}) => el("c-button", { label, variant: "secondary", onclick: fn, ...more });
  const line = (...of) => el("div", { className: "tv-row", dataset: { line: "" } }, ...of);
  const digit = (d) => press(d, () => add(d));
  const pad = el("div", { className: "tv-pad" }, ...["123", "456", "789"].map((l) => line(...[...l].map(digit))),
    line(digit("0"), press("Delete", () => cut(), { className: "wide" })));
  const page = el("section", { className: "tv-gate" }, el("div", { className: "tv-words" },
    el("c-logo", { tone: "light" }), el("h1", { text: "This TV's PIN" }), dots, said,
    el("p", { className: "tv-small", text: "Forgotten? Set another on your phone or computer: Settings, Account, TVs." })), pad);
  const draw = () => {
    dots.ariaLabel = `${pin.length} of ${PIN_LENGTH} digits`;
    dots.replaceChildren(...Array.from({ length: PIN_LENGTH }, (_, i) => el("i", { className: i < pin.length ? "on" : "" })));
  };
  const say = (secs) => {
    const was = pad.hidden;
    pad.hidden = secs > 0;
    if (secs > 0) said.textContent = `Too many wrong tries. Try again in ${minutes(secs)}.`;
    else if (was) { said.textContent = ""; focused(pad); }
  };
  function cut() { if (!busy) { pin = pin.slice(0, -1); draw(); } }
  async function add(d) {
    if (busy || pad.hidden) return;
    if (!pin) said.textContent = "";
    pin += d;
    draw();
    if (pin.length < PIN_LENGTH) return;
    busy = true;
    let why = "That is not this TV's PIN.";
    try { if (await unlock(pin)) return; } catch (e) { why = String(e); }
    [pin, busy] = ["", false];
    if (!pad.hidden) said.textContent = why;
    draw();
  }
  draw();
  say(wait);
  return { page, say, key: (k) => {
    if (/^\d$/.test(k)) add(k); else if (k === "Backspace") cut(); else return false;
    return true;
  } };
}
