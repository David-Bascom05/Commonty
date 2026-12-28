// Projects' finder (docs/design/projects.md, Finding): Ctrl+K, and what is
// typed in the header's search. One list of what can be done here, where to
// go, projects, views and issues, matched word by word in any order. Issues
// are asked of the app, on this device; everything else is matched here at
// once and never waits for them
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail } from "../../app.js";
import { fits, wordsOf } from "./fits.js";

/** `groups`: [{ name, typed, items: [{ label, sub, hint, mark, run }] }], those
 *  `typed` only once something is. `issues(text)` answers items the same way;
 *  `first`: they come before the rest, as in a search. An item with `exact`
 *  comes before everything */
export function finder({ text = "", groups, issues, first = false }) {
  const input = el("input", { className: "pj-pick-find", type: "search", role: "combobox", value: text, placeholder: "Find an issue or do something", ariaLabel: "Find", ariaExpanded: "true", ariaAutoComplete: "list", autocomplete: "off", spellcheck: false, autofocus: true }); // a combobox: the kit's search has no list of its own
  const list = el("div", { className: "pj-pick pj-find", role: "listbox", ariaLabel: "Found" });
  let shown = [], at = 0, found = [], asked = 0, busy = false, moved = false, enter = false;

  const mark = () => {
    const rows = [...list.querySelectorAll(".pj-opt")];
    rows.forEach((r, i) => { r.classList.toggle("at", i === at); r.ariaSelected = String(i === at); });
    input.ariaActiveDescendantElement = rows[at] ?? null;
    // the first one with the heading over it
    if (at) rows[at]?.scrollIntoView({ block: "nearest" }); else list.scrollTop = 0;
  };
  const run = (o) => { p.close(); setTimeout(o.run, 0); };

  function fill() {
    const words = wordsOf(input.value), was = shown[at];
    const mine = groups.filter((g) => words.length || !g.typed).map((g) => ({ name: g.name,
      items: words.length ? g.items.map((o) => [fits(o.label, words), o]).filter(([n]) => n).sort((a, b) => b[0] - a[0]).map(([, o]) => o) : g.items }));
    const theirs = { name: "Issues", items: found.filter((o) => !o.exact) };
    // searched for: nothing else is said to be found before the issues are in
    const all = [{ name: "Issues", items: found.filter((o) => o.exact) }, ...(first && words.length ? [theirs, ...(busy ? [] : mine)] : [...mine, theirs])].filter((g) => g.items.length);
    shown = all.flatMap((g) => g.items);
    // what the person went to stays the one picked, wherever it is now
    at = Math.max(0, moved ? shown.indexOf(was) : 0);
    list.replaceChildren(...all.flatMap((g) => [el("div", { className: "pj-find-head", role: "presentation", text: g.name }), ...g.items.map((o) => el("div", { role: "option", className: "pj-opt", onclick: () => run(o) },
      o.mark?.() ?? null, el("span", { className: "words", text: o.label, title: o.label }), o.sub ? el("span", { className: "sub", text: o.sub }) : null, o.hint ? el("kbd", { text: o.hint }) : null))]),
    ...(shown.length ? [] : [el("p", { className: "pj-find-none", role: "status", text: busy ? "" : "Nothing found" })]));
    mark();
  }

  async function ask() {
    const n = ++asked, typed = input.value.trim();
    busy = Boolean(typed);
    if (!typed) { found = []; return; }
    let got = [];
    try { got = await issues(typed); } catch (e) { if (n === asked) fail(e); }
    if (n !== asked || !p.el.isConnected) return; // typed on since
    busy = false;
    found = got;
    fill();
    if (enter && shown.length) run(shown[0]);
    enter = false;
  }

  input.addEventListener("input", () => { moved = enter = false; found = []; ask(); fill(); });
  input.addEventListener("keydown", (e) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step && shown.length) { e.preventDefault(); moved = true; at = (at + step + shown.length) % shown.length; mark(); }
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      if (shown[at]) run(shown[at]);
      else enter = busy; // the first one, as soon as there is one
    }
  });
  const p = popup({ title: "Find", className: "pj-picker", body: el("div", {}, input, list), onclose: () => { asked++; } });
  input.select();
  ask();
  fill();
}
