// What the page draws a photo through itself: the adjustments from before tools
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

// its sums alone: what it imports is the page's
const code = readFileSync(new URL("../../app/web/screens/photos/filters.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { lookOf } = await import(`data:text/javascript,${encodeURIComponent(code)}`);

test("the adjustments are CSS filters in the device's order", () => {
  const none = { brightness: 0, contrast: 0, warmth: 0, saturation: 0 };
  assert.equal(lookOf(none), "brightness(1) contrast(1) saturate(1) sepia(0)");
  assert.equal(lookOf({ ...none, brightness: 0.2, contrast: -0.1, warmth: 0.5, saturation: -1 }), "brightness(1.2) contrast(0.9) saturate(0) sepia(0.15)");
  assert.equal(lookOf({ ...none, warmth: -1 }), "brightness(1) contrast(1) saturate(1) sepia(0)", "colder is the device's alone");
});
