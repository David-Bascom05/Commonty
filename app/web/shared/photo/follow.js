// A photo that follows the finger (docs/design/photos-everyday.md, Looking at
// one photo): sideways to the one beside it, down to where it was opened
// from, up to its details, and back where it was if it is let go half way.
// The sums first, then the hands. look.js says what the fingers do.
"use strict";

export const GAP = 24; // between two photos, CSS pixels
export const TIME = 180; // ms, to where it goes once let go
const FAST = 0.35; // px a ms: thrown, however short the way
const LEAST = 24; // px: less is no throw

// what a drag is for, from its first pixels; `down`: the page is scrolled to
// the details, so a finger going down brings the photo back first
export const wayOf = (dx, dy, down) => (Math.abs(dx) > Math.abs(dy) ? "side" : dy > 0 && !down ? "close" : "page");
// where it goes, let go at (dx, dy) with a speed in px a ms: -1, 1, 0
export function settled(d, v, size) {
  const thrown = Math.abs(v) > FAST && Math.abs(d) > LEAST;
  // thrown back the way it came: it stays
  if (thrown) return Math.sign(v) === Math.sign(d) ? Math.sign(d) : 0;
  return Math.abs(d) > size / 3 ? Math.sign(d) : 0;
}
// past the last one it goes a little, and less the further
export const held = (d, size) => Math.sign(d) * size * 0.25 * (1 - Math.exp(-Math.abs(d) / (size * 0.5)));
// the finger's speed over its last moments, in px a ms: `all` [{ x, y, t }],
// let go at `until`. One that rested first has none
export function speed(all, until = all.at(-1).t) {
  const last = all.at(-1), from = all.find((p) => last.t - p.t < 90) ?? last;
  const t = last.t - from.t;
  return t < 8 || until - last.t > 60 ? [0, 0] : [(last.x - from.x) / t, (last.y - from.y) / t];
}

const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

// `stage`: what moves, in `root`, the page that scrolls to the details;
// `beside(way)`: the photo there, { p: its picture's promise, place(img): its
// { w, h } in the stage }, or nothing; `step(way)`, `close()`, `details()`: how
// far down the page the details are. `step` shows the next by itself. With
// less movement asked for nothing slides: the same is done at once
export function follow({ stage, root, beside, step, close, details }) {
  let drag = null, ending = null;
  const near = new Map(); // way -> the box beside it
  const clean = () => { for (const b of near.values()) b.remove(); near.clear(); stage.classList.remove("sliding"); stage.style.transform = ""; };
  const draw = (x, y = 0, k = 1) => { stage.style.transform = `translate3d(${x}px, ${y}px, 0) scale(${k})`; };
  function bring(way) {
    if (near.has(way)) return;
    const one = beside(way);
    if (!one) return;
    const box = Object.assign(document.createElement("div"), { className: "ph-near", ariaHidden: "true" });
    box.style.transform = `translateX(${way * (stage.clientWidth + GAP)}px)`;
    near.set(way, box);
    stage.append(box);
    one.p.then((img) => {
      if (!img || near.get(way) !== box) return;
      const s = one.place(img);
      Object.assign(box.style, { width: `${s.w}px`, height: `${s.h}px`, left: `${(stage.clientWidth - s.w) / 2}px`, top: `${(stage.clientHeight - s.h) / 2}px` });
      box.append(img);
      box.ready = true;
    });
  }
  // to there, then `then`; a finger meanwhile has it there at once
  function slide(from, to, then) {
    const a = stage.animate([{ transform: from }, { transform: to }], { duration: TIME, easing: "cubic-bezier(.2, .7, .3, 1)", fill: "forwards" });
    const done = () => { if (ending !== done) return; ending = null; a.cancel(); then(); };
    ending = done;
    a.finished.then(done, () => {}); // a finger had it there already
  }
  const now = () => stage.style.transform || "none";
  return {
    get on() { return Boolean(drag); },
    // the first pixels of a finger alone on a fitted photo, down since `since`
    begin(x, y, t, dx, dy, since) {
      ending?.();
      const way = wayOf(dx, dy, root.scrollTop > 8);
      drag = { way, x: x - dx, y: y - dy, top: root.scrollTop, all: [{ x: x - dx, y: y - dy, t: since }, { x, y, t }], calm: calm() };
      if (way === "side" && !drag.calm) { stage.classList.add("sliding"); bring(1); bring(-1); }
      if (way === "close" && !drag.calm) stage.classList.add("sliding");
    },
    move(x, y, t) {
      if (!drag) return;
      drag.all.push({ x, y, t });
      const dx = x - drag.x, dy = y - drag.y;
      if (drag.way === "page") { root.scrollTop = drag.top - dy; return; }
      if (drag.calm) return;
      if (drag.way === "side") draw(near.has(dx < 0 ? 1 : -1) ? dx : held(dx, stage.clientWidth));
      else { const down = Math.max(0, dy); draw(dx, down, Math.max(0.5, 1 - down / stage.clientHeight / 1.5)); }
    },
    // let go; `gone`: taken away by another finger or the system
    end(gone = false, t = undefined) {
      const d = drag;
      if (!d) return;
      drag = null;
      const last = d.all.at(-1), [vx, vy] = speed(d.all, t), w = stage.clientWidth, h = stage.clientHeight;
      if (d.way === "page") {
        const all = details(), up = settled(last.y - d.y, vy, all);
        const top = gone || !up ? (d.top > 8 ? all : 0) : up < 0 ? all : 0;
        root.scrollTo({ top, behavior: d.calm ? "auto" : "smooth" });
        return;
      }
      if (d.way === "close") {
        if (!gone && settled(last.y - d.y, vy, h / 2) > 0) { close(); return; }
        if (d.calm) clean(); else slide(now(), "translate3d(0, 0, 0) scale(1)", clean);
        return;
      }
      const way = gone ? 0 : -settled(last.x - d.x, vx, w);
      if (!way || !(d.calm ? beside(way) : near.has(way))) { if (d.calm) clean(); else slide(now(), "translate3d(0, 0, 0) scale(1)", clean); return; }
      if (d.calm) { step(way); return; }
      slide(now(), `translate3d(${-way * (w + GAP)}px, 0, 0) scale(1)`, () => {
        // it stands where the next is drawn: none of the one before is seen
        // while its picture is still on its way
        const there = near.get(way).ready;
        clean();
        if (!there) stage.replaceChildren();
        step(way);
      });
    },
    leave() { drag = null; ending = null; clean(); },
  };
}
