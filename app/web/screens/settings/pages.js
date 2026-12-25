// Settings, Pages (docs/design/pages.md): one column of choices, the same on
// every device of the account, and Back to Pages
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, go } from "../../app.js";

const ask = (action) => invoke("pages", { action });

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}

export function pagesTab() {
  const body = el("c-sections", { className: "tab pages-tab" }, el("div", { className: "empty", text: "Loading…" }));
  ask({ do: "prefs_read" }).then((p) => {
    const save = (change) => { Object.assign(p, change); ask({ do: "prefs", ...change }).catch(fail); };
    body.replaceChildren(
      el("section", { className: "sect" }, el("h2", { text: "Opening" }),
        el("div", { className: "card rows" },
          el("c-row", { icon: "file", title: "Open where I left off", meta: "Otherwise Pages opens on your first page",
            end: toggle("Open where I left off", p.resume !== false, (on) => save({ resume: on })) }))),
      el("section", { className: "sect" }, el("h2", { text: "Typing" }),
        el("div", { className: "card rows" },
          el("c-row", { icon: "code", title: "Markdown shortcuts", meta: "# for a heading, - for a list, [] for a to-do",
            end: toggle("Markdown shortcuts", p.shortcuts !== false, (on) => save({ shortcuts: on })) }))),
      el("c-button", { label: "Back to Pages", full: true, onclick: () => go("pages") }));
  }).catch((e) => { body.replaceChildren(el("div", { className: "empty", text: "Pages could not be read" }), el("c-button", { label: "Back to Pages", full: true, onclick: () => go("pages") })); fail(e); });
  return body;
}
