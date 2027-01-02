"use strict";

// What is on the screen now, each once: a source gives a group again for each
// of its tiles that it touches. `features`: as the map's source gives them
export function pinsOf(features, most = Infinity) {
  const all = new Map();
  for (const { properties: p, geometry } of features) {
    const key = p.cluster ? `g${p.cluster_id}` : p.id;
    if (!all.has(key)) all.set(key, { key, at: geometry.coordinates, count: p.cluster ? p.point_count : 1, newest: p.newest, group: p.cluster ? p.cluster_id : null });
    if (all.size >= most) break;
  }
  return all;
}
