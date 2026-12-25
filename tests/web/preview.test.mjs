// The viewers' readers (app/web/shared/preview/read): what they make of files
// made up here, and of damaged and hostile ones. docs/design/previews.md
// names the threats these hold.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad, num } from "../../app/web/shared/preview/read/bytes.js";
import { stl } from "../../app/web/shared/preview/read/stl.js";
import { threemf } from "../../app/web/shared/preview/read/threemf.js";
import { Tags, unescaped } from "../../app/web/shared/preview/read/xml.js";
import { gathered, memory, middleOf, ready } from "../../app/web/shared/preview/read/mesh.js";
import { apart, edgesOf } from "../../app/web/shared/preview/read/apart.js";
import { ball, binary, block, mesh, model, packed, parts, plate, RELS, text, threemf as package3mf } from "./preview/shapes.mjs";

// the same numbers every run: a failure can be run again
function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; }; }
const near = (a, b, by = 1e-3) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) <= by, `${a} is not ${b}`));
const area = (p) => { let sum = 0; for (let i = 0; i < p.length; i += 9) sum += Math.hypot((p[i + 4] - p[i + 1]) * (p[i + 8] - p[i + 2]) - (p[i + 5] - p[i + 2]) * (p[i + 7] - p[i + 1]), (p[i + 5] - p[i + 2]) * (p[i + 6] - p[i]) - (p[i + 3] - p[i]) * (p[i + 8] - p[i + 2]), (p[i + 3] - p[i]) * (p[i + 7] - p[i + 1]) - (p[i + 4] - p[i + 1]) * (p[i + 6] - p[i])) / 2; return sum; };
const refused = (f, why) => assert.rejects(async () => f(), (e) => { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return true; });

test("a number is read as JavaScript reads it", () => {
  const roll = dice(1);
  for (let i = 0; i < 20000; i++) {
    const v = (roll() - 0.5) * 10 ** Math.floor(roll() * 40 - 20);
    const s = [String(v), v.toExponential(7), v.toFixed(6)][i % 3], b = Buffer.from(`${s} `);
    const got = num(b, 0, b.length);
    assert.equal(num.end, s.length);
    assert.ok(Math.abs(got - Number(s)) <= Math.abs(Number(s)) * 1e-15, `${s}: ${got}`);
  }
  for (const s of ["", "-", ".", "nan", "e5"]) assert.ok(Number.isNaN(num(Buffer.from(s), 0, s.length)), s);
  assert.equal(num(Buffer.from("1e99999"), 0, 7), Infinity);
  assert.equal(num(Buffer.from("1e-99999"), 0, 8), 0);
});

test("STL: binary, text and a binary that opens with \"solid\" are the same block", () => {
  const faces = block([1, 2, 3], [21, 12, 8]);
  for (const b of [binary(faces), binary(faces, "solid of steel"), text([["a block", faces]])]) {
    const m = ready(stl(b));
    near(m.min, [1, 2, 3]); near(m.max, [21, 12, 8]);
    assert.equal(m.triangles, 12);
    assert.equal(m.parts[0].edges.length / 6, 12); // a block's twelve, no diagonal
  }
});

test("STL: each solid of a text file is a part with its name", () => {
  const m = ready(stl(text([["one", block([0, 0, 0], [1, 1, 1])], ["two", ball([5, 0, 0], 1, 8)]])));
  assert.deepEqual(m.placed.map((p) => p.name), ["one", "two"]);
});

test("normals look out of the faces, smooth on a ball, flat on a block", () => {
  for (const [faces, smooth] of [[block([-1, -1, -1], [1, 1, 1]), false], [ball([0, 0, 0], 10, 32), true]]) {
    const { pos, nor } = ready(stl(binary(faces))).parts[0];
    for (let i = 0; i < pos.length / 3; i++) {
      const p = [0, 1, 2].map((k) => pos[i * 3 + k]), n = [0, 1, 2].map((k) => nor[i * 4 + k] / 127), l = Math.hypot(...p);
      const out = (p[0] * n[0] + p[1] * n[1] + p[2] * n[2]) / l;
      assert.ok(smooth ? out > 0.99 : Math.abs(out - 1 / Math.sqrt(3)) < 0.02, `corner ${i}: ${out}`);
    }
  }
});

test("a model far from the origin keeps its shape", () => {
  const m = ready(stl(binary(block([1e6, 1e6, 0], [1e6 + 200, 1e6 + 100, 50]))));
  assert.equal(area(m.parts[0].pos), 2 * (200 * 100 + 200 * 50 + 100 * 50));
});

test("STL: what is not a number, and triangles of no area, are left out", () => {
  const faces = block([0, 0, 0], [2, 2, 2]);
  const m = ready(stl(binary([...faces, [[NaN, 0, 0], [1, 0, 0], [0, 1, 0]], [[Infinity, 0, 0], [1, 0, 0], [0, 1, 0]], [[1, 1, 1], [1, 1, 1], [0, 1, 0]]])));
  assert.equal(m.triangles, 12);
  near(m.max, [2, 2, 2]);
});

test("STL: damaged files are refused in words", async () => {
  const b = binary(plate(60, 40, 6, [20, 20], 9));
  await refused(() => stl(Buffer.from("hello there")), /not an STL/);
  await refused(() => stl(b.subarray(0, 5000)), /ends before its last triangle/);
  await refused(() => stl(binary([])), /holds no triangles/);
  await refused(() => stl(Buffer.from("solid x\nvertex 1 2 3\nendsolid")), /without three corners/);
  await refused(() => stl(Buffer.from("solid x\nendsolid x")), /no triangles/);
  const many = Buffer.alloc(200); many.writeUInt32LE(0xffffffff, 80);
  await refused(() => stl(many), /ends before/);
  await refused(() => ready(stl(binary([[[NaN, 0, 0], [1, 0, 0], [0, 1, 0]]]))), /nothing that can be drawn/);
});

test("3MF: parts, their names, colours and places", async () => {
  const m = ready(await threemf(parts()));
  assert.deepEqual(m.placed.map((p) => p.name), ["Base & plate", "Knob", "Knob"]);
  assert.deepEqual(m.parts.map((p) => p.colour), [[0x2e, 0x6d, 0xa4], [0xc0, 0x39, 0x2b]]);
  near(m.min, [0, 0, 0]); near(m.max, [60, 40, 20], 0.01);
});

test("3MF: units, a part turned and moved, a colour a triangle", async () => {
  const cube = mesh(block([0, 0, 0], [1, 2, 3]));
  const inch = ready(await threemf(package3mf(`<resources><object id="1">${cube}</object></resources><build><item objectid="1" transform="0 1 0 -1 0 0 0 0 1 2 0 0"/></build>`, "inch")));
  near(inch.min, [0, 0, 0], 0.01); near(inch.max, [50.8, 25.4, 76.2], 0.01);
  const own = cube.replace("<triangle ", '<triangle pid="9" p1="0" ');
  const m = ready(await threemf(package3mf(`<resources><m:colorgroup id="9"><m:color color="#FF8000FF"/></m:colorgroup><object id="1">${own}</object></resources><build><item objectid="1"/></build>`)));
  assert.deepEqual([...m.parts[0].paint.subarray(0, 4)], [255, 128, 0, 255]);
  assert.equal(m.parts[0].paint[12 + 3], 0);
});

test("3MF: objects in files of their own", async () => {
  const b = packed([["_rels/.rels", RELS], ["3D/3dmodel.model", model(`<resources><object id="1"><components><component p:path="/3D/Objects/a.model" objectid="7"/></components></object></resources><build><item objectid="1"/></build>`)],
    ["3D/Objects/a.model", model(`<resources><object id="7" name="Inside">${mesh(block([0, 0, 0], [3, 3, 3]))}</object></resources><build/>`)]]);
  const m = ready(await threemf(b));
  assert.deepEqual(m.placed.map((p) => p.name), ["Inside"]);
  near(m.max, [3, 3, 3]);
});

test("3MF: damaged and hostile packages are refused in words", async () => {
  const cube = mesh(block([0, 0, 0], [1, 1, 1]));
  const of = (inside) => threemf(package3mf(inside));
  await refused(() => threemf(Buffer.from("PK, but no more")), /damaged/);
  await refused(() => threemf(packed([["a.txt", "hello"]])), /no 3D model/);
  await refused(() => of("<resources/><build/>"), /no 3D model/);
  await refused(() => of(`<resources><object id="1">${cube}</object></resources><build><item objectid="2"/></build>`), /damaged/);
  await refused(() => of(`<resources><object id="1">${cube.replace('v1="0"', 'v1="99"')}</object></resources><build><item objectid="1"/></build>`), /damaged/);
  // an object made of itself
  await refused(() => of(`<resources><object id="1"><components><component objectid="1"/></components></object></resources><build><item objectid="1"/></build>`), /nested too deeply/);
  // each made of the one before, ten times: ten to the thirtieth parts
  const doubling = Array.from({ length: 30 }, (_, i) => `<object id="${i + 2}"><components>${`<component objectid="${i + 1}"/>`.repeat(10)}</components></object>`).join("");
  await refused(() => of(`<resources><object id="1">${cube}</object>${doubling}</resources><build><item objectid="31"/></build>`), /more parts|nested too deeply/);
  // more unpacked than stated, more stated than allowed, locked, packed another way
  const one = [["_rels/.rels", RELS], ["3D/3dmodel.model", model(`<resources><object id="1">${cube}</object></resources><build><item objectid="1"/></build>`)]];
  await refused(() => threemf(packed(one, (f) => ({ ...f, size: f.size - 10 }))), /damaged/);
  await refused(() => threemf(packed(one, (f) => ({ ...f, size: 0xf0000000 }))), /unpacks to more/);
  await refused(() => threemf(packed(one, (f) => ({ ...f, flags: 1 }))), /password/);
  await refused(() => threemf(packed(one, (f) => ({ ...f, how: 14 }))), /can't be shown/);
});

test("XML: entities of a file's own mean nothing, so none can grow", async () => {
  assert.equal(unescaped("a&amp;b&#65;&#x42;&lol;&#0;&#xD800;"), "a&bAB&lol;");
  const t = new Tags(Buffer.from(`<?xml version="1.0"?><!-- <x/> --><p:x n="1 &amp; 2"/><y></y>`), ["x"]);
  const seen = [];
  while (t.next()) seen.push(t.name);
  assert.deepEqual(seen, ["x", null, null]);
  await refused(() => new Tags(Buffer.from('<!DOCTYPE m [<!ENTITY a "aaaa">]><x/>'), ["x"]).next(), /damaged/);
});

// Any bytes at all: a model or a refusal, soon, and never another error
async function held(read, b, what) {
  const began = performance.now();
  try {
    const m = ready(await read(b));
    assert.ok(m.min.every((v, k) => Number.isFinite(v) && v <= m.max[k]), what);
    for (const p of m.parts) if (p) { assert.ok(p.pos.every(Number.isFinite), what); assert.equal(p.nor.length / 4, p.pos.length / 3); }
    for (const p of m.placed) assert.ok(p.m.every(Number.isFinite), what);
  } catch (e) { assert.ok(e instanceof Bad, `${what}: ${e.stack}`); }
  assert.ok(performance.now() - began < 5000, `${what}: too long`);
}

function spoiled(b, roll) {
  const out = Buffer.from(b);
  switch (Math.floor(roll() * 4)) {
    case 0: return out.subarray(0, Math.floor(roll() * out.length));
    case 1: { const at = Math.floor(roll() * out.length), n = Math.floor(roll() * 40); return Buffer.concat([out.subarray(0, at), out.subarray(at + n)]); }
    case 2: { const at = Math.floor(roll() * out.length), from = Math.floor(roll() * out.length); return Buffer.concat([out.subarray(0, at), out.subarray(from, from + 200), out.subarray(at)]); }
    default: for (let k = 0; k <= roll() * 12; k++) out[Math.floor(roll() * out.length)] = Math.floor(roll() * 256); return out;
  }
}

test("spoiled files of every kind are shown or refused, never worse", async () => {
  const roll = dice(7), faces = plate(6, 4, 1, [2, 2], 1, 8);
  const whole = model(`<resources><basematerials id="1"><base displaycolor="#C0392B"/></basematerials><object id="2" pid="1" pindex="0">${mesh(faces)}</object><object id="3"><components><component objectid="2" transform="1 0 0 0 1 0 0 0 1 4 2 1"/></components></object></resources><build><item objectid="3"/></build>`);
  const packedOne = packed([["_rels/.rels", RELS], ["3D/3dmodel.model", whole]]);
  for (let i = 0; i < 1500; i++) {
    await held(stl, spoiled(binary(faces), roll), `binary ${i}`);
    await held(stl, spoiled(text([["a", faces], ["b", faces]]), roll), `text ${i}`);
    await held(threemf, spoiled(packedOne, roll), `package ${i}`);
    // spoiled inside, where the package's own checks don't meet it first
    await held(threemf, packed([["_rels/.rels", RELS], ["3D/3dmodel.model", spoiled(Buffer.from(whole), roll)]]), `model ${i}`);
  }
});

test("a change: what stayed, came and went", () => {
  const over = (a, b) => {
    const old = { ...stl(binary(a)) }, now = { ...stl(binary(b)) };
    Object.assign(old, gathered(old)); Object.assign(now, gathered(now));
    const middle = middleOf(now);
    const o = apart(old, now, middle, edgesOf(ready(now, middle)));
    return { changed: o.changed, ...Object.fromEntries(o.parts.filter(Boolean).map((p) => [p.is, area(p.pos)])) };
  };
  const cube = block([0, 0, 0], [10, 10, 10]), more = block([20, 0, 0], [24, 4, 4]);
  const added = over(cube, [...cube, ...more]);
  near([added.same, added.added ?? 0, added.removed ?? 0], [600, 96, 0], 0.5);
  const removed = over([...cube, ...more], cube);
  near([removed.same, removed.added ?? 0, removed.removed ?? 0], [600, 0, 96], 0.5);
  // the same shape cut into other triangles is no change
  const recut = block([0, 0, 0], [10, 10, 10]).flatMap(([a, b, c]) => { const m = a.map((v, k) => (v + b[k]) / 2); return [[a, m, c], [m, b, c]]; });
  assert.equal(over(cube, recut).changed, false);
  assert.equal(over(cube, cube).changed, false);
});

test("what is handed to the page is handed over once", () => {
  const m = ready(stl(binary(block([0, 0, 0], [1, 1, 1]))));
  const all = memory({ parts: [...m.parts, ...m.parts] });
  assert.equal(all.length, new Set(all).size);
});
