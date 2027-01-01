// The original's pixels as the eyedropper reads them (dropper.js): squares of
// them from the device, in the colours its adjustments and filter give them, each asked
// for once.
"use strict";

const SQUARE = 64; // the device's (photos-render, Deep::pixels)
const MOST = 64; // squares held

export const hex = (c) => `#${[c.r, c.g, c.b].map((n) => n.toString(16).padStart(2, "0")).join("")}`.toUpperCase();

// the pixels of the photo being edited, as it is seen now
export function seenPixels(ed, invoke) {
  const { brightness, contrast, warmth, saturation, filter, tools } = ed.recipe;
  return pixelsOf((x, y) => invoke("photos", { action: { do: "pixels", id: ed.id, x, y, look: { brightness, contrast, warmth, saturation, filter, tools } } }));
}
// squares of one photo's pixels, asked for once each
export function pixelsOf(ask) {
  const held = new Map();
  const square = (x, y) => {
    const k = `${x}-${y}`;
    let s = held.get(k);
    if (!s) {
      s = { p: ask(x, y).then((a) => { s.got = { ...a, rgb: Uint8Array.from(atob(a.rgb), (c) => c.charCodeAt(0)) }; return s.got; }) };
      s.p.catch(() => { if (held.get(k) === s) held.delete(k); });
      held.set(k, s);
      if (held.size > MOST) held.delete(held.keys().next().value);
    }
    return s;
  };
  const from = (s, x, y) => {
    const i = 3 * ((y % SQUARE) * s.w + (x % SQUARE));
    return { r: s.rgb[i], g: s.rgb[i + 1], b: s.rgb[i + 2] };
  };
  const at = (x, y) => [Math.floor(x / SQUARE), Math.floor(y / SQUARE)];
  return {
    size: () => square(0, 0).p.then((s) => ({ w: s.width, h: s.height })),
    // the pixel now, or null while its square is on the way
    now: (x, y) => { const s = square(...at(x, y)).got; return s ? from(s, x, y) : null; },
    get: async (x, y) => from(await square(...at(x, y)).p, x, y),
  };
}
// a step on the page as a step in the original
export function turnedBy(i, j, r) {
  let [x, y] = [i, j];
  for (let n = 0; n < r.turns % 4; n++) [x, y] = [y, -x];
  return [r.flip ? -x : x, y];
}
