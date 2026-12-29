// What Projects' pages share: the kit's parts as they use them, and a draw
// that never takes a field away from someone typing in it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { shortDate } from "./symbols.js";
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
// `options`: [key, label, icon]; with an icon only that is seen
export function seg(ariaLabel, options, active, onpick, cls = "") {
  return el("c-tabs", { className: `pj-seg ${cls}`.trim(), ariaLabel, tabs: options.map(([key, label, ic]) => ({ key, label, ...(ic ? { icon: ic, only: true } : {}) })), active, onchange: (e) => onpick(e.detail) });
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

// how long a team's cycles are
export const CYCLE_LENGTHS = [[0, "Off", "minus"], [1, "One week", "cycle"], [2, "Two weeks", "cycle"], [3, "Three weeks", "cycle"], [4, "Four weeks", "cycle"]];

// A day as a symbol that asks for another. `ask`: projects.js's askDay; `word`:
// what stands before the day, where nothing beside it says what it is
export function dayChoice(label, value, ask, on, { disabled = false, word = "" } = {}) {
  const b = el("button", { type: "button", className: "pj-sym pj-chooser", ariaHasPopup: "dialog", disabled, dataset: { choice: label }, onclick: () => ask(value, (d) => { if (d) { show(d); on(d); } }, label) }); // as every symbol of Projects (symbols.js)
  const show = (d) => {
    value = d;
    b.ariaLabel = b.title = `${label}: ${d ? shortDate(d) : "none"}`;
    b.replaceChildren(icon("calendar", 16), el("span", { className: "w", text: d ? word + shortDate(d) : "Pick a day" }));
  };
  show(value);
  return b;
}

// One of a few, as a symbol that opens its list. `options`: [value, words,
// mark], the mark an icon's name or what makes one. Its `value` is what is
// chosen. `on(value)`: it was changed, shown already
export function choice(label, value, options, on, { disabled = false, cls = "" } = {}) {
  const b = el("button", { type: "button", className: `pj-sym pj-chooser ${cls}`.trim(), ariaHasPopup: "dialog", disabled, dataset: { choice: label } }); // as every symbol of Projects (symbols.js)
  const made = (m) => (typeof m === "function" ? m() : m ? icon(m, 16) : null);
  const show = (v) => {
    const o = options.find((x) => x[0] === v) ?? options[0];
    b.value = o[0];
    b.ariaLabel = b.title = `${label}: ${o[1]}`;
    b.replaceChildren(...[made(o[2]), el("span", { className: "w", text: o[1] }), icon("down", 12)].filter(Boolean));
    value = o[0];
  };
  // a page drawn anew under the list has another of the same name
  const here = () => (b.isConnected ? b : [...document.querySelectorAll("[data-choice]")].find((x) => x.dataset.choice === label));
  b.addEventListener("click", async () => {
    const { picker } = await import("../../kit/picker.js");
    if (here()) picker(here(), { label, find: here, value, items: options.map(([v, words, m]) => ({ value: v, label: words, ...(typeof m === "function" ? { mark: m } : { icon: m }) })), onpick: (v) => { show(v); on?.(v); } });
  });
  show(value);
  return b;
}

// One thing of a list in Settings on one line: its mark, its name, more of it,
// and what can be done to it as a symbol. `sure`: asked first, with that button
export function item({ mark, title, meta = "", change = null, act = null, label = "", run = null, sure = null }) {
  const does = sure ? () => confirmPopup({ title: `${label}?`, text: sure[0], yes: sure[1], onyes: run }) : run;
  return el("div", { className: "pj-set-row pj-item" }, el("span", { className: "name" }, typeof mark === "string" ? icon(mark, 16) : mark, el("span", { className: "title", text: title, title }), meta ? el("span", { className: "meta", text: meta, title: meta }) : null),
    change ? el("c-iconbutton", { icon: "pen", label: change[0], size: "small", onclick: change[1] }) : null, // beside what is done to it
    act ? el("c-iconbutton", { icon: act, label, size: "small", onclick: does }) : null);
}
