// Mania mode in the corner (app/web/monty/own.js): what he wears, whose word
// counts, and that what he has from the start runs in the box as it is.
//   node --test tests/web/monty_own.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import "../kit/page.mjs";

globalThis.window ??= new EventTarget();
const { allOf, wornOf, seasonOf } = await import("../../app/web/monty/own.js");
const { MADE } = await import("../../app/web/monty/made.js");

const w = (more = {}) => ({ on: true, wears: "", things: [], gone: [], ...more });

test("he wears what was picked, else another each day, and nothing while it is off", () => {
  const worn = MADE.filter((m) => m.worn).map((m) => m.id);
  assert.equal(wornOf(w({ on: false }), 1), null);
  assert.equal(wornOf(null, 1), null);
  assert.equal(wornOf(w({ wears: "none" }), 1), null);
  assert.equal(wornOf(w({ wears: "made-hat" }), 1).id, "made-hat");
  assert.deepEqual(new Set([0, 1, 2].map((d) => wornOf(w(), d).id)), new Set(worn));
  // a scene is not worn, and one that is gone gives way
  assert.ok(worn.includes(wornOf(w({ wears: "made-star" }), 1).id));
  assert.notEqual(wornOf(w({ wears: "made-hat", gone: ["made-hat"] }), 1).id, "made-hat");
  assert.equal(wornOf(w({ gone: worn }), 1), null);
});

test("his own come first, and what was thrown away stays away", () => {
  const mine = { id: "a", worn: false };
  const all = allOf(w({ things: [mine], gone: ["made-rain"] }));
  assert.equal(all[0], mine);
  assert.equal(all.length, MADE.length);
  assert.ok(!all.some((t) => t.id === "made-rain"));
});

test("each of what he has from the start has a name of its own, a reason and a kind", () => {
  assert.equal(new Set(MADE.map((m) => m.id)).size, MADE.length);
  for (const m of MADE) {
    assert.match(m.id, /^made-[a-z]+$/);
    assert.ok(m.name.length <= 40 && m.reason.length <= 200 && m.code.length <= 12000, m.id);
    assert.ok(m.code.includes(`kind = "${m.worn ? "worn" : "scene"}"`) && m.code.includes(JSON.stringify(m.name)) && m.code.includes(JSON.stringify(m.reason)), m.id);
  }
});

test("the seasons are the calendar's", () => {
  assert.deepEqual([12, 1, 2, 3, 6, 8, 9, 11].map(seasonOf), ["winter", "winter", "winter", "spring", "summer", "summer", "autumn", "autumn"]);
});
