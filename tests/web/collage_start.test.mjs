// Where collages start (screens/photos/collage/start.js): a good few of a
// large album, and what is said of the collages a photo is in.
import assert from "node:assert/strict";
import { test } from "node:test";
import { offered, said, some } from "../../app/web/screens/photos/collage/good.js";

const album = (n, loved = [], videos = []) => Array.from({ length: n }, (_, i) => ({ id: `p${i}`, flags: loved.includes(i) ? 1 : 0, media: videos.includes(i) ? 1 : 0 }));

test("a small album is taken whole, without its videos", () => {
  assert.deepEqual(some(album(4, [], [2])), ["p0", "p1", "p3"]);
});

test("a large one gives its favourites and some from all through it, in their order", () => {
  const got = some(album(300, [7, 150]));
  assert.ok(got.length === 30 && got.includes("p7") && got.includes("p150"));
  const at = got.map((x) => Number(x.slice(1)));
  assert.deepEqual(at, [...at].sort((a, b) => a - b));
  assert.ok(at[0] < 15 && at.at(-1) > 285);
  assert.equal(some(album(300, Array.from({ length: 200 }, (_, i) => i))).length, 30);
});

test("a collage is counted once", () => {
  assert.equal(said([]), "");
  assert.equal(said([{ id: "a", title: "Gran is 80" }, { id: "a", title: "Gran is 80" }]), "Still in the collage Gran is 80");
  assert.equal(said([{ id: "a", title: "x" }, { id: "b", title: "x" }]), "Still in 2 collages");
});

test("a template for two photos is not offered for thirty, unless it is in use", () => {
  const all = [{ id: "two", least: 2, most: 2 }, { id: "many", least: 2, most: 40 }];
  const ids = (n, on) => offered(all, n, on).map((t) => t.id);
  assert.deepEqual(ids(2), ["two", "many"]);
  assert.deepEqual(ids(3), ["many", "two"]);
  assert.deepEqual(ids(30), ["many"]);
  assert.deepEqual(ids(30, "two"), ["many", "two"]);
});
