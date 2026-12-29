// Every name a script of the window asks another for is there: with one missing
// the browser runs none of them, and the window stays empty.
//   node --test tests/kit/imports.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

// linked as a browser does it, and none of it run
const link = `
import vm from "node:vm";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
const all = new Map(), late = [];
const open = (path) => {
  if (!all.has(path)) {
    const text = readFileSync(path, "utf8");
    all.set(path, new vm.SourceTextModule(text, { identifier: path }));
    for (const [, to] of text.matchAll(/\\bimport\\("(\\.[^"]+\\.js)"\\)/g)) late.push(resolve(dirname(path), to));
  }
  return all.get(path);
};
late.push(resolve(process.argv[1]));
for (const path of late) {
  const m = open(path);
  if (m.status === "unlinked") await m.link((to, from) => open(resolve(dirname(from.identifier), to)));
}
console.log(all.size);
`;
test("every name a script asks another for is there", () => {
  const app = fileURLToPath(new URL("../../app/web/app.js", import.meta.url));
  const r = spawnSync(process.execPath, ["--experimental-vm-modules", "--no-warnings", "--input-type=module", "-e", link, app], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stderr);
  assert.ok(Number(r.stdout) > 100, r.stdout);
});
