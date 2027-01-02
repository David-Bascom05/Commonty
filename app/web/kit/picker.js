// A list to pick from, typed into to narrow it, opened beside what was
// pressed (on a phone at the bottom of the window):
//   picker(button, { label: "Status", items, value, onpick: (value) => ... });
// An item: { value, label, icon, mark, hint, key, group, disabled } (`mark`:
// makes what stands before the label where an icon is not enough; `drawn`: is given
// the element of its words once the line is in view; `group`: the
// heading over it and those like it that follow; `key`: the digit that picks it
// while nothing is typed, said at its end).
// `items` can be a promise, or be asked for with what is typed: (text) => items.
// `opens`: the key that opens it, said in its field; `brief`: a short list has
// no field to see, and what is typed goes to the entry that starts so;
// `wide`: at least so many px.
// `many`: `value` is a list, a pick turns one on or off and the list stays:
// onpick(value, on). `some`: values part of what is changed has, shown with a
// dash; a pick gives them to all. `onnew(text)`: offered when nothing is called that.
// `find`: gives the anchor again when the page was drawn anew under the list.
// Up, Down, Page Up, Page Down, Enter; Esc and Tab close it.
// Only the rows in view are in the page: a thousand open as fast as ten
"use strict";

import { el, icon } from "./dom.js";
import "./iconbutton.js";
import { areKeys, caps } from "./keys.js";
import { open } from "./layer.js";
import "./notice.js";
import { adopt } from "./style.js";

adopt("picker", `
.c-picker { --find: 38px; --head: 0px; display: flex; flex-direction: column; overflow: hidden; width: var(--wide); height: calc(var(--rows) + var(--find) + var(--head) + 12px); }
.c-picker .pick-head { display: none; align-items: center; justify-content: space-between; flex: none; height: var(--head); padding: 0 6px 0 16px; font: 700 var(--t) var(--sans); }
.c-picker .pick-find { display: flex; align-items: center; gap: 10px; flex: none; height: var(--find); padding: 0 14px; border-bottom: 1px solid var(--line-soft); color: var(--ink-3); }
.c-picker input { flex: 1; min-width: 0; height: 100%; padding: 0; border: 0; outline: 0; background: none; color: var(--ink); font: var(--t-sm) var(--sans); }
.c-picker input::placeholder { color: var(--ink-4); opacity: 1; }
.c-picker.brief { --find: 0px; }
.c-picker.brief .pick-find { position: absolute; width: 1px; height: 1px; padding: 0; overflow: hidden; opacity: 0; }
.c-picker .pick-list { position: relative; flex: 1; min-height: 0; margin: 5px 0; overflow-y: auto; outline: 0; }
.c-picker .pick-line { position: absolute; left: 5px; right: 5px; display: flex; align-items: center; gap: 10px; padding: 0 10px; border-radius: var(--r-sm); color: var(--ink); font: 500 var(--t-sm)/1.3 var(--sans); cursor: pointer; }
.c-picker .pick-line.at { background: var(--picked); }
.c-picker .pick-line.pick-group { padding-top: 6px; background: none; font: 700 var(--t-xs) var(--sans); color: var(--ink-3); cursor: default; }
.c-picker .pick-line[aria-disabled="true"] { background: none; color: var(--ink-off); cursor: default; }
.c-picker .pick-line .icon { width: 16px; height: 16px; color: var(--ink-3); }
.c-picker .pick-line .pick-tick { flex: none; display: flex; width: 16px; }
.c-picker .pick-line .pick-tick .icon { color: var(--accent); }
/* one of several: a box to tick, there before it is */
.c-picker .pick-box { flex: none; display: grid; place-items: center; box-sizing: border-box; width: 16px; height: 16px; border: 1px solid var(--edge); border-radius: 4px; background: var(--paper); }
.c-picker [aria-selected="true"] .pick-box, .c-picker [aria-checked="mixed"] .pick-box { border-color: var(--accent); background: var(--accent); }
.c-picker .pick-line .pick-box .icon { width: 12px; height: 12px; color: var(--paper); }
.c-picker .pick-words { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.c-picker .pick-hint { flex: none; font-weight: 400; color: var(--ink-4); }
.c-picker .pick-key { flex: none; min-width: 12px; font: 500 var(--t-xs) var(--mono); color: var(--ink-4); text-align: right; }
.c-picker .pick-said { padding: 10px 16px; font: var(--t-sm) var(--sans); color: var(--ink-3); }
@media (pointer: coarse) { .c-picker:not(.brief) { --find: 50px; } .c-picker input { font-size: var(--t); } }
@media (max-width: 600px) {
  .c-picker { --head: 50px; left: 0 !important; right: 0; top: auto !important; bottom: 0; width: auto; min-width: 0; max-width: none; max-height: 70vh !important; border-width: 1px 0 0; border-radius: var(--r-md) var(--r-md) 0 0; padding-bottom: env(safe-area-inset-bottom); }
  .c-picker .pick-head { display: flex; }
}
@media (forced-colors: active) { .c-picker .pick-line.at { outline: 2px solid Highlight; outline-offset: -2px; } }
`);

const SHOWN = 9.5; // rows, the last one cut: there are more
const OVER = 6; // rows made past the view's edges
const REST = 150; // ms without a key before `items` is asked again
const plain = (s) => String(s).normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
let shown = null; // the one that is open

export function picker(anchor, { label, items, value = null, many = false, some = [], none = "Nothing found", find = null, side, align, gap, opens = "", brief = false, wide = 0, onpick, onnew = null, onclose = null }) {
  // pressed again: closed, as a menu is
  const again = shown?.anchor() === anchor;
  shown?.close();
  if (again) return null;

  const touch = matchMedia("(pointer: coarse)").matches, high = touch ? 46 : 32;
  const chosen = new Set(many ? value : [value]), partly = new Set(some);
  const asks = typeof items === "function";
  let all = [], lines = [], options = [], at = 0, made = new Map(), turn = 0, timer = 0, wrong = null, waits = true;

  const input = el("input", { type: "text", role: "combobox", ariaLabel: label, ariaExpanded: "true", ariaAutoComplete: "list", placeholder: `${label}…`, autocomplete: "off", spellcheck: false });
  const list = el("div", { className: "pick-list", role: "listbox", tabIndex: -1, ariaLabel: label, ariaMultiSelectable: String(many) });
  input.ariaControlsElements = [list];
  const panel = el("div", { className: `c-picker${brief ? " brief" : ""}`, role: "dialog", ariaLabel: label },
    el("div", { className: "pick-head" }, el("span", { text: label }), el("c-iconbutton", { icon: "x", label: "Close", onclick: () => close() })),
    el("div", { className: "pick-find" }, input, opens && !touch && areKeys(opens) ? caps(opens) : null), list);

  // the row the keyboard is at, for a screen reader
  const told = (e) => { for (const x of [input, list]) x.ariaActiveDescendantElement = e; };
  const lineOf = (l, i) => {
    const e = el("div", { className: "pick-line", style: `top:${i * high}px;height:${high}px` });
    e.dataset.i = i;
    if (l.group) { e.className += " pick-group"; e.role = "presentation"; e.append(el("span", { className: "pick-words", text: l.group })); return e; }
    const o = l.item, words = l.make ? `New: ${l.make}` : o.label;
    e.role = "option";
    e.ariaSelected = String(!l.make && chosen.has(o.value));
    const part = !l.make && partly.has(o.value);
    if (part) e.ariaChecked = "mixed";
    e.ariaSetSize = String(options.length);
    e.ariaPosInSet = String(l.at + 1);
    if (o?.disabled) e.ariaDisabled = "true";
    const mark = l.make ? icon("plus") : chosen.has(o.value) ? icon("check") : part ? icon("minus") : null;
    if (l.make || many) e.append(el("span", { className: l.make ? "pick-tick" : "pick-box" }, mark));
    if (o?.mark) e.append(o.mark()); else if (o?.icon) e.append(icon(o.icon));
    const said = el("span", { className: "pick-words", text: words, title: words });
    e.append(said);
    o?.drawn?.(said);
    if (o?.hint) e.append(el("span", { className: "pick-hint", text: o.hint }));
    if (!l.make && !many) e.append(el("span", { className: "pick-tick" }, mark));
    // on a touch screen there is no digit to press beside the list
    if (o?.key && !touch && !input.value) e.append(el("span", { className: "pick-key", text: o.key, ariaHidden: "true" }));
    if (l.at === at) { e.classList.add("at"); told(e); }
    return e;
  };
  // the rows near the view, those already there left as they are
  const draw = () => {
    const from = Math.max(0, Math.floor(list.scrollTop / high) - OVER), to = Math.min(lines.length, Math.ceil((list.scrollTop + list.clientHeight) / high) + OVER);
    for (const [i, e] of made) if (i < from || i >= to) { e.remove(); made.delete(i); }
    const add = [];
    for (let i = from; i < to; i++) if (!made.has(i)) { const e = lineOf(lines[i], i); made.set(i, e); add.push(e); }
    list.append(...add);
  };
  const go = (to, see = true) => {
    made.get(options[at])?.classList.remove("at");
    at = to;
    const i = options[at];
    if (i !== undefined && see) {
      // the first one with the heading over it
      const top = (lines[i - 1]?.group ? i - 1 : i) * high, end = (i + 1) * high;
      if (top < list.scrollTop) list.scrollTop = top;
      else if (end > list.scrollTop + list.clientHeight) list.scrollTop = end - list.clientHeight;
      draw();
    }
    made.get(i)?.classList.add("at");
    told(made.get(i) ?? null);
  };
  const said = () => {
    if (wrong) return el("c-notice", { failure: wrong });
    return waits ? el("p", { className: "pick-said", role: "status", text: "Loading…" }) : lines.length ? null : el("p", { className: "pick-said", role: "status", text: none });
  };
  const fill = (start = 0) => {
    const text = brief ? "" : input.value.trim(), words = plain(text).split(/\s+/).filter(Boolean);
    const left = asks || !words.length ? all : all.filter((o) => { o.words ??= plain(`${o.label} ${o.hint ?? ""}`); return words.every((w) => o.words.includes(w)); });
    lines = [];
    options = [];
    let group;
    const add = (l) => { l.at = options.length; options.push(lines.length); lines.push(l); };
    for (const o of left) {
      if (o.group !== group) { group = o.group; if (group) lines.push({ group }); }
      add({ item: o });
    }
    if (onnew && text && !waits && !wrong && !all.some((o) => plain(o.label) === plain(text))) add({ make: text });
    made = new Map();
    const note = said();
    list.replaceChildren(...(note ? [note] : [el("div", { style: `height:${lines.length * high}px`, role: "presentation" })]));
    list.scrollTop = 0;
    if (note) { made.clear(); lines = []; options = []; }
    draw();
    go(options[start] === undefined ? 0 : start);
  };
  // as high as it opens and no less: what is typed moves nothing
  const size = (n) => panel.style.setProperty("--rows", `${Math.max(1, Math.min(n, SHOWN)) * high}px`);
  const ask = async (text) => {
    const mine = ++turn;
    list.ariaBusy = "true";
    try {
      const got = await (asks ? items(text) : items);
      if (mine !== turn) return;
      all = got.map((o) => ({ ...o }));
      wrong = null;
    } catch (e) { if (mine !== turn) return; wrong = e; all = []; }
    waits = false;
    list.ariaBusy = "false";
    fill(first());
  };
  const first = () => (input.value ? 0 : Math.max(0, all.findIndex((o) => chosen.has(o.value))));

  const pick = (n) => {
    const l = lines[options[n]];
    if (!l || l.item?.disabled) return;
    if (l.make) { close(); onnew(l.make); return; }
    const v = l.item.value;
    if (!many) { close(); onpick(v); return; }
    const on = !chosen.has(v);
    partly.delete(v);
    if (on) chosen.add(v); else chosen.delete(v);
    go(n, false);
    const i = options[n], e = lineOf(l, i);
    made.get(i)?.replaceWith(e);
    made.set(i, e);
    go(n);
    onpick(v, on);
  };
  const lineAt = (e) => lines[e.target.closest?.(".pick-line")?.dataset.i];
  list.addEventListener("scroll", draw, { passive: true });
  // the field keeps the focus: a press here is a pick and no more
  list.addEventListener("mousedown", (e) => e.preventDefault());
  list.addEventListener("click", (e) => { const l = lineAt(e); if (l?.at !== undefined) pick(l.at); });
  // moved over, not scrolled under a pointer that rests
  list.addEventListener("pointermove", (e) => { const l = lineAt(e); if (l?.at !== undefined && l.at !== at) go(l.at, false); });
  let typedAt = 0;
  input.addEventListener("input", (e) => {
    if (brief) {
      // a pause begins a new word
      if (e.timeStamp - typedAt > 700) input.value = input.value.slice(-1);
      typedAt = e.timeStamp;
      const by = options.findIndex((i) => plain(lines[i].item.label).startsWith(plain(input.value)));
      if (by >= 0) go(by);
      return;
    }
    if (!asks) { fill(first()); return; }
    clearTimeout(timer);
    timer = setTimeout(() => ask(input.value.trim()), REST);
  });
  panel.addEventListener("keydown", (e) => {
    // the page's own keys rest while this is open
    e.stopPropagation();
    if (e.isComposing) return;
    const n = options.length, page = Math.max(1, Math.floor(list.clientHeight / high) - 1);
    const to = { ArrowDown: at + 1 >= n ? 0 : at + 1, ArrowUp: at ? at - 1 : n - 1, PageDown: Math.min(n - 1, at + page), PageUp: Math.max(0, at - page) }[e.key];
    const by = (input.value && !brief) || e.ctrlKey || e.metaKey || e.altKey ? -1 : options.findIndex((i) => lines[i].item?.key === e.key);
    if (to !== undefined) { e.preventDefault(); if (n) go(to); }
    else if (by >= 0) { e.preventDefault(); pick(by); }
    else if (e.key === "Enter" && e.target.closest?.(".c-iconbutton, c-iconbutton, c-notice") === null) { e.preventDefault(); pick(at); }
  });

  const now = Array.isArray(items);
  if (now) { all = items.map((o) => ({ ...o })); waits = false; }
  // as wide as the longest line there is, within reason
  const long = now ? Math.max(0, ...all.map((o) => String(o.label).length + (o.hint ? String(o.hint).length + 2 : 0))) : 32;
  panel.style.setProperty("--wide", `${Math.round(Math.max(wide, Math.min(340, Math.max(brief ? 140 : 220, long * 7.6 + 84))))}px`);
  size(now ? all.length + new Set(all.map((o) => o.group).filter(Boolean)).size : SHOWN);
  const on = { el: panel, anchor: () => (anchor?.isConnected ? anchor : (anchor = find?.() ?? anchor)) };
  const close = open(panel, { anchor, find, side, align, ...(gap === undefined ? {} : { gap }), tabCloses: true, onclose: () => { turn++; clearTimeout(timer); if (shown === on) shown = null; onclose?.(); } });
  on.close = close;
  shown = on;
  fill(first());
  if (!now) ask("");
  // on a phone the keyboard would cover the list: it comes with a press on the field
  (touch ? list : input).focus({ preventScroll: true });
  return on;
}
