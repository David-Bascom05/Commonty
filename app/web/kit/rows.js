// A long list. Every row is in the page, so finding text, the keyboard and a
// screen reader reach all of them, but the browser lays out and paints only
// those near the view (kit.css, .rows-block), and only the first are made
// before the page draws: the others follow in short turns
"use strict";

const BLOCK = 50; // rows laid out or left out together
const TURN = 8; // the most milliseconds the other rows take of the page at once
const NEAR = 800; // pixels past the view's edges that are made ahead
const drawn = new WeakMap(); // host -> stops the drawing before

const el = (className) => Object.assign(document.createElement("div"), { className });
// once the page has drawn a frame: a part filled before it was ever left out
// of one is laid out with the rest. A window not shown draws none
function afterFrame(f) {
  let done = false;
  const once = () => { if (!done) { done = true; f(); } };
  requestAnimationFrame(() => setTimeout(once, 0));
  setTimeout(once, 200);
}
function scrollerOf(e) {
  while (e && !/auto|scroll/.test(getComputedStyle(e).overflowY)) e = e.parentElement;
  return e ?? document.documentElement;
}

/** `items` as rows of `host`, each made by `make(item)`. Drawn over an earlier
 *  list, the rows in view stay where they are and the one with the focus keeps
 *  it, known by their data-id. */
export function rows(host, items, make) {
  // DEBUG (throwaway branch): who drew, when, and with what
  (window.__rowsLog ??= []).push({ t: Math.round(performance.now()), host: host.className || host.getAttribute("role"), n: items.length, at: scrollerOf(host).scrollTop,
    focus: host.contains(document.activeElement) ? document.activeElement.closest("[data-id]")?.dataset.id : null, shown: host.getClientRects().length > 0,
    from: new Error().stack.split("\n").slice(2, 6).map((l) => l.trim().replace(/https?:\/\/[^/]+\//, "")).join(" < ") });
  drawn.get(host)?.();
  // a list that is not shown (a phone shows the open message in its place) has
  // no heights and no view: drawn once it is
  if (items.length > 2 * BLOCK && !host.getClientRects().length) {
    const shown = new ResizeObserver(() => {
      if (host.getClientRects().length) rows(host, items, make);
      else if (!host.isConnected) shown.disconnect();
    });
    drawn.set(host, () => shown.disconnect());
    shown.observe(host);
    return;
  }
  const scroller = scrollerOf(host);
  const at = scroller.scrollTop;
  const focus = host.contains(document.activeElement) ? document.activeElement.closest("[data-id]")?.dataset.id : undefined;
  const top = () => scroller.getBoundingClientRect().top;
  const rowOf = (id) => host.querySelector(`[data-id="${CSS.escape(id)}"]`);
  // the first row in view, and how far below the view's edge it begins
  // (by its part of the list: asking where a row is lays out its whole part)
  const inView = (list) => [...list].find((r) => r.getBoundingClientRect().bottom > top());
  const part = at > 0 ? inView(host.children) : undefined;
  const row = part?.matches(".rows-block") ? inView(part.querySelectorAll("[data-id]")) : part;
  const held = row?.dataset.id === undefined ? undefined : [row.dataset.id, row.getBoundingClientRect().top - top()];
  const refocus = () => { if (focus !== undefined && document.activeElement === document.body) rowOf(focus)?.focus({ preventScroll: true }); };
  const back = () => {
    scroller.scrollTop = at;
    // by the row and not the pixels: the height of rows not laid out is a guess
    const now = held && rowOf(held[0]);
    if (now) scroller.scrollTop += now.getBoundingClientRect().top - top() - held[1];
    refocus();
  };
  if (items.length <= 2 * BLOCK) {
    host.replaceChildren(...items.map(make));
    back();
    return;
  }

  const blocks = [];
  for (let i = 0; i < items.length; i += BLOCK) blocks.push({ from: i, to: Math.min(i + BLOCK, items.length), box: el("rows-block") });
  const fill = (b) => { b.box.append(...items.slice(b.from, b.to).map(make)); b.box.style.minHeight = ""; };
  // the last row of the first, always laid out, tells how high a row is (a
  // heading may come before it): the rest take their room before they are made
  blocks[0].box.style.contentVisibility = "visible";
  fill(blocks[0]);
  host.replaceChildren(blocks[0].box);
  const high = blocks[0].box.lastElementChild.getBoundingClientRect().height;
  for (const b of blocks) {
    const px = `${Math.round((b.to - b.from) * high)}px`;
    b.box.style.containIntrinsicBlockSize = `auto ${px}`;
    if (b !== blocks[0]) b.box.style.minHeight = px;
  }
  host.append(...blocks.slice(1).map((b) => b.box));
  scroller.scrollTop = at;

  let left = blocks.slice(1);
  const near = () => {
    const view = scroller.getBoundingClientRect();
    const seen = new Set(left.filter((b) => {
      const r = b.box.getBoundingClientRect();
      return r.bottom > view.top - NEAR && r.top < view.bottom + NEAR;
    }));
    left = left.filter((b) => !seen.has(b));
    seen.forEach(fill);
    (window.__rowsNear ??= []).push({ t: Math.round(performance.now()), filled: seen.size, top: Math.round(view.top), sc: scroller.scrollTop });
  };
  const stop = () => { left = []; scroller.removeEventListener("scroll", near); drawn.delete(host); };
  const turn = () => {
    if (!host.isConnected) stop();
    for (const until = performance.now() + TURN; left.length && performance.now() < until;) fill(left.shift());
    if (left.length) afterFrame(turn);
    else if (drawn.get(host) === stop) { stop(); refocus(); }
  };
  drawn.set(host, stop);
  scroller.addEventListener("scroll", near, { passive: true });
  near();
  back();
  afterFrame(turn);
}
