// A page's icon: the button that shows it, and the picker it opens
"use strict";

import { el, icon } from "../../kit/dom.js";
import { search } from "./iconsearch.js";

// current: the page's icon; used(): the icons the person's pages have;
// choose(emoji): "" takes the icon away; what: its name, where it is not the page's
export function iconButton({ current, used, choose, what = "Page icon" }) {
  const button = el("button", { type: "button", className: "picon", ariaHasPopup: "dialog", ariaExpanded: "false" });
  const show = (v) => {
    button.replaceChildren(v || "☺");
    button.classList.toggle("none", !v);
    button.ariaLabel = v ? `${what} ${v}` : "Add an icon";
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
    panel = picker(what, GROUPS, used(), pick, !button.classList.contains("none"));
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

// for a person who has chosen none yet
const FIRST = ["📄", "📝", "📌", "✅", "📅", "📚", "🏠", "💡", "🎯", "✈️", "🍽️", "💰", "🎁", "🌱", "❤️", "⭐", "🎵", "🔧"];
const ROW = 9;

function picker(what, groups, used, pick, has) {
  const one = ([emoji, words]) => el("button", { type: "button", className: "ico", tabIndex: -1, text: emoji, title: words.split(",")[0], ariaLabel: words.split(",")[0] });
  const part = (name, list) => {
    const s = el("section", { ariaLabel: name || "Found" }, name ? el("h3", { text: name }) : null, el("div", { className: "icogrid" }, ...list.map(one)));
    s.style.setProperty("--rows", Math.ceil(list.length / 9));
    return s;
  };
  const words = new Map(groups.flatMap(([, list]) => list));
  const named = (list) => list.map((e) => [e, words.get(e) ?? e]);
  const mine = used.slice(0, 2 * ROW), more = FIRST.filter((e) => !mine.includes(e)).slice(0, mine.length ? ROW : 2 * ROW);
  const every = [...(mine.length ? [["Recent", named(mine)]] : []), ...(mine.length < ROW ? [["Suggested", named(more)]] : []), ...groups].map(([name, list]) => part(name, list));
  const parts = every.slice(-groups.length);
  const list = el("div", { className: "icolist", onscroll: () => { if (!looked) looked = requestAnimationFrame(at); }, onclick: (e) => { const b = e.target.closest(".ico"); if (b) pick(b.textContent); } }, ...every);
  const find = el("input", { type: "search", className: "icofind", placeholder: "Search", ariaLabel: "Search icons", autocomplete: "off", spellcheck: false, oninput: () => {
    const q = find.value.trim();
    const hits = q && search(groups, q);
    list.replaceChildren(...(!q ? every : hits.length ? [part("", hits)] : [el("p", { className: "iconone", text: "No icon found" })]));
    list.scrollTop = 0;
    tabs.hidden = Boolean(q);
  } });
  const tabs = el("div", { className: "icotabs", role: "tablist", ariaLabel: "Groups" }, ...groups.map(([name, [[emoji]]], i) => el("button", { type: "button", role: "tab", tabIndex: -1, text: emoji, title: name, ariaLabel: name, ariaSelected: "false",
    onclick: () => parts[i].scrollIntoView({ block: "start" }) })));
  // the tab of the group at the top of what is seen
  let looked = 0;
  const at = () => {
    looked = 0;
    const top = list.getBoundingClientRect().top + 8;
    const on = parts.findLastIndex((s) => s.isConnected && s.getBoundingClientRect().top <= top);
    [...tabs.children].forEach((b, i) => { b.ariaSelected = String(i === on); });
  };
  return el("div", { className: "icopick", role: "dialog", ariaLabel: what, tabIndex: -1, onkeydown: (e) => {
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
  } }, el("div", { className: "icohead" }, find, has ? el("button", { type: "button", className: "plain-btn", onclick: () => pick("") }, icon("trash", 14), "Remove") : null), list, tabs);
}
