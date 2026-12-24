import test from "node:test";
import assert from "node:assert/strict";
import { addedText } from "./added.js";

const why = "storage is busy syncing; try again in a moment";
const no = (name) => ({ name, error: why });

test("all in: only how many", () => {
  assert.deepEqual(addedText([{ id: "a" }, { id: "b" }]), ["2 added"]);
});

test("those not added are counted, named and explained", () => {
  assert.deepEqual(addedText([{ id: "a" }, no("1.jpg"), no("2.jpg")]), [`1 added, 2 not added (1.jpg, 2.jpg): ${why}`, "error"]);
  assert.deepEqual(addedText([no("1.jpg")]), [`0 added, 1 not added (1.jpg): ${why}`, "error"]);
});

test("many: three by name", () => {
  assert.equal(addedText(["1", "2", "3", "4", "5"].map(no))[0], `0 added, 5 not added (1, 2, 3 and 2 more): ${why}`);
});
