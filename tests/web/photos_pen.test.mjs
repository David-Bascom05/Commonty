// A canvas in Photos that a person looks at is painted on Android too
// (app/web/screens/photos/pen.js)
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const at = new URL("../../app/web/screens/photos/", import.meta.url);
const code = readFileSync(new URL("pen.js", at), "utf8").replace(/^import .*$/m, "const onPhone = () => globalThis.phone;");
const { pen } = await import(`data:text/javascript,${encodeURIComponent(code)}`);

test("on Android a canvas is kept in memory, elsewhere by the graphics card", () => {
  for (const on of [true, false]) { globalThis.phone = on; assert.deepEqual(pen({ getContext: (...a) => a }), ["2d", { willReadFrequently: on }]); }
});

test("every canvas of Photos says where it is kept", () => {
  const bare = readdirSync(at).filter((f) => f.endsWith(".js")).flatMap((f) => readFileSync(new URL(f, at), "utf8").split("\n").filter((l) => /getContext\(.2d.\)/.test(l)).map((l) => `${f}: ${l.trim()}`));
  // (only measures words, and is never shown)
  assert.deepEqual(bare, ['markup.js: const pen = document.createElement("canvas").getContext("2d");']);
});
