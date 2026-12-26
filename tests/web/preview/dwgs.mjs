// What commonty-shapes writes of a DWG drawing (core/shapes/program/src/dwg.rs),
// written here for the viewer's tests.
const u32 = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n); return b; };
const f64 = (list) => { const b = Buffer.alloc(list.length * 8); list.forEach((v, i) => b.writeDoubleLE(v, i * 8)); return b; };
const text = (s) => { const b = Buffer.from(s); return Buffer.concat([u32(b.length), b]); };

export const LINE = 0, RING = 1, AREA = 2, DASHES = 3;
// `items` [entity, layer, colour, kind, rings], a ring its numbers x, y, x, y ..
export const written = ({ mm = 1, layers, items, left = 0 }) => Buffer.concat([
  Buffer.from("CDWG"), u32(1), f64([mm]),
  u32(layers.length), ...layers.flatMap(([name, colour, off = 0]) => [text(name), Buffer.from([...colour, off])]),
  u32(items.length), ...items.flatMap(([entity, layer, colour, kind, rings]) => [u32(entity), u32(layer), Buffer.from([...colour, kind]), u32(rings.length), ...rings.flatMap((r) => [u32(r.length / 2), f64(r)])]),
  u32(left)]);

// a room 5 x 4 m with a door, drawn far from nought as a site plan is
export const house = ({ door = 900, mm = 1, left = 1, far = [2_500_000, 1_200_000] } = {}) => {
  const white = [255, 255, 255], red = [255, 60, 60], at = (...l) => l.map((v, i) => v + far[i % 2]);
  const swing = Array.from({ length: 13 }, (_, i) => { const a = (i * Math.PI) / 24; return [1000 + door * Math.cos(a), 200 + door * Math.sin(a)]; }).flat();
  return written({ mm, left, layers: [["Walls", white], ["Doors", red], ["Hidden", [0, 0, 255], 1]], items: [
    [40, 0, white, RING, [at(0, 0, 5000, 0, 5000, 4000, 0, 4000)]],
    [41, 0, white, AREA, [at(0, 0, 5000, 0, 5000, 200, 0, 200), at(1000, 0, 1000 + door, 0, 1000 + door, 200, 1000, 200)]],
    [42, 1, red, LINE, [at(1000, 200, 1000, 200 + door)]], [42, 1, red, LINE, [at(...swing)]],
    [43, 1, [0, 200, 80], DASHES, [at(3000, 2000, 3200, 2000, 3400, 2000, 3600, 2000)]],
    [44, 2, [0, 0, 255], LINE, [at(100, 100, 4900, 3900)]],
  ] });
};
