// What commonty-shapes writes of a STEP file (core/shapes/program/src/wire.rs),
// written here for the viewer's tests.
const u32 = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n); return b; };
const text = (s) => { const b = Buffer.from(s); return Buffer.concat([u32(b.length), b]); };
const numbers = (Type, list) => { const a = Type.from(list); return Buffer.from(a.buffer, a.byteOffset, a.byteLength); };

export const HERE = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
// a part of { name, colour, soup, faces }: `soup` nine numbers a triangle,
// `faces` [[r, g, b], ...] and a triangle's number in it, or 0
export const written = ({ parts, placed, left = 0 }) => Buffer.concat([
  Buffer.from("CSHP"), u32(1), u32(parts.length),
  ...parts.flatMap(({ name = "", colour, soup, colours = [], each = [] }) => [text(name), Buffer.from([colour ? 1 : 0, ...(colour ?? [0, 0, 0])]),
    u32(soup.length / 3), numbers(Float32Array, soup), u32(soup.length / 9), numbers(Uint32Array, soup.keys().filter((i) => i < soup.length / 3)),
    u32(colours.length), Buffer.from(colours.flat()), Buffer.from(each)]),
  u32(placed.length), ...placed.flatMap(({ part, m = HERE, path = [] }) => [u32(part), numbers(Float64Array, m), u32(path.length), ...path.map(text)]),
  u32(left)]);
