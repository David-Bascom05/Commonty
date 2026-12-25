// Reads a picture away from the page (open.js): decoded here, and a smaller
// one made of a large one for while it moves. An SVG is only made ready here:
// no worker can draw one.
"use strict";

import { Bad, Budget } from "./read/bytes.js";
import { serve } from "./read/given.js";
import { MOST_PIXELS, pictureOf } from "./read/image.js";
import { svg } from "./read/svg.js";

const SMALL = 3_000_000; // pixels drawn for every picture of a move

async function read(kind, b, budget) {
  if (kind === "svg") {
    const { w, h, svg: ready } = svg(b);
    let s = "";
    for (let i = 0; i < ready.length; i += 0x8000) s += String.fromCharCode(...ready.subarray(i, i + 0x8000));
    return { w, h, svg: `data:image/svg+xml;base64,${btoa(s)}` };
  }
  const { type, w, h } = pictureOf(b);
  budget.take(w * h);
  let whole;
  try { whole = await createImageBitmap(new Blob([b], { type })); } catch (e) { console.warn("preview:", e.message); throw new Bad("This picture can't be shown on this device, or is damaged."); }
  const by = Math.sqrt(SMALL / (whole.width * whole.height));
  const small = by < 0.7 ? await createImageBitmap(whole, { resizeWidth: Math.max(1, Math.round(whole.width * by)), resizeHeight: Math.max(1, Math.round(whole.height * by)), resizeQuality: "medium" }) : null;
  return { w: whole.width, h: whole.height, whole, small };
}

serve(async ({ kind, old, now }) => {
  const budget = new Budget(MOST_PIXELS, "This picture is too large to be shown here."), out = { is: "done" };
  for (const [k, b] of [["old", old], ["now", now]]) if (b) out[k] = await read(kind, b, budget);
  postMessage(out, [out.old, out.now].flatMap((p) => [p?.whole, p?.small]).filter(Boolean));
});
