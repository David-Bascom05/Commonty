// Portrait's settings as the tab makes them are the ones the device reads
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), "utf8");
const { auto, autoOf, changed, dress, dressOf, faceOf, FINE, lookOf, movable, moveTo, nearest, put, shape, shapeOf, thinned, valueOf, wear } = await import(`data:text/javascript,${encodeURIComponent(read("app/web/screens/photos/portrait_sums.js"))}`);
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

test("a ready shape is known by its sliders, as the device rounds them", () => {
  const shapes = [{ name: "Slim", of: "body", set: { waist: -55, legs: 25 } }, { name: "Long", of: "body", set: { waist: 0, legs: 70 } }, { name: "Oval", of: "face", set: { width: -20 } }];
  const set = changed(null, here, [1], (p) => shape(p, shapes[0], 50));
  // -27.5 is -28, as Rust's round
  assert.deepEqual(set.people[0].body, { waist: -28, legs: 13 });
  assert.match(read("core/photos/core/src/portrait_shapes.rs"), /\(v\.as_f64\(\)\.unwrap_or\(0\.0\) \* much \/ 100\.0\)\.round\(\)/);
  assert.deepEqual([shapeOf(set, [1], shapes, "body"), shapeOf(set, [1], shapes, "face")], [{ name: "Slim", much: 50 }, null]);
  assert.equal(shapeOf(changed(set, here, [1], (p) => put(p, "body", "waist", 3)), [1], shapes, "body"), null);
  assert.equal(changed(set, here, [1], (p) => shape(p, shapes[0], 0)), null);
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
  const groups = [...page.matchAll(/^ {2}\["[\w, ]+", "(\w+)", \{(.*)\}\],$/gm)].flatMap(([, g, names]) => [...names.matchAll(/(\w+): "/g)].map(([, n]) => `${g}.${n}`));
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

test("a slider moved by hand counts over the look, and goes with nothing left behind", () => {
  const look = { name: "Classic", set: { brows: { fill: 30 }, makeup: { lips: { much: 80, colour: "#a3121f" }, liner: 60 } } }, found = { body: {} };
  const here = [{ person: 1, found }], on = (set, f) => changed(set, here, [1], f), at = (set, n) => valueOf(set, [1], "makeup", n);
  let set = on(null, (p) => { put(p, "makeup", "blush", 20); put(p, "makeup", "clear", 90); put(p, "skin", "smooth", 10); });
  set = on(set, (p) => wear(p, look, 50));
  assert.deepEqual([at(set, "blush"), at(set, "clear"), at(set, "lips"), valueOf(set, [1], "skin", "smooth"), lookOf(set, [1]).name], [0, 90, 40, 10, "Classic"]);
  assert.equal(dressOf(set, [1], "makeup", "lips").colour, "#a3121f");
  set = on(set, (p) => { put(p, "makeup", "lips", 70); put(p, "makeup", "liner", 0); });
  assert.deepEqual([at(set, "lips"), at(set, "liner"), set.people[0].makeup.lips.colour], [70, 0, "#a3121f"]);
  set = on(set, (p) => wear(p, null));
  assert.deepEqual(set.people, [{ person: 1, found, makeup: { clear: 90, lips: { much: 70, colour: "#a3121f" } }, skin: { smooth: 10 } }]);
  assert.equal(on(on(null, (p) => wear(p, look)), (p) => wear(p, null)), null);
});

test("a place of a face is drawn where the device moves it, and brought back to where it was", () => {
  const all = new Float32Array(478 * 2);
  const put = (i, x, y) => { all[i * 2] = x; all[i * 2 + 1] = y; };
  // a face leaned by a quarter: its chin is to the left of its forehead
  put(468, 0.5, 0.4); put(473, 0.5, 0.6); put(10, 0.6, 0.5); put(152, 0.35, 0.5);
  const at = Buffer.from(new Int16Array([...all].map((v) => Math.round(v * FINE))).buffer).toString("base64"), ratio = 0.5;
  const [h] = movable({ face: { at } }, [{ name: "chin", at: 152, most: 0.315 }], { chin: [0, 0.2] }, ratio);
  assert.ok(h.moved && Math.abs(h.e - 0.1) < 1e-3 && Math.abs(h.x - 0.33) < 1e-3 && Math.abs(h.y - 0.5) < 1e-3, JSON.stringify(h));
  assert.deepEqual(moveTo(h, h, ratio), [0, 0.2]);
  assert.deepEqual(moveTo(h, { x: 0.35, y: 0.5 }, ratio), [0, 0]);
  const far = moveTo(h, { x: 0.35, y: 0.9 }, ratio);
  assert.ok(Math.abs(Math.hypot(...far) - 0.315) < 0.001, String(far));
});
