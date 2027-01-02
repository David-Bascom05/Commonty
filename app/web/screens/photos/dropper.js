// The eyedropper (docs/design/photos.md, Editing): the colour seen at the
// original's own pixel under the pointer, the adjustments in it. The device
// answers with squares of pixels at the photo's full size; a glass beside the
// pointer shows them, the one that would be taken in its middle.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { copyText } from "../../kit/failure.js";
import { pixelAt } from "./frame.js";
import { hex, seenPixels, turnedBy } from "./pixels.js";

const SEEN = 11, CELL = 12; // the glass: pixels across, and each one's size

// Picks once: `done(colour)` with { r, g, b }, or null when it was given up
export function dropper(ed, done) {
  const glass = el("canvas", { width: SEEN * CELL, height: SEEN * CELL });
  const name = el("span", { text: "" });
  const lens = el("div", { className: "ph-lens", hidden: true }, glass, name);
  ed.stage.append(lens);
  ed.stage.classList.add("picking");
  const pixels = seenPixels(ed, invoke);
  let size = null, last = null, over = false;
  const stop = (c) => {
    if (over) return;
    over = true;
    lens.remove();
    ed.stage.classList.remove("picking");
    ed.waits("");
    done(c);
  };
  const late = setTimeout(() => { if (!over) ed.waits("Loading the original"); }, 150);
  pixels.size().then((s) => { size = s; ed.waits(""); if (last) show(last); }, (e) => { ed.waits(""); if (!over) { stop(null); ed.wrong(e); } }).finally(() => clearTimeout(late));
  // the same place whatever the file's size is on the page: by its fraction
  const pixel = (e) => (size ? pixelAt(ed.at(e), size, ed.recipe) : null);
  function show(e) {
    last = e;
    const p = pixel(e);
    lens.hidden = !p;
    if (!p) return;
    const r = ed.stage.getBoundingClientRect(), [x, y] = [e.clientX - r.left, e.clientY - r.top];
    // above a finger, beside a mouse, always inside the window
    const side = SEEN * CELL + 8, low = side + 40;
    const lx = e.pointerType === "touch" ? x - side / 2 : x + 20 + side > r.width ? x - 20 - side : x + 20;
    const ly = e.pointerType === "touch" ? y - low - 24 : y + 20 + low > r.height ? y - 20 - low : y + 20;
    lens.style.left = `${Math.max(4, Math.min(r.width - side - 4, lx))}px`;
    lens.style.top = `${Math.max(4, ly)}px`;
    // (one the GPU keeps is not painted in Android's web view)
    const g = glass.getContext("2d", { willReadFrequently: true }), half = (SEEN - 1) / 2;
    let missing = false;
    for (let j = 0; j < SEEN; j++) for (let i = 0; i < SEEN; i++) {
      // the glass is turned as the picture is, by quarters
      const q = turnedBy(i - half, j - half, ed.recipe);
      const [px, py] = [p.x + q[0], p.y + q[1]];
      const c = px < 0 || py < 0 || px >= size.w || py >= size.h ? { r: 15, g: 31, b: 51 } : pixels.now(px, py);
      if (!c) missing = true;
      g.fillStyle = c ? hex(c) : "#0F1F33";
      g.fillRect(i * CELL, j * CELL, CELL, CELL);
    }
    g.lineWidth = 2;
    g.strokeStyle = "#fff";
    g.strokeRect(half * CELL - 1, half * CELL - 1, CELL + 2, CELL + 2);
    g.strokeStyle = "#0F1F33";
    g.strokeRect(half * CELL - 3, half * CELL - 3, CELL + 6, CELL + 6);
    const c = pixels.now(p.x, p.y);
    name.textContent = c ? hex(c) : "";
    if (missing) pixels.get(p.x, p.y).then(() => setTimeout(() => { if (!over && last === e) show(e); }, 30), () => {}); // a press there asks again, and says why it cannot
  }
  return {
    move: show,
    // exactly this pixel, once its square is here; its HEX is copied too
    async pick(e) {
      const p = pixel(e);
      if (!p || over) return;
      const c = pixels.get(p.x, p.y), copied = copyText(c.then(hex)).catch(() => false);
      try { stop(await c); } catch (err) { stop(null); ed.wrong(err); return; }
      if (!(await copied)) { fail("Could not copy the colour"); return; }
      // over the photo: a toast would stand on the tools
      const told = `${hex(await c)} copied`;
      ed.waits(told);
      setTimeout(() => ed.waits("", told), 2500);
    },
    // a finger that turned out to pinch, or was taken away
    hide() { last = null; lens.hidden = true; },
    stop: () => stop(null),
  };
}
