// The isolation frame (app/isolation/index.js), run as the window runs it:
// what the app has goes on as it came, and a refusal names the command, and
// nothing of what was sent with it.
//   node --test tests/web/isolation.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
const page = {};
new Function("window", read("app/isolation/index.js"))(page);
const hook = page.__TAURI_ISOLATION_HOOK__;

test("every command of the app goes through as it came", () => {
  const list = read("app/core/src/commands.rs").match(/pub const COMMANDS: &\[&str\] = &\[([^]*?)\];/)[1];
  const names = [...list.matchAll(/"(\w+)"/g)].map((m) => m[1]);
  assert.ok(names.length > 30);
  for (const cmd of names) {
    const call = { cmd, payload: { action: {} } };
    assert.equal(hook(call), call);
  }
});

test("Android's fetch of a large answer goes through", () => {
  const call = { cmd: "plugin:__TAURI_CHANNEL__|fetch", payload: null, options: { headers: { "Tauri-Channel-Id": "0" } } };
  assert.equal(hook(call), call);
});

test("a refusal names the command and nothing sent with it", () => {
  assert.throws(() => hook({ cmd: "plugin:opener|open_url", payload: { url: "secret" } }), { message: "not a command of this app: plugin:opener|open_url" });
  assert.throws(() => hook({ cmd: "plugin:__TAURI_CHANNEL__|other" }), /__TAURI_CHANNEL__\|other/);
  assert.throws(() => hook(null), /not a command of this app/);
});
