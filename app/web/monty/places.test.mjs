import test from "node:test";
import assert from "node:assert/strict";
import { PLACES, can, target } from "./places.js";
import { PLACES as OWN, target as own } from "../screens/monty-w9.js";

test("a place opens its screen, once, and a screen the window lacks is not offered", () => {
  assert.deepEqual(target("mail.sent"), { screen: "mail", params: { folder: "sent" } });
  assert.equal(target("mail.sent", (s) => s !== "mail"), null);
  assert.ok(!can((s) => s !== "mail").includes("mail.sent"));
  for (const id of ["__proto__", "files.file", "", undefined]) assert.equal(target(id), null);
  for (const id of can(() => true)) assert.equal(Boolean(target(id)) + Boolean(own(id)), 1, id);
  assert.equal(can(() => true).length, Object.keys(PLACES).length + Object.keys(OWN).length);
});
