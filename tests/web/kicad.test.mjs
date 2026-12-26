// KiCad's files as the viewers read them (docs/design/previews.md): where
// things stand, and what damaged and hostile files do.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { sexp } from "../../app/web/shared/preview/read/sexp.js";
import { board } from "../../app/web/shared/preview/read/board.js";
import { schematic, symbols } from "../../app/web/shared/preview/read/schematic.js";
import { AREA, Plan, dashed, extent } from "../../app/web/shared/preview/read/plan.js";
import { told } from "../../app/web/shared/preview/read/told.js";
import { glyph } from "../../app/web/shared/preview/read/strokes.js";
import * as made from "./preview/kicad.mjs";

const refused = (f, why) => assert.throws(f, (e) => { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return true; });
function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; }; }
// every shape on a layer: its kind, points, width and colour
const shapes = (plan, name) => { const l = plan.byName.get(name), out = []; for (let i = 0; i < (l?.from.n ?? 0); i++) out.push({ kind: l.kind.a[i], width: l.width.a[i], colour: plan.tints[l.tint.a[i]] || l.colour, pts: [...l.pts.a.subarray(l.from.a[i], i + 1 < l.from.n ? l.from.a[i + 1] : l.pts.n)] }); return out; };
const box = (s) => { const x = s.flatMap((v) => v.pts.filter((_, i) => i % 2 === 0)), y = s.flatMap((v) => v.pts.filter((_, i) => i % 2)); return [Math.min(...x), Math.min(...y), Math.max(...x), Math.max(...y)]; };
const near = (a, b, by = 0.02) => { assert.equal(a.length, b.length); a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) <= by, `${a} is not ${b}`)); };
const has = (list, ...at) => list.some((s) => { for (let i = 0; i + 3 < s.pts.length; i += 2) { const v = s.pts.slice(i, i + 4); if (at.every((w, k) => Math.abs(w - v[k]) < 0.01) || [2, 3, 0, 1].every((j, k) => Math.abs(at[j] - v[k]) < 0.01)) return true; } return false; });

test("a sheet's symbols stand as they are turned and mirrored", () => {
  const { plan, sheets, page, count } = schematic(made.sheet());
  const lines = shapes(plan, "lines");
  // pin 1, from where a wire takes hold to the body: as placed, turned by 90, mirrored
  assert.ok(has(lines, 87.3, 92.38, 92.38, 92.38));
  assert.ok(has(lines, 142.38, 112.7, 142.38, 107.62));
  assert.ok(has(lines, 212.7, 92.38, 207.62, 92.38));
  // pin 5 comes in from above
  assert.ok(has(lines, 100, 84.76, 100, 89.84));
  assert.ok(has(shapes(plan, "wires"), 40, 60, 80, 60));
  near(box(shapes(plan, "dots")), [59.543, 59.543, 60.457, 60.457]);
  assert.deepEqual(sheets.map((s) => [s.name, s.file, s.box.join()]), [["power", "sub/power.kicad_sch", "200,40,230,60"]]);
  assert.equal(count, 3);
  assert.equal(page[0], 297.0022);
  assert.equal(plan.left, 0);
});

test("a board's copper, holes and layers are where the file says", () => {
  const { plan, layers, cut } = board(made.board());
  near(cut, [10, 10, 50, 40]);
  assert.deepEqual(layers.map((l) => l.label), ["Edge.Cuts", "F.Courtyard", "F.Silkscreen", "F.Cu", "F.Mask", "In1.Cu", "Under", "B.Silkscreen", "B.Mask"]);
  const top = shapes(plan, "F.Cu"), pads = shapes(plan, "pads"), holes = shapes(plan, "holes");
  // pad 1 of the part that lies, and of the one that is turned by 90
  near(box(top.filter((s) => s.kind === AREA).slice(0, 1)), [18, 19.2, 19, 20.8]);
  near(box(top.filter((s) => s.kind === AREA).slice(1, 2)), [29.2, 26, 30.8, 27]);
  near(box(pads.slice(0, 1)), [20.9, 19, 22.1, 21]);
  near(box(holes.slice(0, 1)), [21.2, 19.4, 21.8, 20.6]);
  assert.ok(has(top, 18.5, 20, 18.5, 32));
  near(box(shapes(plan, "In1.Cu zones")), [11, 11, 49, 39]);
  near(box(shapes(plan, "vias")), [18.1, 31.6, 18.9, 32.4]);
  // the arc goes round by its middle
  near([box(shapes(plan, "B.Cu"))[2]], [43]);
  // a mask is open wider than its pad
  assert.ok(Math.abs(shapes(plan, "F.Mask")[0].width - 0.1) < 1e-6);
});

test("a pad's name goes with its copper", () => {
  const { plan } = board(made.board()), of = (n) => [shapes(plan, n).length > 0, plan.byName.get(n)?.of.join()];
  assert.deepEqual(of("words front"), [true, "F.Cu"]);
  assert.deepEqual(of("words"), [true, "F.Cu,In1.Cu,B.Cu"]);
});

test("a net named by number or by name, a layer by its old name or its new one", () => {
  const a = board(made.board()), b = board(Buffer.from(String(made.board()).replace(/\(net (\d) "([^"]+)"\)\)/g, '(net "$2"))').replaceAll('"F.SilkS")', '"F.Silkscreen")')));
  assert.deepEqual(a.plan.items, b.plan.items);
});

// as KiCad 9 writes every pad with teardrops
test("a bracket KiCad itself leaves out is no damage, any other is", () => {
  const drops = "(teardrops (best_length_ratio 0.5) (curved_edges no)filter_ratio 0.9) (enabled yes))", at = "(gr_line (start 0 0) (end 9 0) (layer \"F.SilkS\") (width 0.1) ";
  const plain = board(made.board(`${at})`)), so = board(made.board(`${at}${drops})`));
  assert.deepEqual(so.plan.items, plain.plan.items);
  for (const s of ["(teardrops filter_ratio 0.9) (enabled yes))", "(other (curved_edges no)filter_ratio 0.9) (enabled yes))", "(teardrops (curved_edges no)max_width 2) (enabled yes))"]) refused(() => board(made.board(`${at}${s})`)));
});

test("characters KiCad writes out in a name are shown as what they are", () => {
  const word = (s) => shapes(board(made.board(`(gr_text "${s}" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.1))))`, "")).plan, "F.SilkS").map((v) => v.pts);
  assert.deepEqual(word("A{slash}B"), word("A/B"));
  assert.deepEqual(word("~{A{slash}B}"), word("~{A/B}"));
  assert.notDeepEqual(word("{none}"), word("none"));
  assert.notDeepEqual(word("~{bar}"), word("|"));
  assert.deepEqual(extent("A{slash}B", [1, 1]), extent("A/B", [1, 1]));
});

test("a text stands on its line, by its side, and never upside down on a part", () => {
  const word = (more) => shapes(board(made.board(`(gr_text "H" (at 0 0 ${more})`, "")).plan, "F.SilkS").slice(-3), say = (turn, how) => `${turn}) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.1)) ${how})`;
  const at = (turn, how) => box(word(say(turn, how)));
  // as KiCad sets the same: the line 0.13 above a bottom, 0.46 under a middle
  near(at(0, "(justify left bottom)"), [0.3, -1.13, 0.88, -0.13], 0.06);
  near(at(0, ""), [-0.29, -0.54, 0.29, 0.46], 0.06);
  near(at(0, "(justify left top)"), [0.3, 0.04, 0.88, 1.04], 0.06);
  near(at(90, "(justify left bottom)"), [-1.13, -0.88, -0.13, -0.3], 0.06);
  near(at(0, "(justify left bottom mirror)"), [-0.88, -1.13, -0.3, -0.13], 0.06);
  const ref = (turn) => box(shapes(board(made.board("", made.part(20, 20, turn))).plan, "F.SilkS").slice(0, 3));
  const up = ref(0), over = ref(180);
  assert.ok(Math.abs(over[2] - over[0] - (up[2] - up[0])) < 1e-6 && over[1] > 21);
});

test("every letter of a keyboard has strokes, accents stand over theirs, others keep a place", () => {
  for (let c = 33; c < 127; c++) { const g = glyph(String.fromCharCode(c)); assert.ok(g.on > 0.3 && g.strokes.length && g.strokes.flat().every(Number.isFinite), String.fromCharCode(c)); }
  assert.ok(glyph("Ü").strokes.length > glyph("U").strokes.length);
  assert.equal(glyph("漢"), null);
  for (const c of ["constructor", "__proto__", "\u0301"]) assert.equal(glyph(c), null);
  assert.ok(extent("漢字", [1, 1])[0] > 2);
});

test("what changed is told by item, in whatever order the file has them", () => {
  const items = (b) => [...board(b).plan.items].sort((x, y) => x - y);
  assert.deepEqual(items(made.board("", made.part(20, 20, 0) + made.part(30, 25, 90, "R2"))), items(made.board("", made.part(30, 25, 90, "R2") + made.part(20, 20, 0))));
  const a = schematic(made.sheet()).plan.items, b = schematic(made.sheet(made.placed(40, 60, 130, 0, "U9"))).plan.items;
  assert.equal(b.filter((i) => !a.includes(i)).length, 1);
});

test("nothing is called the same for its number alone", () => {
  // the numbers made equal on purpose: each item is still found, and only it
  const numb = (plan) => { plan.items.fill(7); return plan; }, sum = (l) => l.reduce((n, v) => n + v, 0);
  const of = (more, ...parts) => board(made.board(more, parts.join(""))).plan, one = made.part(20, 20, 0), two = made.part(30, 25, 90, "R2");
  const line = (x, more = "") => `(gr_line (start ${x} 12) (end 20 12) (stroke (width 0.2) (type solid)) (layer "F.SilkS") ${more})`;
  const pairs = [
    [["", one, two], ["", two, one], 0, 0], // the order alone
    [["", one, two], ["", one, made.part(30, 25, 90, "R3")], 1, 1],
    [[line(12), one], [line(12.000001), one], 1, 1], // KiCad's own smallest step
    [[line(12), one], [line(12) + line(12), one], 0, 1], // the same twice
    [[`(gr_text "\u6f22" (at 30 12 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))`, one], [`(gr_text "\u5b57" (at 30 12 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))`, one], 1, 1], // a letter of another script
  ];
  for (const [was, is, gone, added] of pairs) {
    for (const by of [(p) => p, numb]) {
      assert.deepEqual(told(by(of(...was)), by(of(...is))).map(sum), [gone, added], JSON.stringify([was[0], is[0]]));
      assert.deepEqual(told(by(of(...is)), by(of(...was))).map(sum), [added, gone]);
    }
  }
  // a colour of its own, a width, a layer
  const drawn = (name, colour, width, end = true) => { const p = new Plan(); p.layer("other"); p.layer(name).line([0, 0, 5, 5], width, { colour }); if (end) p.end(); return p; };
  for (const [was, is, off] of [[["a", "#112233", 1], ["a", "#112233", 1], 0], [["a", "#112233", 1], ["a", "#112234", 1], 1], [["a", undefined, 1], ["a", "#112233", 1], 1], [["a", undefined, 1], ["a", undefined, 1.5], 1], [["a", undefined, 1], ["b", undefined, 1], 1], [["a", undefined, 1], ["a", undefined, 1.5, false], 1]]) {
    for (const by of [(p) => p, numb]) assert.deepEqual(told(by(drawn(...was)), by(drawn(...is))).map(sum), [off, off], JSON.stringify([was, is]));
  }
  // more colours than most: each is still its own
  const many = (last) => { const p = new Plan(); for (let i = 0; i < 3000; i++) { p.layer("a").line([i, 0, i, 5], 1, { colour: `#${(i === 2999 ? last : i).toString(16).padStart(6, "0")}` }); p.end(); } return p; };
  assert.deepEqual(told(many(1), many(2)).map(sum), [1, 1]);
});

test("a drawing whose items all have one number is compared quickly", () => {
  const p = (by) => { const q = new Plan(); for (let i = 0; i < 200_000; i++) { q.layer("a").line([i, by, i, 5], 1); q.end(); } q.items.fill(7); return q; }, at = performance.now();
  const [gone, added] = told(p(0), p(1));
  assert.ok(!gone.includes(0) && !added.includes(0) && performance.now() - at < 4000, `${performance.now() - at} ms`);
});

test("a library lays its symbols out by name, two of them alike", () => {
  const a = symbols(made.library(made.CHIP("B"), made.CHIP("A"), '(symbol "C" (extends "A") (property "Value" "C" (at 0 0 0) (effects (font (size 1 1)))))'), ["A2"]);
  assert.deepEqual(a.found.map((f) => f.name), ["A", "B", "C"]);
  assert.ok(shapes(a.plan, "lines").length % 3 === 0);
  const b = symbols(made.library(made.CHIP("A"), made.CHIP("A2"), made.CHIP("B")), ["B", "A", "C"]);
  assert.deepEqual(a.found[0].box, b.found[0].box);
});

test("a file that is not whole, or not what its name says, is refused", () => {
  const whole = String(made.sheet());
  for (const t of ["", "(", ")", "kicad_sch", "()", "(kicad_sch", "(kicad_sch))", "(kicad_sch) (kicad_sch)", '("kicad_sch")', '(kicad_sch (text "a)', "(kicad_sch (()))", "(kicad_sch (wire (pts (xy a b) (xy 1 2))))", "(kicad_sch (wire (pts (xy 1e300 0) (xy 1 2))))", `(kicad_sch ${"(a ".repeat(100)}${")".repeat(100)})`]) refused(() => schematic(Buffer.from(t)));
  refused(() => schematic(made.board()), /not the KiCad file/);
  refused(() => sexp(Buffer.from([40, 0xff, 41]), ["a"], () => {}));
  for (let i = 1; i < whole.length - 1; i += 97) refused(() => schematic(Buffer.from(whole.slice(0, i))));
});

test("spoiled files are drawn or refused, and nothing else", () => {
  const roll = dice(7), kinds = [[board, made.board()], [schematic, made.sheet()], [symbols, made.library(made.CHIP("A"), made.CHIP("B"))], [board, made.footprint()]], bits = ["(", ")", '"', "\\", "-", "1e9", "99999", "NaN", " ", "(at)", "(pts)", "(xy)", "(size)", "(layer)", "nan", "0", "(arc)", '""'];
  let drawn = 0;
  for (let n = 0; n < 3000; n++) {
    const [read, whole] = kinds[n % 4];
    let t = String(whole);
    for (let k = 0; k <= n % 3; k++) {
      const i = Math.floor(roll() * t.length), j = i + Math.floor(roll() * 30);
      t = [t.slice(0, i) + bits[Math.floor(roll() * bits.length)] + t.slice(j), t.slice(0, i) + t.slice(j), t.slice(0, j) + t.slice(i)][Math.floor(roll() * 3)];
    }
    // a number changed keeps the file whole
    if (n % 2) t = String(whole).replace(/-?\d+(\.\d+)?/g, (v) => (roll() < 0.02 ? ["0", "-1", "1e5", "0.0000001", "-99999", "360", "x"][Math.floor(roll() * 7)] : v));
    try { const { plan } = read(Buffer.from(t)); drawn++; for (const l of plan.layers) for (let i = 0; i < l.pts.n; i++) assert.ok(Number.isFinite(l.pts.a[i])); } catch (e) { assert.ok(e instanceof Bad, `${e.stack}\n${n}`); }
  }
  assert.ok(drawn > 1000, `${drawn} drawn`);
});

test("limits are for the whole file, repeats and measuring too", () => {
  const began = performance.now(), heavy = `(symbol "T:CHIP" (symbol "CHIP_1_1" ${"(circle (center 0 0) (radius 90000) (stroke (width 1) (type default)) (fill (type none)))".repeat(400)}))`;
  refused(() => schematic(made.sheet(Array.from({ length: 20000 }, (_, i) => made.placed(1000 + i, i % 200, 50, 0, "U")).join(""), heavy)), /more in it/);
  refused(() => symbols(made.library(heavy, ...Array.from({ length: 20000 }, (_, i) => `(symbol "S${i}" (extends "T:CHIP"))`))), /more in it/);
  // one made of itself
  symbols(made.library('(symbol "A" (extends "B"))', '(symbol "B" (extends "A"))'));
  // marks in marks, a text without end, dashes without end
  schematic(made.sheet(`(text "${"~{".repeat(50000)}" (at 0 0 0))`));
  refused(() => schematic(made.sheet(`(text "${"m".repeat(200000)}" (at 0 0 0))`)), /more in it/);
  assert.equal(dashed([0, 0, 1e5, 0], [1e-9, 1e-9]).length, 1);
  schematic(made.sheet(`(polyline (pts (xy 0 0) (xy 90000 0)) (stroke (width 0.000001) (type dash)))`));
  schematic(made.sheet(`(paper "User" 100000 100000)`));
  assert.ok(performance.now() - began < 15000, `${performance.now() - began} ms`);
});

test("two drawings side by side: a sharper picture of one never costs the other its own", async () => {
  // its worker as it runs beside the page, every look at the clock a turn later
  const answers = [], now = performance.now, pen = new Proxy({}, { get: () => () => {}, set: () => true });
  let clock = 0;
  Object.assign(globalThis, { self: {}, postMessage: (what) => answers.push(what), OffscreenCanvas: class { getContext() { return pen; } transferToImageBitmap() { return {}; } } });
  performance.now = () => (clock += 30);
  try {
    await import("../../app/web/shared/preview/plan-worker.js");
    const wires = (y) => made.sheet(Array.from({ length: 9000 }, (_, i) => `(wire (pts (xy ${i % 200} ${y}) (xy ${i % 200} 90)))`).join("")).toString("base64");
    const ask = (of, no) => self.onmessage({ data: { ask: true, of, no, whole: false, off: [], ground: "#fff", view: { k: 4, x: 0, y: 0, w: 1200, h: 800, thin: 1 } } });
    await self.onmessage({ data: { kind: "kicad_sch", name: "a.kicad_sch", old: wires(10), now: wires(20) } });
    assert.equal(answers.shift().is, "drawing");
    await Promise.all([ask("old", 1), ask("now", 2)]);
    assert.deepEqual(answers.splice(0).map((a) => [a.is, a.of, a.no]).sort(), [["seen", "now", 2], ["seen", "old", 1]]);
    // a newer look at the same side still takes the place of the one before
    await Promise.all([ask("old", 3), ask("old", 4)]);
    assert.deepEqual(answers.map((a) => a.no), [4]);
  } finally { performance.now = now; for (const k of ["self", "postMessage", "OffscreenCanvas"]) delete globalThis[k]; }
});
