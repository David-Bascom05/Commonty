// Pictures and tables made up for the viewers' tests.
import { deflateSync, crc32 } from "node:zlib";

// a PNG of `w` by `h`, each point `at(x, y)` -> [r, g, b, a]
export function png(w, h, at) {
  const raw = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) raw.set(at(x, y), y * (w * 4 + 1) + 1 + x * 4);
  return wrapped(w, h, deflateSync(raw));
}
// the size it says, whatever is in it
export function wrapped(w, h, data) {
  const chunk = (name, body) => { const b = Buffer.concat([Buffer.from(name), body]), out = Buffer.alloc(b.length + 8); out.writeUInt32BE(body.length); b.copy(out, 4); out.writeUInt32BE(crc32(b), b.length + 4); return out; };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w); head.writeUInt32BE(h, 4); head.set([8, 6, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([0x89, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", head), chunk("IDAT", data), chunk("IEND", Buffer.alloc(0))]);
}
export const svgOf = (inner, attrs = 'viewBox="0 0 200 100"') => Buffer.from(`<?xml version="1.0"?>\n<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" ${attrs}>${inner}</svg>`);
