// A collage's photos are placed in the window as the device places them
// (core/photos/collage, its tests/cells.json), and its lines are dragged
// without a hole or a photo too small to take hold of.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { cells, dragged, lines, viewBox, viewed, LEAST } from "../../app/web/screens/photos/collage/cells.js";

const all = JSON.parse(readFileSync(new URL("../../core/photos/collage/tests/cells.json", import.meta.url)));
const near = (a, b, what) => assert.ok(Math.abs(a - b) < 2e-3, `${what}: ${a} ${b}`);

test("every photo is where the device has it, and shows the same part", () => {
  assert.ok(all.length >= 5);
  for (const { aspect, page, cells: want, views } of all) {
    const got = cells(page, aspect);
    assert.equal(got.length, want.length);
    got.forEach((c, i) => {
      assert.equal(c.tile, want[i][0]);
      ["x", "y", "w", "h", "turn", "round"].forEach((k, n) => near(c[k], want[i][n + 1], `${c.tile} ${k}`));
      const v = viewBox(page.tiles.find((t) => t.id === c.tile), c.w, c.h);
      ["x", "y", "w", "h"].forEach((k, n) => near(v[k], views[i][n], `${c.tile} view ${k}`));
    });
  }
});

test("a line dragged as far as it goes leaves each photo large enough", () => {
  const { aspect, page } = structuredClone(all[0]), ls = lines(page, aspect), n = cells(page, aspect).length;
  assert.equal(ls.length, n - 1);
  for (const far of [-9, 9]) for (const l of lines(page, aspect)) {
    const was = l.node.parts.map((p) => p.share), [a, b] = dragged(l, was, far);
    near(a + b, was[l.i - 1] + was[l.i], "nothing beside them moves");
    [l.node.parts[l.i - 1].share, l.node.parts[l.i].share] = [a, b];
    for (const c of cells(page, aspect)) assert.ok(Math.min(c.w, c.h) > LEAST * 0.5, JSON.stringify(c));
    [l.node.parts[l.i - 1].share, l.node.parts[l.i].share] = [was[l.i - 1], was[l.i]];
  }
});

test("a photo moved stays over all of its place", () => {
  const t = { w: 400, h: 300 };
  for (const dx of [-5, 0.1, 5]) for (const by of [0.01, 1, 3, 99]) {
    const view = viewed(t, 1, 1, { dx, dy: -dx, by, px: 0.2 }), v = viewBox({ ...t, view }, 1, 1);
    const inside = (a, s) => (s >= 1 ? Math.abs(a + s / 2 - 0.5) < 1e-6 : a >= -1e-6 && a + s <= 1 + 1e-6);
    assert.ok(inside(v.x, v.w) && inside(v.y, v.h), JSON.stringify(v));
  }
});
