// The files of a package made by `packed` (shapes.mjs), unpacked again.
import { inflateRawSync } from "node:zlib";

export function inflated(b) {
  const out = [];
  let at = b.readUInt32LE(b.length - 6);
  for (let n = b.readUInt16LE(b.length - 12); n > 0; n--) {
    const long = b.readUInt16LE(at + 28), packed = b.readUInt32LE(at + 20), name = b.toString("utf8", at + 46, at + 46 + long), from = b.readUInt32LE(at + 42) + 30 + long;
    out.push([name, inflateRawSync(b.subarray(from, from + packed))]);
    at += 46 + long;
  }
  return out;
}
