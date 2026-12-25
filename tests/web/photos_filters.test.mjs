// The editor's filters are the ones the device draws an export with
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), "utf8");
// its sums alone: what it imports is the page's
const code = read("app/web/screens/photos/filters.js").replace(/^import .*$/gm, "");
const { FILTERS, lookOf } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
const plain = { brightness: 0, contrast: 0, warmth: 0, saturation: 0, filter: null };

test("each filter's steps are the device's, in its order", () => {
  const table = read("core/photos/core/src/recipe.rs").match(/pub const FILTERS[^=]*= \[\n([\s\S]*?)\n\];/)[1];
  const device = Object.fromEntries([...table.matchAll(/\("(\w+)", &\[(.*)\]\),/g)].map(([, name, steps]) => [name, [...steps.matchAll(/Look::(\w+), ([\d.]+)/g)].map(([, f, v]) => [f.toLowerCase(), Number(v)])]));
  assert.equal(Object.keys(device).length, 9);
  assert.deepEqual(FILTERS, device);
  assert.deepEqual(Object.keys(FILTERS), Object.keys(device));
});

test("a filter comes after the adjustments, by its strength", () => {
  const own = "brightness(1.2) contrast(1) saturate(1) sepia(0)";
  assert.equal(lookOf({ ...plain, brightness: 0.2 }), own);
  assert.equal(lookOf({ ...plain, brightness: 0.2, filter: { name: "Noir", strength: 0.5 } }), `${own} brightness(0.975) grayscale(0.5) contrast(1.225)`);
  assert.equal(lookOf({ ...plain, brightness: 0.2, filter: { name: "Later", strength: 1 } }), own, "one this version does not know");
});
