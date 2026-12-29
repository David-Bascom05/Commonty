import test from "node:test";
import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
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

// one that is renamed or gone would only fall silent: Monty offers what opens
test("each place's screen is one of the app's", async () => {
  const web = fileURLToPath(new URL("../", import.meta.url));
  const files = (await readdir(web + "screens", { recursive: true })).filter((f) => f.endsWith(".js")).map((f) => `screens/${f}`);
  const lists = (await Promise.all(["app.js", ...files].map((f) => readFile(web + f, "utf8")))).flatMap((s) => s.match(/^(?:export )?const screens = \{[^}]*\}/gm) ?? []).join("\n");
  for (const [id, [screen]] of Object.entries({ ...PLACES, ...OWN })) assert.match(lists, new RegExp(`\\b${screen}\\b`), id);
});
