import { test } from "node:test";
import assert from "node:assert/strict";
import { approval, arranged, choosing, differences, freed, offered, placeOf, rows, said as carried, spared, viewAt } from "./choices.js";

const state = (c) => [c.at, c.slots.join(""), c.focused, c.over];

test("two at a time: the one that goes gives its place to the next, the kept one stays to compare with", () => {
  const c = choosing([{ ids: ["a", "b", "c", "d"] }, { ids: ["e", "f"] }], 2);
  assert.deepEqual(state(c), [0, "ab", "a", false]);
  c.say("keep");
  assert.deepEqual(state(c), [0, "ab", "b", false], "the other is asked about");
  c.say("go");
  assert.deepEqual(state(c), [0, "ac", "c", false], "the next beside the one kept");
  c.say("keep");
  assert.deepEqual(state(c), [0, "dc", "d", false]);
  c.say("go");
  assert.deepEqual(state(c), [1, "ef", "e", false], "then the next group");
  assert.deepEqual(c.going(0), ["b", "d"]);
  for (let i = 0; i < 4; i++) assert.ok(c.undo());
  assert.deepEqual(state(c), [0, "ab", "a", false]);
  assert.deepEqual(c.going(0), []);
  assert.equal(c.undo(), false);
});

test("one large: each answer brings the next, and the end comes after the last group", () => {
  const c = choosing([{ ids: ["a", "b"] }, { ids: ["c", "d", "e"] }], 1);
  c.say("go"); c.say("keep");
  assert.deepEqual(state(c), [1, "c", "c", false]);
  c.only("d");
  assert.equal(c.over, true);
  assert.deepEqual(c.going(1), ["c", "e"]);
  c.undo();
  assert.deepEqual(state(c), [1, "c", "c", false]);
});

test("the best stands first, and keeping it spares what only a hand may mark", () => {
  const c = choosing([{ ids: ["a", "b", "c"], best: "b" }, { ids: ["d", "e"] }], 2);
  assert.deepEqual(c.slots, ["b", "a"]);
  c.best((id) => id === "c");
  assert.deepEqual([c.going(0), c.mark("c", 0), c.at], [["a"], "keep", 1]);
  c.best();
  assert.equal(c.at, 1, "no best known: nothing happens");
  c.later();
  assert.deepEqual([c.over, c.going(1)], [true, []]);
  c.undo(); c.all();
  assert.deepEqual(c.going(1), []);
});

test("later takes back what was marked, and one press turns any photo", () => {
  const c = choosing([{ ids: ["a", "b"] }, { ids: ["c", "d"] }], 1);
  c.say("go");
  c.later();
  assert.deepEqual(c.decided(), []);
  c.turn("c", 1); c.turn("a", 0);
  assert.deepEqual(c.decided(), [0, 1]);
  c.turn("a", 0);
  assert.equal(c.mark("a", 0), "keep");
  c.undo(); c.undo();
  assert.deepEqual(c.decided(), [1]);
});

test("moving changes no mark, and runs on into the groups beside", () => {
  const c = choosing([{ ids: ["a", "b", "c"] }, { ids: ["d", "e"] }], 2);
  c.move(1); c.move(1);
  assert.deepEqual(state(c), [0, "ac", "c", false]);
  c.move(1);
  assert.equal(c.at, 1);
  c.move(-1);
  assert.equal(c.at, 0);
  assert.equal(c.move(-1), false);
  assert.equal(c.marked, false);
  c.to("c"); c.show(1);
  assert.deepEqual(c.slots, ["c"]);
  c.show(4);
  assert.deepEqual([c.slots, c.focused], [["a", "b", "c"], "c"]);
});

test("undo after another number side by side still shows what was decided", () => {
  const c = choosing([{ ids: ["a", "b", "c"] }], 1);
  c.say("go");
  c.show(3);
  c.undo();
  assert.deepEqual([c.slots, c.focused, c.mark("a")], [["a", "b", "c"], "a", null]);
});

test("every answer to groups of any size ends, with a mark on each", () => {
  let seed = 7;
  const chance = (n) => (seed = (seed * 48271) % 2147483647) % n;
  for (let round = 0; round < 300; round++) {
    const groups = Array.from({ length: 1 + chance(4) }, (_, g) => ({ ids: Array.from({ length: 2 + chance(7) }, (_, i) => `${g}-${i}`) }));
    const c = choosing(groups, 1 + chance(4)), all = groups.reduce((n, g) => n + g.ids.length, 0);
    let n = 0;
    for (; !c.over; n++) {
      assert.ok(n < all, "never the same one twice");
      assert.equal(c.mark(c.focused), null, "one without a mark is asked about");
      assert.equal(new Set(c.slots).size, c.slots.length);
      c.say(chance(2) ? "go" : "keep");
    }
    assert.equal(n, all);
    while (c.undo()) n--;
    assert.deepEqual([n, c.at, c.decided()], [0, 0, []]);
  }
});

test("an approval holds what was shown, and says where none is kept", () => {
  const groups = [{ ids: ["a", "b"] }, { ids: ["c", "d"] }, { ids: ["e", "f"] }];
  const c = choosing(groups, 1);
  c.only("a"); c.say("go"); c.say("go"); c.say("go"); c.say("keep");
  const facts = new Map(["a", "b", "c", "d", "e"].map((id) => [id, { stamp: `${id}1` }]));
  assert.deepEqual(approval(c, groups, facts), [
    { of: 0, all: [["a", "a1"], ["b", "b1"]], go: ["b"] },
    { of: 1, all: [["c", "c1"], ["d", "d1"]], go: ["c", "d"], none: true },
  ], "the last was never whole on the page");
});

test("photos only looked through together are each approved for itself", () => {
  const groups = [{ ids: ["a", "b", "c"], loose: true, go: ["a", "c"] }];
  const facts = new Map(["a", "b", "c"].map((id) => [id, { stamp: `${id}1`, place: id === "a" }]));
  const c = choosing(groups, 1);
  assert.deepEqual(approval(c, groups, facts, [0], true), [{ of: 0, all: [["a", "a1"]], go: ["a"], none: true }, { of: 0, all: [["c", "c1"]], go: ["c"], none: true }]);
  assert.deepEqual(offered(c, groups, facts, [0]), { places: 0, captions: 0, albums: 0 });
});

test("the one kept is offered what it lacks, and given it when that is wanted", () => {
  const groups = [{ ids: ["a", "b", "c"], best: "b", go: ["a", "c"] }];
  const facts = new Map([["a", { stamp: "1", place: true, albums: ["T", "U"] }], ["b", { stamp: "1", caption: "Tea", albums: ["U"] }], ["c", { stamp: "1", caption: "No", albums: ["T"] }]]);
  const c = choosing(groups, 1);
  assert.deepEqual(offered(c, groups, facts, [0]), { places: 1, captions: 0, albums: 1 });
  assert.equal(approval(c, groups, facts, [0], true)[0].give, "b");
  assert.equal(approval(c, groups, facts)[0].give, undefined);
  c.turn("a"); c.turn("b");
  assert.equal(approval(c, groups, facts, [0], true)[0].give, "a", "the best goes: the first kept");
  c.turn("a");
  assert.equal(approval(c, groups, facts, [0], true)[0].give, undefined, "none is kept");
});

test("an original several photos show comes free with the last of them", () => {
  const facts = new Map([["a", { bytes: 10, over: ["x", 2] }], ["b", { bytes: 10, over: ["x", 2] }], ["c", { bytes: 3 }]]);
  assert.deepEqual([freed(["a", "c"], facts), freed(["a", "b", "c", "b"], facts), freed(["z"], facts)], [3, 13, 0]);
});

test("those it is less sure of come after, out of an approval of all, and what was said stays", () => {
  const sets = [{ ids: ["a", "b"], best: "a", go: ["b"], sure: false }, { ids: ["c", "d"], best: "c", go: ["d"], sure: true }];
  const g = arranged(sets, false);
  assert.deepEqual(g.map((x) => [x.ids[0], x.in]), [["c", true], ["a", false]]);
  const c = choosing(g, 1);
  c.turn("b", 1); g[1].in = true;
  const again = arranged(sets, false, carried(g, c));
  assert.deepEqual([again[1].in, again[1].go, again[0].go], [true, [], ["d"]]);
  // a month of many is drawn in pieces, and marked whole in one step
  const ids = Array.from({ length: 130 }, (_, i) => `p${i}`), loose = arranged([{ ids, go: ["p0", "p129"], sure: true }], true);
  assert.deepEqual(loose.map((x) => [x.ids.length, x.first, x.go.length]), [[60, true, 1], [60, false, 0], [10, false, 1]]);
  const l = choosing(loose, 1), all = () => loose.reduce((n, _, i) => n + l.going(i).length, 0);
  l.turnAll([0, 1, 2], true);
  assert.equal(all(), 130);
  l.undo();
  assert.equal(all(), 2);
  l.turn("p0", 0);
  assert.deepEqual(arranged([{ ids, go: ["p0", "p129"], sure: true }], true, carried(loose, l)).map((x) => x.go.length), [0, 0, 1]);
});

test("a photo gone meanwhile leaves its group", () => {
  const groups = [{ ids: ["a", "b", "c"] }];
  const c = choosing(groups, 2);
  c.say("go");
  c.drop(0, ["a"]);
  assert.deepEqual([c.slots, c.going(0), groups[0].ids, c.undo()], [["b", "c"], [], ["b", "c"], false]);
});

const words = { day: (f) => `day ${Math.floor(f.taken / 100)}`, clock: (f) => `at ${f.taken % 100}`, bytes: (n) => `${n} B`, long: (n) => `${n} ms` };
test("only what differs is said", () => {
  const one = { id: "a", taken: 501, w: 40, h: 30, bytes: 9, camera: "X", kind: "jpeg", albums: [] };
  const said = (list, sharp = new Map()) => differences(list, sharp, words).map((l) => l.map((x) => x.text));
  assert.deepEqual(said([one, { ...one, id: "b" }]), [[], []]);
  assert.deepEqual(said([one, { ...one, id: "b", taken: 502, camera: null }]), [["at 1", "X"], ["at 2"]]);
  assert.deepEqual(said([one, { ...one, id: "b", taken: 900, w: 20, h: 15, bytes: 4, kind: "png" }]), [["day 5", "40 × 30", "9 B", "JPEG"], ["day 9", "20 × 15", "4 B", "PNG"]]);
  assert.deepEqual(said([{ ...one, edit: 3, favourite: true, albums: ["T", "U", "V"] }, one]), [["Favourite", "Edited", "In T", "In U", "and 1 more"], []]);
  const sharp = new Map([["a", 10], ["b", 7], ["c", 3], ["d", 9]]);
  assert.deepEqual(said(["a", "b", "c", "d"].map((id) => ({ ...one, id })), sharp), [["Sharpest"], ["Softer"], ["Blurred"], []]);
  assert.deepEqual(said([one, { ...one, id: "b" }, { ...one, id: "e" }], new Map([...sharp, ["e", 9.8]])), [["Sharp"], ["Softer"], ["Sharp"]]);
  assert.deepEqual(said([one, { ...one, id: "d" }], sharp), [[], []], "the eye sees no difference");
  assert.ok(spared({ albums: ["T"] }) && spared({ edit: 1 }) && spared({ favourite: true }) && spared({ shared: true }) && !spared(one));
});

test("the same place of photos of other sizes is in the middle of each", () => {
  const box = { w: 400, h: 300 }, place = { s: 5, cx: 0.3, cy: 0.6 };
  for (const pic of [{ w: 400, h: 300 }, { w: 225, h: 300 }]) for (const off of [{ x: 0, y: 0 }, { x: 0.05, y: -0.02 }]) {
    const got = placeOf(viewAt(place, off, box, pic), box, pic);
    assert.ok(Math.abs(got.cx - 0.3 - off.x) < 1e-9 && Math.abs(got.cy - 0.6 - off.y) < 1e-9 && got.s === 5);
  }
});

test("a long list knows its rows in sight", () => {
  const r = rows([10, 30, 20, 40]);
  assert.deepEqual([r.all, r.seen(0, 9), r.seen(10, 39), r.seen(39, 61), r.seen(90, 500)], [100, [0, 1], [1, 2], [1, 4], [3, 4]]);
  assert.deepEqual(rows([]).seen(0, 100), [0, 0]);
});
