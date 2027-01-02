// A photo out of its tile and back (grow.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { asTile } from "./grow.js";

test("a wide picture becomes its tile: as small, its middle alone", () => {
  const t = asTile({ left: 0, top: 200, width: 400, height: 300 }, { left: 10, top: 20, width: 100, height: 100 });
  // its short side is the tile's, its middle the tile's middle
  assert.equal(t.transform, `translate(${60 - 200}px, ${70 - 350}px) scale(${100 / 300})`);
  assert.equal(t.clipPath, "inset(0px 50px)");
});
