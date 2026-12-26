// URDF and Collada as the viewer reads them (docs/design/previews.md): where
// each link stands, which files are asked for, and what damaged and hostile
// files do.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { collada } from "../../app/web/shared/preview/read/collada.js";
import { besides, urdf } from "../../app/web/shared/preview/read/urdf.js";
import { gathered } from "../../app/web/shared/preview/read/mesh.js";
import * as made from "./preview/robots.mjs";

const AT = "arm_parts/urdf/arm.urdf";
const FILES = { "arm_parts/meshes/arm.stl": made.arm(), "arm_parts/meshes/hand.dae": made.hand() };
const needs = (files, asked = []) => async (paths) => { asked.push(paths); const p = paths.find((x) => Object.hasOwn(files, x)); return p ? new Uint8Array(files[p]) : null; };
const read = (b, files = FILES, at = AT) => urdf(new Uint8Array(b), at, needs(files));
const text = (s) => new TextEncoder().encode(s);
const refused = async (f, why) => { try { await f(); } catch (e) { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return; } assert.fail("not refused"); };
function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const near = (a, b, by = 0.05) => { assert.equal(a.length, b.length); a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) <= by, `${a} is not ${b}`)); };
// the box of what is drawn of one link, or of all
const span = (r, name) => { const g = gathered({ parts: r.parts, placed: r.placed.filter((p) => !name || p.name === name) }); return [...g.min, ...g.max]; };
// what a closed shape holds, above nothing when its faces look out
const holds = (r, p) => { const s = r.parts[p.part].soup, { m } = p, at = (i) => [0, 1, 2].map((k) => s[i] * m[k] + s[i + 1] * m[3 + k] + s[i + 2] * m[6 + k] + m[9 + k]); let v = 0; for (let i = 0; i < s.length; i += 9) { const [a, b, c] = [at(i), at(i + 3), at(i + 6)]; v += a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0]); } return v / 6; };

test("each link stands where its joints put it", async () => {
  const r = await read(made.robot());
  assert.equal(r.left, 0);
  near(span(r, "foot"), [-100, -100, 0, 100, 100, 50]);
  near(span(r, "upper"), [-35, -35, 50, 35, 35, 285]);
  // bent by a quarter about y: what went up goes along x
  near(span(r, "lower"), [0, -15, 230, 150, 15, 270]);
  near(span(r, "hand"), [150, -20, 210, 230, 20, 290]);
  assert.deepEqual([...new Set(r.placed.map((p) => p.name))], ["foot", "upper", "lower", "hand"]);
  assert.deepEqual(r.placed.map((p) => String(p.shade)), ["102,107,115", "242,115,26", "null", "242,115,26", "null", "26,77,204", "26,77,204"].map((c) => (c === "null" ? "null" : c)));
});

test("every face looks out, of what is made here, mirrored or not", async () => {
  const r = await read(made.robot());
  const want = [Math.PI * 100 ** 2 * 50, 60 * 40 * 200, (4 / 3) * Math.PI * 35 ** 3, 40 * 30 * 150, 80 * 40 * 20, 10 * 20 * 60, 10 * 20 * 60];
  r.placed.forEach((p, i) => { const v = holds(r, p); assert.ok(Math.abs(v / want[i] - 1) < 0.02, `${i}: ${v}, not ${want[i]}`); });
  const m = await read(text('<robot name="m"><link name="a"><visual><geometry><mesh filename="a.stl" scale="1 -1 1"/></geometry></visual></link></robot>'), { "a.stl": made.arm() }, "a.urdf");
  assert.ok(holds(m, m.placed[0]) > 0);
});

test("a joint that can't be at nothing is in the middle of where it can be", async () => {
  // between 0.5 and 1.5: bent by one more
  const r = await read(made.robot({ lower: "0.5" })), [x0, , z0, x1, , z1] = span(r, "lower");
  const c = Math.cos(1), s = Math.sin(1);
  near([x0, z0, x1, z1], [-20 * s, 250 - 150 * s - 20 * c, 150 * c + 20 * s, 250 + 20 * c], 0.1);
  const slide = '<link name="a"><visual><geometry><box size="0.1 0.1 0.1"/></geometry></visual></link><link name="b"><visual><geometry><box size="0.1 0.1 0.1"/></geometry></visual></link><link name="c"><visual><geometry><box size="0.1 0.1 0.1"/></geometry></visual></link>'
    + '<joint name="one" type="prismatic"><parent link="a"/><child link="b"/><axis xyz="0 0 2"/><limit lower="0.2" upper="0.4"/></joint><joint name="two" type="prismatic"><parent link="a"/><child link="c"/><axis xyz="1 0 0"/><mimic joint="one" multiplier="-2" offset="0.1"/></joint>';
  const p = await read(text(`<robot name="s">${slide}</robot>`));
  near(span(p, "b"), [-50, -50, 250, 50, 50, 350]);
  near(span(p, "c"), [-550, -50, -50, -450, 50, 50]);
});

test("a mesh is looked for in its package and beside the file, never outside", () => {
  assert.deepEqual(besides("../meshes/a.stl", AT), ["arm_parts/meshes/a.stl"]);
  assert.deepEqual(besides("package://arm_parts/meshes/a.stl", AT).slice(0, 2), ["arm_parts/meshes/a.stl", "arm_parts/urdf/arm_parts/meshes/a.stl"]);
  assert.ok(besides("package://other/a.stl", AT).includes("other/a.stl"));
  // the repository is the package
  assert.ok(besides("package://arm_parts/meshes/a.stl", "urdf/arm.urdf").includes("meshes/a.stl"));
  for (const name of ["../../../a.stl", "/etc/passwd", "file:///etc/passwd", "https://example.org/a.stl", "package://x/../../../../../../a.stl", "a\\b.stl", ""]) assert.deepEqual(besides(name, AT), [], name);
  const deep = `${"d/".repeat(200)}a.urdf`;
  assert.ok(besides("package://x/a.stl", deep).length <= 12);
});

test("a file two links are made of is asked for once, and one that isn't there is counted", async () => {
  const two = '<robot name="t"><link name="a"><visual><geometry><mesh filename="a.stl"/></geometry></visual><visual><geometry><mesh filename="./a.stl" scale="2 2 2"/></geometry></visual><visual><geometry><mesh filename="gone.stl"/></geometry></visual><visual><geometry><mesh filename="a.step"/></geometry></visual></link></robot>';
  const asked = [], r = await urdf(text(two), "a.urdf", needs({ "a.stl": made.arm() }, asked));
  assert.deepEqual(asked, [["a.stl"], ["gone.stl"]]);
  assert.equal(r.placed.length, 2);
  assert.equal(r.left, 2);
  // what it bumps into, where what is seen of it can't be
  const c = await read(text('<robot name="t"><link name="a"><visual><geometry><mesh filename="gone.stl"/></geometry></visual><collision><geometry><box size="0.1 0.1 0.1"/></geometry></collision></link></robot>'));
  assert.equal(c.left, 0);
  near(span(c), [-50, -50, -50, 50, 50, 50]);
  await refused(() => read(made.robot().toString().replace(/<(cylinder|sphere|box) [^>]*>/g, "") && text('<robot name="t"><link name="a"><visual><geometry><mesh filename="gone.stl"/></geometry></visual></link></robot>')), /aren't in this repository/);
});

test("what is no robot, or goes round, is refused", async () => {
  await refused(() => read(text("<svg/>")), /not a URDF/);
  await refused(() => read(text("")), /not a URDF/);
  await refused(() => read(text('<robot name="x"/>')), /no links/);
  await refused(() => read(text('<robot name="x" xmlns:xacro="x"><xacro:include filename="y"/></robot>')), /xacro/);
  const l = (n) => `<link name="${n}"><visual><geometry><sphere radius="1"/></geometry></visual></link>`, j = (a, b) => `<joint name="${a}${b}" type="fixed"><parent link="${a}"/><child link="${b}"/></joint>`;
  await refused(() => read(text(`<robot>${l("a")}${l("b")}${l("c")}${j("a", "b")}${j("b", "a")}</robot>`)), /damaged/);
  await refused(() => read(text(`<robot>${l("a")}${l("b")}${j("c", "b")}</robot>`)), /damaged/);
  await refused(() => read(text(`<robot>${l("a")}${l("a")}</robot>`)), /damaged/);
  await refused(async () => collada(text("<svg/>")), /not a Collada/);
  await refused(async () => collada(new Uint8Array(made.hand({ p: "99 0 0 0 1 0" }))), /damaged/);
});

test("small files that ask for too much end soon", async () => {
  const link = (n, inner) => `<link name="${n}">${inner}</link>`, mesh = (f, s = "1 1 1") => `<visual><geometry><mesh filename="${f}" scale="${s}"/></geometry></visual>`;
  const large = Buffer.alloc(84 + 50 * 200_000, 1); large.writeUInt32LE(200_000, 80);
  // nodes in nodes, each twice what is in it
  const nodes = Array.from({ length: 40 }, (_, i) => `<node id="n${i}"><instance_node url="#n${i + 1}"/><instance_node url="#n${i + 1}"/></node>`).join("");
  const all = {
    "one mesh at every size": [text(`<robot>${link("a", Array.from({ length: 3000 }, (_, i) => mesh("a.stl", `1 1 ${i + 1}`)).join(""))}</robot>`), { "a.stl": large }],
    "one mesh again and again": [text(`<robot>${link("a", mesh("a.stl").repeat(15_000))}</robot>`), { "a.stl": large }],
    "more files than there may be": [text(`<robot>${link("a", Array.from({ length: 5000 }, (_, i) => mesh(`${i}.stl`)).join(""))}</robot>`), {}],
    "more shapes than there may be": [text(`<robot>${link("a", '<visual><geometry><sphere radius="1"/></geometry></visual>'.repeat(30_000))}</robot>`), {}],
    "nodes in nodes": [text(`<robot>${link("a", mesh("a.dae"))}</robot>`), { "a.dae": made.hand({ node: `${nodes}` }) }],
  };
  for (const [name, [b, files]] of Object.entries(all)) {
    const began = performance.now();
    // drawn as far as it goes, or refused: soon, either way
    try { gathered(await read(b, files, "x.urdf")); } catch (e) { assert.ok(e instanceof Bad, `${name}: ${e.stack}`); }
    assert.ok(performance.now() - began < 8000, `${name}: ${performance.now() - began}`);
  }
  // joints that follow each other round
  const r = '<robot><link name="a"><visual><geometry><sphere radius="1"/></geometry></visual></link><link name="b"/><joint name="x" type="revolute"><parent link="a"/><child link="b"/><mimic joint="x" multiplier="1e300"/></joint></robot>';
  try { await read(text(r)); } catch (e) { assert.ok(e instanceof Bad, e.stack); }
});

test("spoiled files are drawn or refused, and nothing else", async () => {
  const roll = dice(11), letters = "0123456789<>/=\"' .-exyzrobtlinkjac#:";
  const spoil = (b, n) => { let s = b.toString().split(""); for (let k = 0; k <= n % 6; k++) s[Math.floor(roll() * s.length)] = letters[Math.floor(roll() * letters.length)]; if (n % 7 === 0) s.length = Math.floor(roll() * s.length); return Buffer.from(s.join("")); };
  for (let n = 0; n < 1500; n++) {
    const b = spoil(made.robot(), n), h = spoil(made.hand(), n);
    try { gathered(await read(b)); } catch (e) { assert.ok(e instanceof Bad, `${e.stack}\n${b}`); }
    try { gathered(collada(new Uint8Array(h))); } catch (e) { assert.ok(e instanceof Bad, `${e.stack}\n${h}`); }
  }
});
