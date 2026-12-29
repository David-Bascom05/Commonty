// Every script of the app loads: it parses, and what it imports is there. The
// tests beside the screens read a few scripts each, so one that does not
// parse, or that names what another no longer gives, was found by the window
// alone: it stayed empty.

import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const HERE = fileURLToPath(import.meta.url), WEB = dirname(HERE);

// what is wrong in a folder's scripts, each said once; nothing of them runs
async function broken(web) {
  const files = readdirSync(web, { recursive: true }).filter((f) => f.endsWith(".js")).map((f) => resolve(web, f));
  const read = new Map(), wrong = new Set();
  const name = (f) => relative(web, f);
  for (const f of files) {
    const text = readFileSync(f, "utf8");
    try { read.set(f, new vm.SourceTextModule(text, { identifier: f })); } catch (e) { wrong.add(`${name(f)}: ${e.message}`); }
    // a screen asked for later, by its name
    for (const [, to] of text.matchAll(/\bimport\("(\.[^"]+\.js)"\)/g)) if (!files.includes(resolve(dirname(f), to))) wrong.add(`${name(f)} imports ${to}, which is not there`);
  }
  const at = (from, to) => resolve(dirname(from.identifier), to);
  for (const m of read.values()) for (const { specifier: to } of m.moduleRequests) if (!files.includes(at(m, to))) wrong.add(`${name(m.identifier)} imports ${to}, which is not there`);
  // the names they take from each other, once every script is there to be asked
  for (const m of wrong.size ? [] : read.values()) {
    if (m.status !== "unlinked") continue;
    try { await m.link((to, from) => read.get(at(from, to))); } catch (e) { wrong.add(`${name(m.identifier)} or what it imports: ${e.message}`); }
  }
  return { files: files.length, wrong: [...wrong] };
}

if (process.argv[2] === "--read") {
  process.stdout.write(JSON.stringify(await broken(process.argv[3])));
} else {
  // node reads a module without running it only when told so at its start
  const look = (web) => {
    const r = spawnSync(process.execPath, ["--experimental-vm-modules", "--no-warnings", HERE, "--read", web], { encoding: "utf8", timeout: 60000 });
    assert.equal(r.status, 0, r.stderr);
    return JSON.parse(r.stdout);
  };

  test("every script of the app loads", () => {
    const { files, wrong } = look(WEB);
    assert.ok(files > 100, "the app's scripts were not found");
    assert.deepEqual(wrong, []);
  });

  test("a script that does not load is named", async () => {
    const { mkdtempSync, rmSync, writeFileSync } = await import("node:fs");
    const { tmpdir } = await import("node:os");
    const dir = mkdtempSync(resolve(tmpdir(), "loads-"));
    const said = (scripts) => {
      for (const [f, text] of Object.entries(scripts)) writeFileSync(resolve(dir, f), text);
      return look(dir).wrong.join("\n");
    };
    try {
      assert.equal(said({ "a.js": 'import { b } from "./b.js";', "b.js": "export const b = 1;" }), "");
      assert.match(said({ "b.js": "let b = 1;\nlet b = 2;" }), /b\.js: Identifier 'b' has already been declared/);
      assert.match(said({ "b.js": "export const c = 1;" }), /a\.js.*named 'b'/);
      assert.match(said({ "a.js": 'import "./gone.js";' }), /a\.js imports \.\/gone\.js, which is not there/);
      assert.match(said({ "a.js": 'const later = () => import("./gone.js");' }), /a\.js imports \.\/gone\.js, which is not there/);
    } finally { rmSync(dir, { recursive: true }); }
  });
}
