// Portrait's settings as the tab makes them are the ones the device reads
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), "utf8");
const { auto, autoOf, changed, dress, dressOf, faceOf, FINE, nearest, put, thinned, valueOf } = await import(`data:text/javascript,${encodeURIComponent(read("app/web/screens/photos/portrait_sums.js"))}`);
const rust = read("core/photos/core/src/portrait.rs");
const here = [{ person: 1, found: { face: 1 }, marks: [[0.1, 0.1, 0.01, 1]] }, { person: 2, found: { face: 2 }, marks: [] }];
const USUAL = { skin: { smooth: 30, blemishes: 50, shine: 30 }, eyes: { iris: 15 } };

test("a slider is set for one or for everyone, and back at 0 nothing of anyone is left", () => {
  let set = changed(null, here, [2], (p) => put(p, "skin", "smooth", 30));
  assert.deepEqual(set, { people: [{ person: 2, found: { face: 2 }, skin: { smooth: 30 } }] });
  const before = structuredClone(set), more = changed(set, here, [1, 2], (p) => put(p, "skin", "blemishes", 40));
  assert.deepEqual(set, before, "an earlier step is not changed by a later one");
  assert.deepEqual(more.people.map((p) => [p.person, p.marks.length, p.skin.smooth]), [[1, 1, undefined], [2, 0, 30]]);
  set = changed(more, here, [1, 2], (p) => put(p, "skin", "blemishes", 0));
  assert.deepEqual(set, before, "the blemishes found go with their slider");
  assert.equal(changed(set, here, [2], (p) => put(p, "skin", "smooth", 0)), null);
});

test("a side is set by itself, and two alike are one number", () => {
  const p = {};
  put(p, "eyes", "under", 20, "left");
  assert.deepEqual(p.eyes, { under: { left: 20, right: 0 } });
  put(p, "eyes", "under", 20, "right");
  assert.deepEqual(p.eyes, { under: 20 });
  put(p, "eyes", "under", 5, "right");
  const set = { people: [{ person: 1, ...p }] };
  assert.deepEqual(["left", "right", null].map((s) => valueOf(set, [1], "eyes", "under", s)), [20, 5, 20]);
  put(p, "eyes", "under", 0);
  assert.deepEqual(p.eyes, {});
});

test("what the edit has of a person is kept, whatever is found now", () => {
  const set = { people: [{ person: 1, found: { face: "then" }, teeth: { white: 5 } }], hold: [{ r: 0.1, at: [[0, 0]] }] };
  const to = changed(set, here, [1, 2], (p) => put(p, "teeth", "white", 9));
  assert.deepEqual([to.people[0].found.face, to.people[1].found.face, to.hold.length], ["then", 2, 1]);
});

test("Auto's strength is the device's sum, and is read back", () => {
  assert.match(rust, /\(v \* k\)\.min\(100\.0\)\.round\(\)/);
  for (const [k, smooth, blemishes] of [[50, 30, 50], [100, 60, 100], [25, 15, 25], [1, 1, 1]]) {
    const set = changed(null, here, [1], (p) => auto(p, USUAL, k));
    assert.deepEqual([set.people[0].skin.smooth, set.people[0].skin.blemishes, autoOf(set, [1], USUAL)], [smooth, blemishes, k]);
  }
  assert.equal(autoOf(changed(null, here, [1], (p) => put(p, "skin", "smooth", 30)), [1], USUAL), 0);
});

test("a brush line has as many places as it needs", () => {
  const line = thinned(Array.from({ length: 101 }, (_, i) => [i / 1000, 0.5]), 0.04, 1);
  assert.ok(line.length > 8 && line.length < 12, String(line.length));
});

test("a face's place is read from its points, and a press is the nearest one's", () => {
  assert.match(read("core/photos/core/src/found.rs"), new RegExp(`const FINE: f32 = ${FINE}\\.0;`));
  const at = Buffer.from(new Int16Array([0.25, 0.25, 0.5, 0.75].map((v) => v * FINE)).buffer).toString("base64").replace(/=+$/, "");
  const face = faceOf({ face: { at } });
  assert.deepEqual(face, { x: 0.25, y: 0.25, w: 0.25, h: 0.5 });
  const two = [{ person: 1, face }, { person: 2, face: { x: 0.7, y: 0.3, w: 0.2, h: 0.3 } }, { person: 3, face: null }];
  assert.deepEqual([nearest(two, { x: 0.3, y: 0.3 }).person, nearest(two, { x: 0.9, y: 0.3 }).person], [1, 2]);
});

test("every slider the device has is named in the tab", () => {
  const table = rust.match(/pub const SLIDERS[^=]*= &\[\n([\s\S]*?)\n\];/)[1], page = read("app/web/screens/photos/portrait.js");
  const groups = [...page.matchAll(/^ {2}\["\w+", "(\w+)", \{(.*)\}\],$/gm)].flatMap(([, g, names]) => [...names.matchAll(/(\w+): "/g)].map(([, n]) => `${g}.${n}`));
  const device = [...table.matchAll(/(?:to|both)\("(\w+)", "(\w+)"\)/g)].map(([, g, n]) => `${g}.${n}`);
  assert.ok(device.length > 20);
  assert.deepEqual([...groups].sort(), [...device].sort());
});

test("a colour and a style stay while the strength changes, and go with it", () => {
  const p = {}, now = () => [p.makeup.lips, dressOf({ people: [{ person: 1, ...p }] }, [1], "makeup", "lips")];
  dress(p, "makeup", "lips", { colour: "#aa3040" });
  assert.deepEqual(now(), [{ much: 50, colour: "#aa3040" }, { colour: "#aa3040", style: null }]);
  dress(p, "makeup", "lips", { style: "matt" });
  put(p, "makeup", "lips", 30);
  assert.deepEqual(now()[0], { much: 30, colour: "#aa3040", style: "matt" });
  assert.equal(valueOf({ people: [{ person: 1, ...p }] }, [1], "makeup", "lips"), 30);
  dress(p, "makeup", "lips", { colour: null, style: null });
  assert.equal(now()[0], 30);
  dress(p, "makeup", "blush", { style: "lifted" });
  put(p, "makeup", "blush", 10, "left");
  assert.deepEqual(p.makeup.blush, { left: 10, right: 50, style: "lifted" });
  put(p, "makeup", "blush", 0);
  put(p, "makeup", "lips", 0);
  assert.deepEqual(p.makeup, {});
});
