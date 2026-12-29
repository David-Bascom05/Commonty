// The small pictures in Files' list and grid: asked for a few at a time and
// only for rows near the view. One scrolled past before its turn is let go,
// and asked for when it comes near again. While the list flies past (the
// scroll bar is dragged), none is asked for: only where it comes to stand
"use strict";

import { el } from "../../kit/dom.js";

const AT_ONCE = 4;
const STAND = 10; // frames without another leap: the list stands. Not a time: a slow computer's leaps are further apart
const TRIES = 3; // one renamed a moment ago is there under its new name soon

/** For one screen, whose rows scroll in `scroller`: `put(box, src, sign)`
 *  gives `box` the picture at `src` in place of `sign`, `stop` ends it */
export function smallPictures(scroller) {
  const drawn = new Map(); // by address: a picture that is here does not blink when its row is made again
  const asks = new WeakMap(); // box -> { src, sign, tries }
  const wanted = new Set(); // boxes near the view
  let loading = 0;
  let was = scroller.scrollTop, flying = 0; // frames left until it stands
  const land = () => { if (--flying > 0) requestAnimationFrame(land); else next(); };
  const scrolled = () => {
    const by = Math.abs(scroller.scrollTop - was);
    was = scroller.scrollTop;
    if (by <= scroller.clientHeight / 2) return;
    if (flying <= 0) requestAnimationFrame(land);
    flying = STAND;
  };
  scroller.addEventListener("scroll", scrolled, { passive: true });
  const near = new IntersectionObserver((l) => {
    for (const { target, isIntersecting } of l) if (isIntersecting) wanted.add(target); else wanted.delete(target);
    next();
  }, { root: scroller, rootMargin: "200px" });
  const done = (box) => { wanted.delete(box); near.unobserve(box); };
  const show = (box, img) => { asks.get(box).sign.remove(); box.append(img); done(box); };
  const next = () => {
    if (flying > 0) return;
    for (const box of wanted) {
      if (loading >= AT_ONCE) return;
      const ask = asks.get(box), had = drawn.get(ask.src);
      if (!box.isConnected) { done(box); continue; }
      if (had) { show(box, had); continue; }
      wanted.delete(box);
      loading++;
      const img = el("img", { alt: "", draggable: false, src: ask.src });
      img.onload = () => { loading--; drawn.set(ask.src, img); show(box, img); next(); };
      img.onerror = () => {
        loading--;
        if (++ask.tries >= TRIES) done(box);
        else setTimeout(() => { if (box.isConnected) { near.unobserve(box); near.observe(box); } }, 1000 * ask.tries);
        next();
      };
    }
  };
  return {
    put(box, src, sign) {
      asks.set(box, { src, sign, tries: 0 });
      if (drawn.has(src)) show(box, drawn.get(src)); else near.observe(box);
    },
    stop() { scroller.removeEventListener("scroll", scrolled); near.disconnect(); wanted.clear(); drawn.clear(); },
  };
}
