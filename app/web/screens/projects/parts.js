// What Projects' pages share: the kit's parts as they use them, and a draw
// that never takes a field away from someone typing in it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { writingIn } from "./written.js";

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

// Words of the page itself, written where they stand (a heading, a line under
// it), wrapped as they are read: saved when left, Esc puts them back
export function inPlace(tag, { text, cls, label, hint = "", needed = false, save }) {
  const e = el(tag, { className: `pj-inplace ${cls}`, text, title: label, spellcheck: true, dataset: { hint } });
  e.contentEditable = "plaintext-only";
  const words = () => e.textContent.replace(/\s+/gu, " ").trim();
  e.addEventListener("keydown", (k) => {
    if (k.isComposing) return;
    if (k.key === "Enter") { k.preventDefault(); e.blur(); }
    if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); e.textContent = text; e.blur(); }
  });
  e.addEventListener("blur", () => {
    const now = words();
    if (now === text || (needed && !now)) { e.textContent = text; return; }
    e.textContent = now;
    text = now;
    save(now);
  });
  return e;
}

// a field as high as what is in it
export function growing(box) {
  const fit = () => { box.style.height = "auto"; box.style.height = `${box.scrollHeight}px`; };
  // its width says how its words wrap; its height is set here, and set in the
  // next frame, as a change of it while sizes are told is told as an error
  let wide = -1;
  new ResizeObserver(() => { if (box.offsetWidth === wide) return; wide = box.offsetWidth; requestAnimationFrame(fit); }).observe(box);
  box.addEventListener("input", fit);
  return box;
}

export const note = (text) => el("c-notice", { className: "pj-note bad", tone: "warn", text });

// draws now, or once the person has left the field they are typing in
const waiting = new WeakMap(); // root -> the field it waits for
export function drawIdle(root, draw) {
  // a moment later: the press that left the field finds its button still there
  const later = () => setTimeout(() => { waiting.delete(root); if (root.isConnected) drawIdle(root, draw); }, 300);
  const text = writingIn(root);
  if (text) {
    if (waiting.get(root) !== text) { waiting.set(root, text); text.left.push(later); }
    return;
  }
  const at = document.activeElement;
  if (!root.contains(at) || !at.matches("[contenteditable], textarea, input:not([type=checkbox], [type=radio], [type=search])")) { draw(); return; }
  if (waiting.get(root) === at) return;
  waiting.set(root, at);
  at.addEventListener("blur", later, { once: true });
}

// a list row whose action does `run`: the kit's row takes it as a property,
// where el() would only listen for an event of that name
export function actRow(props, run) {
  const r = el("c-row", props);
  r.onaction = run;
  return r;
}
