// "@" in a comment: the people who can open the page, offered while a name is typed, and
// the names that stand in the words
"use strict";

import { el } from "../../kit/dom.js";
import { named } from "./people.js";

const LETTER = /[\p{L}\p{N}_-]/u;

// the name being typed at `at`: { from, query }, or null. An address has its "@" behind a letter
export function askedAt(text, at) {
  const from = text.lastIndexOf("@", at - 1);
  if (from < 0 || (from > 0 && LETTER.test(text[from - 1])) || /\s/.test(text.slice(from, at))) return null;
  return { from, query: text.slice(from + 1, at) };
}
// where people are named: [{ text, name }] in the text's order, `name` null for other words.
// of: { name: account }
export function parts(text, of) {
  const out = [], names = Object.keys(of ?? {}).sort((a, b) => b.length - a.length);
  let from = 0;
  const put = (to, name = null) => { if (to > from) out.push({ text: text.slice(from, to), name }); from = to; };
  for (let i = text.indexOf("@"); i >= 0; i = text.indexOf("@", Math.max(i + 1, from))) {
    const name = names.find((n) => text.startsWith(n, i + 1) && !LETTER.test(text[i + 1 + n.length] ?? ""));
    if (name) { put(i); put(i + 1 + name.length, name); }
  }
  put(text.length);
  return out;
}
// the accounts of those named in a text: { name: account }, or undefined for none
export function namedIn(text, people) {
  const all = Object.fromEntries(people.map((p) => [p.name, p.key])), on = parts(text, all).filter((p) => p.name);
  return on.length ? Object.fromEntries(on.map((p) => [p.name, all[p.name]])) : undefined;
}

// offers them under `field`, a c-field with lines. people(): a promise of those there are
export function offers(field, people) {
  const list = el("div", { className: "cnames", role: "listbox", ariaLabel: "People", hidden: true });
  let hits = [], on = 0, asked = null, turn = 0;
  const shut = () => { turn++; list.hidden = true; hits = []; };
  const put = (p) => {
    const text = field.value, i = field.input, to = i.selectionEnd;
    field.value = `${text.slice(0, asked.from)}@${p.name} ${text.slice(to).replace(/^ /, "")}`;
    const at = asked.from + p.name.length + 2;
    shut();
    i.focus();
    i.setSelectionRange(at, at);
    i.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const draw = () => {
    list.hidden = !hits.length;
    // (the field keeps the keys: a press here takes nothing from it)
    list.replaceChildren(...hits.map((p, i) => el("button", { type: "button", role: "option", className: "cname", ariaSelected: String(i === on), tabIndex: -1, onmousedown: (e) => e.preventDefault(), onclick: () => put(p) }, `@${p.name}`))); // one of a list the field's own keys walk
  };
  const look = async () => {
    const mine = ++turn, q = field.input && field.input.selectionStart === field.input.selectionEnd ? askedAt(field.value, field.input.selectionEnd) : null;
    if (!q) { shut(); return; }
    const all = await people();
    if (mine !== turn) return;
    asked = q;
    hits = named(all.filter((p) => !p.me), q.query, 6);
    // (typed in full already)
    if (hits.length === 1 && hits[0].name === q.query) hits = [];
    on = 0;
    draw();
  };
  const box = el("div", { className: "cfield", oninput: look, onclick: (e) => { if (e.target === field.input) look(); }, onfocusout: (e) => { if (!box.contains(e.relatedTarget)) shut(); } }, field, list);
  // before the keys mean anything else here
  box.addEventListener("keydown", (e) => {
    if (list.hidden || e.isComposing) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) { on = (on + step + hits.length) % hits.length; draw(); }
    else if ((e.key === "Enter" && !e.ctrlKey && !e.metaKey && !e.shiftKey) || e.key === "Tab") put(hits[on]);
    else if (e.key === "Escape") shut();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }, true);
  return box;
}
