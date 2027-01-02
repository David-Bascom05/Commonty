// What a screen reader says of a photo (said.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { told } from "./said.js";

const one = { taken: Date.UTC(2025, 10, 24, 16, 12) / 1000, offset: 0, media: 0, flags: 0 };

test("its kind, its day, its town, and its caption last", () => {
  assert.match(told({ ...one, caption: " The boat,\n at last " }, "New York"), /^Photo, .*2025.*, New York: The boat, at last$/);
  assert.match(told({ ...one, media: 1, duration: 42_000, flags: 1 }, "New York"), /^Video, 42 seconds, .*, New York, favourite$/);
  assert.ok(!told({ ...one, caption: "  " }, "").includes(": "), "an empty one says nothing");
});

test("a long caption is cut: it is a name, and the photo's page has all of it", () => {
  assert.ok(told({ ...one, caption: "a".repeat(4000) }, "").length < 260);
});
