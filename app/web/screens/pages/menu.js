// The page's menu: one button in its corner, the same on every size
"use strict";

import { el, icon } from "../../kit/dom.js";
import { searchIn } from "../../kit/searchin.js";

// items: { label, icon, run, danger }, a function that gives one as it is when the menu opens,
// { note, icon } for a line that only says something (`note` a function: as it is when the menu opens; what comes later it says by the function it is given), "-" for a rule. With `on()` a line is on
// or off, and the menu stays as it is pressed unless it `shuts`. { choice, of: [[value, name]],
// now(), pick(value) }: one of a few, side by side
export function pageMenu(items) {
  const button = el("button", { type: "button", className: "pmenu-open", title: "Page menu", ariaLabel: "Page menu", ariaHasPopup: "menu", ariaExpanded: "false" }, icon("more", 18));
  const shut = () => {
    list.hidden = true;
    button.ariaExpanded = "false";
    document.removeEventListener("mousedown", away, true);
  };
  const away = (e) => { if (!wrap.contains(e.target)) shut(); };
  const act = (run) => () => { shut(); button.focus(); run(); };
  const item = (props, run, ...inside) => el("button", { type: "button", role: "menuitem", tabIndex: -1, ...props, onclick: act(run) }, ...inside);
  // (what is on may have been changed elsewhere)
  const looks = [], fresh = () => looks.forEach((f) => f());
  const list = el("div", { className: "pmenu", role: "menu", ariaLabel: "Page menu", hidden: true }, ...items.filter(Boolean).map((i) => {
    if (i === "-") return el("hr", {});
    if (typeof i === "function") {
      const b = item({ className: "pmenu-item" }, () => i().run());
      looks.push(() => { const now = i(); b.replaceChildren(icon(now.icon, 16), now.label); });
      return b;
    }
    if (i.note) {
      const p = el("p", { className: "pmenu-note" }, icon(i.icon, 16), typeof i.note === "string" ? i.note : "");
      if (typeof i.note === "function") looks.push(() => { p.lastChild.data = i.note((words) => { p.lastChild.data = words; }); });
      return p;
    }
    if (i.choice) return el("div", { className: "pmenu-choice", role: "group", ariaLabel: i.choice }, ...i.of.map(([v, name]) => {
      const b = el("button", { type: "button", role: "menuitemradio", tabIndex: -1, className: v ? `as-${v}` : "", onclick: () => { i.pick(v); fresh(); } }, el("b", { text: "Ag", ariaHidden: "true" }), name); // drawn in its font
      looks.push(() => { b.ariaChecked = String(i.now() === v); });
      return b;
    }));
    if (i.on) {
      const b = el("button", { type: "button", role: "menuitemcheckbox", tabIndex: -1, className: "pmenu-item", onclick: () => { if (i.shuts) { shut(); button.focus(); } i.run(); fresh(); } }, icon(i.icon, 16), i.label, el("span", { className: "pmenu-on", ariaHidden: "true" })); // a line of the menu
      looks.push(() => { b.ariaChecked = String(i.on()); });
      return b;
    }
    return item({ className: `pmenu-item${i.danger ? " danger" : ""}` }, i.run, icon(i.icon, 16), i.label);
  }));
  const field = searchIn(list, "Search actions", null, () => list.querySelector("button:not([hidden])")?.click());
  const wrap = el("div", { className: "pmenu-wrap", onkeydown: (e) => {
    if (list.hidden) return;
    const all = [...list.querySelectorAll("button")].filter((b) => !b.closest("[hidden]")), at = all.indexOf(document.activeElement);
    if (document.activeElement === field && ["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
    const to = { ArrowDown: at + 1, ArrowRight: at + 1, ArrowUp: at - 1, ArrowLeft: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (to !== undefined && all.length) { e.preventDefault(); all.at(at < 0 && to < 0 ? -1 : to % all.length).focus(); } else if (e.key === "Escape") { e.preventDefault(); shut(); button.focus(); } else if (e.key === "Tab") shut();
  } }, button, list);
  button.onclick = () => {
    if (!list.hidden) { shut(); return; }
    fresh();
    field.value = "";
    field.dispatchEvent(new Event("input"));
    list.hidden = false;
    button.ariaExpanded = "true";
    document.addEventListener("mousedown", away, true);
    // (a finger's keyboard would lie over it)
    (matchMedia("(pointer: coarse)").matches ? list.querySelector("button") : field).focus();
  };
  return wrap;
}
