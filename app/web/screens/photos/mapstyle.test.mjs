import test from "node:test";
import assert from "node:assert/strict";
import { land, layers } from "./mapstyle.js";

const s = { version: 8, glyphs: "g", sources: { protomaps: { type: "vector", tiles: ["cmap://tiles/{z}/{x}/{y}"], maxzoom: 15 } },
  layers: [{ id: "background", type: "background" }, { id: "earth", type: "fill", source: "protomaps" }, { id: "roads", type: "line", source: "protomaps", minzoom: 9 },
    { id: "water", type: "fill", source: "protomaps" }, { id: "places", type: "symbol", source: "protomaps" }] };
const ids = (x) => x.layers.map((l) => l.id);

test("a map starts with the world's land and water alone: no names, no letters, nothing of the planet", () => {
  const d = land(s);
  assert.deepEqual(ids(d), ["background", "world-earth", "world-water"]);
  assert.equal(d.sources.world.maxzoom, 4);
  assert.match(d.sources.world.tiles[0], /^cmap:\/\/world\//);
  assert.ok(!d.sources.protomaps);
  assert.equal(s.layers[1].id, "earth", "the style itself is left as it was");
});

test("the land waits for no names: nothing else shares its source", () => {
  const { words } = layers(s);
  assert.deepEqual(words.map((l) => [l.id, l.source]), [["world-places", "world-words"]]);
});

test("the planet goes over the land, all of it and as it is", () => {
  const { over } = layers(s);
  assert.deepEqual(over, s.layers.slice(1));
});
