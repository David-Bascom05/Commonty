// OBJ and its materials as the viewer reads them (docs/design/previews.md):
// faces of any shape, colours from the file beside it, and what damaged and
// hostile files do.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { obj } from "../../app/web/shared/preview/read/obj.js";
import { gathered } from "../../app/web/shared/preview/read/mesh.js";
import * as made from "./preview/objs.mjs";

const text = (s) => new TextEncoder().encode(s);
const read = (b, files = {}, asked = []) => obj(typeof b === "string" ? text(b) : new Uint8Array(b), "cad/a.obj", async (paths) => { asked.push(...paths); const p = paths.find((x) => Object.hasOwn(files, x)); return p ? new Uint8Array(files[p]) : null; });
const refused = async (b, why) => { try { await read(b); } catch (e) { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return; } assert.fail(`not refused: ${String(b).slice(0, 80)}`); };
const holds = (s) => { let v = 0; for (let i = 0; i < s.length; i += 9) v += s[i] * (s[i + 4] * s[i + 8] - s[i + 5] * s[i + 7]) + s[i + 1] * (s[i + 5] * s[i + 6] - s[i + 3] * s[i + 8]) + s[i + 2] * (s[i + 3] * s[i + 7] - s[i + 4] * s[i + 6]); return v / 6; };
const area = (s) => { let a = 0; for (let i = 0; i < s.length; i += 9) { const u = [0, 1, 2].map((k) => s[i + 3 + k] - s[i + k]), w = [0, 1, 2].map((k) => s[i + 6 + k] - s[i + k]); a += Math.hypot(u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]) / 2; } return a; };
function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const FILES = { "cad/paint.mtl": made.paint() };

test("its objects are the parts, whole and in their materials' colours", async () => {
  for (const end of ["\n", "\r\n"]) {
    const r = await read(made.model({ end }), FILES), [plate, nut] = r.parts;
    assert.deepEqual(r.placed.map((p) => p.name), ["plate", "nut"]);
    // the notch stays open: no triangle across it
    assert.ok(Math.abs(holds(plate.soup) - (60 * 40 - 20 * 25) * 6) < 0.01, `${holds(plate.soup)}`);
    assert.ok(Math.abs(area(plate.soup) - (2 * (60 * 40 - 20 * 25) + 6 * (2 * 60 + 2 * 40 + 2 * 25))) < 0.01, `${area(plate.soup)}`);
    assert.equal(holds(nut.soup), 1000);
    assert.deepEqual([nut.colour, plate.colour], [[217, 153, 38], null]);
    const seen = new Map(); for (let t = 0; t < plate.soup.length / 9; t++) seen.set(String(plate.paint.get(t)), (seen.get(String(plate.paint.get(t))) ?? 0) + 1);
    assert.deepEqual([...seen], [["102,115,128", 22], ["26,89,191", 6]]);
  }
});

test("materials come from beside the file, and nowhere else", async () => {
  const asked = [], bare = await read(made.model(), {}, asked);
  assert.deepEqual([asked, bare.parts.map((p) => p.colour), bare.parts[0].paint.get(0)], [["cad/paint.mtl"], [null, null], null]);
  for (const lib of ["/etc/a.mtl", "../../a.mtl", "https://example.org/a.mtl", "C:/a.mtl", "a.png", ".mtl/.."]) { const no = []; await read(made.model({ lib }), {}, no); assert.deepEqual(no, [], lib); }
  const more = []; await read(made.model({ lib: "my paint.mtl" }), {}, more);
  assert.deepEqual(more, ["cad/my paint.mtl", "cad/paint.mtl"]);
  const up = []; await read(made.model({ lib: "..\\paint.mtl" }), {}, up);
  assert.deepEqual(up, ["paint.mtl"]);
});

test("any face stays within its outline, whichever way it lies", async () => {
  const roll = dice(3);
  for (let n = 0; n < 300; n++) {
    // a star about a middle: never crosses itself
    const many = 4 + Math.floor(roll() * 40), ring = Array.from({ length: many }, (_, i) => { const a = (i * 2 * Math.PI) / many, r = 5 + 20 * roll(); return [r * Math.cos(a), r * Math.sin(a)]; });
    const want = Math.abs(ring.reduce((s, [x, y], i) => { const [u, w] = ring[(i + 1) % many]; return s + x * w - y * u; }, 0) / 2);
    const place = [([x, y]) => [x, y, 1], ([x, y]) => [y, x, 1], ([x, y]) => [3, x, y], ([x, y]) => [y, 3, x], ([x, y]) => [x, y, x + y]][n % 5], flat = n % 5 === 4 ? want * Math.sqrt(3) : want;
    const r = await read(`${ring.map((p) => `v ${place(p).join(" ")}`).join("\n")}\nf ${ring.map((_, i) => i + 1).join(" ")}\n`);
    assert.ok(Math.abs(area(r.parts[0].soup) / flat - 1) < 1e-4, `${n}: ${area(r.parts[0].soup)}, not ${flat}`);
  }
});

test("groups are the parts where no object is named, and a file without either is one", async () => {
  const v = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";
  assert.deepEqual((await read(`${v}g a\nf 1 2 3\ng b\nf 1/1 2/2 3/3\ng a\nf 3 2 1\n`)).parts.map((p) => [p.name, p.soup.length / 9]), [["a", 2], ["b", 1]]);
  assert.deepEqual((await read(`${v}f 1 2 3 # one\nl 1 2\n`)).placed.map((p) => p.path), [[]]);
});

test("damaged and hostile files are refused, soon", async () => {
  const v = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";
  await refused("", /not an OBJ/);
  await refused(new Uint8Array(4096), /not an OBJ/);
  await refused("v 0 0 0\nv 1 1 1\nl 1 2\n", /no faces/);
  for (const s of ["f 1 2 4", "f 0 1 2", "f 1 2", "f -4 1 2", "f 1.5 2 3", "f a b c", "v 1 2", "f 1 2 3 99999999999999999999"]) await refused(`${v}${s}\nf 1 2 3\n`, /damaged/);
  // small files that ask for much
  const ring = (n) => `${Array.from({ length: n }, (_, i) => `v ${Math.cos((i * 6.28318) / n) * (i % 2 ? 9 : 10)} ${Math.sin((i * 6.28318) / n) * (i % 2 ? 9 : 10)} 0`).join("\n")}\n`, face = (n) => `f ${Array.from({ length: n }, (_, i) => i + 1).join(" ")}\n`;
  for (const [name, s] of Object.entries({
    "endless objects": v + Array.from({ length: 20_000 }, (_, i) => `o ${i}\nf 1 2 3\n`).join(""),
    "endless materials": v + Array.from({ length: 70_000 }, (_, i) => `usemtl ${i}\nf 1 2 3\n`).join(""),
    "one face of a great many corners": ring(60_000) + face(60_000),
    "many of them": ring(3000) + face(3000).repeat(400),
    "all of its corners in one place": `v 1 1 1\n`.repeat(20_000) + face(20_000),
    "a face that crosses itself": ring(2000) + `f ${Array.from({ length: 2000 }, (_, i) => ((i * 7) % 2000) + 1).join(" ")}\n`.repeat(20),
    "lines that never end": `${v}f 1 2 3 ${"\\\n".repeat(200_000)}`,
  })) {
    const began = performance.now();
    try { gathered(await read(s)); } catch (e) { assert.ok(e instanceof Bad, `${name}: ${e.stack}`); }
    assert.ok(performance.now() - began < 8000, `${name}: ${performance.now() - began}`);
  }
});

test("spoiled files are drawn or refused, and nothing else", async () => {
  const roll = dice(5), letters = "0123456789 -./\\\n#vfogeKd";
  const spoil = (b, n) => { const s = b.toString().split(""); for (let k = 0; k <= n % 6; k++) s[Math.floor(roll() * s.length)] = letters[Math.floor(roll() * letters.length)]; if (n % 7 === 0) s.length = Math.floor(roll() * s.length); return Buffer.from(s.join("")); };
  for (let n = 0; n < 6000; n++) {
    const b = spoil(made.model(), n), m = spoil(made.paint(), n);
    try { gathered(await read(b, { "cad/paint.mtl": m })); } catch (e) { assert.ok(e instanceof Bad, `${e.stack}\n${b}`); }
  }
});
