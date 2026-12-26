// What the page reads of the device's glances (photos_glance.rs, view).
import { test } from "node:test";
import assert from "node:assert/strict";
import { read, colours, complete } from "./glances.js";

// two months: 202512 with two photos, the second with none; 202511 with one
function given() {
  const b = new Uint8Array(4 + 16 + 3 * 49), v = new DataView(b.buffer);
  [2, 202512, 2, 202511, 1].forEach((n, i) => v.setUint32(4 * i, n, true));
  b.fill(10, 20, 69); b[20] = 1;
  b.fill(30, 118, 167); b[118] = 1;
  return b;
}

test("each photo's colours are found by its month and place", () => {
  const g = read(given().buffer);
  assert.deepEqual([...colours(g, 202512, 2, 0).slice(0, 8)], [10, 10, 10, 255, 10, 10, 10, 255]);
  assert.equal(colours(g, 202511, 1, 0)[0], 30);
  assert.equal(g.whole, false);
});

test("a photo with none, a month since changed and one not there give nothing", () => {
  const g = read(given().buffer);
  assert.equal(colours(g, 202512, 2, 1), null);
  assert.equal(colours(g, 202512, 3, 0), null);
  assert.equal(colours(g, 202510, 1, 0), null);
  assert.equal(colours(g, 202511, 1, 1), null);
  assert.equal(colours(null, 202511, 1, 0), null);
});

test("they are read again once the library is another", () => {
  const all = given();
  all[69] = 1;
  const g = read(all.buffer), now = [{ month: 202512, count: 2 }, { month: 202511, count: 1 }];
  assert.equal(complete(g, now), true);
  assert.equal(complete(g, [{ month: 202512, count: 3 }, now[1]]), false);
  assert.equal(complete(g, [...now, { month: 202510, count: 1 }]), false);
  assert.equal(complete(read(given().buffer), now), false);
  assert.equal(complete(undefined, now), false);
});

test("an answer cut short is refused", () => {
  assert.throws(() => read(given().slice(0, 100).buffer));
});
