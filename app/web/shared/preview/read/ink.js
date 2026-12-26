// Draws a plan (plan.js) on a canvas, in the worker, a little at a time: it
// yields between, so that a newer look at it can take its place.
"use strict";

import { AREA, HOLE, LETTER } from "./plan.js";

const MOST_IN_ONE = 300; // lines to a stroke: more in one takes a canvas far longer than its share

// `view` { k, x, y, w, h, thin }: the scale, where the drawing's 0, 0 is, the
// canvas's size and the thinnest line, all in its pixels. `look`: on(layer)
// says if it is seen; tone(item, colour) the colour an item has, null for none
export function* ink(q, plan, { k, x: ox, y: oy, w, h, thin = 1 }, { on = () => true, tone = null } = {}) {
  q.lineCap = q.lineJoin = "round";
  let spent = 0;
  for (const l of plan.layers) {
    if (!l.from.n || !on(l)) continue;
    const { a: pts } = l.pts, { a: from } = l.from, { a: width } = l.width, { a: kind } = l.kind, { a: tint } = l.tint, { a: item } = l.item, { a: box } = l.box, n = l.from.n;
    q.globalAlpha = tone ? 1 : l.clear;
    let lines = 0, wide = -1, colour = "";
    const close = () => { if (lines) { q.stroke(); lines = 0; } };
    for (let i = 0; i < n; i++) {
      const what = kind[i];
      if (what === HOLE) continue;
      const b = i * 4, x0 = box[b] * k + ox, y0 = box[b + 1] * k + oy, x1 = box[b + 2] * k + ox, y1 = box[b + 3] * k + oy;
      if (x1 < 0 || y1 < 0 || x0 > w || y0 > h) continue;
      const far = Math.max(x1 - x0, y1 - y0);
      if (far < 0.4 || Math.min(x1 - x0, y1 - y0) < l.least * thin) continue;
      let c = tint[i] ? plan.tints[tint[i]] : l.colour;
      if (tone) { c = tone(item[i], c, l); if (!c) continue; }
      if (what === LETTER) {
        close();
        const p = from[i], [ax, ay, bx, by, cx, cy] = pts.subarray(p, p + 6).map((v, j) => v * k + (j % 2 ? oy : ox)), size = Math.hypot(cx - ax, cy - ay);
        if (size < 2) continue;
        q.save();
        q.setTransform((bx - ax) / size, (by - ay) / size, (ax - cx) / size, (ay - cy) / size, ax, ay);
        q.font = `${size.toFixed(2)}px sans-serif`;
        q.fillStyle = c;
        q.fillText(l.letters[width[i]], 0, 0, size * 1.05);
        q.restore();
        colour = "";
        continue;
      }
      if (c !== colour) { close(); colour = c; q.strokeStyle = q.fillStyle = c; }
      const drawn = what === AREA ? width[i] : Math.max(thin, width[i] * k);
      if (what !== AREA && drawn !== wide) { close(); wide = drawn; q.lineWidth = drawn; }
      if (what === AREA) close();
      if (!lines || what === AREA) q.beginPath();
      for (let r = i; r === i || (r < n && kind[r] === HOLE); r++) {
        const end = r + 1 < n ? from[r + 1] : l.pts.n;
        let p = from[r], px = pts[p] * k + ox, py = pts[p + 1] * k + oy;
        q.moveTo(px, py);
        spent += (end - p) / 2;
        for (p += 2; p < end; p += 2) {
          const nx = pts[p] * k + ox, ny = pts[p + 1] * k + oy;
          // points closer than half a pixel make no difference
          if (p + 2 < end && Math.abs(nx - px) < 0.5 && Math.abs(ny - py) < 0.5) continue;
          q.lineTo(nx, ny);
          px = nx; py = ny;
        }
        if (end - from[r] === 2) q.lineTo(px + 0.001, py);
        if (what === AREA) q.closePath();
        else break;
      }
      if (what === AREA) {
        q.fill("evenodd");
        // half a pixel on each side: two areas that touch would show a line of
        // the ground between them, as if they were apart
        const edge = width[i] ? Math.max(0.5, width[i] * k) : q.globalAlpha === 1 ? 1 : 0;
        if (edge) { q.lineWidth = edge; wide = -1; q.stroke(); }
        spent += 40;
      } else if (++lines >= MOST_IN_ONE) close();
      if (spent > 4000) { spent = 0; close(); yield; colour = ""; wide = -1; q.globalAlpha = tone ? 1 : l.clear; }
    }
    close();
  }
  q.globalAlpha = 1;
}
