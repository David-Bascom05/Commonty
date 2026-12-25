import { test } from "node:test";
import assert from "node:assert/strict";
import { byId, byName, columnId, optionsOf } from "./fields.js";

const columns = [{ id: "name", name: "Name" }, { id: "c1", name: "Cost" }, { id: "c2", name: "How many" }];

test("a formula is written with names and kept with ids", () => {
  assert.deepEqual(byId('prop("Cost") * prop( "how many" )', columns), { text: 'prop("c1") * prop("c2")', missing: null });
  assert.equal(byName('prop("c1") * prop("c2")', columns), 'prop("Cost") * prop("How many")');
  // one written before, with ids
  assert.equal(byId('prop("c1") + 1', columns).text, 'prop("c1") + 1');
  assert.equal(byId('prop("Price")', columns).missing, "Price");
  assert.equal(byName('prop("gone")', columns), 'prop("gone")');
});

test("columns stand in the order they are made in, behind older ones", () => {
  const ids = [columnId(1_790_000_000_000, "ffff"), columnId(1_790_000_000_001, "0000"), columnId(9_000_000_000_000, "0000")];
  assert.deepEqual([...ids].reverse().concat("cffffffffffff").sort(), ["cffffffffffff", ...ids]);
  assert.match(columnId(), /^[a-z0-9]{15}$/);
});

test("options are typed one on a line, or with commas", () => {
  assert.deepEqual(optionsOf("To do\nDoing, Done\n\nDone"), ["To do", "Doing", "Done"]);
});
