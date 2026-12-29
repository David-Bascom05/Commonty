// Every page small, at the side of the one being read: a click goes there.
//
//   smallPages(side, { sizes, picture, onpick })  ->  { close() }
//
// - side: where they go, which scrolls
// - picture(page, width): the address of a page so many of the window's pixels wide
"use strict";

import { el } from "../../kit/dom.js";

const WIDE = 120;          // and as tall as a page of twice that at most

export function smallPages(side, { sizes, picture, onpick }) {
  // pictures for those near; far ones are let go
  const near = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const at = Number(target.dataset.page), sheet = target.firstChild;
      if (!isIntersecting) sheet.replaceChildren();
      else if (!sheet.firstChild) sheet.append(el("img", { alt: "", draggable: false, src: picture(at, sheet.clientWidth) }));
    }
  }, { root: side, rootMargin: "50% 0px" });
  side.replaceChildren(...sizes.map(({ w, h }, i) => {
    const wide = Math.min(WIDE, 2 * WIDE * w / h);
    const one = el("button", { type: "button", className: "pdfv-mini", ariaLabel: `Page ${i + 1}`, dataset: { page: i }, onclick: () => onpick(i) }, // a page of the list
      el("span", { style: `width: ${wide}px; aspect-ratio: ${w} / ${h}` }), el("small", { text: String(i + 1) }));
    near.observe(one);
    return one;
  }));
  return { close: () => { near.disconnect(); side.replaceChildren(); } };
}
