import test from "node:test";
import assert from "node:assert/strict";
import { notIn } from "./notin.js";

test("what an export of all pages is without is said, and nothing when all is there", () => {
  assert.equal(notIn({ left: [], photos: 0, unread: null }), null);
  assert.equal(notIn({ left: ["plan.pdf in Trip"] }), "Not in the file: plan.pdf in Trip.");
  assert.equal(notIn({ left: ["a", "b", "c", "d", "e", "f", "g"] }), "Not in the file: a, b, c, d, e and 2 more.");
  assert.equal(notIn({ photos: 1 }), "1 photo from Photos is not in it: export it from Photos.");
  assert.match(notIn({ photos: 3, unread: "behind" }), /^3 photos from Photos are not in it: export them from Photos\. Some pages have not come/);
});
