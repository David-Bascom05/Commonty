// The editor moves a photo's places by the device's own sums
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { toSource, fromSource, scale, carried, css, left, seenEdit } from "../../app/web/screens/photos/frame.js";

const { marks, cases } = JSON.parse(readFileSync(new URL("../../core/photos/core/tests/frame.json", import.meta.url), "utf8"));
const near = (a, b, by, said) => assert.ok(Math.abs(a - b) <= by * (1 + Math.abs(b)), `${said}: ${a} is not ${b}`);
function alike(a, b, said) {
  if (typeof b === "number") near(a, b, 3e-5, said);
  else if (b && typeof b === "object") for (const k of Object.keys(b)) alike(a[k], b[k], `${said}.${k}`);
  else assert.equal(a, b, said);
}

test("the device is told how the photo is cut where a vignette is set, and nothing where no tool is", () => {
  const r = { turns: 1, flip: true, straighten: 2, crop: { x: 0, y: 0, w: 0.5, h: 1 }, markup: [1], tools: { perspective: { v: 1, vertical: 3 } } };
  assert.deepEqual(seenEdit(r), {});
  const grain = { v: 1, amount: 9 }, vignette = { v: 1, amount: -9 };
  assert.deepEqual(seenEdit({ ...r, tools: { ...r.tools, grain } }), { tools: { grain } });
  assert.deepEqual(seenEdit({ ...r, tools: { ...r.tools, vignette } }), { turns: 1, flip: true, straighten: 2, crop: r.crop, tools: { ...r.tools, vignette } });
});

test("each place is the device's, there and back", () => {
  assert.equal(cases.length, 12);
  cases.forEach(({ size, to, places }, i) => {
    for (const [x, y, u, v, k] of places) {
      const s = toSource({ x, y }, size, to), b = fromSource(s, size, to);
      near(s.x, u, 1e-6, i); near(s.y, v, 1e-6, i); near(b.x, x, 1e-6, i); near(b.y, y, 1e-6, i);
      near(scale({ x, y }, size, to), k, 1e-6, i);
    }
  });
});

test("marks are carried as the device carries them, blurs over all they hid", () => {
  cases.forEach(({ size, from, to, marks: after }, i) => alike(carried(marks, size, from, to), after, `case ${i}`));
});

test("the page's own drawing stands where the sums say", () => {
  for (const { size, to, places } of cases) {
    const said = css(size, to, 0.25).match(/matrix3d\((.*)\)/);
    if (!said) continue;
    const m = said[1].split(",").map(Number), l = left(size, to);
    for (const [x, y, u, v] of places) {
      const [px, py] = [u * size.w * 0.25, v * size.h * 0.25], w = m[3] * px + m[7] * py + m[15];
      near((m[0] * px + m[4] * py + m[12]) / w, x * l.w * 0.25, 1e-3, "x");
      near((m[1] * px + m[5] * py + m[13]) / w, y * l.h * 0.25, 1e-3, "y");
    }
  }
});
