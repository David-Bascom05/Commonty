// Computers' numbers: a little is never told as none, and what its box did
// not say is unknown, never 0
//   node --test tests/web/computers.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/computers/computers.js", import.meta.url), "utf8");
function cut(from) {
  const a = text.indexOf(from);
  const b = text.indexOf("\n}\n", a) + 3;
  assert.ok(a > 0 && b > a, `${from} is where this test looks`);
  return text.slice(a, b);
}
const el = (tag, props = {}, ...children) => ({ tag, style: {}, ...props, children });
const { share, bar } = new Function("el", `${cut("function share(n) {")}${cut("function bar(label")}return { share, bar };`)(el);
const shown = (...a) => {
  const [head, track] = bar("CPU", ...a).children;
  return { said: head.children[1].text, now: track.ariaValueNow, read: track.ariaValueText, width: track.children[0].style.width };
};

test("a share in words", () => {
  assert.deepEqual([0, 0.0004, 0.0099, 0.01, 0.234, 0.999, 1, 3].map(share),
    ["under 1%", "under 1%", "under 1%", "1%", "23%", "100%", "100%", "100%"]);
  assert.deepEqual([null, undefined, NaN, "0.5"].map(share), ["unknown", "unknown", "unknown", "unknown"]);
});

test("an idle machine's bar, one not known and one that does not run", () => {
  assert.deepEqual(shown(0.004), { said: "under 1%", now: "0", read: "under 1%", width: "0.4%" });
  assert.deepEqual(shown(null), { said: "unknown", now: undefined, read: "unknown", width: "0%" });
  assert.deepEqual(shown(undefined), { said: "", now: undefined, read: "not running", width: "0%" });
  assert.equal(shown(0.5, "cp-meter", "4 of 8 GB").said, "4 of 8 GB");
  assert.equal(shown(null, "cp-meter", "4 of 8 GB").said, "unknown");
});
