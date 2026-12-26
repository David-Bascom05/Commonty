// A button in a page (docs/design/pages.md, Buttons): what it says and the lines
// it adds are asked here, those lines written as in a page and kept as Markdown
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import { popup } from "../../kit/popup.js";
import { LINES } from "../../shared/editor/adds.js";
import { textEditor } from "../../shared/editor/text.js";

// `done({ text, button })` once it is set
export function askButton({ text = "", button = "- [ ] ", open, fail, done }) {
  const name = el("c-field", { label: "Name", value: text, required: true, placeholder: "Add a task" });
  const what = textEditor({ value: button, label: "Lines it adds", small: true, kinds: LINES, open, fail });
  // (the first thing in the text is its box to tick: the words are what is meant)
  name.addEventListener("keydown", (e) => { if (e.key === "Tab" && !e.shiftKey) { e.preventDefault(); what.focus("end"); } });
  const p = popup({ title: "Button", className: "pages-pop small", body: el("form", { className: "pbuttonform", onsubmit: (e) => {
    e.preventDefault();
    if (!name.value.trim()) { name.focus(); return; }
    p.close();
    done({ text: name.value.trim(), button: what.value });
  } }, name, el("div", { className: "adds" }, el("span", { className: "label", text: "Lines it adds" }), what.el),
  el("div", { className: "go" }, el("c-button", { label: "Save", type: "submit" }))) });
}
