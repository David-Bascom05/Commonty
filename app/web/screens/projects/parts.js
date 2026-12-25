// What Projects' pages share: the kit's parts as they use them, and a draw
// that never takes a field away from someone typing in it
"use strict";

import { el, icon } from "../../kit/dom.js";

// a small action in a row or a bar
export function act(label, onclick, { variant = "secondary", ic, cls = "", title } = {}) {
  return el("c-button", { className: `pj-act ${cls}`.trim(), label, variant, size: "tiny", icon: ic, title, onclick });
}

// "+ Add ..." under a list
export const addLine = (label, onclick) => act(label, onclick, { variant: "quiet", ic: "plus", cls: "pj-addline" });

// the way back, as on every other app's pages
export function backLink(label, onclick) {
  return el("button", { type: "button", className: "back-link", onclick }, icon("back"), el("span", { text: label })); // the .back-link of every app (app.css): no part of the kit yet
}

// one of a few ways to look at the same thing
export function seg(ariaLabel, options, active, onpick) {
  return el("c-tabs", { className: "pj-seg", ariaLabel, tabs: options.map(([key, label]) => ({ key, label })), active, onchange: (e) => onpick(e.detail) });
}

export const field = (label, props = {}) => el("c-field", { label, ...props });

export const note = (text) => el("c-notice", { className: "pj-note bad", tone: "warn", text });

// draws now, or once the person has left the field they are typing in
const waiting = new WeakMap(); // root -> the field it waits for
export function drawIdle(root, draw) {
  const at = document.activeElement;
  if (!root.contains(at) || !at.matches("textarea, input:not([type=checkbox], [type=radio], [type=search])")) { draw(); return; }
  if (waiting.get(root) === at) return;
  waiting.set(root, at);
  // a moment later: the press that left the field finds its button still there
  at.addEventListener("blur", () => setTimeout(() => { waiting.delete(root); if (root.isConnected) drawIdle(root, draw); }, 300), { once: true });
}

// a list row whose action does `run`: the kit's row takes it as a property,
// where el() would only listen for an event of that name
export function actRow(props, run) {
  const r = el("c-row", props);
  r.onaction = run;
  return r;
}
