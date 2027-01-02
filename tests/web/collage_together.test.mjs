// A collage others work on too (screens/photos/collage): Undo takes back what
// was done here, and nothing of theirs.
import assert from "node:assert/strict";
import { test } from "node:test";
import { carried } from "../../app/web/screens/photos/collage/carry.js";

const page = (tiles, more = {}) => ({ title: "Us", pages: [{ id: "p", gap: 0.01, tiles: tiles.map((id) => ({ id })), ...more }] });

test("what another did stays in an older step", () => {
  const from = page(["a", "b", "mine"]), to = { ...page(["a", "theirs", "b", "mine"], { gap: 0.05 }), seen: { ravi: 2 } };
  const was = { ...page(["a", "b"]), title: "Before" };
  const got = carried(from, to, was);
  assert.deepEqual(got, { title: "Before", pages: [{ id: "p", gap: 0.05, tiles: [{ id: "a" }, { id: "theirs" }, { id: "b" }] }], seen: { ravi: 2 } });
});

test("what another took away or changed is so in an older step too, and nothing else is touched", () => {
  const from = page(["a", "b"]), to = structuredClone(from);
  to.pages[0].tiles.shift();
  to.pages[0].tiles[0].view = { zoom: 2 };
  const was = page(["a", "b", "c"]);
  assert.deepEqual(carried(from, to, was).pages[0].tiles, [{ id: "b", view: { zoom: 2 } }, { id: "c" }]);
  assert.equal(carried(from, from, was), was);
});

// the model, with a device that joins as the real one does
const { held } = await (async () => { globalThis.window = { __TAURI__: { core: { invoke: () => Promise.reject(new Error("none")) } } }; return import("../../app/web/screens/photos/collage/model.js"); })();
test("undo after another's photo came in keeps it, and the undone goes", async () => {
  let all = page(["a", "b"]), drew = 0;
  const device = async (a) => {
    if (a.do === "collageMend") return { collage: a.collage };
    all = carried(a.was ?? a.collage, a.collage, all);
    return { collage: structuredClone(all) };
  };
  const errors = [];
  const it = held({ id: "x", collage: structuredClone(all), kept: true }, { drawn: () => { drew++; }, fail: (e) => errors.push(e), ask: device, together: true });
  it.set((c) => { c.title = "Mine"; });
  await it.flush();
  all.pages[0].tiles.push({ id: "theirs" });
  await it.look();
  assert.ok(drew > 0 && it.now.pages[0].tiles.length === 3);
  assert.ok(it.go(-1));
  await it.flush();
  assert.equal(it.now.title, "Us");
  assert.deepEqual(it.now.pages[0].tiles.map((t) => t.id), ["a", "b", "theirs"]);
  assert.deepEqual(all.pages[0].tiles.map((t) => t.id), ["a", "b", "theirs"], "nor is it taken from them");
  assert.ok(it.go(1));
  await it.flush();
  assert.equal(all.title, "Mine");
  assert.equal(all.pages[0].tiles.length, 3);
  assert.deepEqual(errors, []);
  await it.leave();
});
