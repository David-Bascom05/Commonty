// What a finger's way over a photo means (follow.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { held, settled, speed, wayOf } from "./follow.js";

test("a drag is for the one beside it, for closing or for the details", () => {
  assert.equal(wayOf(12, 5, false), "side");
  assert.equal(wayOf(5, 12, false), "close");
  assert.equal(wayOf(5, -12, false), "page");
  assert.equal(wayOf(5, 12, true), "page", "from the details the photo comes back first");
});

test("let go half way it stays, far enough or thrown it goes", () => {
  assert.equal(settled(-100, 0, 390), 0);
  assert.equal(settled(-140, 0, 390), -1);
  assert.equal(settled(140, 0, 390), 1);
  assert.equal(settled(-40, -0.8, 390), -1, "thrown");
  assert.equal(settled(-10, -0.8, 390), 0, "too little to be a throw");
  assert.equal(settled(-200, 0.8, 390), 0, "thrown back again");
});

test("past the last one it is held", () => {
  assert.ok(held(50, 390) < 50 && held(50, 390) > 5);
  assert.ok(held(-2000, 390) >= -390 * 0.25 && held(-2000, 390) < -90);
});

test("the speed is of the last moments", () => {
  const all = [{ x: 0, y: 0, t: 0 }, { x: 200, y: 0, t: 400 }, { x: 200, y: 0, t: 600 }, { x: 200, y: 50, t: 650 }];
  assert.deepEqual(speed(all), [0, 1]);
  assert.deepEqual(speed(all.slice(0, 1)), [0, 0]);
  assert.deepEqual(speed(all, 900), [0, 0], "rested before it was let go");
});
