// Arranging a row of tiles by hand (Home's apps, a PDF's pages): pressed and dragged with a
// mouse or a pen, or, with a finger, held a moment first so the page still
// scrolls; the others move aside as it passes, and what they are in scrolls
// when it is held near the edge. From the keyboard, a tile
// focused and Alt with an arrow key moves it one place; the arrows alone
// move between tiles. `done(keys, key)` gets the new order, once it changed,
// and which tile was moved.
"use strict";

const HOLD = 350;
const SLOP = 6;
const EDGE = 48;      // this near the top or bottom, it scrolls
const FAST = 14;      // pixels a frame, at most

export function arrange(row, done) {
  const tiles = () => [...row.children].filter((c) => c.dataset.key);
  const keys = () => tiles().map((t) => t.dataset.key);
  const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
  const said = document.createElement("span");
  said.className = "sr";
  said.ariaLive = "polite";
  // inside the row, which is not in the page yet when this runs (no tile)
  row.append(said);

  // the tiles moved, each sliding from where it was
  const flip = (change, skip) => {
    const before = new Map(tiles().map((t) => [t, t.getBoundingClientRect()]));
    change();
    if (still()) return;
    for (const t of tiles()) {
      if (t === skip) continue;
      const a = before.get(t);
      const b = t.getBoundingClientRect();
      // a move nobody sees
      if (!a || (Math.min(a.top, b.top) > innerHeight || Math.max(a.bottom, b.bottom) < 0)) continue;
      const dx = a.left - b.left;
      const dy = a.top - b.top;
      if (dx || dy) t.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], { duration: 180, easing: "ease-out" });
    }
  };

  let drag = null;
  let dragged = false;

  // Each tile's box in the layout (transforms and their animations left
  // out), read once when a drag begins and again only after the order
  // changes: a move of the pointer reads no layout, it only sets the dragged
  // tile's transform, so it costs no layout pass however busy the machine
  let boxes = [];
  const measure = () => {
    boxes = tiles().map((t) => ({ t, x: t.offsetLeft, y: t.offsetTop, w: t.offsetWidth, h: t.offsetHeight }));
  };
  // the pointer in the tiles' own coordinates (the row never moves in a drag)
  const local = (x, y) => [x - drag.rowX, y - drag.rowY];

  // where among the others the pointer is: how many come before it
  const slot = (tile, x, y) => boxes.filter((b) => b.t !== tile && (y > b.y + b.h || (y >= b.y && x > b.x + b.w / 2))).length;

  const follow = (cx, cy) => {
    const { tile } = drag;
    const [x, y] = local(cx, cy);
    const want = slot(tile, x, y);
    if (tiles().indexOf(tile) !== want) {
      const others = tiles().filter((t) => t !== tile);
      flip(() => row.insertBefore(tile, others[want] ?? null), tile);
      measure();
    }
    const b = boxes.find((v) => v.t === tile);
    tile.style.transform = `translate(${x - drag.gx - b.x}px, ${y - drag.gy - b.y}px)`;
  };

  // where the row's corner is, on the screen and in the tiles' coordinates
  const corner = () => {
    const r = row.getBoundingClientRect();
    drag.rowX = r.left - row.offsetLeft;
    drag.rowY = r.top - row.offsetTop;
  };

  // what scrolls around the row, and where its edges are
  const around = () => {
    for (let n = row; n && n !== document.body; n = n.parentElement) {
      if (n.scrollHeight > n.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(n).overflowY)) {
        const r = n.getBoundingClientRect();
        return { n, top: Math.max(0, r.top), bottom: Math.min(innerHeight, r.bottom) };
      }
    }
    return null;
  };
  const pull = () => {
    const a = drag.around;
    if (!a) return 0;
    const over = Math.min(1, Math.max(0, (a.top + EDGE - drag.y) / EDGE)) - Math.min(1, Math.max(0, (drag.y - a.bottom + EDGE) / EDGE));
    return -Math.round(over * FAST);
  };
  const creep = () => {
    if (!drag?.started) return;
    drag.frame = 0;
    const by = pull();
    if (!by) return;
    const was = drag.around.n.scrollTop;
    drag.around.n.scrollTop = was + by;
    if (drag.around.n.scrollTop === was) return;
    corner();
    follow(drag.x, drag.y);
    drag.frame = requestAnimationFrame(creep);
  };

  const begin = () => {
    drag.started = true;
    dragged = true;
    // the row, which never moves, keeps the pointer while tiles move in it
    try { row.setPointerCapture(drag.id); } catch { /* the pointer is gone */ }
    corner();
    drag.around = around();
    measure();
    row.classList.add("arranging");
    drag.tile.classList.add("dragging");
    follow(drag.x, drag.y);
  };

  const end = (keep) => {
    if (!drag) return;
    const { tile, started, before, timer, frame } = drag;
    clearTimeout(timer);
    cancelAnimationFrame(frame);
    drag = null;
    if (!started) return;
    if (!keep) flip(() => before.forEach((t) => row.append(t)), null);
    const from = tile.style.transform;
    tile.style.transform = "";
    tile.classList.remove("dragging");
    row.classList.remove("arranging");
    if (!still() && from && from !== "none") tile.animate([{ transform: from }, { transform: "none" }], { duration: 160, easing: "ease-out" });
    const now = keys();
    if (keep && now.join() !== before.map((t) => t.dataset.key).join()) done(now, tile.dataset.key);
  };

  row.addEventListener("pointerdown", (e) => {
    const tile = e.target.closest?.("[data-key]");
    if (!tile || drag || (e.pointerType === "mouse" && e.button !== 0)) return;
    const r = tile.getBoundingClientRect();
    dragged = false;
    drag = { tile, id: e.pointerId, x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, gx: e.clientX - r.left, gy: e.clientY - r.top, started: false, before: tiles(), around: null, frame: 0, touch: e.pointerType === "touch", timer: 0 };
    if (drag.touch) drag.timer = setTimeout(() => { if (drag && !drag.started) begin(); }, HOLD);
  });
  row.addEventListener("pointermove", (e) => {
    if (!drag || e.pointerId !== drag.id) return;
    drag.x = e.clientX;
    drag.y = e.clientY;
    const far = Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) > SLOP;
    if (!drag.started) {
      // a finger that moves before the hold is scrolling
      if (far && drag.touch) end(false);
      else if (far) begin();
      return;
    }
    follow(e.clientX, e.clientY);
    if (!drag.frame && pull()) drag.frame = requestAnimationFrame(creep);
  });
  // scrolled by a wheel while it is held
  addEventListener("scroll", () => { if (drag?.started && !drag.frame) { corner(); follow(drag.x, drag.y); } }, { capture: true, passive: true });
  row.addEventListener("pointerup", (e) => { if (drag && e.pointerId === drag.id) end(true); });
  row.addEventListener("pointercancel", (e) => { if (drag && e.pointerId === drag.id) end(false); });
  // while dragging with a finger the page stays where it is
  row.addEventListener("touchmove", (e) => { if (drag?.started) e.preventDefault(); }, { passive: false });
  row.addEventListener("contextmenu", (e) => { if (drag) e.preventDefault(); });
  // a drag is not a tap
  row.addEventListener("click", (e) => {
    if (dragged) {
      e.preventDefault();
      e.stopPropagation();
      dragged = false;
    }
  }, true);

  row.addEventListener("keydown", (e) => {
    const tile = e.target.closest?.("[data-key]");
    if (!tile) return;
    if (e.key === "Escape" && drag) {
      end(false);
      return;
    }
    const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key];
    if (!step || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    const all = tiles();
    const i = all.indexOf(tile);
    const to = i + step;
    if (to < 0 || to >= all.length) return;
    if (!e.altKey) {
      all[to].focus();
      return;
    }
    // the neighbour moves, not the tile: a focused element taken out of the
    // page loses its focus
    flip(() => row.insertBefore(all[to], step < 0 ? tile.nextSibling : tile), null);
    tile.focus();
    said.textContent = `${tile.dataset.name}, ${to + 1} of ${all.length}`;
    done(keys(), tile.dataset.key);
  });
}
