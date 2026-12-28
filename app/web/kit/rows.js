// A long list. Every row is in the page, so finding text, the keyboard and a
// screen reader reach all of them, but the browser lays out and paints only
// those near the view (kit.css, .rows-block), and only the first are made
// before the page draws: the others follow in short turns
"use strict";

const BLOCK = 50; // rows laid out or left out together
const TURN = 8; // the most milliseconds the other rows take of the page at once
const NEAR = 800; // pixels past the view's edges that are made ahead
const drawn = new WeakMap(); // host -> stops the drawing before
const seen = new WeakMap(); // host -> stops showing its parts as they come into view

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

// The browser lays out a part that was left out only the frame after it came
// into view: dragging the scroll bar, each frame is elsewhere, and the list
// stayed empty until the hand held still. The parts in view are shown by the
// scroll itself, before its frame is painted
function showInView(host, scroller) {
  let on = [];
  const look = () => {
    if (!host.isConnected) { scroller.removeEventListener("scroll", look); return; }
    const view = scroller.getBoundingClientRect(), parts = host.children;
    let from = 0, to = parts.length - 1;
    while (from < to) {
      const half = (from + to) >> 1;
      if (parts[half].getBoundingClientRect().bottom <= view.top) from = half + 1; else to = half;
    }
    const now = [];
    for (let i = from; i < parts.length && (i === from || parts[i].getBoundingClientRect().top < view.bottom); i++) now.push(parts[i]);
    for (const b of on) if (!now.includes(b)) b.style.contentVisibility = "";
    // (the first part is always visible, and stays so)
    on = now.filter((b) => b.matches(".rows-block") && (on.includes(b) || !b.style.contentVisibility));
    for (const b of on) b.style.contentVisibility = "visible";
  };
  scroller.addEventListener("scroll", look, { passive: true });
  seen.set(host, () => { scroller.removeEventListener("scroll", look); seen.delete(host); });
}

/** `items` as rows of `host`, each made by `make(item)`. Drawn over an earlier
 *  list, the rows in view stay where they are and the one with the focus keeps
 *  it, known by their data-id. */
export function rows(host, items, make) {
  drawn.get(host)?.();
  seen.get(host)?.();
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
  // their places in the old list (its part times BLOCK, and where in it): the
  // new list's part there is made at once, so that they are found by their id
  // however far the guessed heights put them (a row first measured before the
  // page's styles came, say)
  const placeOf = (r) => {
    let e = r && host.contains(r) ? r : null;
    while (e && e.parentElement !== host && !e.parentElement?.classList.contains("rows-block")) e = e.parentElement;
    if (!e) return -1;
    // (parts not made yet are full ones; rows may stand beside parts: `moreRows`)
    const part = e.parentElement === host ? null : e.parentElement;
    const above = [...host.children].slice(0, [...host.children].indexOf(part ?? e));
    return above.reduce((n, c) => n + (c.matches(".rows-block") ? c.childElementCount || BLOCK : 1), part ? [...part.children].indexOf(e) : 0);
  };
  const near0 = [placeOf(row), placeOf(focus === undefined ? null : rowOf(focus))].filter((i) => i >= 0);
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
  const fill = (b) => {
    b.box.append(...items.slice(b.from, b.to).map(make));
    b.box.style.minHeight = "";
    room(b.box, sample, heading);
  };
  // the last row of the first, always laid out, tells how high a row is (never
  // a heading): the rest take their room before they are made
  let sample, heading;
  blocks[0].box.style.contentVisibility = "visible";
  fill(blocks[0]);
  host.replaceChildren(blocks[0].box);
  sample = [...blocks[0].box.children].findLast((r) => r.dataset.id !== undefined) ?? blocks[0].box.lastElementChild;
  heading = headingIn(blocks[0].box);
  const guess = (high) => {
    for (const b of blocks) {
      const px = `${Math.round((b.to - b.from) * high)}px`;
      if (b.box.childElementCount) { room(b.box, sample, heading); continue; }
      b.box.style.containIntrinsicBlockSize = `auto ${px}`;
      b.box.style.minHeight = px;
    }
  };
  let high = sample.getBoundingClientRect().height;
  guess(high);
  // measured before the screen's styles had come, the guess is put right once
  // they have: rows not yet made take the height the made ones really have
  const restyled = new ResizeObserver(() => {
    if (!host.isConnected) { restyled.disconnect(); return; }
    const now = sample.getBoundingClientRect().height;
    if (!(now > 0 && Math.abs(now - high) >= 1)) return;
    // whoever is scrolling keeps the row at the top of the view where it was
    // last seen: rows above it grew with the styles, parts above it take the
    // new guess. Only rows not yet made change here, never the sample, so this
    // cannot call itself again
    high = now;
    guess(high);
    if (pin?.row.isConnected) scroller.scrollTop += pin.row.getBoundingClientRect().top - top() - pin.at;
  });
  restyled.observe(sample);
  host.append(...blocks.slice(1).map((b) => b.box));
  scroller.scrollTop = at;

  let left = blocks.slice(1);
  let pin;
  const pinned = () => {
    const first = scroller.scrollTop > 0 ? inView(host.children) : undefined;
    const r = first?.matches(".rows-block") ? inView(first.querySelectorAll("[data-id]")) ?? first : first;
    pin = r ? { row: r, at: r.getBoundingClientRect().top - top() } : undefined;
  };
  const near = () => {
    const view = scroller.getBoundingClientRect();
    const seen = new Set(left.filter((b) => {
      const r = b.box.getBoundingClientRect();
      return r.bottom > view.top - NEAR && r.top < view.bottom + NEAR;
    }));
    left = left.filter((b) => !seen.has(b));
    seen.forEach(fill);
    pinned();
  };
  const stop = () => { left = []; scroller.removeEventListener("scroll", near); restyled.disconnect(); drawn.delete(host); };
  const turn = () => {
    if (!host.isConnected) stop();
    for (const until = performance.now() + TURN; left.length && performance.now() < until;) fill(left.shift());
    if (left.length) afterFrame(turn);
    else if (drawn.get(host) === stop) { stop(); refocus(); }
  };
  drawn.set(host, stop);
  scroller.addEventListener("scroll", near, { passive: true });
  showInView(host, scroller); // after `near`: a part is filled, then shown
  for (const at of near0) {
    const b = Math.floor(at / BLOCK);
    const ahead = left.filter((x) => Math.abs(blocks.indexOf(x) - b) <= 1);
    left = left.filter((x) => !ahead.includes(x));
    ahead.forEach(fill);
  }
  near();
  back();
  // the rows the anchor brought into view, and the place once more: a part
  // filled above it is as high as its rows, no longer a guess
  near();
  back();
  afterFrame(turn);
}

// a heading (a row without an id) is lower than a row: a part that is made but
// not laid out yet takes the room of both, or the list moves once it is seen
const headingIn = (box) => [...box.querySelectorAll(".rows-block > :not([data-id])")].at(-1) ?? [...box.children].findLast((r) => !r.matches("[data-id], .rows-block"));
function room(box, row, heading) {
  if (!row) return;
  const rows = box.querySelectorAll(":scope > [data-id]").length;
  const high = row.getBoundingClientRect().height, low = heading ? heading.getBoundingClientRect().height : high; // 0 where a phone hides it
  box.style.containIntrinsicBlockSize = `auto ${Math.round(rows * high + (box.childElementCount - rows) * low)}px`;
}

/** `items` added under the rows of `host`, which stay as they are: the next
 *  page of the list `rows` drew. False, and nothing done, where that list is
 *  not drawn yet (not shown): drawn whole again then. */
export function moreRows(host, items, make) {
  const above = host.querySelector("[data-id]");
  if (!above || !host.getClientRects().length) return false;
  const heading = headingIn(host);
  for (let i = 0; i < items.length; i += BLOCK) {
    const box = el("rows-block");
    box.append(...items.slice(i, i + BLOCK).map(make));
    room(box, above, heading);
    host.append(box);
  }
  return true;
}
