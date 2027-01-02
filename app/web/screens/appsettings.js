// An app's own settings page, one part for every app (David, on 0.14: an app's
// settings live inside the app, Commonty's Settings has no tab per app). A
// title, a way back to the app, sections of rows from the kit. An app gives
// its name, where Back goes, and what the page holds; this draws it, says when
// it could not be read, and is the same everywhere.
"use strict";

import { says } from "../kit/failure.js";
import { el } from "../kit/dom.js";
import { fail, go } from "../app.js";

// a titled section of rows
export const section = (title, ...rows) =>
  el("section", { className: "sect" }, el("h2", { text: title }), el("div", { className: "card rows" }, ...rows.filter(Boolean)));

// a section that holds something of its own (a note, a form), not a list of rows
export const block = (title, ...children) => el("section", { className: "sect" }, el("h2", { text: title }), ...children.filter(Boolean));

export function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  // shown as the app has it, whatever became of the change
  t.addEventListener("change", (e) => Promise.resolve(change(e.detail)).then((now) => { if (typeof now === "boolean") t.checked = now; }));
  return t;
}

export function select(label, options, value, change) {
  return el("c-select", { bare: true, size: "small", label, value, onchange: (e) => change(e.detail), options: options.map(([v, words]) => ({ value: v, label: words })) });
}

// the screen of an app's settings: `load()` answers the sections (or a list of
// nodes), and may be asked again by the page itself when something changed
export function appSettings({ app, label, load }) {
  const toApp = () => go(app);
  return {
    frame: "app",
    service: label,
    render() {
      const body = el("div", { className: "aset-body" }, el("div", { className: "empty", text: "Loading…" }));
      Promise.resolve().then(load).then(
        (parts) => body.replaceChildren(...[].concat(parts).filter(Boolean)),
        (e) => { body.replaceChildren(says(el("div", { className: "empty" }), `${label} could not be read: ${e}`)); });
      return el("div", { className: "aset", dataset: { app } },
        el("div", { className: "aset-head" },
          el("c-button", { label: `← ${label}`, variant: "secondary", size: "small", onclick: toApp }),
          el("h1", { text: `${label} settings` })),
        body);
    },
    // Back goes to the app, never on to Commonty's Settings
    back() { toApp(); return true; },
  };
}
