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
  return el("button", { type: "button", className: "back-link", onclick }, icon("back"), el("span", { text: label })); // app.css's own, on every app's pages
}

// one of a few ways to look at the same thing
export function seg(ariaLabel, options, active, onpick) {
  return el("c-tabs", { className: "pj-seg", ariaLabel, tabs: options.map(([key, label]) => ({ key, label })), active, onchange: (e) => onpick(e.detail) });
}

// one of a list: `options` [[value, label]], or [{ title, options }] for groups.
// `label` is said, and shown before it with `shown`
export function choose(label, value, options, onchange, { shown = false, disabled = false, cls = "" } = {}) {
  const pick = el("c-select", { className: cls, bare: true, size: "small", label, value: String(value ?? ""), disabled,
    options: options.map(([v, t]) => ({ value: String(v), label: t })), onchange: (e) => onchange?.(e.detail) });
  return shown ? el("span", { className: "pj-select" }, el("span", { className: "k", ariaHidden: "true", text: label }), pick) : pick;
}

// a button that is only an icon
export const only = (ic, label, onclick, cls = "") => el("c-iconbutton", { className: `pj-only ${cls}`.trim(), icon: ic, label, size: "small", onclick });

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
