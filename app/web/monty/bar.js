"use strict";

// The scroll bar of the page that reaches Monty's corner ends above him while
// he is out, and goes all the way down once he is tucked away (kit.css,
// .c-bar-ends). His place is fixed (corner.css): only the page is looked for.

// as --corner-top in corner.css: his button, its distance and a gap
const TOP = 84, HAT = 20;
const scrolls = (e) => /auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight;

// `root` is his own, `off()` whether he is tucked away
export function barEnds(root, on, off) {
  let ended = null;
  const under = (x, y) => document.elementsFromPoint(x, y).find((e) => !root.contains(e));
  function edgePage() {
    for (let e = under(innerWidth - 1, innerHeight - TOP / 2); e && e !== document.body; e = e.parentElement) {
      if (e.getBoundingClientRect().right < innerWidth - 2) return null;
      if (scrolls(e)) return e;
    }
    return null;
  }
  function end(page, px) {
    if (ended !== page) { ended?.style.removeProperty("--c-bar-end"); ended?.classList.remove("c-bar-ends"); }
    ended = page;
    if (!page) return;
    // written only where it changed: a page that rests is not styled again
    if (!page.classList.contains("c-bar-ends")) page.classList.add("c-bar-ends");
    if (page.style.getPropertyValue("--c-bar-end") !== `${px}px`) page.style.setProperty("--c-bar-end", `${px}px`);
  }
  function look() {
    if (!root.isConnected) return;
    const page = edgePage();
    const top = TOP + (document.documentElement.classList.contains("monty-hat") ? HAT : 0);
    end(page, page && !off() ? Math.max(0, Math.round(page.getBoundingClientRect().bottom - (innerHeight - top))) : 0);
  }
  // looked at again once the page has settled, never while it moves
  let settle = 0, changed = 0;
  const later = () => { clearTimeout(settle); clearTimeout(changed); changed = 0; settle = setTimeout(() => { settle = 0; look(); }, 150); };
  on(window, "resize", later);
  on(document, "scroll", later, { capture: true });
  // a list that brings rows as it scrolls changes all the while: the scroll's own look, once it rests, is enough
  const changes = new MutationObserver((list) => { if (!settle && !changed && list.some((m) => !root.contains(m.target))) changed = setTimeout(() => { changed = 0; look(); }, 150); });
  changes.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "hidden", "open"] });
  return { look, stop() { changes.disconnect(); clearTimeout(settle); clearTimeout(changed); end(null); } };
}
