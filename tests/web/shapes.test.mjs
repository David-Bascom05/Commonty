// The viewer's side of STEP files (app/web/shared/preview/read/shapes.js): what
// commonty-shapes wrote is read, and none of it is believed.
//   node --test tests/web/shapes.test.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { besides } from "../../app/web/shared/preview/read/alike.js";
import { gathered, ready } from "../../app/web/shared/preview/read/mesh.js";
import { assembly, shapes } from "../../app/web/shared/preview/read/shapes.js";
import { block } from "./preview/shapes.mjs";
import { told } from "../../app/web/shared/preview/words.js";
import { HERE, written } from "./preview/cshp.mjs";

const soup = block([0, 0, 0], [10, 6, 20]).flat(2);
const blue = [51, 102, 204], red = [255, 0, 0];
const stand = () => ({
  parts: [{ name: "Plate", colour: blue, soup: block([0, 0, 0], [60, 40, 4]).flat(2), colours: [red], each: [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] }, { soup }],
  placed: [{ part: 0, path: ["Stand", "Plate"] }, { part: 1, m: [...HERE.slice(0, 9), 5, 5, 4], path: ["Stand", "Left post", "Post"] }, { part: 1, m: [0, 1, 0, -1, 0, 0, 0, 0, 1, 45, 25, 4], path: ["Stand", "Right post", "Post"] }],
});
const read = (what) => shapes(new Uint8Array(written(what)));

test("parts, their colours and places", () => {
  const s = read(stand()), r = ready({ ...s, ...gathered(s) });
  assert.deepEqual(s.parts.map((p) => [p.name, p.colour, p.shade]), [["Plate", blue, blue], ["", null, null]]);
  assert.deepEqual([r.min, r.max, r.triangles, r.placed.length], [[0, 0, 0], [60, 40, 24], 36, 3]);
  // a face's own colour, and the part's for the rest
  const seen = new Set(Array.from({ length: 36 }, (_, i) => String([...r.parts[0].paint.subarray(i * 4, i * 4 + 4)])));
  assert.deepEqual([...seen].sort(), ["255,0,0,255", "51,102,204,255"]);
  // one nothing names goes by what it is used as
  assert.deepEqual(s.placed.map((p) => p.name), ["Plate", "Post", "Post"]);
});

test("the assembly as a tree", () => {
  const [top] = assembly(read(stand()).placed);
  assert.deepEqual([top.name, top.parts, top.kids.map((k) => [k.name, k.parts, k.shade])], ["Stand", [0, 1, 2], [["Plate", [0], blue], ["Left post", [1], null], ["Right post", [2], null]]]);
  assert.deepEqual(top.kids[1].kids.map((k) => k.name), ["Post"]);
  // names that are words of the language's own
  assert.deepEqual(assembly([{ path: ["__proto__", "constructor"], name: "", shade: null }])[0].kids[0].name, "constructor");
  assert.deepEqual(assembly([{ path: [], name: "Bolt", shade: null }]).map((n) => n.name), ["Bolt"]);
});

test("what it can't be is refused in words", () => {
  const b = written(stand()), at = (n, v) => { const c = Buffer.from(b); c.writeUInt32LE(v, n); return new Uint8Array(c); };
  const first = 12 + 4 + 5 + 4; // the plate's number of corners
  for (const [what, bytes] of Object.entries({ nothing: new Uint8Array(0), "another file": new Uint8Array(Buffer.from("solid none")), "another version": at(4, 2), "too many parts": at(8, 1e9), "too many corners": at(first, 0xffffffff),
    "a corner there is none of": at(first + 4 + 36 * 12 + 4, 36), "a part there is none of": at(b.indexOf("Stand") - 4 - 4 - 96 - 4, 9), more: new Uint8Array([...b, 0]) })) {
    assert.throws(() => shapes(bytes), (e) => e instanceof Bad, what);
  }
  for (let n = 0; n < b.length; n += 7) assert.throws(() => shapes(new Uint8Array(b.subarray(0, n))), Bad, String(n));
  const nan = stand(); nan.placed[0].m = [NaN, ...HERE.slice(1)];
  assert.throws(() => read(nan), Bad);
  assert.throws(() => read({ parts: [], placed: [], left: 2 }), /shapes in this file can't be drawn/);
  assert.throws(() => read({ ...stand(), placed: Array(20_001).fill({ part: 1 }) }), /more parts/);
  // one large part used over and over is as much to draw as many
  const many = read({ parts: [{ soup: Array(1000).fill(soup).flat() }], placed: Array(400).fill({ part: 0 }) });
  assert.throws(() => gathered(many), /more triangles/);
});

test("spoiled bytes are drawn or refused, never worse", () => {
  const b = written(stand());
  let seed = 1;
  const next = (n) => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) % n;
  for (let i = 0; i < 6000; i++) {
    const c = new Uint8Array(b);
    for (let k = next(5); k >= 0; k--) c[next(c.length)] = next(256);
    try { const s = shapes(c); ready({ ...s, ...gathered(s) }); assembly(s.placed); } catch (e) { assert.ok(e instanceof Bad, e.stack); }
  }
});

test("colours and names that changed are found where the shape did not", () => {
  const g = (change) => { const s = stand(); change?.(s); const f = read(s); return { ...f, ...gathered(f) }; };
  const seen = (change) => { const { names, count, colours } = besides(g(), g(change)); return [names, [...colours], ...(count ? ["count"] : [])]; };
  assert.deepEqual(seen(), [false, []]);
  assert.deepEqual(seen((s) => { s.parts[0].colour = [51, 102, 205]; }), [false, [0]]);
  // one face alone, and as much of the colour on another face
  assert.deepEqual(seen((s) => { s.parts[0].each[2] = 1; }), [false, [0]]);
  assert.deepEqual(seen((s) => { s.parts[0].each = [0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]; }), [false, [0]]);
  assert.deepEqual(seen((s) => { s.placed[1].path = ["Stand", "Left leg", "Post"]; }), [true, []]);
  assert.deepEqual(seen((s) => { s.placed[1].path[1] = "Left leg"; s.parts[1].colour = red; }), [true, [1]]);
  // one more, or one less, is no other name
  const more = (s) => { s.placed.push({ part: 1, m: [...HERE.slice(0, 9), 30, 5, 4], path: ["Stand", "Third post", "Post"] }); };
  assert.deepEqual(seen(more), [false, [], "count"]);
  assert.deepEqual(seen((s) => { s.placed.pop(); }), [false, [], "count"]);
  assert.equal(told({ changed: true, names: false, count: true }), "");
  assert.equal(told({ changed: false, names: false, count: true, near: 0.01 }), "Number of parts changed, no difference above 0.01 mm");
  // the same parts written in another order are no change
  assert.deepEqual(seen((s) => { s.placed.reverse(); }), [false, []]);
});
