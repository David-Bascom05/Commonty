// What the map draws, from the vendored style (map.js): the world built into
// the app always, and the fleet's planet over it when it has one, so a tile
// still on its way shows the world and never a gap.
"use strict";

// the built-in world's zooms are 0 to 4; MapLibre draws on past 4 (map.rs, WORLD_ZOOM)
export const WORLD_ZOOM = 4;
// what stays under the planet's own: land and water
const UNDER = new Set(["earth", "water"]);

// a tile is drawn once all of it is ready: the land has a source of its own,
// so it never waits for the names and their letters
const world = (source) => (l) => ({ ...l, id: `world-${l.id}`, source });
// `under`: the background, and the world's land and water; `words`: the rest
// of the world, for a map without the planet; `over`: the planet's layers
export function layers(s) {
  const own = s.layers.filter((l) => l.source);
  return { under: [...s.layers.filter((l) => !l.source), ...own.filter((l) => UNDER.has(l.id)).map(world("world"))],
    words: own.filter((l) => !UNDER.has(l.id) && (l.minzoom ?? 0) <= WORLD_ZOOM).map(world("world-words")), over: own };
}
// what a map starts with: land and water, and the source the names will use
export function land(s) {
  const { protomaps } = s.sources;
  const own = { ...protomaps, tiles: ["cmap://world/{z}/{x}/{y}"], maxzoom: WORLD_ZOOM };
  return { ...s, layers: layers(s).under, sources: { world: own, "world-words": { ...own } } };
}
