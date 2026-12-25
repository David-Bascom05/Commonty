// A page's icon: the button that shows it, and the picker it opens
"use strict";

import { el, icon } from "../../shared/kit/dom.js";
import { search } from "./iconsearch.js";

// current: the page's icon; used(): the icons the person's pages have;
// choose(emoji): "" takes the icon away
export function iconButton({ current, used, choose }) {
  const button = el("button", { type: "button", className: "picon", ariaHasPopup: "dialog", ariaExpanded: "false" });
  const show = (v) => {
    button.replaceChildren(v || "☺");
    button.classList.toggle("none", !v);
    button.ariaLabel = v ? `Page icon ${v}` : "Add an icon";
    button.title = v ? "Change the icon" : "Add an icon";
  };
  show(current);
  let panel = null;
  const shut = () => {
    panel?.remove();
    panel = null;
    button.ariaExpanded = "false";
    document.removeEventListener("mousedown", away, true);
  };
  const away = (e) => { if (!wrap.contains(e.target)) shut(); };
  const pick = (v) => { shut(); show(v); button.focus(); choose(v); };
  button.onclick = async () => {
    if (panel) { shut(); return; }
    const { GROUPS } = await import("./emoji.js");
    if (panel || !button.isConnected) return;
    panel = picker(GROUPS, used(), pick, !button.classList.contains("none"));
    wrap.append(panel);
    button.ariaExpanded = "true";
    document.addEventListener("mousedown", away, true);
    // a phone's keyboard would cover the emoji: there it comes with a tap
    if (matchMedia("(pointer: fine)").matches) panel.querySelector("input").focus(); else panel.focus();
  };
  const wrap = el("div", { className: "picon-wrap", onkeydown: (e) => { if (panel && e.key === "Escape") { e.preventDefault(); shut(); button.focus(); } } }, button);
  wrap.show = show;
  return wrap;
}

function picker(groups, used, pick, has) {
  const one = ([emoji, words]) => el("button", { type: "button", className: "ico", tabIndex: -1, text: emoji, title: words.split(",")[0], ariaLabel: words.split(",")[0] });
  const part = (name, list) => {
    const s = el("section", { ariaLabel: name || "Found" }, name ? el("h3", { text: name }) : null, el("div", { className: "icogrid" }, ...list.map(one)));
    s.style.setProperty("--rows", Math.ceil(list.length / 9));
    return s;
  };
  const words = new Map(groups.flatMap(([, list]) => list));
  const mine = used.map((e) => [e, words.get(e) ?? e]);
  const every = [...(mine.length ? [["In your pages", mine]] : []), ...groups].map(([name, list]) => part(name, list));
  const list = el("div", { className: "icolist", onclick: (e) => { const b = e.target.closest(".ico"); if (b) pick(b.textContent); } }, ...every);
  const find = el("input", { type: "search", className: "icofind", placeholder: "Search", ariaLabel: "Search icons", autocomplete: "off", spellcheck: false, oninput: () => {
    const q = find.value.trim();
    const hits = q && search(groups, q);
    list.replaceChildren(...(!q ? every : hits.length ? [part("", hits)] : [el("p", { className: "iconone", text: "No icon found" })]));
    list.scrollTop = 0;
    tabs.hidden = Boolean(q);
  } });
  const tabs = el("div", { className: "icotabs" }, ...every.slice(-groups.length).map((s, i) => el("button", { type: "button", tabIndex: -1, text: groups[i][1][0][0], title: groups[i][0], ariaLabel: groups[i][0],
    onclick: () => s.scrollIntoView({ block: "start" }) })));
  return el("div", { className: "icopick", role: "dialog", ariaLabel: "Page icon", tabIndex: -1, onkeydown: (e) => {
    const all = [...list.querySelectorAll(".ico")], at = all.indexOf(document.activeElement);
    if (at < 0) {
      if (e.target !== find) return;
      if (e.key === "ArrowDown") { e.preventDefault(); all[0]?.focus(); } else if (e.key === "Enter" && find.value.trim() && all[0]) { e.preventDefault(); pick(all[0].textContent); }
      return;
    }
    // the next line's emoji under this one, over a group's end too
    const line = (step) => {
      const { left, top } = all[at].getBoundingClientRect();
      let to = null, y = null;
      for (let i = at + step; all[i]; i += step) {
        const r = all[i].getBoundingClientRect();
        if (r.top === top) continue;
        if (y !== null && r.top !== y) break;
        y = r.top;
        if (!to || Math.abs(r.left - left) < Math.abs(to.getBoundingClientRect().left - left)) to = all[i];
      }
      return to;
    };
    const to = { ArrowRight: () => all[at + 1], ArrowLeft: () => all[at - 1], ArrowDown: () => line(1), ArrowUp: () => line(-1) ?? find }[e.key]?.();
    if (to) { e.preventDefault(); to.focus(); } else if (e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey) find.focus();
  } }, el("div", { className: "icohead" }, find, has ? el("button", { type: "button", className: "plain-btn", onclick: () => pick("") }, icon("trash", 14), "Remove") : null), tabs, list);
}
