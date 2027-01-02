// Words on a photo, as its export draws them (photos-render, text.rs).
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { penOf } from "./phone.js";

// Words on a photo drawn by this device's renderer (photos-render, layer),
// the one its export uses, so the editor shows exactly what saving makes on
// every window engine: the words alone, laid over the editor's canvas. Each
// text on the photo (`who`) has one layer, the last that came: until the one
// it needs now is here, that one is drawn where the words are, in their size
const held = new Map(); // who -> { canvas, bytes, left, top, x, y, px, color, key }
const asked = new Set();
const MOST_BYTES = 64 << 20; // of all the layers together
const MOST_PX = 2000; // the largest letters asked for
let opening = 0; // another once the layers are let go: what comes late is not kept

export const wordsBytes = () => [...held.values()].reduce((n, l) => n + l.bytes, 0);
// the editor is left, or the device locked
export function letWordsGo() { held.clear(); asked.clear(); opening++; }
// only these are on the photo now
export function wordsOnly(whos) { for (const who of held.keys()) if (!whos.has(who)) held.delete(who); }

// one of `many` texts, `wide` its width in ems: where to draw which layer, and
// `then` once a nearer one is here
export function wordsLayer(who, { text, x, y, px, color, wide, many }, then) {
  const most = Math.min(MOST_PX, Math.sqrt(MOST_BYTES / 4 / many / (1.5 * (wide + 1))));
  const k = Math.max(1, px / most), key = JSON.stringify([text, x / k, y / k, px / k]);
  if (held.get(who)?.key !== key && !asked.has(who)) ask(who, key, { text, x: x / k, y: y / k, px: px / k }, color, then);
  const l = held.get(who);
  if (!l?.canvas) return null;
  if (l.color !== color) paint(l, color);
  const by = l.key === key ? k : px / l.px;
  // as it was made, where nothing is scaled: no pixel is mixed with the next
  if (by === 1) return { canvas: l.canvas, x: Math.round(x - l.x) + l.left, y: Math.round(y - l.y) + l.top, w: l.canvas.width, h: l.canvas.height };
  return { canvas: l.canvas, x: x + (l.left - l.x) * by, y: y + (l.top - l.y) * by, w: l.canvas.width * by, h: l.canvas.height * by };
}
function paint(l, color) {
  const g = penOf(l.canvas);
  g.globalCompositeOperation = "source-in";
  g.fillStyle = l.color = color;
  g.fillRect(0, 0, l.canvas.width, l.canvas.height);
}
function ask(who, key, at, color, then) {
  asked.add(who);
  window.__wordsAsked = (window.__wordsAsked ?? 0) + 1;
  const started = performance.now(), mine = opening;
  invoke("photos", { action: { do: "textLayer", ...at } }).then((l) => {
    window.__wordsMs = performance.now() - started;
    window.__wordsRenderMs = (l.renderUs ?? 0) / 1000;
    if (mine !== opening) return;
    asked.delete(who);
    const made = { key, ...at, color, left: l.left, top: l.top, bytes: 4 * l.width * l.height, canvas: null };
    if (l.width && l.height) {
      const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
      const cover = Uint8Array.from(atob(l.cover), (c) => c.charCodeAt(0));
      const d = new ImageData(l.width, l.height);
      for (let i = 0; i < cover.length; i++) { d.data[4 * i] = r; d.data[4 * i + 1] = g; d.data[4 * i + 2] = b; d.data[4 * i + 3] = cover[i]; }
      made.canvas = el("canvas", { width: l.width, height: l.height });
      penOf(made.canvas).putImageData(d, 0, 0);
    }
    held.set(who, made);
    then();
  }).catch((e) => { if (mine !== opening) return; asked.delete(who); fail(e); }).finally(() => { window.__wordsDrawn = (window.__wordsDrawn ?? 0) + 1; });
}
