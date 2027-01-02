import assert from "node:assert/strict";
import test from "node:test";
import { cornerState, findControl, mark, markedIds, monty, validId } from "./monty.js";

// the little of a DOM these need
function fake(ids) {
  const els = ids.map((id) => ({ dataset: { monty: id } }));
  return { querySelectorAll: () => els, els };
}

test("ids are the registry's: app.rest, lowercase", () => {
  for (const ok of ["files.share-button", "settings.apps.games", "a.b"]) assert.ok(validId(ok), ok);
  for (const bad of ["files", "Files.x", "files..x", "files.-x", "a b.c", "", null, 5, `a.${"x".repeat(80)}`]) {
    assert.ok(!validId(bad), String(bad));
  }
});

test("mark sets data-monty and refuses a bad id at once", () => {
  const e = { dataset: {} };
  assert.equal(mark(e, "files.share-button"), e);
  assert.equal(e.dataset.monty, "files.share-button");
  assert.throws(() => mark({ dataset: {} }, "Share"));
  assert.throws(() => mark({ dataset: {} }, "x\"y.z"));
});

test("a control is found only by its exact marked id", () => {
  const root = fake(["files.share-button", "files.share-button-2"]);
  assert.equal(findControl(root, "files.share-button"), root.els[0]);
  assert.equal(findControl(root, "files.share"), null);
  assert.equal(findControl(root, "not an id"), null);
  assert.deepEqual(markedIds(root), ["files.share-button", "files.share-button-2"]);
});

test("of two with the same mark, the one that is shown is found", () => {
  const root = fake(["files.search", "files.search"]);
  const [box, button] = root.els;
  box.getClientRects = button.getClientRects = () => [];
  assert.equal(findControl(root, "files.search"), box);
  button.getClientRects = () => [{}];
  assert.equal(findControl(root, "files.search"), button);
  box.getClientRects = () => [{}];
  assert.equal(findControl(root, "files.search"), box);
});

test("the state is asked for, never pushed, and a broken screen answers nothing", () => {
  assert.equal(monty.ask(), null, "no screen registered: nothing to share");
  const before = monty.asked;
  let calls = 0;
  const off = monty.state(() => (calls++, { place: "files.home" }));
  assert.equal(calls, 0, "registering does not call it");
  assert.deepEqual(monty.ask(), { place: "files.home" });
  assert.equal(calls, 1);
  assert.equal(monty.asked, before + 1);
  off();
  assert.equal(monty.ask(), null);
  monty.state(() => { throw new Error("screen bug"); });
  assert.equal(monty.ask(), null);
  monty.state(() => "a string");
  assert.equal(monty.ask(), null);
  assert.throws(() => monty.state(5));
});

test("a screen going away does not take its successor's registration", () => {
  const off1 = monty.state(() => ({ n: 1 }));
  monty.state(() => ({ n: 2 }));
  off1();
  assert.deepEqual(monty.ask(), { n: 2 });
});

test("the corner sends the screen's state when it has one, else where the member is", () => {
  const where = { app: "files", place: "files", title: "Files", summary: "" };
  assert.deepEqual(cornerState(where), where, "nothing registered");
  const off = monty.state(() => ({ app: "settings", place: "settings.apps", title: "Apps", fields: [] }));
  assert.equal(cornerState(where).place, "settings.apps");
  off();
  monty.state(() => ({ note: "no app or place" }));
  assert.deepEqual(cornerState(where), where, "a state without its app and place is not used");
  monty.state(() => { throw new Error("screen bug"); });
  assert.deepEqual(cornerState(where), where);
});
