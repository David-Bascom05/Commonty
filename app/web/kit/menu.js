// A menu of things to do, made only when it opens.
//   menuButton(button, () => [{ label: "Rename", icon: "read", onpick }, "-",
//     { label: "Delete", danger: true, onpick }]);
//   contextMenu(list, (e) => items for what was pressed, or null for none);
// An item: { label, icon, tint (the icon's own colour), hint, danger, disabled, onpick, checked } (`checked`
// true or false makes it a choice, `many` one of several that can be on; a
// `hint` of keys, "Ctrl D", is shown as key caps),
// "-" a line between, { heading } a group's name. One with `items` (a list, or
// what makes one) opens a menu of its own beside it, one with `list` (() => what
// picker.js takes) a list to pick from.
// Up, Down, Home, End, a letter, Enter; Right and Left go into such a one and
// back; Esc and Tab close it. The mouse moves the same mark the keys move.
// `search`: the name of a field on top that leaves only what has the words typed
"use strict";

import { el, icon } from "./dom.js";
import { areKeys, caps } from "./keys.js";
import { open } from "./layer.js";
import { searchIn } from "./searchin.js";
import { adopt } from "./style.js";

adopt("menu", `
.c-menu { min-width: 180px; padding: 5px; display: flex; flex-direction: column; }
.c-menu button { display: flex; align-items: center; gap: 10px; flex: none; min-height: 32px; padding: 0 10px; border: 0; border-radius: var(--r-sm);
  background: none; color: var(--ink); font: 500 var(--t-sm)/1.3 var(--sans); text-align: left; cursor: pointer; }
.c-menu button:focus, .c-menu button[aria-expanded="true"] { background: var(--picked); }
.c-menu button:focus { outline: 0; }
.c-menu button.danger { color: var(--danger-ink); }
.c-menu button:disabled { color: var(--ink-off); background: none; cursor: default; }
.c-menu .icon { width: 16px; height: 16px; color: var(--ink-3); }
.c-menu .danger .icon { color: inherit; }
.c-menu .tick { width: 16px; flex: none; display: flex; margin-left: 4px; }
.c-menu .into { width: 14px; height: 14px; margin-right: -4px; rotate: -90deg; }
.c-menu .tick .icon { color: var(--accent); }
.c-menu input { flex: none; height: 38px; margin: 0 0 6px; padding: 0 12px; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--paper); color: var(--ink); font: 500 var(--t-sm) var(--sans); }
.c-menu [hidden] { display: none; }
.c-menu .words { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.c-menu .hint { font-weight: 400; color: var(--ink-4); }
.c-menu hr { width: 100%; margin: 5px 0; border: 0; border-top: 1px solid var(--line-soft); }
.c-menu .group { padding: 8px 10px 4px; font: 700 var(--t-xs) var(--sans); color: var(--ink-3); }
@media (pointer: coarse) { .c-menu button, .c-menu input { min-height: 46px; font-size: var(--t); }
  /* with large letters what is said beside a name goes into two lines, not the name */
  .c-menu .words:has(+ .hint) { flex-shrink: 0; flex-basis: auto; max-width: 75%; } .c-menu .hint { text-align: right; } }
@media (forced-colors: active) { .c-menu button:focus { outline: 2px solid Highlight; } }
`);

// `anchor`: the element it belongs to, focused again afterwards; `at`: a
// point to open at instead, as a context menu does. `all`, `take`: for a menu
// in a menu: what closes them all, and whether it takes the focus
export function menu(anchor, items, { label = "", at = null, side, align, gap, onclose = null, all = null, take = true, search = "" } = {}) {
  const ticks = items.some((i) => i.checked !== undefined);
  let close = null, sub = null, wait = 0;
  let buttons = [];
  const whole = () => (all ?? close)();
  // the menu or the list an item leads to; `focus`: gone into, not only shown
  const shut = () => sub?.close();
  const into = async (i, b, focus) => {
    clearTimeout(wait);
    if (sub?.b === b) { if (focus) sub.first?.(); return; }
    shut();
    const mine = sub = { b, close() { if (sub === mine) sub = null; } };
    const done = () => { b.ariaExpanded = "false"; if (sub === mine) sub = null; };
    const opts = { label: i.label, side: "right", gap: 2, onclose: done };
    let on;
    if (i.items) on = menu(b, typeof i.items === "function" ? i.items() : i.items, { ...opts, all: whole, take: focus });
    else {
      const { picker } = await import("./picker.js");
      if (sub !== mine || !b.isConnected) return;
      const l = i.list(), ends = (f) => f && ((...a) => { whole(); f(...a); });
      on = picker(b, { ...opts, ...l, onpick: l.many ? l.onpick : ends(l.onpick), onnew: ends(l.onnew), onclose: () => { done(); l.onclose?.(); } });
    }
    if (!on) { done(); return; }
    b.ariaExpanded = "true";
    mine.close = on.close;
    mine.first = on.first;
    on.el.addEventListener("pointerenter", () => clearTimeout(wait));
    on.el.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowLeft" || e.target.value) return;
      e.preventDefault();
      e.stopPropagation();
      on.close();
    });
  };
  // the mouse on a line. On its way into an open menu it crosses others: they
  // wait a moment
  const over = (e, i, b) => {
    if (e.pointerType === "touch" || (sub ? sub.b === b : document.activeElement === b)) { if (sub?.b === b) clearTimeout(wait); return; }
    const go = () => {
      shut();
      if (!field || document.activeElement !== field) b.focus({ preventScroll: true }); // (who types in the field goes on)
      if (i.items || i.list) wait = setTimeout(() => into(i, b, false), 100);
    };
    clearTimeout(wait);
    if (sub) wait = setTimeout(go, 150); else go();
  };
  const panel = el("div", { className: "c-menu", role: "menu", ariaLabel: label || null }, items.map((i) => {
    if (i === "-") return el("hr");
    if (i.heading) return el("span", { className: "group", role: "presentation", text: i.heading });
    const b = el("button", { type: "button", tabIndex: -1, className: i.danger ? "danger" : "", disabled: Boolean(i.disabled),
      role: i.checked === undefined ? "menuitem" : i.many ? "menuitemcheckbox" : "menuitemradio",
      onclick: () => { if (i.items || i.list) { into(i, b, true); return; } whole(); i.onpick?.(); } },
    i.icon ? icon(i.icon) : null, el("span", { className: "words", text: i.label, title: i.label }),
    i.hint ? (areKeys(i.hint) ? caps(i.hint) : el("span", { className: "hint", text: i.hint })) : null,
    ticks ? el("span", { className: "tick" }, i.checked ? icon("check") : null) : null,
    i.items || i.list ? el("span", { className: "icon i-down into", ariaHidden: "true" }) : null);
    if (i.items || i.list) { b.ariaHasPopup = i.items ? "menu" : "dialog"; b.ariaExpanded = "false"; }
    if (i.tint) b.querySelector(`.i-${i.icon}`).style.color = i.tint;
    if (i.checked !== undefined) b.ariaChecked = String(Boolean(i.checked));
    if (!i.disabled) { buttons.push(b); b.addEventListener("pointermove", (e) => over(e, i, b)); }
    b.leads = i.items || i.list ? () => into(i, b, true) : null;
    return b;
  }));
  const every = [...buttons], field = search ? searchIn(panel, search, () => { buttons = every.filter((b) => !b.hidden); }, () => buttons[0]?.click()) : null;
  let typed = "", typedAt = 0;
  panel.addEventListener("keydown", (e) => {
    const now = buttons.indexOf(document.activeElement), n = buttons.length;
    if (!n || (document.activeElement === field && !["ArrowDown", "ArrowUp"].includes(e.key))) return;
    clearTimeout(wait);
    if (e.key === "ArrowRight" && buttons[now]?.leads) { e.preventDefault(); e.stopPropagation(); buttons[now].leads(); return; }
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
    shut();
    buttons[(to + n) % n].focus();
  });
  close = open(panel, { anchor, at, side, align, ...(gap === undefined ? {} : { gap }), tabCloses: true, onclose: () => { clearTimeout(wait); onclose?.(); } });
  // (a finger's keyboard would lie over the field)
  const first = () => (field && !matchMedia("(pointer: coarse)").matches ? field : buttons.find((b) => b.ariaChecked === "true") ?? buttons[0])?.focus({ preventScroll: true });
  if (take) first();
  return { el: panel, close, first };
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
