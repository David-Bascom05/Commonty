// The ring round what the keyboard is on is seen: 3 to 1 at least against
// the grounds it stands on (WCAG 1.4.11).
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const css = await readFile(new URL("../../app/web/kit/kit.css", import.meta.url), "utf8");
const colour = (name) => css.match(new RegExp(`--${name}: *(#[0-9A-Fa-f]{6})`))[1];
const ring = (rule) => css.match(new RegExp(`${rule}[^}]*--focus: var\\(--([a-z-]+)\\)`))[1];
const light = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
  .map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4))
  .reduce((sum, x, i) => sum + x * [0.2126, 0.7152, 0.0722][i], 0);
const contrast = (a, b) => { const [hi, lo] = [light(a), light(b)].sort((x, y) => y - x); return (hi + 0.05) / (lo + 0.05); };

test("the keyboard's ring is seen on light and on navy", () => {
  for (const [of, grounds] of [[":root \\{", ["paper", "ground", "panel"]], ["\\.c-dark, c-header", ["navy", "navy-deep"]]])
    for (const ground of grounds) {
      const has = contrast(colour(ring(of)), colour(ground));
      assert.ok(has >= 3, `${ring(of)} on ${ground}: ${has.toFixed(1)}`);
    }
});
