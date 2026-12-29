import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

// (the part that draws needs a window)
const text = (await readFile(new URL("./outline.js", import.meta.url), "utf8")).replace(/^import .*$/gm, "");
const { headsOf, readNow } = await import(`data:text/javascript,${encodeURIComponent(text)}`);

test("the headings with words, each as far in as it stands below the largest", () => {
  const blocks = [["h2", " Plan "], ["text", "x"], ["h3", "Costs"], ["h2", "  "], ["h2", "Dates"]].map(([type, text], i) => ({ id: `b${i}`, type, text }));
  assert.deepEqual(headsOf(blocks), [{ id: "b0", text: "Plan", deep: 0 }, { id: "b2", text: "Costs", deep: 1 }, { id: "b4", text: "Dates", deep: 0 }]);
  assert.deepEqual(headsOf([]), []);
});

test("the one read now is the last that went past the top", () => {
  assert.equal(readNow([300, 900]), 0);
  assert.equal(readNow([-500, 100, 700]), 1);
  assert.equal(readNow([-900, -500, 20]), 2);
  assert.equal(readNow([]), -1);
});
