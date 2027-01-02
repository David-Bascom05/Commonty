// What Photos does by itself, a line with a switch each (docs/design/photos.md,
// Settings of Photos). The lines and their names are the device's
// (core/photos/store/src/switches.rs); a part of another shows while that is on.
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/row.js";
import "../../kit/toggle.js";

const ICONS = { memories: "clock", people: "person", looks: "search" };

// `ask(action)` asks the device. The rows; `start` reads them
export function switches({ ask, fail }) {
  const body = el("div", { className: "ph-switches" });
  const show = (lines) => {
    const on = (key) => lines.find((l) => l.key === key)?.on ?? false;
    body.replaceChildren(...lines.filter((l) => !l.of || on(l.of)).map((l) => el("c-row", { className: l.of ? "part" : "", dataset: { key: l.key },
      icon: ICONS[l.of ?? l.key] ?? "photos", title: l.name, end: el("c-toggle", { label: l.name, checked: l.on, onchange: (e) => set(l.key, e.detail) }) })));
  };
  const read = () => ask({ do: "switches" }).then(show);
  // drawn anew, the keyboard stays on the switch; one not taken goes back to what is so
  const set = (key, on) => ask({ do: "switch", key, on }).then((lines) => {
    show(lines);
    body.querySelector(`[data-key="${key}"] c-toggle button`)?.focus();
  }, (e) => { fail(e); return read().catch(fail); });
  return { body, start: read };
}
