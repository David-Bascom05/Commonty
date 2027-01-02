// Zooming and moving over a picture (docs/design/photos.md, Browsing), the
// viewer's and the editor's: the sums first, then the hands. A view is
// { s, x, y }: how many times the fitted size, and where the picture's left
// top corner is in its box, all in CSS pixels.
"use strict";

// 100 % is one of the original's pixels to one of the screen's
export const MOST = 8;
export const fitted = (box, size) => {
  const k = Math.min(box.w / size.w, box.h / size.h);
  return { w: size.w * k, h: size.h * k };
};
// what the size is called: "Fit" while all of it is shown, however large that is
export const called = (s, percent) => (s === 1 && percent !== 100 ? "Fit" : `${percent} %`);
// on the screen's own pixels, so that one of a photo's at 100 % is one of them
export const onPixel = (n, dpr) => Math.round(n * dpr) / dpr;
// how many times the fitted size 100 % is
export const whole = (pic, original, dpr) => Math.max(1, original.w / (pic.w * dpr));
// kept over its box: in the middle where it is smaller, never past an edge
export function within(v, box, pic) {
  const one = (at, space, size) => (size <= space ? (space - size) / 2 : Math.min(0, Math.max(space - size, at)));
  return { s: v.s, x: one(v.x, box.w, pic.w * v.s), y: one(v.y, box.h, pic.h * v.s) };
}
// to `s` times with the point (px, py) of the box staying where it is
export function zoomed(v, s, px, py, box, pic, most) {
  const to = Math.min(most, Math.max(1, s));
  const k = to / v.s;
  return within({ s: to, x: px - (px - v.x) * k, y: py - (py - v.y) * k }, box, pic);
}
// two taps of a finger are one double tap: this close, in ms and pixels
export const again = (a, b) => b.t - a.t < 320 && Math.hypot(b.x - a.x, b.y - a.y) < 32;
const MOVED = 8; // px: less is a finger that only trembles

// A mouse's wheel turns by whole notches, 120 each; two fingers on a touchpad
// come as whatever they moved
export const notched = (e) => !e.deltaX && Boolean(e.wheelDeltaY) && e.wheelDeltaY % 120 === 0;
// The wheel's turns closer together than this are one, and do one thing: out
// to "Fit" does not run on into the page, nor the page's way up into zooming
export const TURN = 250;

// The hands on `stage`: the wheel or a pinch zooms around the pointer, a drag
// or two fingers on a touchpad move a zoomed picture. `drawn(view)`
// is called for each change, `hand` (follow.js) has a finger alone on a picture
// that is not zoomed; `mine(e)` says whether a press moves the picture (the
// editor's tools take the others), `twice` whether a double click zooms, `over`
// what the wheel and a pinch are heard on, where more than the stage; `there`
// says whether there is a picture to zoom, `below(down)` whether the page has
// somewhere to go that way with the picture fitted: the wheel is then its own.
export function look(stage, { drawn, hand = null, mine = () => true, twice = true, over = stage, there = () => true, below = () => false, room = () => ({ l: 0, t: 0, r: 0, b: 0 }) }) {
  let v = { s: 1, x: 0, y: 0 }, box = { w: 1, h: 1 }, pic = { w: 1, h: 1 }, original = { w: 1, h: 1 }, off = { l: 0, t: 0 };
  const downs = new Map();
  let was = null, from = null, held = 0, tap = null, fingers = false;
  let full = null; // where 100 % was asked for, until the view is changed again
  const most = () => MOST * whole(pic, original, devicePixelRatio);
  const say = (to, at = null) => { full = at; v = to; stage.classList.toggle("zoomed", v.s > 1); drawn(api); };
  const point = (e) => { const r = stage.getBoundingClientRect(); return [e.clientX - r.left - off.l, e.clientY - r.top - off.t]; };
  const middle = () => [box.w / 2, box.h / 2];
  const fit = () => within({ s: 1, x: 0, y: 0 }, box, pic);
  // from fitted to 100 % at a point; twice as big where it has no more
  // pixels than the screen shows
  const own = (at) => { const w = whole(pic, original, devicePixelRatio); say(zoomed(fit(), w > 1.05 ? w : 2, ...at, box, pic, most()), at); };
  const api = {
    get view() { return { ...v, x: v.x + off.l, y: v.y + off.t }; },
    get pic() { return pic; },
    get original() { return original; },
    get moving() { return downs.size > 0 && Boolean(from?.moved || downs.size > 1); },
    percent: () => Math.round((100 * v.s * pic.w * devicePixelRatio) / original.w),
    // the picture there now: its size on the page when fitted, and its original's
    show(p, o) { pic = p; original = o; say(fit()); },
    // its original's size learnt, or the box changed: the same place kept
    known(o) {
      original = o;
      // the fitted picture's sides are whole pixels: its own shape instead
      const h = (pic.w * o.h) / o.w;
      if (Math.abs(h - pic.h) < 2) pic = { w: pic.w, h };
      // 100 % is the learnt original's, not the size its record had
      if (full) own(full);
      else say(zoomed(v, v.s, ...middle(), box, pic, most()));
    },
    resize(p) {
      const r = room();
      const old = fit(), spot = full && [(full[0] - old.x) / pic.w, (full[1] - old.y) / pic.h];
      const mid = [(box.w / 2 - v.x) / (pic.w * v.s), (box.h / 2 - v.y) / (pic.h * v.s)];
      off = { l: r.l, t: r.t };
      box = { w: Math.max(1, stage.clientWidth - r.l - r.r), h: Math.max(1, stage.clientHeight - r.t - r.b) };
      if (p) pic = p(box);
      // the same place of the photo, still at 100 %
      if (spot) { const now = fit(); own([now.x + spot[0] * pic.w, now.y + spot[1] * pic.h]); return; }
      say(within({ s: v.s, x: box.w / 2 - mid[0] * pic.w * v.s, y: box.h / 2 - mid[1] * pic.h * v.s }, box, pic));
    },
    box: () => box,
    fit: () => say(fit()),
    // that view, as another picture beside it is looked at
    to: (view) => say(within(view, box, pic)),
    by: (k, at = middle()) => say(zoomed(v, v.s * k, ...at, box, pic, most())),
    pan: (dx, dy) => say(within({ s: v.s, x: v.x + dx, y: v.y + dy }, box, pic)),
    // 100 % at that point, and back
    toggle(at = middle()) {
      if (v.s > 1) { api.fit(); return; }
      own(at);
    },
    point,
  };
  // one pinch or turn of the wheel is reckoned from the view it began with: a
  // small picture is centred again at each step, and would leave the pointer
  let began = v, grown = 1, left = null, stepped = -Infinity;
  const grow = (k, at, time) => {
    if (left !== v || time - stepped > TURN) { began = v; grown = 1; }
    stepped = time;
    say(zoomed(began, began.s * grown * k, ...at, box, pic, most()));
    grown = v.s / began.s;
    left = v;
  };
  let turned = -Infinity, page = false; // the wheel's last turn, and whether it is the page's
  over.addEventListener("wheel", (e) => {
    if (!there()) return;
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? box.h : 1;
    const [dx, dy] = [e.deltaX * unit, e.deltaY * unit];
    const wheel = notched(e) && !e.shiftKey;
    if (wheel) {
      if (e.timeStamp - turned > TURN) page = v.s === 1 && below(dy > 0);
      turned = e.timeStamp;
    }
    if (e.ctrlKey || e.metaKey || (wheel && !page)) {
      e.preventDefault();
      grow(Math.exp(-Math.max(-30, Math.min(30, dy)) / 100), point(e), e.timeStamp);
    } else if (v.s > 1) {
      e.preventDefault();
      if (e.shiftKey && !dx) api.pan(-dy, 0); else api.pan(-dx, -dy);
    }
  }, { passive: false });
  // a Mac's touchpad pinch comes as WebKit's own gesture events
  let pinched = 1;
  over.addEventListener("gesturestart", (e) => { e.preventDefault(); if (!there()) return; pinched = v.s; });
  over.addEventListener("gesturechange", (e) => { e.preventDefault(); if (!there()) return; grow((pinched * e.scale) / v.s, point(e), e.timeStamp); });
  const spread = () => {
    const [a, b] = [...downs.values()];
    return { d: Math.max(1, Math.hypot(a[0] - b[0], a[1] - b[1])), at: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2] };
  };
  stage.addEventListener("pointerdown", (e) => {
    fingers = e.pointerType === "touch";
    // a finger goes on over a video too, but for its own controls at the foot
    const film = fingers && hand && e.target.closest?.("video");
    if (film ? e.clientY > film.getBoundingClientRect().bottom - 88 : e.target.closest?.("button, input, textarea, video")) return;
    if (e.pointerType !== "touch" && !mine(e)) return;
    if (downs.size === 2) return;
    downs.set(e.pointerId, point(e));
    held = Math.max(held, downs.size);
    if (downs.size === 2) { was = spread(); hand?.end(true); stage.dispatchEvent(new CustomEvent("two")); }
    from = { at: point(e), now: performance.now(), moved: false, still: v.s === 1, id: e.pointerId, hand: mine(e), x: e.clientX, y: e.clientY };
    // a tap on a video stays its own: it is held once it moves
    if (!film && (from.hand || downs.size === 2)) for (const id of downs.keys()) try { stage.setPointerCapture(id); } catch { /* it is gone */ }
  });
  stage.addEventListener("pointermove", (e) => {
    const old = downs.get(e.pointerId);
    if (!old) return;
    const at = point(e);
    downs.set(e.pointerId, at);
    if (downs.size === 2) {
      const now = spread();
      const k = now.d / was.d;
      const moved = zoomed(v, v.s * k, ...was.at, box, pic, most());
      say(within({ s: moved.s, x: moved.x + now.at[0] - was.at[0], y: moved.y + now.at[1] - was.at[1] }, box, pic));
      was = now;
      return;
    }
    if (!from.hand) return;
    if (hand && v.s === 1 && fingers && held === 1) {
      const dx = e.clientX - from.x, dy = e.clientY - from.y;
      if (hand.on) hand.move(e.clientX, e.clientY, e.timeStamp);
      else if (!from.moved && Math.hypot(dx, dy) > MOVED) {
        from.moved = true;
        try { stage.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
        hand.begin(e.clientX, e.clientY, e.timeStamp, dx, dy);
      }
      return;
    }
    if (Math.hypot(at[0] - from.at[0], at[1] - from.at[1]) > 3) from.moved = true;
    if (v.s > 1 && from.moved) { stage.classList.add("panning"); api.pan(at[0] - old[0], at[1] - old[1]); }
  });
  const up = (e) => {
    const at = downs.get(e.pointerId);
    if (!at) return;
    downs.delete(e.pointerId);
    if (downs.size) return;
    const alone = held === 1;
    held = 0;
    stage.classList.remove("panning");
    if (hand?.on) { hand.end(e.type === "pointercancel", e.timeStamp); return; }
    // twice at one place: zoomed there, and back
    if (e.type !== "pointerup" || !fingers || !twice || !alone || from.moved || Math.hypot(e.clientX - from.x, e.clientY - from.y) > MOVED || e.target.closest?.("video")) { tap = null; return; }
    const here = { x: e.clientX, y: e.clientY, t: e.timeStamp };
    if (tap && again(tap, here) && there()) { tap = null; api.toggle(at); } else tap = here;
  };
  stage.addEventListener("pointerup", up);
  stage.addEventListener("pointercancel", up);
  if (twice) stage.addEventListener("dblclick", (e) => { if (!fingers && !e.target.closest?.("button, video")) api.toggle(point(e)); });
  return api;
}

// The original's own pixels over a zoomed picture: pieces of it the device
// cuts (photos-render, Deep), each an ordinary picture the window decodes, only
// those in sight, so a 50-megapixel photo never stands decoded here whole.
// The fitted picture stays under them, so nothing is ever blank.
export const PIECE = 512;
// the pieces in sight: how far down the original is halved, and which
export function pieces(view, box, pic, original, dpr) {
  const seen = (view.s * pic.w * dpr) / original.w; // screen pixels to one of its own
  const level = Math.max(0, Math.min(4, Math.floor(Math.log2(1 / seen) + 0.001)));
  const side = PIECE * 2 ** level; // in the original's pixels
  const k = original.w / (pic.w * view.s);
  const [cols, rows] = [Math.ceil(original.w / side), Math.ceil(original.h / side)];
  const range = (at, space, n) => [Math.max(0, Math.floor((-at * k) / side)), Math.min(n - 1, Math.floor(((space - at) * k - 0.001) / side))];
  const [c0, c1] = range(view.x, box.w, cols), [r0, r1] = range(view.y, box.h, rows);
  const out = [];
  for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) out.push({ level, c, r, x: c * side, y: r * side });
  return out;
}
// Pieces out of sight stay a moment, until those in sight are drawn; never
// more than this many are held, or than are in sight
export const HELD = 36;
// `url(level, c, r)` names a piece; `layer` is laid over the fitted picture
export function deep(layer, url) {
  const here = new Map(); // "level/c-r" -> img
  let want = new Set(), over = false;
  const tidy = () => {
    // the ones out of sight go once those in sight are all drawn
    if ([...want].some((k) => !here.get(k)?.isConnected)) return;
    for (const [k, img] of here) if (!want.has(k)) { img.remove(); here.delete(k); }
  };
  return {
    show(view, box, pic, original) {
      if (over) return;
      const list = pieces(view, box, pic, original, devicePixelRatio);
      want = new Set(list.map((p) => `${p.level}/${p.c}-${p.r}`));
      // the ones longest out of sight first; what is under them shows
      for (const [k, img] of here) {
        if (here.size + list.filter((p) => !here.has(`${p.level}/${p.c}-${p.r}`)).length <= Math.max(HELD, want.size)) break;
        if (!want.has(k)) { img.remove(); here.delete(k); }
      }
      for (const p of list) {
        const k = `${p.level}/${p.c}-${p.r}`;
        if (here.has(k)) continue;
        const img = Object.assign(document.createElement("img"), { alt: "", draggable: false, src: url(p.level, p.c, p.r) });
        here.set(k, img);
        img.decode().then(() => {
          if (over || here.get(k) !== img) return;
          // each a pixel wider and taller than its place, so no seam shows
          const own = 2 ** p.level;
          img.style.cssText = `left:${(100 * p.x) / original.w}%;top:${(100 * p.y) / original.h}%;width:${(100 * img.naturalWidth * own) / original.w}%;height:${(100 * img.naturalHeight * own) / original.h}%;z-index:${5 - p.level}`;
          layer.append(img);
          tidy();
        }, () => { if (here.get(k) === img) here.delete(k); });
      }
      tidy();
    },
    clear() { over = true; here.clear(); layer.replaceChildren(); },
  };
}
