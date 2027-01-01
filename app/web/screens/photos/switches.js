// What Photos does by itself, a line with a switch each (docs/design/photos.md,
// Settings of Photos). The lines and their names are the device's
// (core/photos/store/src/switches.rs); a part of another shows while that is on.
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/toggle.js";

// `ask(action)` asks the device. The card's body; `start` when the app is
// ready. `some(yes)` is told whether there is a line at all
export function switches({ ask, fail, some }) {
  const body = el("div", { className: "ph-switches" });
  const show = (lines) => {
    some(lines.length > 0);
    const on = (key) => lines.find((l) => l.key === key)?.on ?? false;
    body.replaceChildren(...lines.filter((l) => !l.of || on(l.of)).map((l) => el("div", { className: l.of ? "ph-line part" : "ph-line", dataset: { key: l.key } },
      el("span", { text: l.name }), el("c-toggle", { label: l.name, checked: l.on, onchange: (e) => set(l.key, e.detail) }))));
  };
  const read = () => ask({ do: "switches" }).then(show, fail);
  // drawn anew, the keyboard stays on the switch; one not taken goes back to what is so
  const set = (key, on) => ask({ do: "switch", key, on }).then((lines) => {
    show(lines);
    body.querySelector(`[data-key="${key}"] c-toggle button`)?.focus();
  }, (e) => { fail(e); return read(); });
  return { body, start: read };
}
