// Words on a photo, as its export draws them (photos-render, text.rs).
"use strict";

import { el } from "../../shared/kit/dom.js";
import { invoke, fail } from "../../app.js";

// Words on a photo drawn by this device's renderer (photos-render, layer),
// the one its export uses, so the editor shows exactly what saving makes on
// every window engine: the words alone, laid over the editor's canvas. A
// layer not made yet is asked for and `then` called once it is
const layers = new Map(); // what and where -> { canvas, left, top } | null | "asked"
const MOST_LAYERS = 32;
export function wordsLayer(text, x, y, px, color, then) {
  const key = JSON.stringify([text, x, y, px, color]);
  const had = layers.get(key);
  if (had !== undefined) return had === "asked" ? null : had;
  layers.set(key, "asked");
  while (layers.size > MOST_LAYERS) layers.delete(layers.keys().next().value);
  window.__wordsAsked = (window.__wordsAsked ?? 0) + 1;
  const asked = performance.now();
  invoke("photos", { action: { do: "textLayer", text, x, y, px } }).then((l) => {
    window.__wordsMs = performance.now() - asked;
    window.__wordsRenderMs = (l.renderUs ?? 0) / 1000;
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
    const cover = Uint8Array.from(atob(l.cover), (c) => c.charCodeAt(0));
    let made = null;
    if (l.width && l.height) {
      const d = new ImageData(l.width, l.height);
      for (let i = 0; i < cover.length; i++) { d.data[4 * i] = r; d.data[4 * i + 1] = g; d.data[4 * i + 2] = b; d.data[4 * i + 3] = cover[i]; }
      const canvas = el("canvas", { width: l.width, height: l.height });
      canvas.getContext("2d").putImageData(d, 0, 0);
      made = { canvas, left: l.left, top: l.top };
    }
    layers.set(key, made);
    then();
  }).catch((e) => { layers.delete(key); fail(e); }).finally(() => { window.__wordsDrawn = (window.__wordsDrawn ?? 0) + 1; });
  return null;
}
