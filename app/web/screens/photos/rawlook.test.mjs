import test from "node:test";
import assert from "node:assert/strict";
import { plain } from "./steps.js";
import { lookOfRaw, toolsOfRaw } from "./rawlook.js";

const bright = { ...plain(), tools: { exposure: { v: 1, amount: 1 } } };
const flat = { ...plain(), tools: { raw: { v: 1, look: "plain" } } };

test("a raw file has its camera's look, and an edit saved before keeps what it had", () => {
  assert.equal(lookOfRaw(plain(), plain()), "camera");
  assert.equal(lookOfRaw(bright, plain()), "camera");
  assert.equal(lookOfRaw(bright, bright), "plain");
  assert.equal(lookOfRaw(flat, plain()), "plain");
  assert.equal(lookOfRaw(plain(), bright), "camera", "without its edit");
});
test("a photo whose kept picture is plain is drawn once its edit is off", () => {
  assert.deepEqual(toolsOfRaw(plain(), flat), { raw: { v: 1, look: "camera" } });
  assert.deepEqual(toolsOfRaw(plain(), plain()), {});
  assert.equal(toolsOfRaw(bright, flat), bright.tools);
});
