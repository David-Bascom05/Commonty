import { test } from "node:test";
import assert from "node:assert/strict";
import { GROUPS } from "./emoji.js";
import { search } from "./iconsearch.js";

const found = (q) => search(GROUPS, q).map(([e]) => e);

test("an icon is found by its name and by other words for it", () => {
  assert.equal(found("house")[0], "🏠");
  assert.equal(found("rocket")[0], "🚀");
  assert.ok(found("car").slice(0, 9).includes("🚗"), "in the first line, though it is called automobile");
  assert.ok(found("Germ").includes("🇩🇪"));
  assert.ok(found("red heart").slice(0, 3).includes("❤️"));
  assert.ok(found("birthday cake").includes("🎂"));
  assert.deepEqual(found("no such thing"), []);
});

test("every icon is one a page can keep", () => {
  const all = GROUPS.flatMap(([, list]) => list);
  assert.equal(new Set(all.map(([e]) => e)).size, all.length);
  // the core's rule for an icon (pages.rs, set_icon)
  for (const [e, words] of all) assert.ok([...e].length <= 8 && !/[<>\p{Cc}]/u.test(e) && words, e);
});
