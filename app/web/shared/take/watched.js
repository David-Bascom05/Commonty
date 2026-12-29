// The folders of this computer an app watches for new files (app/shared/take,
// watched.rs), as one section of the app's settings: the list, how the pass is
// going, and the buttons. It knows no app: `ask(what)` asks the app's own
// device part ("view", "add", "now", or "remove" with `at`) and gives back
// what it said; `stopping(name)` names a folder's Stop for a reader; `words`
// are the app's own for what is done with a file; `note` is a row under the
// folders, its title and what is said with it; `which`: those that did not
// come in are named, each with why
"use strict";

import { el } from "../../kit/dom.js";

// one that did not come in, told as "its name: why"
const missed = (f) => { const at = f.indexOf(": "); return el("c-row", { icon: "warn", title: at < 0 ? f : f.slice(0, at), meta: at < 0 ? "" : f.slice(at + 2) }); };

// The page is drawn afresh when a look ends, maybe while a folder is stopped on
// the one before: the changes begun and answered are counted for both, and the
// one that shows looks again after each
let changes = 0;
const shown = new Set();

export function watched({ title, ask, when, fail, stopping, words = { going: "Backing up", missed: "not sent", now: "Back up now", act: "Back up" }, note, which = false }) {
  const button = (label, onclick, more) => el("c-button", { label, variant: "secondary", size: "small", onclick, ...more });
  const folders = el("div", { className: "card rows" });
  let again = 0, left = false;
  const show = (b) => {
    const state = b.running ? `${words.going}: ${b.done.toLocaleString()} of ${b.total.toLocaleString()}`
      : b.last ? `Last looked ${when(b.last)}, ${b.lastSent.toLocaleString()} new${b.failed.length ? `, ${b.failed.length} ${words.missed}` : ""}` : "";
    folders.replaceChildren(...(b.folders.length ? b.folders.map((f) => el("c-row", { icon: "folder", title: f.name,
      end: button("Stop", () => get("remove", { at: f.at }), { says: stopping(f.name) }) }))
      : [el("c-row", { icon: "folder", title: "No folders yet" })]),
    ...(note ? [el("c-row", { icon: "info", title: note[0], meta: note[1] })] : []),
    el("c-row", { icon: "again", title: words.now, meta: state, end: button(words.act, () => get("now"), {}) }),
    ...(which ? b.failed.map(missed) : []));
    clearTimeout(again);
    if (b.running && !left) again = setTimeout(() => get("view"), 1000);
  };
  // One that answers without the folders (a pass begun, a picker closed) is
  // asked for; so is one while something was changed, which may be from before
  const get = async (what, more = {}) => {
    const change = what !== "view", at = change ? ++changes : changes;
    try {
      const b = await ask(what, more).finally(() => {
        if (!change) return;
        changes++;
        for (const other of shown) if (other !== look) other();
      });
      if (b.folders && changes === at + change) show(b); else await get("view");
    } catch (e) { fail(e); }
  };
  const look = () => get("view");
  return {
    section: el("section", { className: "sect" }, el("div", { className: "sect-head" }, el("h2", { text: title }),
      button("Add a folder", () => get("add"), { icon: "plus" })), folders),
    start() { shown.add(look); return look(); },
    leave() { left = true; shown.delete(look); clearTimeout(again); },
  };
}
