// To: under what is typed, those the person has written with whose names have
// it. Down and Up go through them, Enter or Tab takes the one gone to, Esc puts
// them away. None is taken by itself: "bo" may be a member too, not only "bob"
//   suggest(input, () => names)      `names`: a promise, asked for once
"use strict";

import { el } from "../../kit/dom.js";

const MOST = 6;

export function suggest(input, ask) {
  let names = null, list = null, shut = null, at = -1, turn = 0;
  input.role = "combobox";
  input.ariaAutoComplete = "list";
  input.ariaExpanded = "false";
  const light = (to) => {
    at = to;
    [...list.children].forEach((o, i) => { o.ariaSelected = String(i === at); });
    input.ariaActiveDescendantElement = list.children[at] ?? null;
  };
  const away = () => shut?.(false);
  const take = (name) => {
    away();
    input.value = name;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    away();
  };
  const show = async () => {
    const mine = ++turn, words = input.value.trim().toLowerCase();
    names ??= ask().catch(() => []); // a help only: the name can be typed whole
    // the layer only when there is something to show: the app's start reads none
    const [all, { open }] = await Promise.all([names, import("../../kit/layer.js")]);
    if (mine !== turn || document.activeElement !== input) return;
    const found = words ? all.filter((n) => n.includes(words) && n !== words).sort((a, b) => b.startsWith(words) - a.startsWith(words)).slice(0, MOST) : [];
    if (!found.length) { away(); return; }
    const lines = found.map((name) => el("div", { role: "option", className: "name", text: name, onclick: () => take(name) }));
    if (list) list.replaceChildren(...lines);
    else {
      // a press on it leaves the field as it is
      list = el("div", { className: "mail-names", role: "listbox", ariaLabel: "People you have written with", onpointerdown: (e) => e.preventDefault(), onmousedown: (e) => e.preventDefault() }, ...lines);
      shut = open(list, { anchor: input, onclose: () => { list = shut = null; at = -1; input.ariaExpanded = "false"; input.ariaActiveDescendantElement = null; } });
      input.ariaControlsElements = [list];
      input.ariaExpanded = "true";
    }
    light(-1);
  };
  input.addEventListener("input", show);
  input.addEventListener("blur", () => { turn++; away(); });
  input.addEventListener("keydown", (e) => {
    if (!list || e.isComposing || e.ctrlKey || e.metaKey) return;
    const n = list.children.length;
    if (e.key === "ArrowDown") light((at + 1) % n);
    else if (e.key === "ArrowUp") light(at < 1 ? n - 1 : at - 1);
    // Tab takes it and goes on to the next field
    else if (at < 0) return;
    else if (e.key === "Enter" || (e.key === "Tab" && !e.shiftKey)) { take(list.children[at].textContent); if (e.key === "Tab") return; }
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
}
