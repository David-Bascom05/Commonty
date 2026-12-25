// The page's menu: one button in its corner, the same on every size
"use strict";

import { el, icon } from "../../shared/kit/dom.js";

// items: { label, icon, run, danger }, one with `choices` ([label, run]) beside
// its label, { note, icon } for a line that only says something, "-" for a rule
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
  const list = el("div", { className: "pmenu", role: "menu", ariaLabel: "Page menu", hidden: true }, ...items.filter(Boolean).map((i) => {
    if (i === "-") return el("hr", {});
    if (i.note) return el("p", { className: "pmenu-note" }, icon(i.icon, 16), i.note);
    if (i.choices) return el("div", { className: "pmenu-row", role: "group", ariaLabel: i.label }, icon(i.icon, 16), el("span", { text: i.label }),
      ...i.choices.map(([label, run]) => item({ className: "pmenu-choice", text: label, ariaLabel: `${i.label} as ${label}` }, run)));
    return item({ className: `pmenu-item${i.danger ? " danger" : ""}` }, i.run, icon(i.icon, 16), i.label);
  }));
  const wrap = el("div", { className: "pmenu-wrap", onkeydown: (e) => {
    if (list.hidden) return;
    const all = [...list.querySelectorAll("button")], at = all.indexOf(document.activeElement);
    const to = { ArrowDown: at + 1, ArrowRight: at + 1, ArrowUp: at - 1, ArrowLeft: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (to !== undefined) { e.preventDefault(); all.at(to % all.length).focus(); } else if (e.key === "Escape") { e.preventDefault(); shut(); button.focus(); } else if (e.key === "Tab") shut();
  } }, button, list);
  button.onclick = () => {
    if (!list.hidden) { shut(); return; }
    list.hidden = false;
    button.ariaExpanded = "true";
    document.addEventListener("mousedown", away, true);
    list.querySelector("button").focus();
  };
  return wrap;
}
