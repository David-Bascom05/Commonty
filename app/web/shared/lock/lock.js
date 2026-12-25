"use strict";

import { el, icon } from "../kit/dom.js";
import "../kit/button.js";
import "../kit/notice.js";
import "../kit/pin.js";

// The lock card: the person, what is locked, the device PIN and Unlock.
// Commonty's own lock screen and Passwords' unlock (over the page) are this
// one card, over `who`'s name; `needsPin()` says whether this device asks its
// PIN. `unlock(pin)` gets the PIN taken from the field (emptied before
// it is awaited, so nothing in the page keeps it) and throws to show why
// not; `below` are links under the button, `action` its label
export function lockCard({ id, who, needsPin, state, unlock, below = [], action = "Unlock" }) {
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const pin = needsPin() ? el("c-pin", { id, label: "Device PIN", autofocus: true }) : null;
  const taken = () => { const v = pin.value; pin.value = ""; return v; };
  const f = el("form", { noValidate: true },
    pin,
    el("c-button", { label: action, type: "submit", full: true, autofocus: !needsPin() }),
    problem,
    ...below);
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const call = unlock(needsPin() ? taken() : null);
    try {
      await call;
    } catch (err) {
      problem.failure = err;
      problem.hidden = false;
    }
  });
  return el("div", { className: "card-in" },
    el("span", { className: "avatar", text: (who || "?").slice(0, 1).toUpperCase() }),
    el("div", { className: "who" }, el("h1", { text: who }),
      el("span", { className: "state" }, icon("lock"), state)),
    f);
}
