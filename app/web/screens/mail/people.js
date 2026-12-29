// To: under what is typed, those the person has written with whose names have
// it. Down and Up go through them, Enter or Tab takes the one gone to, Esc puts
// them away. None is taken by itself: "bo" may be a member too, not only "bob".
// Several names have commas between, and the last one is the one offered for
//   suggest(input, () => names)      `names`: a promise, asked for once
"use strict";

import { el } from "../../kit/dom.js";

const MOST = 6;

// the names in a field, as the app reads them (app/mail/src/send.rs)
export const namesIn = (text) => text.split(/[\s,;]+/u).filter(Boolean);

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
  const last = () => /[^\s,;]*$/u.exec(input.value)[0];
  const away = () => shut?.(false);
  const take = (name) => {
    away();
    input.value = input.value.slice(0, input.value.length - last().length) + name;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    away();
  };
  const show = async () => {
    const mine = ++turn, words = last().toLowerCase(), had = namesIn(input.value.toLowerCase());
    names ??= ask().catch(() => []); // a help only: the name can be typed whole
    // the layer only when there is something to show: the app's start reads none
    const [all, { open }] = await Promise.all([names, import("../../kit/layer.js")]);
    if (mine !== turn || document.activeElement !== input) return;
    const atEnd = input.selectionStart === input.value.length;
    const found = words && atEnd ? all.filter((n) => n.includes(words) && !had.includes(n)).sort((a, b) => b.startsWith(words) - a.startsWith(words)).slice(0, MOST) : [];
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
  // a list of people out of another program: "Bob Hill <bob@example.org>, ..."
  input.addEventListener("paste", (e) => {
    const all = [...(e.clipboardData?.getData("text/plain") ?? "").matchAll(/<([^<>\s@]+@[^<>\s@]+)>/gu)].map((m) => m[1]);
    if (!all.length) return;
    e.preventDefault();
    const before = input.value.slice(0, input.selectionStart), after = input.value.slice(input.selectionEnd);
    const text = `${before}${/[^\s,;]\s*$/u.test(before) ? ", " : ""}${all.join(", ")}`;
    input.value = text + (/^\s*[^\s,;]/u.test(after) ? ", " : "") + after;
    input.setSelectionRange(text.length, text.length);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    away();
  });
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
