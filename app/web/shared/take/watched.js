// The folders of this computer an app watches for new files (app/shared/take,
// watched.rs), as one section of the app's settings: the list, how the pass is
// going, and the buttons. It knows no app: `ask(what)` asks the app's own
// device part ("view", "add", "now", or "remove" with `at`) and gives back
// what it said; `stopping(name)` names a folder's Stop for a reader; `words`
// are the app's own for what is done with a file
"use strict";

import { el } from "../../kit/dom.js";

export function watched({ title, ask, when, fail, stopping, words = { going: "Backing up", missed: "not sent", now: "Back up now", act: "Back up" } }) {
  const button = (label, onclick, more) => el("c-button", { label, variant: "secondary", size: "small", onclick, ...more });
  const folders = el("div", { className: "card rows" });
  let again = 0, left = false;
  const show = (b) => {
    const state = b.running ? `${words.going}: ${b.done.toLocaleString()} of ${b.total.toLocaleString()}`
      : b.last ? `Last looked ${when(b.last)}, ${b.lastSent.toLocaleString()} new${b.failed.length ? `, ${b.failed.length} ${words.missed}` : ""}` : "";
    folders.replaceChildren(...(b.folders.length ? b.folders.map((f) => el("c-row", { icon: "folder", title: f.name,
      end: button("Stop", () => get("remove", { at: f.at }), { title: stopping(f.name) }) }))
      : [el("c-row", { icon: "folder", title: "No folders yet" })]),
    el("c-row", { icon: "again", title: words.now, meta: state, end: button(words.act, () => get("now"), {}) }));
    clearTimeout(again);
    if (b.running && !left) again = setTimeout(() => get("view"), 1000);
  };
  // one that answers without the folders (a pass begun, a picker closed): asked for
  const get = (what, more = {}) => ask(what, more).then((b) => (b.folders ? show(b) : get("view")), fail);
  return {
    section: el("section", { className: "sect" }, el("div", { className: "sect-head" }, el("h2", { text: title }),
      button("Add a folder", () => get("add"), { icon: "plus" })), folders),
    start: () => get("view"),
    leave() { left = true; clearTimeout(again); },
  };
}
