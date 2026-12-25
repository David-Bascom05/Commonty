// A list to pick from, opened at what was pressed and typed into to narrow it.
//   pick(button, "Status", [{ value, label, mark }], { current: ["todo"], onpick });
// `options` may be a promise: the list is there at once and fills when it
// comes; `none` is said when it comes empty. `multi`: it stays open, and
// `onpick(value, on)` is told of each turned on or off. `current`: the values
// picked now, ticked. An option's `hint` stands at its end: the key for it.
// `more(text)` promises further options for what is typed, under the rest. The anchor may be layer.js's follow(), for a page drawn
// again while the list is open. Up, Down, Enter; Esc closes it
"use strict";

import { el, icon } from "./dom.js";
import { open, place } from "./layer.js";
import { adopt } from "./style.js";

adopt("pick", `
.c-pick { box-sizing: border-box; width: 280px; max-height: 380px; display: flex; flex-direction: column; overflow: hidden; }
.c-pick:focus { outline: 0; }
.c-picklist { display: flex; flex-direction: column; min-height: 0; }
.c-popup .c-picklist .options { max-height: 50vh; }
.c-picklist input { box-sizing: border-box; flex: none; width: 100%; padding: 11px 14px; border: 0; border-bottom: 1px solid var(--line-soft); outline: 0; background: none; color: var(--ink); font: var(--t-sm) var(--sans); }
.c-picklist input::placeholder { color: var(--ink-4); opacity: 1; }
.c-picklist .options { flex: 1; min-height: 0; overflow-y: auto; padding: 6px; display: flex; flex-direction: column; }
.c-picklist button { display: flex; align-items: center; gap: 10px; flex: none; min-height: 34px; padding: 4px 10px; border: 0; border-radius: var(--r-sm); background: none; color: var(--ink); font: 500 var(--t-sm)/1.3 var(--sans); text-align: left; cursor: pointer; }
.c-picklist button.at { background: var(--panel); }
.c-picklist button:active { background: var(--picked); }
.c-picklist .words { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.c-picklist .hint { flex: none; font: 500 var(--t-xs) var(--mono); color: var(--ink-4); }
.c-picklist .tick { color: var(--green); }
.c-picklist .said { padding: 10px; font-size: var(--t-sm); color: var(--ink-4); }
@media (pointer: coarse) { .c-picklist button { min-height: 44px; font-size: var(--t); } .c-picklist input { font-size: var(--t); } }
@media (forced-colors: active) { .c-picklist button.at { outline: 2px solid Highlight; } }
`);

const MOST = 100; // drawn at once: past that a few letters find it sooner
let made = 0;

// the field and the list alone, for a place of its own (a popup). `done` is
// called before `onpick` when one value was asked for
export function picklist(title, options, { multi = false, current = [], none = "Nothing here", more = null, onpick, done } = {}) {
  let all = Array.isArray(options) ? options : null;
  let shown = [], at = -1, rows = [];
  let further = [], asking = 0; // what more() found, and the timer to ask it
  const id = `c-pick-${++made}`;
  const chosen = new Set(current);
  const list = el("div", { className: "options", id, role: "listbox", ariaLabel: title, ariaMultiSelectable: String(multi) });
  const input = el("input", { type: "text", placeholder: title, ariaLabel: title, autocomplete: "off", spellcheck: false, role: "combobox", ariaExpanded: "true", ariaAutoComplete: "list", autofocus: true });
  input.setAttribute?.("aria-controls", id);
  const go = (to) => {
    rows[at]?.classList.remove("at");
    at = to;
    rows[at]?.classList.add("at");
    rows[at]?.scrollIntoView?.({ block: "nearest" });
    input.setAttribute?.("aria-activedescendant", rows[at]?.id ?? "");
  };
  const row = (o, i) => el("button", { type: "button", tabIndex: -1, id: `${id}-${i}`, role: "option", ariaSelected: String(chosen.has(o.value)), title: o.label, onclick: () => choose(o), onpointermove: () => { if (at !== i) go(i); } },
    o.mark ?? null, el("span", { className: "words", text: o.label }), o.hint ? el("span", { className: "hint", text: o.hint }) : null, chosen.has(o.value) ? el("span", { className: "tick" }, icon("check", 14)) : null);
  const fill = (to) => {
    const q = input.value.trim().toLowerCase();
    const found = [...(all ?? []).filter((o) => o.label.toLowerCase().includes(q)), ...further];
    shown = found.slice(0, MOST);
    rows = shown.map(row);
    const said = !all ? "" : !all.length ? none : !found.length ? "No match" : found.length > MOST ? `${found.length - MOST} more` : "";
    list.replaceChildren(...rows, ...(said ? [el("span", { className: "said", text: said })] : []));
    list.ariaBusy = String(!all);
    at = -1;
    go(Math.min(to, shown.length - 1));
  };
  const first = () => (multi ? 0 : Math.max(0, shown.findIndex((o) => chosen.has(o.value))));
  const choose = (o) => {
    if (o.off) return;
    if (!multi) { done?.(); onpick(o.value); return; }
    const on = !chosen.has(o.value);
    if (on) chosen.add(o.value); else chosen.delete(o.value);
    const top = list.scrollTop;
    fill(shown.indexOf(o));
    list.scrollTop = top;
    onpick(o.value, on);
  };
  const ask = async () => {
    const q = input.value.trim();
    const found = await more(q);
    if (input.value.trim() !== q || !input.isConnected) return; // typed on, or gone
    further = found;
    fill(Math.max(0, at));
  };
  input.addEventListener("input", () => {
    further = [];
    fill(0);
    if (!more) return;
    clearTimeout(asking);
    if (input.value.trim().length > 1) asking = setTimeout(() => ask().catch((e) => { further = [{ value: null, label: e.message ?? String(e), off: true }]; fill(0); }), 80);
  });
  const box = el("div", { className: "c-picklist" }, input, list);
  box.addEventListener("keydown", (e) => {
    const n = shown.length;
    const to = { ArrowDown: at + 1, ArrowUp: at - 1 }[e.key];
    if (to !== undefined && n) { e.preventDefault(); go((to + n) % n); }
    if (e.key === "Enter" && shown[at]) { e.preventDefault(); choose(shown[at]); }
  });
  fill(0);
  go(first());
  const ready = all ? null : options.then((o) => { all = o; fill(0); go(first()); });
  return { el: box, input, ready };
}

export function pick(anchor, title, options, { side, align, onclose = null, onfail = null, ...opts } = {}) {
  let close = null;
  const parts = picklist(title, options, { ...opts, done: () => close() });
  const panel = el("div", { className: "c-pick", role: "dialog", ariaLabel: title }, parts.el);
  close = open(panel, { anchor, side, align, tabCloses: true, onclose });
  parts.ready?.then(() => { if (panel.isConnected) place(panel, anchor, { side, align }); }, (e) => { close(); onfail?.(e); });
  // on a touch screen the keyboard comes when the field is pressed
  if (globalThis.matchMedia?.("(pointer: coarse)").matches) { panel.tabIndex = -1; panel.focus({ preventScroll: true }); } else parts.input.focus({ preventScroll: true });
  return { el: panel, close };
}
