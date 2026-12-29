// To: under what is typed, those the person has written with whose names have
// it. Down and Up go through them, Enter or Tab takes the one gone to, Esc puts
// them away. None is taken by itself: "bo" may be a member too, not only "bob".
// Several names have commas between, and the last one is the one offered for
// A group is offered by any word of its name, and its people are what is taken
//   suggest(input, () => names, () => groups)      promises, asked for once
"use strict";

import { el } from "../../kit/dom.js";

const MOST = 6;

// the names in a field, as the app reads them (app/mail/src/send.rs)
export const namesIn = (text) => text.split(/[\s,;]+/u).filter(Boolean);

// the addresses in "Bob Hill <bob@example.org>, ann@example.org", as other
// programs write them; none where no name stands beside one
function addressesIn(text) {
  const all = [...text.matchAll(/<([^<>\s@]+@[^<>\s@]+)>|(?<=^|[,;\s])([^<>\s,;@"]+@[^<>\s,;@"]+)(?=$|[,;\s])/gu)];
  return all.some((m) => m[1]) ? all.map((m) => m[1] ?? m[2]) : [];
}

// a list of people pasted out of another program: the addresses alone
export function takesLists(input) {
  input.addEventListener("paste", (e) => {
    const all = addressesIn(e.clipboardData?.getData("text/plain") ?? "");
    if (!all.length) return;
    e.preventDefault();
    const before = input.value.slice(0, input.selectionStart), after = input.value.slice(input.selectionEnd);
    const text = `${before}${/[^\s,;]\s*$/u.test(before) ? ", " : ""}${all.join(", ")}`;
    input.value = text + (/^\s*[^\s,;]/u.test(after) ? ", " : "") + after;
    input.setSelectionRange(text.length, text.length);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

export function suggest(input, ask, askGroups) {
  let names = null, groups = null, list = null, shut = null, at = -1, turn = 0;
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
  // since the last comma: a group's name has spaces
  const since = () => /[^,;]*$/u.exec(input.value)[0].trimStart();
  const take = (name, typed = last()) => {
    away();
    input.value = input.value.slice(0, input.value.length - typed.length) + name;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    away();
  };
  const show = async () => {
    const mine = ++turn, words = last().toLowerCase(), had = namesIn(input.value.toLowerCase());
    names ??= ask().catch(() => []); // a help only: the name can be typed whole
    groups ??= askGroups().catch(() => []); // and so can its people
    // the layer only when there is something to show: the app's start reads none
    const [all, sets, { open }] = await Promise.all([names, groups, import("../../kit/layer.js")]);
    if (mine !== turn || document.activeElement !== input) return;
    const atEnd = input.selectionStart === input.value.length;
    const found = words && atEnd ? all.filter((n) => n.includes(words) && !had.includes(n)).sort((a, b) => b.startsWith(words) - a.startsWith(words)).slice(0, MOST) : [];
    const typed = since(), called = (g, text) => text && ` ${g.name}`.toLowerCase().includes(` ${text.toLowerCase()}`);
    const lines = found.map((name) => el("div", { role: "option", className: "name", text: name, onclick: () => take(name) }));
    if (atEnd) lines.push(...sets.map((g) => [g, called(g, typed) ? typed : called(g, last()) ? last() : null]).filter(([, cut]) => cut).slice(0, 3).map(([g, cut]) => {
      const more = g.people.filter((p) => !had.includes(p));
      return el("div", { role: "option", className: "name", onclick: () => take(more.join(", "), cut) }, el("span", { text: g.name }), el("span", { className: "many", text: g.people.length === 1 ? "1 person" : `${g.people.length} people` }));
    }));
    if (!lines.length) { away(); return; }
    if (list) list.replaceChildren(...lines);
    else {
      // a press on it leaves the field as it is
      list = el("div", { className: "mail-names", role: "listbox", ariaLabel: "People and groups", onpointerdown: (e) => e.preventDefault(), onmousedown: (e) => e.preventDefault() }, ...lines);
      shut = open(list, { anchor: input, onclose: () => { list = shut = null; at = -1; input.ariaExpanded = "false"; input.ariaActiveDescendantElement = null; } });
      input.ariaControlsElements = [list];
      input.ariaExpanded = "true";
    }
    light(-1);
  };
  input.addEventListener("input", show);
  takesLists(input);
  input.addEventListener("blur", () => { turn++; away(); });
  input.addEventListener("keydown", (e) => {
    if (!list || e.isComposing || e.ctrlKey || e.metaKey) return;
    const n = list.children.length;
    if (e.key === "ArrowDown") light((at + 1) % n);
    else if (e.key === "ArrowUp") light(at < 1 ? n - 1 : at - 1);
    // Tab takes it and goes on to the next field
    else if (at < 0) return;
    else if (e.key === "Enter" || (e.key === "Tab" && !e.shiftKey)) { list.children[at].click(); if (e.key === "Tab") return; }
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
}
