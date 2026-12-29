// Choosing an emoji, in any app: the button that shows a thing's icon with the
// picker it opens, and the picker alone beside a cursor (`pickEmoji`)
"use strict";

import { el, icon } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { search } from "./search.js";
import { manage, ownEmoji, ownImage } from "./own.js";

adopt("emoji", `
.picon-wrap { position: relative; z-index: 3; width: max-content; margin: 0 0 4px -6px; }
button.picon { display: grid; place-items: center; min-width: 0; height: 60px; padding: 0 6px; border: 0; border-radius: var(--r); background: transparent; font: 40px/1 var(--sans); color: var(--ink); cursor: pointer; }
button.picon.none { color: var(--ink-4); }
button.picon:hover,
button.picon[aria-expanded="true"] { background: var(--panel); }
.picon-wrap .icopick { position: absolute; top: 100%; left: 6px; margin-top: 4px; }
.icopick { display: flex; flex-direction: column; width: 356px; max-width: calc(100vw - 32px); height: 380px; background: var(--paper); border: 1px solid var(--edge); border-radius: var(--r); box-shadow: 0 10px 28px rgba(22, 48, 79, .16); outline: 0; }
.icohead { display: flex; gap: 8px; padding: 10px 10px 6px; }
input.icofind { flex: 1; min-width: 0; height: 36px; padding: 0 10px; border: 1px solid var(--edge); border-radius: var(--r-sm); background: var(--paper); font: 14px var(--sans); color: var(--ink); }
/* the groups, quiet and in one tone, so that none of them looks like an icon to pick */
.icotabs { display: flex; justify-content: space-between; padding: 4px 10px; border-top: 1px solid var(--line); }
.icotabs[hidden] { display: none; }
.icotabs button { min-width: 0; width: 34px; height: 32px; padding: 0; border: 0; border-radius: var(--r-sm); background: none; font-size: 15px; line-height: 1; filter: grayscale(1); opacity: .55; cursor: pointer; }
.icotabs button:hover,
.icotabs button[aria-selected="true"] { opacity: 1; background: var(--panel); }
.icolist { flex: 1; overflow-y: auto; overscroll-behavior: contain; padding: 0 10px 10px; }
/* a group out of sight is not laid out, and keeps the height it will have */
.icolist section { content-visibility: auto; contain-intrinsic-size: auto calc(var(--rows) * 36px + 32px); }
.icolist h3 { height: 32px; margin: 0; font: 600 12px/36px var(--sans); color: var(--ink-3); }
.icoown { display: flex; align-items: center; justify-content: space-between; }
.ico .ownemoji { width: 24px; height: 24px; }
.ico span { overflow: hidden; font: 600 12px/36px var(--sans); }
.icogrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(36px, 1fr)); }
button.ico { min-width: 0; height: 36px; padding: 0; border: 0; border-radius: var(--r-sm); background: none; font-size: 22px; line-height: 1; cursor: pointer; }
button.ico:hover,
button.ico:focus-visible { background: var(--panel); }
`);

// current: the page's icon; used(): the icons the person's pages have;
// choose(emoji): "" takes the icon away; what: its name, where it is not the page's
// own(e): one of the person's own, { id, name }, was chosen; without it only letters
// are offered. sign: an element shown for the icon, as `show(emoji, sign)` takes one
export function iconButton({ current, used, choose, own = null, sign = null, what = "Page icon" }) {
  const button = el("button", { type: "button", className: "picon", ariaHasPopup: "dialog", ariaExpanded: "false" });
  const show = (v, seen = null) => {
    button.replaceChildren(seen ?? (v || "☺"));
    button.classList.toggle("none", !v && !seen);
    button.ariaLabel = seen ? what : v ? `${what} ${v}` : "Add an icon";
    button.title = v || seen ? "Change the icon" : "Add an icon";
  };
  show(current, sign);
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
    const { GROUPS, more } = await offered(own, shut, () => button.click(), button);
    if (panel || !button.isConnected) return;
    panel = picker(what, GROUPS, used(), pick, !button.classList.contains("none"), more);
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

// the picker beside `anchor`, an element, and with it when the window changes (a
// phone's keyboard comes up); Esc or a press elsewhere closes it
// `own(e)`: one of the person's own, { id, name }, was chosen; without it only
// letters are offered. `find()`: the anchor on a page that was drawn anew
export async function pickEmoji({ anchor, find = null, used, choose, own = null, what = "Emoji" }) {
  const [{ open }, { GROUPS, more }] = await Promise.all([import("../../kit/layer.js"), offered(own, () => shut(), () => pickEmoji({ anchor, find, used, choose, own, what }), anchor)]);
  const panel = picker(what, GROUPS, used(), (v) => { shut(); choose(v); }, false, more);
  const shut = open(panel, { anchor: find?.() ?? anchor, find });
  if (matchMedia("(pointer: fine)").matches) panel.querySelector("input").focus(); else panel.focus();
}

// what a picker offers, the person's own with the others where `own` takes one;
// `shut` closes the picker, `again` opens it when their list was changed, which is done at `at`
async function offered(own, shut, again, at) {
  // (the others can be picked where the person's own cannot be read)
  const [{ GROUPS }, mine] = await Promise.all([import("./list.js"), own && ownEmoji().catch(() => null /* the keyboard's are offered without them */), own && import("../../kit/late.js")]);
  return { GROUPS, more: own && { mine, pick: (e) => { shut(); own(e); }, manage: () => { shut(); manage(at).then((back) => { if (back) again(); }); } } };
}

// those a word typed behind ":" may mean, best first: [emoji, its name]
export async function emojiFor(word, most = 8) {
  const { GROUPS } = await import("./list.js");
  return search(GROUPS, word).slice(0, most).map(([e, words]) => [e, words.split(",")[0]]);
}

// for a person who has chosen none yet
const FIRST = ["📄", "📝", "📌", "✅", "📅", "📚", "🏠", "💡", "🎯", "✈️", "🍽️", "💰", "🎁", "🌱", "❤️", "⭐", "🎵", "🔧"];
const ROW = 9;

// the person's own whose name begins as the word does, or has it
export async function ownFor(word, most = 4) {
  const q = word.toLowerCase().replace(/[ -]/g, "_"), all = await ownEmoji().catch(() => []); // the others are offered all the same
  return [...all.filter((e) => e.name.startsWith(q)), ...all.filter((e) => !e.name.startsWith(q) && e.name.includes(q))].slice(0, most);
}

function picker(what, groups, used, pick, has, own = null) {
  // what a button of the person's own does; the others are their letters
  const chosen = new Map(), press = (b) => (chosen.get(b) ?? (() => pick(b.textContent)))();
  const ico = (name, shown) => el("button", { type: "button", className: "ico", tabIndex: -1, title: name, ariaLabel: name }, shown);
  const one = ([emoji, words]) => ico(words.split(",")[0], emoji);
  const part = (name, list) => {
    const s = el("section", { ariaLabel: name || "Found" }, name ? el("h3", { text: name }) : null, el("div", { className: "icogrid" }, ...list.map(one)));
    s.style.setProperty("--rows", Math.ceil(list.length / 9));
    return s;
  };
  // a function: made after what it uses
  const ownOne = (e) => { const b = ico(e.name, ownImage(e)); chosen.set(b, () => own.pick(e)); return b; };
  function ownPart() {
    return el("section", { ariaLabel: "Yours" }, el("div", { className: "icoown" }, el("h3", { text: "Yours" }), el("c-button", { variant: "quiet", size: "tiny", label: own.mine?.length ? "Edit" : "Add a picture", onclick: own.manage })),
      own.mine?.length ? el("div", { className: "icogrid" }, ...own.mine.map(ownOne)) : null);
  }
  const words = new Map(groups.flatMap(([, list]) => list));
  const named = (list) => list.map((e) => [e, words.get(e) ?? e]);
  const mine = used.slice(0, 2 * ROW), more = FIRST.filter((e) => !mine.includes(e)).slice(0, mine.length ? ROW : 2 * ROW);
  const every = [...(own ? [ownPart()] : []), ...[...(mine.length ? [["Recent", named(mine)]] : []), ...(mine.length < ROW ? [["Suggested", named(more)]] : []), ...groups].map(([name, list]) => part(name, list))];
  const parts = every.slice(-groups.length);
  const list = el("div", { className: "icolist", onscroll: () => { if (!looked) looked = requestAnimationFrame(at); }, onclick: (e) => { const b = e.target.closest(".ico"); if (b) press(b); } }, ...every);
  const find = el("input", { type: "search", className: "icofind", placeholder: "Search", ariaLabel: "Search icons", autocomplete: "off", spellcheck: false, oninput: () => {
    const q = find.value.trim();
    const hits = q && search(groups, q), its = q && own?.mine?.filter((e) => e.name.includes(q.toLowerCase().replace(/\s+/g, "_")));
    const found = its?.length ? [el("section", { ariaLabel: "Yours" }, el("div", { className: "icogrid" }, ...its.map(ownOne)))] : [];
    list.replaceChildren(...(!q ? every : hits.length || found.length ? [...found, ...(hits.length ? [part("", hits)] : [])] : [el("p", { className: "iconone", text: "No icon found" })]));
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
      if (e.key === "ArrowDown") { e.preventDefault(); all[0]?.focus(); } else if (e.key === "Enter" && find.value.trim() && all[0]) { e.preventDefault(); press(all[0]); }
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
