// The time as a video's bar writes it (film.js)
import assert from "node:assert/strict";
import { test } from "node:test";

// the kit its bar is made of wants a page
globalThis.HTMLElement = class {};
globalThis.customElements = { define() {} };
const { clock } = await import("./film.js");

test("minutes, and hours only where there are any", () => {
  assert.equal(clock(0), "0:00");
  assert.equal(clock(65.9), "1:05");
  assert.equal(clock(3600 + 125), "1:02:05");
  assert.equal(clock(NaN), "0:00");
});
