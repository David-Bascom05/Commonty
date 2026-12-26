// The view cube: a cube with cut edges, turned as the model is; its 6 faces, 12
// edges and 8 corners are the 26 ways to look from. After ForgeCAD's
// (interface/forge-render/src/viewcube.rs): the drawing and what a press finds
// are the same outlines.
"use strict";

import { dot } from "./camera.js";

export const FACES = [["Front", [0, -1, 0]], ["Back", [0, 1, 0]], ["Top", [0, 0, 1]], ["Bottom", [0, 0, -1]], ["Left", [-1, 0, 0]], ["Right", [1, 0, 0]]];
const CUT = 0.24;
const EYE = 9; // in half sides: a mild perspective
const SCALE = 0.6;
// a face's right, for its name to be written along
const RIGHT = { "0,-1,0": [1, 0, 0], "0,1,0": [-1, 0, 0], "0,0,1": [1, 0, 0], "0,0,-1": [1, 0, 0], "-1,0,0": [0, -1, 0], "1,0,0": [0, 1, 0] };

function pieces() {
  const b = 1 - CUT, out = [];
  const put = (region, pts) => out.push({ region, pts, normal: region.map((v) => v / Math.hypot(...region)) });
  for (let axis = 0; axis < 3; axis++) {
    const i = (axis + 1) % 3, j = (axis + 2) % 3;
    const at = (x, y, z) => { const v = [0, 0, 0]; v[axis] = x; v[i] = y; v[j] = z; return v; };
    for (const s of [-1, 1]) {
      put(at(s, 0, 0), [at(s, -b, -b), at(s, b, -b), at(s, b, b), at(s, -b, b)]);
      for (const t of [-1, 1]) put(at(0, s, t), [at(-b, s, t * b), at(b, s, t * b), at(b, s * b, t), at(-b, s * b, t)]);
    }
  }
  for (const x of [-1, 1]) for (const y of [-1, 1]) for (const z of [-1, 1]) put([x, y, z], [[x, y * b, z * b], [x * b, y, z * b], [x * b, y * b, z]]);
  return out;
}
const PIECES = pieces();

// the pieces towards the eye, as outlines in a square of `side`
export function outlines(camera, side) {
  const [f, r, u] = camera.axes(), k = (side / 2) * SCALE;
  const px = (p) => { const s = EYE / (EYE + dot(p, f)); return [side / 2 + dot(p, r) * k * s, side / 2 - dot(p, u) * k * s]; };
  return PIECES.filter(({ pts, normal }) => dot(f.map((v, i) => -v * EYE - pts[0][i]), normal) > 1e-9)
    .map(({ region, pts, normal }) => ({ region, normal, px, pts: pts.map(px), light: dot(normal, f) }));
}

const inside = (pts, x, y) => {
  let sign = 0;
  for (let k = 0; k < pts.length; k++) {
    const a = pts[k], b = pts[(k + 1) % pts.length], c = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    if (c * sign < 0) return false;
    if (c) sign = c;
  }
  return true;
};
// the way to look from that is under a place, or null
export const found = (camera, side, x, y) => outlines(camera, side).find((p) => inside(p.pts, x, y))?.region ?? null;

export function drawCube(ctx, camera, side, scale, over, { paper, line, ink, picked, font }) {
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  ctx.clearRect(0, 0, side, side);
  ctx.lineJoin = "round";
  for (const { region, pts, px, normal, light } of outlines(camera, side)) {
    ctx.beginPath();
    pts.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
    ctx.closePath();
    ctx.fillStyle = over && String(over) === String(region) ? picked : paper;
    ctx.fill();
    // a face turned away is a little darker, so it reads as a solid
    ctx.globalAlpha = Math.max(0, 0.16 * (1 + light));
    ctx.fillStyle = ink;
    ctx.fill();
    ctx.globalAlpha = 1;
    ctx.strokeStyle = line;
    ctx.lineWidth = 1;
    ctx.stroke();
    const right = RIGHT[String(region.map((v) => v + 0))];
    if (!right || light > -0.35) continue;
    // the name lies on its face: the face's own right and down, on the screen
    const o = px(normal), a = px(normal.map((v, i) => v + right[i] * 0.01));
    const up = [normal[1] * right[2] - normal[2] * right[1], normal[2] * right[0] - normal[0] * right[2], normal[0] * right[1] - normal[1] * right[0]];
    const d = px(normal.map((v, i) => v - up[i] * 0.01)), unit = (side / 2) * SCALE * 0.01;
    ctx.save();
    ctx.transform((a[0] - o[0]) / unit, (a[1] - o[1]) / unit, (d[0] - o[0]) / unit, (d[1] - o[1]) / unit, o[0], o[1]);
    ctx.fillStyle = ink;
    ctx.font = font;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    const name = FACES.find(([, way]) => String(way) === String(region.map((v) => v + 0)))[0], fits = Math.min(1, (side * SCALE * 0.72) / ctx.measureText(name).width);
    ctx.scale(fits, fits);
    ctx.fillText(name, 0, 0);
    ctx.restore();
  }
}
