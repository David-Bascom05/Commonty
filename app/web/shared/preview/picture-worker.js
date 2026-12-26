// Reads a picture away from the page (open.js): decoded here, and a smaller
// one made of a large one for while it moves. An SVG is made anew here, but no
// worker can draw one: the page does, a slice at a time (picture.js).
"use strict";

import { Bad, Budget } from "./read/bytes.js";
import { serve } from "./read/given.js";
import { MOST_PIXELS, pictureOf } from "./read/image.js";
import { address, svg } from "./read/svg.js";

const SMALL = 3_000_000; // pixels drawn for every picture of a move

async function read(kind, b, budget) {
  if (kind === "svg") {
    const { w, h, slices } = svg(b);
    return { w, h, slices: slices.map(address) };
  }
  const { type, w, h, bytes } = pictureOf(b);
  budget.take(w * h);
  let whole;
  try { whole = await createImageBitmap(new Blob([bytes], { type })); } catch (e) { console.warn("preview:", e.message); throw new Bad("This picture can't be shown on this device, or is damaged."); }
  // the size that was counted, or on its side as a camera held it
  if (!(whole.width === w && whole.height === h) && !((type === "image/jpeg" || type === "image/avif") && whole.width === h && whole.height === w)) { whole.close(); throw new Bad("This picture is damaged, or can't be shown safely."); }
  const by = Math.sqrt(SMALL / (whole.width * whole.height));
  const small = by < 0.7 ? await createImageBitmap(whole, { resizeWidth: Math.max(1, Math.round(whole.width * by)), resizeHeight: Math.max(1, Math.round(whole.height * by)), resizeQuality: "medium" }) : null;
  return { w: whole.width, h: whole.height, whole, small };
}

serve(["image", "svg"], async ({ kind, old, now }) => {
  const budget = new Budget(MOST_PIXELS, "This picture is too large to be shown here."), out = { is: "done" };
  for (const [k, b] of [["old", old], ["now", now]]) if (b) out[k] = await read(kind, b, budget);
  postMessage(out, [out.old, out.now].flatMap((p) => [p?.whole, p?.small]).filter(Boolean));
});
