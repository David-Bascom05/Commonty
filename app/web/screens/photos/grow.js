// A photo opens out of its tile and goes back into it
// (docs/design/photos-everyday.md, Looking at one photo). It is there from
// the first frame, at its full sharpness: only its place and size move.
"use strict";

const TIME = 150, EASE = "cubic-bezier(.2, .7, .3, 1)";
const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

// The tile being pressed, and where it stands: read as the finger or the mouse
// goes down, so that opening, which begins as it comes up, lays out nothing
// for it. Opened by a key there is none, and the photo is just there
const TILE = ":is(.ph-tile, .ph-sq)";
let pressed = null;
globalThis.document?.addEventListener("pointerdown", (e) => {
  const t = e.target.closest?.(TILE);
  pressed = t ? { id: t.dataset.id, at: t.getBoundingClientRect() } : null;
}, { capture: true, passive: true });
export const pressedAt = (id) => (pressed?.id === id ? pressed.at : null);

// where a photo's tile stands on the page now, in the window or not at all
function tileAt(id) {
  const t = document.querySelector(`${TILE}[data-id="${id}"]`), r = t?.getBoundingClientRect();
  return r && r.width && r.bottom > 0 && r.top < innerHeight ? r : null;
}
// A picture at `at` looking as its tile does: as small, its middle square
// alone. The sums apart, for the test
export function asTile(at, tile) {
  const least = Math.min(at.width, at.height), k = tile.width / least;
  const [x, y] = [tile.left + tile.width / 2 - at.left - at.width / 2, tile.top + tile.height / 2 - at.top - at.height / 2];
  return { transform: `translate(${x}px, ${y}px) scale(${k})`, clipPath: `inset(${(at.height - least) / 2}px ${(at.width - least) / 2}px)` };
}
const WHOLE = { transform: "none", clipPath: "inset(0px 0px)" };

// `box`, just drawn in its place, out of its tile. Its place is read from
// what it was given: measured, the page would be laid out once more before
// the photo is seen
export function opens(box, tile) {
  if (!box || !tile || calm()) return;
  const [left, top, width, height] = ["left", "top", "width", "height"].map((k) => parseFloat(box.style[k]));
  box.animate([asTile({ left, top, width, height }, tile), WHOLE], { duration: TIME, easing: EASE });
}

// The picture `img` seen at `at`, over the page that comes in its place, back
// into the tile of `id`; where there is none in sight it fades
export function closes(img, at, id) {
  if (!img || calm()) return;
  const fly = Object.assign(document.createElement("div"), { className: "ph-fly", ariaHidden: "true" });
  fly.append(img);
  Object.assign(fly.style, { left: `${at.left}px`, top: `${at.top}px`, width: `${at.width}px`, height: `${at.height}px` });
  document.body.append(fly);
  let frames = 12; // as many as the page may take to have it
  const look = () => {
    const tile = tileAt(id);
    if (!tile && --frames > 0) { requestAnimationFrame(look); return; }
    const a = fly.animate(tile ? [WHOLE, asTile(at, tile)] : [{ opacity: 1 }, { opacity: 0 }], { duration: TIME, easing: EASE, fill: "forwards" });
    a.finished.catch(() => {}).then(() => fly.remove()); // taken away by the page's end, it is gone too
  };
  look();
}
