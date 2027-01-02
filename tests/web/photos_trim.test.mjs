// Cutting a video shorter (app/web/screens/photos/trim.js): where its left end
// may stand
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

globalThis.page = { el() {}, icon() {}, invoke() {}, go() {}, fail() {}, toast() {}, iconButton() {}, ready() {}, videoUrl() {}, forgetMonths() {}, nowIn() {}, hiddenView() {}, leftHidden() {}, playIn() {}, deskView() {}, phoneView() {}, phonePages: {}, TABS: [] };
const code = readFileSync(new URL("../../app/web/screens/photos/trim.js", import.meta.url), "utf8")
  .replace(/^import ".*$/gm, "").replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;");
const { begins, clock } = await import(`data:text/javascript,${encodeURIComponent(code)}`);

test("a cut begins only where a picture stands by itself, and before its end", () => {
  const starts = [0, 1000, 2000, 3500];
  for (const [v, end, want] of [[0, 4000, 0], [499, 4000, 0], [501, 4000, 1000], [2700, 4000, 2000], [2800, 4000, 3500], [3900, 4000, 3500], [3900, 3500, 2000], [9000, 1, 0]]) assert.equal(begins(starts, v, 0, end), want, `${v} before ${end}`);
});

test("a key goes one further, and no further than there is", () => {
  const starts = [0, 1000, 2000, 3500], key = (was, way, end = 4000) => begins(starts, 0, was, end, way);
  assert.deepEqual([key(0, 1), key(1000, 1), key(2000, 1, 3000), key(3500, 1), key(3500, -1), key(0, -1)], [1000, 2000, 2000, 3500, 2000, 0]);
});

test("a place in a video is said in minutes, seconds and tenths", () => {
  assert.deepEqual([0, 950, 59_960, 83_400, 3_600_000].map(clock), ["0:00.0", "0:01.0", "1:00.0", "1:23.4", "60:00.0"]);
});
