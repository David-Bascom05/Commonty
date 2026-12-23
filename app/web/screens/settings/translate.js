// Settings, Translate (docs/design/translator.md): the model files on this
// device, and Delete
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, go, size } from "../../app.js";

const ask = (action) => invoke("translate", { action });

export function translateTab() {
  const body = el("div", { className: "tab translate-tab" }, el("div", { className: "empty", text: "Loading…" }));
  const draw = (s) => {
    const here = s.models.here;
    const row = el("c-row", { icon: "translate", title: "Translation files", meta: here ? size(here) : "Not downloaded",
      ...(here ? { action: "Delete", danger: true, confirm: "Delete the files?" } : {}) });
    row.onaction = () => ask({ do: "delete" }).then(draw, fail);
    body.replaceChildren(
      el("section", { className: "sect" }, el("h2", { text: "Files on this device" }), el("div", { className: "card rows" }, row)),
      el("c-button", { label: "Back to Translate", full: true, onclick: () => go("translate") }));
  };
  ask({ do: "state" }).then(draw, (e) => { body.replaceChildren(el("div", { className: "empty", text: "Translate is not available here" })); fail(e); });
  return body;
}
