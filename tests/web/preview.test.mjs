// The viewers' readers (app/web/shared/preview/read): what they make of files
// made up here, and of damaged and hostile ones. docs/design/previews.md
// names the threats these hold.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { Bad, num } from "../../app/web/shared/preview/read/bytes.js";
import { stl } from "../../app/web/shared/preview/read/stl.js";
import { threemf } from "../../app/web/shared/preview/read/threemf.js";
import { Tags, unescaped } from "../../app/web/shared/preview/read/xml.js";
import { gathered, middleOf, ready } from "../../app/web/shared/preview/read/mesh.js";
import { drawing, memory } from "../../app/web/shared/preview/read/draw.js";
import { LIGHT, handedOver, light } from "../../app/web/shared/preview/read/light.js";
import { besides, closed } from "../../app/web/shared/preview/read/alike.js";
import { apart, edgesOf } from "../../app/web/shared/preview/read/apart.js";
import { told } from "../../app/web/shared/preview/words.js";
import { ball, binary, block, mesh, model, normal, packed, parts, plate, RELS, text, threemf as package3mf } from "./preview/shapes.mjs";
import { worked } from "./preview/soon.mjs";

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

// a refusal that came soon, and made at most `most` bytes for corners
async function cheap(f, why, most) {
  const ms = worked(), real = globalThis.Float64Array;
  let made = 0;
  globalThis.Float64Array = class extends real { constructor(...a) { super(...a); made += this.byteLength; } };
  try { await refused(f, why); } finally { globalThis.Float64Array = real; }
  assert.ok(ms() < 5000, "too long");
  assert.ok(made <= most, `${made} bytes made`);
}

test("a part placed again and again counts each time", async () => {
  const many = mesh(ball([0, 0, 0], 5, 48)), uses = (n) => '<item objectid="1"/>'.repeat(n);
  const of = (n) => package3mf(`<resources><object id="1">${many}</object></resources><build>${uses(n)}</build>`);
  // 9,024 triangles: 443 times is just within four million
  assert.equal(ready(await threemf(of(443))).triangles, 443 * 9024);
  await refused(() => threemf(of(444)), /more triangles/);
  await refused(() => threemf(of(20000)), /more triangles/);
  await refused(() => threemf(of(20001)), /more parts/);
  // the same through components, and for a reader that did not count
  const nested = package3mf(`<resources><object id="1">${many}</object><object id="2"><components>${'<component objectid="1"/>'.repeat(100)}</components></object></resources><build>${'<item objectid="2"/>'.repeat(100)}</build>`);
  await refused(() => threemf(nested), /more triangles/);
  const part = { name: "", ...stl(binary(ball([0, 0, 0], 5, 48))).parts[0] }, here = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
  await refused(() => gathered({ parts: [part], placed: Array.from({ length: 444 }, () => ({ part: 0, m: here })) }), /more triangles/);
  await refused(() => gathered({ parts: Array.from({ length: 444 }, () => part) }), /more triangles/);
  await refused(() => gathered({ parts: Array.from({ length: 10001 }, () => part) }), /more parts/);
});

test("objects spread over many files count together, and an empty one takes no memory", async () => {
  const objects = '<object id="1"/>'.repeat(6000);
  const of = (inside, n) => packed([["_rels/.rels", RELS], ["3D/3dmodel.model", model(`<resources/><build>${Array.from({ length: n }, (_, i) => `<item p:path="/3D/${i}.model" objectid="1"/>`).join("")}</build>`)],
    ...Array.from({ length: n }, (_, i) => [`3D/${i}.model`, model(`<resources>${inside}</resources>`)])]);
  await cheap(() => threemf(of(objects, 2)), /more parts/, 0);
  await cheap(() => threemf(of("<object id='1'><mesh><vertices/></mesh></object>", 1999)), /no 3D model/, 0);
  // corners alone, no triangle: twelve million and a few, no file near it
  const corners = `<object id="1"><mesh><vertices>${"<vertex/>".repeat(250000)}</vertices></mesh></object>`;
  await refused(() => threemf(of(corners, 49)), /more triangles/);
  await refused(() => threemf(of(`<basematerials id="9">${'<base displaycolor="#FFFFFF"/>'.repeat(60000)}</basematerials><object id="1"/>`, 2)), /more colours/);
});

test("a change too large to lay over is refused by the overlay alone", async () => {
  const g = gathered(stl(binary(ball([0, 0, 0], 5, 48))));
  await refused(() => apart({ ...g, all: Array.from({ length: 200 }, () => g.all[0]) }, g, [0, 0, 0], new Float32Array(0)), /more triangles/);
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
  const ms = worked();
  try {
    const m = ready(await read(b));
    assert.ok(m.min.every((v, k) => Number.isFinite(v) && v <= m.max[k]), what);
    for (const p of m.parts) if (p) { assert.ok(p.pos.every(Number.isFinite), what); assert.equal(p.nor.length / 4, p.pos.length / 3); }
    for (const p of m.placed) assert.ok(p.m.every(Number.isFinite), what);
  } catch (e) { assert.ok(e instanceof Bad, `${what}: ${e.stack}`); }
  assert.ok(ms() < 5000, `${what}: too long`);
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

const compared = (old, now) => {
  const [a, b] = [old, now].map((f) => ({ ...f, ...gathered(f) })), middle = middleOf(b), o = apart(a, b, middle, edgesOf(ready(b, middle))), { names, colours } = besides(a, b);
  return told({ same: null, names, colours: colours.size > 0, changed: o.changed, near: o.agrees && closed(a) && closed(b) ? o.near : null, some: !o.agrees });
};

test("no more is said of a change than was looked at", () => {
  const size = (x, y = 100) => stl(binary(block([0, 0, 0], [x, y, 10])));
  // moved by less than is compared: how far that goes, and not that it is the same
  assert.equal(compared(size(100), size(100.004)), "No difference above 0.01 mm");
  assert.equal(compared(size(1000), size(1000.05)), "No difference above 0.1 mm");
  assert.equal(compared(size(100), size(100.5)), "");
  // a limit is never said finer than it is
  for (const near of [0.0001, 0.00123, 0.01001, 0.0996, 0.5049, 1.2345, 12.31, 123.4]) {
    const said = Number(/above (\S+) mm/.exec(told({ near }))?.[1]);
    assert.ok(said >= near * 0.999999 && said <= near * 1.1, `${near}: ${said}`);
  }
  // one that is open somewhere may differ where nothing was looked at
  const open = block([0, 0, 0], [100, 100, 10]).slice(1);
  assert.equal(compared(stl(binary(open)), stl(binary(open))), "No difference in shape found");
  assert.equal(told({ same: "file" }), "The same file");
  assert.equal(told({ same: "drawn" }), "Nothing drawn has changed");
});

test("something too small to be drawn is still not nothing", () => {
  // a pit in a plate, far smaller than the places compared stand apart
  const side = 100, s = 0.2, c = 37.3, d = 1, z = 10;
  const quad = (a, b, e, f) => [[a, b, e], [a, e, f]], P = (x, y, h) => [x, y, h];
  const lid = [quad(P(0, 0, z), P(side, 0, z), P(c + s, c, z), P(c, c, z)), quad(P(side, 0, z), P(side, side, z), P(c + s, c + s, z), P(c + s, c, z)), quad(P(side, side, z), P(0, side, z), P(c, c + s, z), P(c + s, c + s, z)), quad(P(0, side, z), P(0, 0, z), P(c, c, z), P(c, c + s, z))].flat();
  const pit = [quad(P(c, c, z - d), P(c + s, c, z - d), P(c + s, c + s, z - d), P(c, c + s, z - d)),
    quad(P(c, c, z), P(c + s, c, z), P(c + s, c, z - d), P(c, c, z - d)), quad(P(c + s, c, z), P(c + s, c + s, z), P(c + s, c + s, z - d), P(c + s, c, z - d)),
    quad(P(c + s, c + s, z), P(c, c + s, z), P(c, c + s, z - d), P(c + s, c + s, z - d)), quad(P(c, c + s, z), P(c, c, z), P(c, c, z - d), P(c, c + s, z - d))].flat();
  const plain = block([0, 0, 0], [side, side, z]), rest = plain.filter((t) => !t.every((p) => p[2] === z)), pitted = [...rest, ...lid, ...pit];
  assert.ok(closed({ ...gathered(stl(binary(pitted))) }), "the pitted plate is closed");
  for (const [a, b] of [[plain, pitted], [pitted, plain]]) assert.doesNotMatch(compared(stl(binary(a)), stl(binary(b))), /^No difference/);
});

const handed = (found) => { const g = { ...found, ...gathered(found) }; return handedOver(ready(g), light(g.welded, g.all), () => light(g.welded, g.all, undefined, true)); };
const count = (pieces) => pieces.reduce((n, p) => n + p.pos.length / 9, 0);

test("many small parts are drawn as few pieces, each where it stands", async () => {
  const blocks = Array.from({ length: 3000 }, (_, i) => `<item objectid="1" transform="0 1 0 -1 0 0 0 0 1 ${i % 60 * 3} ${Math.floor(i / 60) * 3} 0"/>`).join("");
  const found = await threemf(package3mf(`<resources><basematerials id="8"><base displaycolor="#C0392B"/></basematerials><object id="1" pid="8" pindex="0">${mesh(block([0, 0, 0], [1, 2, 1]))}</object></resources><build>${blocks}</build>`));
  const m = handed(found);
  assert.equal(count(m.full), 36000);
  assert.ok(m.full.length <= 3 && m.light.length <= 5, `${m.full.length} and ${m.light?.length} pieces`);
  for (const p of m.full) {
    assert.deepEqual([...p.paint.subarray(0, 4)], [0xc0, 0x39, 0x2b, 255]);
    for (let i = 0; i < p.pos.length; i++) assert.ok(p.pos[i] >= m.min[i % 3] - m.middle[i % 3] - 1e-3 && p.pos[i] <= m.max[i % 3] - m.middle[i % 3] + 1e-3);
    // turned with their part, normals still stand on the faces
    for (let t = 0; t < p.pos.length; t += 9 * 97) {
      const at = (k) => [0, 1, 2].map((d) => p.pos[t + k * 3 + d]), n = normal([at(0), at(1), at(2)]), l = Math.hypot(...n);
      assert.ok([0, 1, 2].reduce((sum, d) => sum + n[d] * p.nor[(t / 3) * 4 + d], 0) / l > 125);
    }
  }
});

// by its triangles alone, a plate would be a box under six finely made screws
test("a large plain part keeps its shape beside small fine ones", () => {
  const plate = stl(binary(ball([0, 0, 0], 100, 40))).parts[0], screw = stl(binary(ball([0, 0, 0], 5, 200))).parts[0], here = (x) => [1, 0, 0, 0, 1, 0, 0, 0, 1, x, 0, 0];
  const found = { parts: [plate, screw], placed: [{ part: 0, m: here(0) }, ...Array.from({ length: 6 }, (_, i) => ({ part: 1, m: here(120 + i * 12) }))], left: 0 };
  const g = gathered(found), l = light(g.welded, g.all);
  assert.equal(l.parts[0].pos.length, plate.soup.length);
  assert.ok(l.parts[1].pos.length / 9 > 100);
  assert.ok([...l.placed].reduce((n, k) => n + l.parts[g.all[k].part].pos.length / 9, 0) <= LIGHT.triangles * 1.3);
});

test("a large model has a light one of the same size and place, a small one none", () => {
  assert.equal(handed(stl(binary(block([0, 0, 0], [1, 1, 1])))).light, null);
  for (const faces of [ball([3, 4, 5], 10, 200), [...ball([0, 0, 0], 10, 150), ...block([20, 0, 0], [21, 1, 1])]]) {
    const m = handed(stl(binary(faces))), at = [0, 1, 2].map((k) => { let lo = Infinity, hi = -Infinity; for (const p of m.light) for (let i = k; i < p.pos.length; i += 3) { lo = Math.min(lo, p.pos[i]); hi = Math.max(hi, p.pos[i]); } return [lo, hi]; });
    assert.ok(count(m.light) > LIGHT.triangles / 4 && count(m.light) <= LIGHT.triangles * 2, `${count(m.light)}`);
    at.forEach(([lo, hi], k) => near([lo, hi], [m.min[k] - m.middle[k], m.max[k] - m.middle[k]], 0.4));
    assert.ok(Math.abs(m.light.reduce((n, p) => n + area(p.pos), 0) / m.full.reduce((n, p) => n + area(p.pos), 0) - 1) < 0.03);
  }
});

test("what is handed to the page is handed over once", () => {
  const m = ready(stl(binary(ball([0, 0, 0], 1, 40)))), here = m.placed[0];
  const pieces = drawing(m.parts, [here, here, here]);
  assert.equal(pieces.length, 3);
  assert.equal(memory([...pieces, ...pieces]).length, 3); // its corners, normals and edges
});

// a reader is given bytes and answers with a picture or a sentence: neither
// it nor anything it is made of can reach the network, the app, what the
// browser keeps, or code that is not here (app/core/src/audit.rs lists it)
const HERE = new URL("../../app/web/shared/preview/", import.meta.url);
const REACHES = /\b(fetch|fetchLater|XMLHttpRequest|WebSocket|WebSocketStream|WebTransport|EventSource|BroadcastChannel|MessageChannel|SharedWorker|Worker|importScripts|eval|Function|caches|indexedDB|navigator|location|globalThis|ipc|invoke|__TAURI\w*)\b|\bimport\s*(\(|\.)|(\.|["'`])\s*constructor\b|\bself\b(?!\.onmessage = )/;
function reaches(name, text, read = (n) => readFileSync(new URL(n, HERE), "utf8")) {
  const bad = [], seen = new Set();
  const look = (at, code) => {
    if (seen.has(at)) return;
    seen.add(at);
    const word = REACHES.exec(code);
    if (word) bad.push(`${at} uses ${word[0]}`);
    // every import and "export from", whatever names it brings; an import
    // written any other way is none of ours
    const from = [...code.matchAll(/\b(import\s*(?:[\w\s{},*$]*?\bfrom\s*)?|export\s*[\w\s{},*$]*?\bfrom\s*)(["'`])([^"'`]*)\2/g)];
    if (from.filter(([, how]) => how.startsWith("import")).length !== code.match(/\bimport\b/g)?.length && /\bimport\b/.test(code)) bad.push(`${at} imports in a way not known`);
    for (const [, , , from_] of from) {
      const to = new URL(from_, new URL(at, "file:///")).pathname.slice(1);
      if (!/^\.{1,2}\/[\w./-]+$/.test(from_) || !/^read\/[\w-]+\.js$/.test(to)) bad.push(`${at} imports ${from_}`);
      else look(to, read(to));
    }
  };
  look(name, text);
  return { bad, seen };
}

test("a reader reaches nothing but the files it is made of", () => {
  const readers = readdirSync(HERE).filter((n) => /worker\.js$/.test(n));
  assert.ok(readers.includes("solid-worker.js"));
  // no worker is started from a file that is not looked at here
  for (const n of readdirSync(HERE).filter((n) => n.endsWith(".js"))) {
    for (const [, from] of readFileSync(new URL(n, HERE), "utf8").matchAll(/new Worker\(([^)]*)/g)) assert.match(from, /^new URL\("\.\/([\w-]*worker\.js)", import\.meta\.url$/, n);
  }
  for (const n of readers) {
    const { bad, seen } = reaches(n, readFileSync(new URL(n, HERE), "utf8"));
    assert.deepEqual(bad, []);
    assert.ok(seen.size > 1, n);
  }
  const none = () => "";
  for (const code of ['fetch("/x");', "new XMLHttpRequest();", "new WebSocket(u);", "new EventSource(u);", 'importScripts("x");', 'await import("./read/stl.js");', 'eval("1");', 'new Function("1")();', "caches.open(1);", 'indexedDB.open("x");', "ipc.postMessage(1);", 'self["fe" + "tch"]();', "globalThis.x;", "(() => 1).constructor(\"1\")();", '(() => 1)["constructor"]("1")();', '1; import/**/"../../app.js";',
    'import "../../app.js";', 'import { a } from "./open.js";', 'import {\n  a,\n} from "../kit/dom.js";', 'export { a } from "./read/../open.js";', 'import a from "https://example.com/a.js";', "import a from '/kit/dom.js';"]) {
    assert.notDeepEqual(reaches("worker.js", code, none).bad, [], code);
  }
  // nor by a file it is made of
  assert.notDeepEqual(reaches("worker.js", 'import { a } from "./read/a.js";', () => "fetch(1);").bad, []);
  assert.notDeepEqual(reaches("worker.js", 'import { a } from "./read/a.js";', () => 'import "../open.js";').bad, []);
});

test("why a file can't be shown is never in the file's own words", async () => {
  // written out here, each of them: none is put together
  for (const n of readdirSync(HERE, { recursive: true }).filter((n) => /^read\/|worker\.js$/.test(n) && n.endsWith(".js"))) {
    for (const [, how] of readFileSync(new URL(n, HERE), "utf8").matchAll(/new Bad\(([^;]*?)\)(?=[;,)\s}])/g)) assert.match(how, /^(?:"[^"]*"|[A-Z_]+|why|this\.why|[\w.]+ \? (?:"[^"]*"|[A-Z_]+) : (?:"[^"]*"|[A-Z_]+))$/, `${n}: ${how}`);
  }
  const said = [], MARK = "Zq7Mark", noisy = console.error;
  globalThis.self = {};
  globalThis.postMessage = (what) => { if (what.is === "bad") said.push(what.why); };
  console.error = () => {};
  try {
    const whole = [`solid ${MARK}\nfacet ${MARK}`, `<svg xmlns="${MARK}"><${MARK}`, `<svg xmlns="http://www.w3.org/2000/svg"><foreignObject ${MARK}="1">${MARK}</foreignObject></svg>`, `(${MARK} "${MARK}`, `(kicad_sch (${MARK} (${MARK})`, `PK\x03\x04${MARK}`, `\x89PNG\r\n\x1a\n${MARK}`, MARK, ""];
    for (const n of readdirSync(HERE).filter((n) => /worker\.js$/.test(n))) {
      await import(new URL(`${n}?words`, HERE));
      for (const kind of ["stl", "3mf", "image", "svg", "csv", "tsv", "fg", "kicad_sch", "kicad_pcb", "kicad_sym", "kicad_mod", "docx", "odt", "xlsx", "ods", MARK]) for (const text of whole) await self.onmessage({ data: { kind, now: Uint8Array.from(Buffer.from(text, "latin1")).buffer } });
    }
  } finally { console.error = noisy; delete globalThis.self; delete globalThis.postMessage; }
  assert.ok(said.length > 50 && said.every((why) => /^[A-Z][^]*\.$/.test(why) && !why.includes(MARK)), [...new Set(said)].join("\n"));
});

test("a kind of file no reader is there for gets the plain sentence", async () => {
  const said = [];
  globalThis.self = {};
  globalThis.postMessage = (what) => said.push(what);
  try {
    for (const n of readdirSync(HERE).filter((n) => /worker\.js$/.test(n))) {
      said.length = 0;
      await import(new URL(n, HERE));
      for (const kind of ["pdf", "constructor", "toString", "__proto__", "hasOwnProperty", undefined]) await self.onmessage({ data: { kind, now: new ArrayBuffer(4) } });
      assert.deepEqual(said, Array(6).fill({ is: "bad", why: "This file can't be read." }), n);
    }
  } finally { delete globalThis.self; delete globalThis.postMessage; }
});
