// The folders of this computer an app watches for new files (app/shared/take,
// watched.rs): the list, how the pass is going, and the buttons. It knows no
// app: `ask(what)` asks the app's own device part ("view", "add", "now", or
// "remove" with `at`) and gives back what it said; `look` is what the app's
// classes start with; `button(text, press, more)` makes one of the app's
// buttons; `stopping(name)` names a folder's Stop for a reader; `words` are
// the app's own for what is done with a file; `which`: those that did not
// come in are named, each with why
"use strict";

import { el } from "../../kit/dom.js";

export function watched({ ask, look, button, when, fail, stopping, words = { going: "Backing up", missed: "not sent", now: "Back up now" }, which = false }) {
  const c = (name) => `${look}-${name}`;
  const folders = el("div", { className: c("folders") });
  const state = el("p", { className: c("status") });
  const missed = which ? el("div", { className: c("missed") }) : null;
  let again = 0, left = false;
  const show = (b) => {
    folders.replaceChildren(...(b.folders.length ? b.folders.map((f) => el("div", { className: c("line") }, el("span", { text: f.name }),
      button("Stop", () => get("remove", { at: f.at }), { ariaLabel: stopping(f.name) })))
      : [el("p", { className: c("status"), text: "No folders yet" })]));
    state.textContent = b.running ? `${words.going}: ${b.done.toLocaleString()} of ${b.total.toLocaleString()}`
      : b.last ? `Last looked ${when(b.last)}, ${b.lastSent.toLocaleString()} new${b.failed.length ? `, ${b.failed.length} ${words.missed}` : ""}` : "";
    missed?.replaceChildren(...b.failed.map((f) => el("p", { className: c("status"), text: f })));
    clearTimeout(again);
    if (b.running && !left) again = setTimeout(() => get("view"), 1000);
  };
  // One that answers without the folders (a pass begun, a picker closed) is
  // asked for; so is one while something was changed, which may be from before
  let changes = 0; // begun, and answered
  const get = async (what, more = {}) => {
    const change = what !== "view", at = change ? ++changes : changes;
    try {
      const b = await ask(what, more).finally(() => { if (change) changes++; });
      if (b.folders && changes === at + change) show(b); else await get("view");
    } catch (e) { fail(e); }
  };
  return {
    parts: [folders, state, ...(missed ? [missed] : []), el("div", { className: c("tools") },
      button("Add a folder", () => get("add"), { primary: true }), button(words.now, () => get("now"), {}))],
    start: () => get("view"),
    leave() { left = true; clearTimeout(again); },
  };
}
