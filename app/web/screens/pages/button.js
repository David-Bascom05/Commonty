// A button in a page (docs/design/pages.md, Buttons): what it says and the lines
// it adds are asked here, those lines written as in a page and kept as Markdown
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import { LINES } from "../../shared/editor/adds.js";
import { textEditor } from "../../shared/editor/text.js";

// `done({ text, button })` once it is set: with Save, or as the panel closes, for
// what was written is never lost. One without a name is none.
// `at(label, body, onclose)`: the panel at its line
export async function askButton({ text = "", button = "- [ ] ", open, fail, done, at }) {
  let set = false;
  const name = el("c-field", { label: "Name", value: text, required: true, placeholder: "Add a task" });
  const what = textEditor({ value: button, label: "Lines it adds", small: true, kinds: LINES, open, fail });
  // (the first thing in the text is its box to tick: the words are what is meant)
  name.addEventListener("keydown", (e) => { if (e.key === "Tab" && !e.shiftKey) { e.preventDefault(); what.focus("end"); } });
  const p = await at("Button", el("form", { className: "pbuttonform", onsubmit: (e) => {
    e.preventDefault();
    set = Boolean(name.value.trim());
    if (set) p.close(); else name.focus();
  } }, name, el("div", { className: "adds" }, el("span", { className: "label", text: "Lines it adds" }), what.el),
  el("div", { className: "go" }, el("c-button", { label: "Save", type: "submit" }))),
  () => { const said = name.value.trim(); if (said && (said !== text || what.value !== button || set)) done({ text: said, button: what.value }); });
}
