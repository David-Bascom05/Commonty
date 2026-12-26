import test from "node:test";
import assert from "node:assert/strict";
import { lift, hides, gutter, barEnd, SIZE, EDGE } from "./place.js";

const box = (left, top, w, h) => ({ left, top, right: left + w, bottom: top + h });
// the page's side of `lift`: which of these controls he would touch
const page = (...controls) => (top) => controls.filter((c) => c.top < top + SIZE && c.bottom > top).map((c) => c.top);

test("nothing in his corner: he stays in it", () => {
  assert.equal(lift(800, page()), 0);
  assert.equal(lift(800, page(box(700, 100, 60, 60))), 0);
});

test("a button in his corner: he is clear above it, and above a second one", () => {
  const fab = box(700, 716, 60, 60);
  const up = lift(800, page(fab));
  assert.ok(800 - EDGE - up <= fab.top, "his foot is above it");
  const two = lift(800, page(fab, box(700, 640, 60, 60)));
  assert.ok(800 - EDGE - two <= 640);
});

test("no free place in the lower half: the corner, and it ends whatever the page says", () => {
  assert.equal(lift(800, () => [0]), 0);
  assert.equal(lift(800, (top) => [top + 500]), 0);
});

test("a button counts, a row whose corner he covers does not", () => {
  const his = box(728, 728, 52, 52);
  assert.equal(hides(box(700, 716, 60, 60), his), true);
  assert.equal(hides(box(16, 740, 768, 48), box(320, 740, 52, 52)), false);
  assert.equal(hides(box(16, 740, 358, 48), box(318, 728, 52, 52)), true, "a phone's full-width button");
  assert.equal(hides(box(0, 0, 60, 60), his), false);
});

test("a scroll bar keeps its place, drawn over the page or beside it", () => {
  assert.equal(gutter(15, true), 15);
  assert.equal(gutter(0, true), 14);
  assert.equal(gutter(0, false), 0);
});

test("a page's scroll bar ends above him, and only where it would pass him", () => {
  // his top is 700 - 20 - 52; eight more keep the bar clear of him
  assert.equal(barEnd(700, 700, 0), 80);
  assert.equal(barEnd(700, 700, 60), 140);
  assert.equal(barEnd(700, 660, 0), 40);
  assert.equal(barEnd(700, 500, 0), 0);
});
