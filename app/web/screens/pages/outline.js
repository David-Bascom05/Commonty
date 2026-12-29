// The page's headings at its right edge, as Notion has them: a short mark for each, the one
// that is read now darker; with the pointer or the keys on it, their words, each a way there
"use strict";

import { el } from "../../kit/dom.js";

// how far down the window a heading counts as the one that is read
const READ = 140;
// the last heading above that line, or the first; -1: none
export const readNow = (tops, line = READ) => (tops.length ? Math.max(0, tops.findLastIndex((t) => t <= line)) : -1);
// { id, text, deep }: how far in each stands, from the largest there is
export function headsOf(blocks) {
  const all = blocks.filter((b) => /^h[123]$/.test(b.type) && b.text?.trim());
  const top = Math.min(...all.map((b) => Number(b.type[1])));
  return all.map((b) => ({ id: b.id, text: b.text.trim(), deep: Number(b.type[1]) - top }));
}

// `v`: the page as it stands (its mirror and its editor)
export function outline(v) {
  const box = el("nav", { className: "poutline", ariaLabel: "Headings", hidden: true });
  let was = "", soon = 0;
  const lit = () => {
    const now = readNow([...box.children].map((b) => v.ed.rowOf(b.dataset.to)?.getBoundingClientRect().top ?? Infinity));
    for (const [i, b] of [...box.children].entries()) if (i === now) b.setAttribute("aria-current", "true"); else b.removeAttribute("aria-current");
  };
  const draw = () => {
    soon = 0;
    if (!v.ed.body.isConnected) return;
    const heads = headsOf(v.mirror.blocks), said = JSON.stringify(heads);
    if (said !== was) {
      was = said;
      // (one alone leads nowhere)
      box.hidden = heads.length < 2;
      box.replaceChildren(...heads.map((h) => el("button", { type: "button", className: `d${h.deep}`, dataset: { to: h.id }, onclick: () => { v.ed.rowOf(h.id)?.scrollIntoView({ block: "center" }); v.ed.focusAt(h.id, "end"); } }, // a mark at the page's edge
        el("span", { className: "dash", ariaHidden: "true" }), el("span", { className: "words", text: h.text }))));
    }
    lit();
  };
  const later = () => { soon ||= requestAnimationFrame(draw); };
  new MutationObserver(later).observe(v.ed.body, { childList: true, characterData: true, subtree: true, attributes: true, attributeFilter: ["class"] });
  // whatever it is that scrolls; it ends with the page
  const scrolled = () => { if (box.isConnected) later(); else document.removeEventListener("scroll", scrolled, true); };
  queueMicrotask(() => { document.addEventListener("scroll", scrolled, true); later(); });
  return el("div", { className: "poutside" }, box);
}
