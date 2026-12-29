// The field on top of a menu that leaves only what has the words typed. Apart from
// menu.js, so that a menu a screen draws itself can have it from the start
"use strict";

import { el } from "./dom.js";

// the words as a menu's line is found by them: every one begins a word of it
export function has(line, typed) {
  const words = line.toLowerCase().split(/\s+/);
  return typed.toLowerCase().split(/\s+/).filter(Boolean).every((t) => words.some((w) => w.startsWith(t)));
}
// a field on top of a menu's lines; what is no button, a rule or a group's name, is there
// only while nothing is typed. `enter`: the first that is left is meant
export function searchIn(list, name, changed, enter) {
  const field = el("input", { type: "search", placeholder: name, ariaLabel: name, autocomplete: "off", spellcheck: false,
    oninput: () => {
      const q = field.value.trim();
      for (const x of list.children) if (x !== field) x.hidden = Boolean(q) && !(x.matches("button") && has(x.querySelector(".words")?.textContent ?? x.textContent, q));
      changed?.();
    },
    onkeydown: (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); enter(); } } });
  list.prepend(field);
  return field;
}
