// The keyboard's way over the grid (keys.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { into, stepped } from "./keys.js";

// two months: rows of 4, 4, 2 and of 4, 1
const row = (month, start, n, top) => ({ kind: "row", month, start, n, top, height: 100 });
const all = [{ kind: "head", top: 0, height: 44 }, { kind: "days", top: 44, height: 30 }, row(2, 0, 4, 74), row(2, 4, 4, 178), row(2, 8, 2, 282),
  { kind: "head", top: 386, height: 44 }, row(1, 0, 4, 430), row(1, 4, 1, 534)];

test("left and right go through every photo, over the ends of rows and months", () => {
  let at = { i: 2, c: 0 }, n = 1;
  for (let next; (next = stepped(all, at, "ArrowRight")); at = next) n++;
  assert.equal(n, 15);
  assert.deepEqual(at, { i: 7, c: 0 });
  for (let next; (next = stepped(all, at, "ArrowLeft")); at = next) n--;
  assert.equal(n, 1);
  assert.deepEqual(at, { i: 2, c: 0 });
});

test("up and down keep to their column over a shorter row", () => {
  const short = stepped(all, { i: 3, c: 3 }, "ArrowDown", { want: 3 });
  assert.deepEqual(short, { i: 4, c: 1 });
  assert.deepEqual(stepped(all, short, "ArrowDown", { want: 3 }), { i: 6, c: 3 });
  assert.equal(stepped(all, { i: 2, c: 1 }, "ArrowUp"), null);
});

test("Home, End and a screen on", () => {
  assert.deepEqual(stepped(all, { i: 4, c: 1 }, "Home"), { i: 2, c: 0 });
  assert.deepEqual(stepped(all, { i: 4, c: 1 }, "End"), { i: 7, c: 0 });
  assert.deepEqual(stepped(all, { i: 2, c: 2 }, "PageDown", { h: 210 }), { i: 4, c: 1 });
  assert.deepEqual(stepped(all, { i: 2, c: 2 }, "PageDown", { h: 20 }), { i: 3, c: 2 }, "a row at least");
  assert.deepEqual(stepped(all, { i: 7, c: 0 }, "PageUp", { h: 5000, want: 2 }), { i: 2, c: 2 });
});

test("the page goes only as far as it has to", () => {
  assert.equal(into(0, 400, row(2, 0, 4, 74)), 0);
  assert.equal(into(200, 400, row(2, 4, 4, 178)), 130);
  assert.equal(into(0, 400, row(1, 0, 4, 430)), 138);
});
