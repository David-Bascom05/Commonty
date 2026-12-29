// A menu of things to do, made only when it opens.
//   menuButton(button, () => [{ label: "Rename", icon: "read", onpick }, "-",
//     { label: "Delete", danger: true, onpick }]);
//   contextMenu(list, (e) => items for what was pressed, or null for none);
// An item: { label, icon, tint (the icon's own colour), hint, danger, disabled, onpick, checked } (`checked`
// true or false makes it a choice, `many` one of several that can be on),
// "-" a line between, { heading } a group's name.
// Up, Down, Home, End, a letter, Enter; Esc and Tab close it. `search`: the name of a
// field on top that leaves only what has the words typed
"use strict";

import { el, icon } from "./dom.js";
import { open } from "./layer.js";
import { adopt } from "./style.js";

adopt("menu", `
.c-menu { min-width: 200px; padding: 6px; display: flex; flex-direction: column; }
.c-menu button { display: flex; align-items: center; gap: 10px; flex: none; min-height: 38px; padding: 0 12px; border: 0; border-radius: var(--r-sm);
  background: none; color: var(--ink); font: 500 var(--t-sm)/1.3 var(--sans); text-align: left; cursor: pointer; }
.c-menu button:hover, .c-menu button:focus { background: var(--panel); outline-offset: -2px; }
.c-menu button:active { background: var(--picked); }
.c-menu button[aria-checked="true"] { font-weight: 700; }
.c-menu button.danger { color: var(--danger-ink); }
.c-menu button:disabled { color: var(--ink-off); background: none; cursor: default; }
.c-menu .icon { width: 16px; height: 16px; color: var(--ink-3); }
.c-menu .danger .icon { color: inherit; }
.c-menu .tick { width: 16px; flex: none; display: flex; }
.c-menu .tick .icon { color: var(--accent); }
.c-menu input { flex: none; height: 38px; margin: 0 0 6px; padding: 0 12px; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--paper); color: var(--ink); font: 500 var(--t-sm) var(--sans); }
.c-menu [hidden] { display: none; }
.c-menu .words { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.c-menu .hint { font-weight: 400; color: var(--ink-4); }
.c-menu hr { width: 100%; margin: 6px 0; border: 0; border-top: 1px solid var(--line-soft); }
.c-menu .group { padding: 8px 12px 4px; font: 700 var(--t-xs) var(--sans); color: var(--ink-3); }
@media (pointer: coarse) { .c-menu button, .c-menu input { min-height: 46px; font-size: var(--t); } }
@media (forced-colors: active) { .c-menu button:focus { outline: 2px solid Highlight; } }
`);

// `anchor`: the element it belongs to, focused again afterwards; `at`: a
// point to open at instead, as a context menu does
export function menu(anchor, items, { label = "", at = null, side, align, onclose = null, search = "" } = {}) {
  const ticks = items.some((i) => i.checked !== undefined);
  let close = null;
  let buttons = [];
  const panel = el("div", { className: "c-menu", role: "menu", ariaLabel: label || null }, items.map((i) => {
    if (i === "-") return el("hr");
    if (i.heading) return el("span", { className: "group", role: "presentation", text: i.heading });
    const b = el("button", { type: "button", tabIndex: -1, className: i.danger ? "danger" : "", disabled: Boolean(i.disabled),
      role: i.checked === undefined ? "menuitem" : i.many ? "menuitemcheckbox" : "menuitemradio",
      onclick: () => { close(); i.onpick?.(); } },
    ticks ? el("span", { className: "tick" }, i.checked ? icon("check") : null) : null,
    i.icon ? icon(i.icon) : null, el("span", { className: "words", text: i.label, title: i.label }),
    i.hint ? el("span", { className: "hint", text: i.hint }) : null);
    if (i.tint) b.querySelector(`.i-${i.icon}`).style.color = i.tint;
    if (i.checked !== undefined) b.ariaChecked = String(Boolean(i.checked));
    if (!i.disabled) buttons.push(b);
    return b;
  }));
  const all = [...buttons], field = search ? searchIn(panel, search, () => { buttons = all.filter((b) => !b.hidden); }, () => buttons[0]?.click()) : null;
  let typed = "", typedAt = 0;
  panel.addEventListener("keydown", (e) => {
    const now = buttons.indexOf(document.activeElement), n = buttons.length;
    if (!n || (document.activeElement === field && !["ArrowDown", "ArrowUp"].includes(e.key))) return;
    let to = { ArrowDown: now + 1, ArrowUp: now < 0 ? n - 1 : now - 1, Home: 0, End: n - 1 }[e.key];
    if (to === undefined) {
      if (e.key.length !== 1 || e.key === " " || e.ctrlKey || e.metaKey || e.altKey) return;
      typed = e.timeStamp - typedAt < 700 ? typed + e.key.toLowerCase() : e.key.toLowerCase();
      typedAt = e.timeStamp;
      const from = typed.length > 1 ? Math.max(now, 0) : now + 1;
      const hit = buttons.findIndex((_, i) => buttons[(from + i) % n].querySelector(".words").textContent.toLowerCase().startsWith(typed));
      if (hit < 0) return;
      to = from + hit;
    }
    e.preventDefault();
    e.stopPropagation();
    buttons[(to + n) % n].focus();
  });
  close = open(panel, { anchor, at, side, align, tabCloses: true, onclose });
  // (a finger's keyboard would lie over it)
  (field && !matchMedia("(pointer: coarse)").matches ? field : buttons.find((b) => b.ariaChecked === "true") ?? buttons[0])?.focus({ preventScroll: true });
  return { el: panel, close };
}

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

// `host`, a button or a kit button, opens a menu of `items` (a list, or what
// makes one) and closes it again
export function menuButton(host, items, opts = {}) {
  let shown = null;
  const says = (on) => {
    if ("popup" in host) { host.popup = "menu"; host.expanded = on; }
    else { host.ariaHasPopup = "menu"; host.ariaExpanded = String(on); }
  };
  const show = () => {
    shown = menu(host, typeof items === "function" ? items() : items, { ...opts, onclose: () => { shown = null; says(false); } });
    says(true);
  };
  says(false);
  host.addEventListener("click", () => (shown ? shown.close() : show()));
  host.addEventListener("keydown", (e) => {
    if (shown || (e.key !== "ArrowDown" && e.key !== "ArrowUp")) return;
    e.preventDefault();
    e.stopPropagation();
    show();
  });
  return host;
}

// a right click, a long press or the menu key anywhere in `target`
export function contextMenu(target, items, opts = {}) {
  target.addEventListener("contextmenu", (e) => {
    const list = items(e);
    if (!list?.length) return;
    e.preventDefault();
    const on = document.activeElement;
    // the menu key: no pointer, so beside what has the focus
    const keyed = e.button !== 2 && e.pointerType !== "touch" && target.contains(on);
    if (keyed) menu(on, list, opts);
    else menu(e.target, list, { ...opts, at: { x: e.clientX, y: e.clientY } });
  });
}
