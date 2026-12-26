// Gerber, Excellon, DXF and DWG as the viewers read them (docs/design/previews.md):
// where things stand, and what damaged and hostile files do.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { gerber } from "../../app/web/shared/preview/read/gerber.js";
import { drill } from "../../app/web/shared/preview/read/drill.js";
import { dwg } from "../../app/web/shared/preview/read/dwg.js";
import { dxf } from "../../app/web/shared/preview/read/dxf.js";
import { AREA, HOLE, LINE } from "../../app/web/shared/preview/read/plan.js";
import { told } from "../../app/web/shared/preview/read/told.js";
import * as dwgs from "./preview/dwgs.mjs";
import * as made from "./preview/boards.mjs";
import { taken, worked } from "./preview/soon.mjs";

const { at, gbr, pairs, drawing } = made;
const refused = (f, why) => assert.throws(f, (e) => { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return true; });
function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const shapes = (plan, name = plan.layers[0].name) => { const l = plan.byName.get(name), out = []; for (let i = 0; i < (l?.from.n ?? 0); i++) out.push({ kind: l.kind.a[i], width: l.width.a[i], colour: plan.tints[l.tint.a[i]] || l.colour, pts: [...l.pts.a.subarray(l.from.a[i], i + 1 < l.from.n ? l.from.a[i + 1] : l.pts.n)] }); return out; };
const near = (a, b, by = 0.02) => { assert.equal(a.length, b.length); a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) <= by, `${a} is not ${b}`)); };
const WIPED = "#001023";
// how much of a mm² is drawn there: the last shape over a point says
const covered = (list, x, y) => {
  const inside = (r) => { let is = false; for (let i = 0, j = r.length - 2; i < r.length; j = i, i += 2) if (r[i + 1] > y !== r[j + 1] > y && x < ((r[j] - r[i]) * (y - r[i + 1])) / (r[j + 1] - r[i + 1]) + r[i]) is = !is; return is; };
  let on = false;
  for (let i = 0; i < list.length; i++) {
    const s = list[i];
    if (s.kind === LINE) { for (let k = 0; k < Math.max(2, s.pts.length - 2); k += 2) { const [ax, ay, bx = ax, by = ay] = s.pts.slice(k, k + 4), l = (bx - ax) ** 2 + (by - ay) ** 2, t = l ? Math.min(1, Math.max(0, ((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / l)) : 0; if (Math.hypot(ax + (bx - ax) * t - x, ay + (by - ay) * t - y) <= s.width / 2) on = s.colour !== WIPED; } } else if (s.kind === AREA) { let is = inside(s.pts); for (let k = i + 1; list[k]?.kind === HOLE; k++) if (inside(list[k].pts)) is = !is; if (is) on = s.colour !== WIPED; }
  }
  return on;
};

test("copper is where a Gerber file puts it, and gone where it wipes it", () => {
  const { plan } = gerber(made.copper()), all = shapes(plan);
  near(plan.box, [1, -29, 59, -1]);
  assert.equal(plan.layers[0].colour, "#c83434");
  for (const [x, y, is] of [[2, 2, true], [20, 25, false], [8, 6, true], [8, 6.5, false], [24.4, 6, true], [24, 6, false], [50, 15, true], [50, 9.25, false], [50, 8, false], [51, 8, true], [50 + Math.SQRT1_2, 8 + Math.SQRT1_2, false], [20, 13, true], [35, 20, true], [27, 20, true], [31, 20, false]]) assert.equal(covered(all, x, -y), is, `${x}, ${y}`);
});

test("a Gerber file's numbers, units and old ways of saying things", () => {
  const one = (body, head) => gerber(gbr(body, head)).plan.box;
  // inches, zeros after the number left out, a point after all
  near(one("%ADD10C,0.1*%\nD10*\nX01Y02D03*", "%FSTAX24Y24*%\n%MOIN*%\n"), [25.4 - 1.27, -50.8 - 1.27, 25.4 + 1.27, -50.8 + 1.27]);
  near(one("%ADD10C,1*%\nD10*\nX1.5Y2.5D03*"), [1, -3, 2, -2]);
  // G54 before a tool, G70 for inches, one step after another, the last way kept
  near(one("%ADD10C,0.1*%\nG54D10*\nX10000Y0D03*\n", "%FSLAX24Y24*%\nG70*\n%MOIN*%\n"), [24.13, -1.27, 26.67, 1.27]);
  near(one("%ADD10C,1*%\nD10*\nG91*\nX1000000Y0D02*\nX1000000D01*\nX1000000*"), [0.5, -0.5, 3.5, 0.5]);
  refused(() => one("%IPNEG*%"), /old kind/);
});

test("an arc goes the way it says, by a quarter or by the whole", () => {
  const box = (s) => gerber(gbr(`%ADD10C,0.000001*%\nD10*\n${at(5, 0, 2)}\n${s}`)).plan.box;
  near(box(`G75*\nG03*\nX0Y5000000I-5000000J0D01*`), [0, -5, 5, 0]);
  near(box(`G75*\nG02*\nX0Y5000000I-5000000J0D01*`), [-5, -5, 5, 5]);
  near(box(`G74*\nG03*\nX0Y5000000I5000000J0D01*`), [0, -5, 5, 0]);
  near(box(`G75*\nG03*\nX5000000Y0I-5000000J0D01*`), [-5, -5, 5, 5]);
});

test("a tool that isn't round leaves its own shape behind it", () => {
  const all = shapes(gerber(gbr(`%ADD10R,2X1*%\nD10*\n${at(0, 0, 2)}\n${at(4, 4, 1)}`)).plan);
  for (const [x, y, is] of [[2, 2, true], [0.9, -0.4, true], [-0.9, 0.4, true], [4.9, 4.4, true], [0, 2, false], [-0.9, 0.7, false]]) assert.equal(covered(all, x, -y), is, `${x}, ${y}`);
});

test("macros, blocks and repeats are put together", () => {
  const macro = shapes(gerber(gbr("%AMBOX*\n0 a comment*\n$3=$1x0.5*\n21,1,$1,$2,0,0,90*\n1,0,$3,0,0*%\n%ADD11BOX,3X2*%\nD11*\nX0Y0D03*")).plan);
  for (const [x, y, is] of [[0, 1.4, true], [1.4, 0, false], [0, 0, false], [0.7, 1.2, true]]) assert.equal(covered(macro, x, -y), is, `${x}, ${y}`);
  const repeat = gerber(gbr("%ADD10C,1*%\n%SRX3Y2I5J4*%\nD10*\nX0Y0D03*\n%SR*%")).plan;
  assert.equal(shapes(repeat).length, 6);
  near(repeat.box, [-0.5, -4.5, 10.5, 0.5]);
  // turned by 90, two dots beside each other stand over each other
  near(gerber(gbr(`%ADD10C,1*%\n%ABD20*%\nD10*\nX0Y0D03*\nX2000000Y0D03*\n%AB*%\nD20*\n%LR90*%\n${at(10, 10, 3)}`)).plan.box, [9.5, -12.5, 10.5, -9.5]);
});

test("holes by their tools, slots and what is milled", () => {
  const { plan, layers } = drill(made.holes());
  assert.deepEqual(layers.map((l) => l.label), ["0.6 mm, 2", "1 mm, 1", "3.2 mm, 2"]);
  near(plan.box, [2.4, -27.6, 57.6, -2.4]);
  near(shapes(plan, "1.0000")[0].pts, [24, -18, 27, -18]);
  const text = (s) => new TextEncoder().encode(s);
  // inches without a point, a row of the same
  near(drill(text("M48\nINCH,TZ\nT1C0.0400\n%\nT1\nX010000Y005000\nR3X001000\nM30\n")).plan.box, [24.892, -13.208, 33.528, -12.192]);
  near(drill(text("M48\nMETRIC,LZ,000.000\nT1C1.0\n%\nT1\nX01Y002\nM30\n")).plan.box, [9.5, -2.5, 10.5, -1.5]);
  // down, along, round, up; what is moved over isn't cut
  const milled = drill(text("M48\nMETRIC\nT1C1.0\n%\nT1\nG00X0.0Y0.0\nM15\nG01X10.0Y0.0\nG03X10.0Y4.0A2.0\nM16\nG00X50.0Y50.0\nM30\n")).plan;
  assert.equal(shapes(milled).length, 2);
  near(milled.box, [-0.5, -4.5, 12.5, 0.5]);
});

test("a drawing's lines, bends, blocks and layers", () => {
  const { plan, layers, unit } = dxf(made.plate());
  assert.equal(unit, "mm");
  assert.deepEqual(layers.map((l) => [l.name, l.off]), [["CENTRE", false], ["HATCH", false], ["HIDDEN", true], ["NOTES", false], ["OUTLINE", false]]);
  const outline = shapes(plan, "OUTLINE");
  // the corner's bend is a quarter of a circle of 8
  const p = outline[0].pts, mid = [92 + 8 * Math.SQRT1_2, -(8 - 8 * Math.SQRT1_2)];
  assert.ok(p.some((_, i) => i % 2 === 0 && Math.hypot(p[i] - mid[0], p[i + 1] - mid[1]) < 0.3));
  // a bolt in its use's colour where the block says so, else its layer's
  assert.deepEqual(outline.filter((s) => s.pts.length === 14).map((s) => s.colour), ["#ff0000", "#00ffff", "#ff00ff", "#ff8000"]);
  // a centre line in dashes, the hatching inside the ring only
  assert.ok(shapes(plan, "CENTRE").length > 15);
  const hatch = shapes(plan, "HATCH");
  assert.ok(hatch.length > 18);
  for (const s of hatch) for (let i = 0; i < s.pts.length; i += 2) { const r = Math.hypot(s.pts[i] - 50, s.pts[i + 1] + 30); assert.ok(r < 15.05 && r > 7.95, `${r}`); }
  assert.ok(hatch.every((s) => { const r = Math.hypot((s.pts[0] + s.pts[2]) / 2 - 50, (s.pts[1] + s.pts[3]) / 2 + 30); return r > 7.9; }));
  // what stands on the paper isn't part of the drawing
  assert.ok(plan.box[2] < 130);
});

test("a drawing in other units, turned over, or of a whole country", () => {
  const line = pairs(0, "LINE", 8, 0, 10, 0, 20, 0, 11, 1, 21, 0);
  near(dxf(drawing({ head: pairs(9, "$INSUNITS", 70, 1), items: line })).plan.box, [0, 0, 25.4, 0]);
  assert.equal(dxf(drawing({ head: "", items: line })).unit, "");
  // an arc whose axis points away is seen from behind
  near(dxf(drawing({ items: pairs(0, "ARC", 8, 0, 10, 10, 20, 0, 40, 2, 50, 0, 51, 90, 210, 0, 220, 0, 230, -1) })).plan.box, [-12, -2, -10, 0]);
  const far = dxf(drawing({ head: pairs(9, "$INSUNITS", 70, 6, 9, "$EXTMIN", 10, 500000, 20, 5600000, 9, "$EXTMAX", 10, 510000, 20, 5610000), items: pairs(0, "LINE", 8, 0, 10, 500000, 20, 5600000, 11, 510000, 21, 5610000) }));
  assert.equal(far.unit, "m");
  near([far.plan.box[2] - far.plan.box[0], far.plan.box[3] - far.plan.box[1]], [10000, 10000]);
});

const ofDwg = (what) => dwg(new Uint8Array(what));
test("a DWG drawing as the app worked it out", () => {
  const r = ofDwg(dwgs.house()), { plan } = r;
  assert.deepEqual([r.unit, plan.left, plan.box[2] - plan.box[0], plan.box[3] - plan.box[1]], ["mm", 1, 5000, 4000]);
  // near nought, whole millions taken off, and up is up
  assert.ok(plan.box.every((v) => Math.abs(v) < 2e6), `${plan.box}`);
  assert.deepEqual(r.layers.map((l) => [l.name, l.off]), [["Doors", false], ["Hidden", true], ["Walls", false]]);
  const walls = shapes(plan, "Walls"), doors = shapes(plan, "Doors");
  assert.deepEqual(walls.map((s) => [s.kind, s.pts.length]), [[LINE, 10], [AREA, 8], [HOLE, 8]]);
  assert.ok(doors[0].pts[1] > doors[0].pts[3], "a door opens upwards");
  // two dashes, not the gap between them, in their own colour
  assert.deepEqual(doors.slice(2).map((s) => [s.pts[2] - s.pts[0], s.colour]), [[200, "#00c850"], [200, "#00c850"]]);
  // of what is one entity, one item
  assert.equal(plan.items.length, 5);
  assert.deepEqual([[25.4, "mm", 127000], [0, "", 5000], [10_000, "m", 50_000]].map(([mm, unit, wide]) => { const o = ofDwg(dwgs.house({ mm, far: [0, 0] })); assert.ok(Math.abs(o.plan.box[2] - o.plan.box[0] - wide) < 0.01, `${mm}`); return o.unit === unit; }), [true, true, true]);
});

test("what changed in a DWG drawing is told by its entities", () => {
  const p = (o) => ofDwg(dwgs.house(o)).plan, sum = (l) => l.reduce((x, y) => x + y, 0);
  assert.deepEqual(told(p(), p({ door: 1100 })).map(sum), [2, 2]);
  assert.deepEqual(told(p(), p()).map(sum), [0, 0]);
});

test("what the app's reader of DWG says is not believed", () => {
  const one = (o) => dwgs.written({ layers: [["0", [1, 2, 3]]], items: [[1, 0, [1, 2, 3], dwgs.LINE, [[0, 0, 1, 1]]]], ...o }), whole = one();
  assert.equal(ofDwg(whole).layers.length, 1);
  for (const n of [0, 4, 11, 20, 40, whole.length - 1]) refused(() => ofDwg(whole.subarray(0, n)), /can't be read/);
  refused(() => ofDwg(Buffer.concat([whole, Buffer.from([0])])));
  refused(() => ofDwg(one({ items: [[1, 7, [0, 0, 0], 0, [[0, 0]]]] })));
  refused(() => ofDwg(one({ items: [[1, 0, [0, 0, 0], 9, [[0, 0]]]] })));
  refused(() => ofDwg(one({ items: [[1, 0, [0, 0, 0], 0, [[NaN, 0]]]] })));
  // drawn, though there is nothing to a line of no points
  assert.equal(ofDwg(one({ items: [[1, 0, [0, 0, 0], 0, [[]]], [2, 0, [0, 0, 0], 2, []]] })).layers.length, 0);
  const roll = dice(9), house = dwgs.house();
  for (let n = 0; n < 4000; n++) {
    const b = Buffer.from(house);
    for (let k = 0; k <= n % 4; k++) b[Math.floor(roll() * b.length)] = Math.floor(roll() * 256);
    try { ofDwg(b); } catch (e) { assert.ok(e instanceof Bad, e.stack); }
  }
});

test("curves through their points", () => {
  const spline = pairs(0, "SPLINE", 8, 0, 70, 8, 71, 3, 72, 8, 73, 4) + [0, 0, 0, 0, 1, 1, 1, 1].map((k) => pairs(40, k)).join("") + [[0, 0], [0, 10], [10, 10], [10, 0]].map(([x, y]) => pairs(10, x, 20, y)).join("");
  const p = shapes(dxf(drawing({ items: spline })).plan)[0].pts;
  near(p.slice(0, 2), [0, 0]); near(p.slice(-2), [10, 0]);
  assert.ok(p.some((_, i) => i % 2 === 0 && Math.hypot(p[i] - 5, p[i + 1] + 7.5) < 0.05));
  near(dxf(drawing({ items: pairs(0, "ELLIPSE", 8, 0, 10, 0, 20, 0, 11, 10, 21, 0, 40, 0.5, 41, 0, 42, Math.PI / 2) })).plan.box, [0, -5, 10, 0]);
});

test("what changed in each is told", () => {
  const gone = (a, b) => told(a.plan, b.plan).map((l) => l.reduce((x, y) => x + y, 0));
  assert.deepEqual(gone(gerber(made.copper()), gerber(made.copper("G04 none*"))), [1, 0]);
  assert.deepEqual(gone(dxf(made.plate()), dxf(made.plate(pairs(0, "CIRCLE", 8, 0, 10, 5, 20, 5, 40, 1)))), [0, 1]);
  assert.deepEqual(gone(dxf(made.plate()), dxf(made.plate())), [0, 0]);
});

test("files that are not what their name says are refused", () => {
  const text = (s) => new TextEncoder().encode(s);
  for (const f of [gerber, drill, dxf]) for (const s of ["", "\n\n", "hello there\nthis is a text *\n", "ISO-10303-21;\nHEADER;\n", "\0\0\0\0", "{}"]) refused(() => f(text(s)));
  // a layer without anything on it, or a board without holes, is one all the same
  assert.equal(gerber(text("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nM02*\n")).plan.layers.every((l) => !l.from.n), true);
  assert.equal(drill(text("M48\nMETRIC\n%\nG90\nM30\n")).plan.layers.every((l) => !l.from.n), true);
  refused(() => dxf(text("AutoCAD Binary DXF\r\n\u001a\0")), /binary/);
  refused(() => gerber(gbr("%ADD10C,1*%\nD10*\nQ1*")));
});

// small files that would draw without end: each limit is for the whole file
test("small files that ask for too much end soon", () => {
  const nest = (n, inner) => { let s = `%ADD10C,1*%\n%ABD20*%\n${inner}%AB*%\n`; for (let i = 21; i < n; i++) s += `%ABD${i}*%\nD${i - 1}*\n${"X0Y0D03*\n".repeat(20)}%AB*%\n`; return gbr(`${s}D${n - 1}*\nX0Y0D03*`); };
  const blocks = (body) => drawing({ blocks: Array.from({ length: 30 }, (_, i) => pairs(0, "BLOCK", 2, `B${i}`) + pairs(0, "INSERT", 2, `B${i + 1}`).repeat(20) + pairs(0, "ENDBLK")).join(""), items: body });
  const triangle = pairs(0, "HATCH", 8, 0, 91, 1, 92, 2, 72, 0, 73, 1, 93, 3, 10, 0, 20, 0, 10, 1e6, 20, 0, 10, 0, 20, 1e6);
  const all = {
    "blocks in blocks": () => gerber(nest(60, "D10*\nX0Y0D03*\n")), "empty blocks in blocks": () => gerber(nest(60, "")),
    "a repeat": () => gerber(gbr("%ADD10C,1*%\n%SRX999999Y999999I5J4*%\nD10*\nX0Y0D03*\n%SR*%")),
    "brackets": () => gerber(gbr(`%AMA*\n1,1,${"(".repeat(50_000)}1*%\n%ADD10A*%`)),
    "uses in uses": () => dxf(blocks(pairs(0, "INSERT", 2, "B0"))),
    "a grid of uses": () => dxf(drawing({ blocks: pairs(0, "BLOCK", 2, "A", 0, "ENDBLK"), items: pairs(0, "INSERT", 2, "A", 70, 32767, 71, 32767) })),
    "a hatch as fine as dust": () => dxf(drawing({ items: triangle + pairs(78, 1, 53, 0, 43, 0, 44, 0, 45, 0, 46, 0.00001, 79, 0) })),
  };
  for (const [name, f] of Object.entries(all)) { const ms = worked(); refused(f); assert.ok(ms() < 8000, name); }
  // blocks and repeats are counted before any of it is drawn, in each other too
  const inside = gbr("%ADD10C,1*%\n%ABD20*%\n%SRX3000Y3000I5J4*%\nD10*\nX0Y0D03*\n%SR*%\n%AB*%\nD20*\nX0Y0D03*");
  for (const f of [all["blocks in blocks"], all["empty blocks in blocks"], all["a repeat"], () => gerber(inside)]) assert.ok(taken(() => refused(f, /more in it/)) < 10_000);
  // a block that uses itself is left out where it would go on
  assert.ok(dxf(drawing({ blocks: pairs(0, "BLOCK", 2, "A", 0, "INSERT", 2, "A", 0, "LINE", 11, 5, 0, "ENDBLK"), items: pairs(0, "INSERT", 2, "A") })).plan.left > 0);
});

test("spoiled files are drawn or refused, and nothing else", () => {
  const roll = dice(7), pick = (list) => list[Math.floor(roll() * list.length)];
  const letters = "0123456789XYIJDGMR*%$,.-(/;\nT", values = ["0", "-1", "1e300", "99999999", "INSERT", "BOLT", "", "10", "nan", "\\", "42", "HATCH", "0.0000001"];
  const text = (b) => new TextDecoder().decode(b);
  for (const [f, whole, by] of [[gerber, text(made.copper()), ""], [drill, text(made.holes()), ""], [dxf, text(made.plate()), "\n"]]) {
    for (let n = 0; n < 1500; n++) {
      const s = whole.split(by);
      for (let k = 0; k <= n % 5; k++) s[Math.floor(roll() * s.length)] = by ? pick(values) : pick(letters);
      if (n % 7 === 0) s.length = Math.floor(roll() * s.length);
      try { f(new TextEncoder().encode(s.join(by))); } catch (e) { assert.ok(e instanceof Bad, `${e.stack}\n${s.join(by).slice(0, 2000)}`); }
    }
  }
});
