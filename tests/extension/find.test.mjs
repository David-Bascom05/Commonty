// The finder on what the reader saw of each form of forms.mjs in a real
// browser (browser.mjs --record wrote fields.json): no browser needed here
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "../../app/extension/find.js";
import { forms } from "./forms.mjs";

const { find, sends } = globalThis.commonty;
const kept = JSON.parse(readFileSync(new URL("fields.json", import.meta.url), "utf8"));

for (const { name, want, fields } of kept) test(name, () => {
  const roles = fields.map(() => null);
  for (const g of find(fields)) for (const [role, ids] of Object.entries(g.fields)) for (const id of ids) roles[id] = `${g.kind}:${role}`;
  assert.deepEqual(roles, want);
});

test("every form of the set was recorded", () => {
  const names = kept.map((k) => k.name);
  for (const f of forms) assert.ok(names.some((n) => n === f.name || n.startsWith(`${f.name},`)), `${f.name}: run browser.mjs --record`);
});

test("a field that is not drawn is never found", () => {
  for (const { fields } of kept) {
    const got = find(fields.map((f) => ({ ...f, shown: false })));
    assert.deepEqual(got, []);
  }
});

test("the button that sends a login, by its words", () => {
  for (const s of ["Sign in", "Log in", "Anmelden", "Se connecter", "Next", "Continue"]) assert.ok(sends(s), s);
  for (const s of ["Sign in with Google", "Continue with Apple", "Log in with a passkey", "Forgot password?", "Show", "Create account", "Cancel", ""]) assert.ok(!sends(s), s);
});
