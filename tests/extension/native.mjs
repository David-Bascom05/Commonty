// The native messaging proof (docs/design/extension.md, Proved), on Linux in
// a real Chromium, headless: a test extension, a host and a stand-in app on
// the app's real agent. No account, nothing outside a new temporary folder
//   cargo build -p commonty-agent --example browser_proof
//   node tests/extension/native.mjs
import { createRequire } from "node:module";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, cpSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const { chromium } = createRequire(import.meta.url)("playwright");

const root = fileURLToPath(new URL("../..", import.meta.url));
const dir = mkdtempSync(join(tmpdir(), "commonty-proof-"));
// under the name of the app's own command: the agent passes over that name,
// at that file, to the program that ran it
const bin = join(dir, "commonty-cli");
copyFileSync(join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "debug/examples/browser_proof"), bin);
chmodSync(bin, 0o755);
const socket = join(dir, "agent", "agent.sock");
// an unpacked extension's id is its folder's hash, in the letters a to p
const idOf = (p) => createHash("sha256").update(p).digest("hex").slice(0, 32).replace(/./g, (c) => String.fromCharCode(97 + parseInt(c, 16)));

const ours = join(dir, "ours"), other = join(dir, "other");
for (const d of [ours, other]) cpSync(join(root, "tests/extension/native"), d, { recursive: true });
const origin = `chrome-extension://${idOf(ours)}/`;
const env = { ...process.env, COMMONTY_AGENT: socket, PROOF_ORIGIN: origin };

const profile = join(dir, "profile");
mkdirSync(join(profile, "NativeMessagingHosts"), { recursive: true });
const known = (name, path, id) => writeFileSync(join(profile, `NativeMessagingHosts/${name}.json`), JSON.stringify({
  name, description: "A test", path, type: "stdio", allowed_origins: [`chrome-extension://${id}/`] }));
known("org.commonty.proof", bin, idOf(ours));
// another extension's own host, a shell script that runs ours
const script = join(dir, "script.sh");
writeFileSync(script, `#!/bin/sh\n${bin} ${origin}\n`, { mode: 0o755 });
known("org.commonty.script", script, idOf(other));

// the stand-in app, and what the person sees of it
let app, seen = [], tell;
const start = () => new Promise((ready) => {
  app = spawn(bin, ["app", socket, bin], { env, stdio: ["pipe", "pipe", "inherit"] });
  let rest = "";
  app.stdout.on("data", (d) => {
    const lines = (rest + d).split("\n"); rest = lines.pop();
    for (const l of lines) l === "ready" ? ready() : l === "done" ? tell?.() : seen.push(l);
  });
});
const say = (w) => new Promise((done) => { tell = done; app.stdin.write(`${w}\n`); });
const until = async (f) => { for (let i = 0; i < 100; i++) { if (f()) return; await new Promise((r) => setTimeout(r, 50)); } assert.fail(`never seen: ${f}; seen ${JSON.stringify(seen)}`); };
const step = (s) => console.log(`ok  ${s}`);

let ctx;
try {
  ctx = await chromium.launchPersistentContext(profile, { channel: "chromium", headless: true, env, args: [`--disable-extensions-except=${ours},${other}`, `--load-extension=${ours},${other}`] });
  const worker = async (id) => { for (let i = 0; i < 100; i++) { const w = ctx.serviceWorkers().find((s) => s.url().includes(id)); if (w) return w; await new Promise((r) => setTimeout(r, 100)); } throw new Error(`no worker ${id}: ${ctx.serviceWorkers().map((s) => s.url())}`); };
  const w = await worker(idOf(ours)), stranger = await worker(idOf(other));
  const list = { ask: { do: "files.list" } };
  const ask = (m) => w.evaluate((m) => ask(m), m);

  assert.match((await ask(list)).error, /not running/);
  step("the app is not running: said at once");

  await start();
  assert.match((await ask(list)).error, /locked/);
  assert.deepEqual(seen, []);
  step("locked, and nobody pressed: said at once, no window comes up");

  await say("unlock"); await say("deny");
  const no = await ask(list);
  assert.ok(no.error, JSON.stringify(no));
  step(`the person says no: "${no.error}"`);
  await say("allow"); await say("lock"); seen = [];

  const waits = ask({ ...list, person: true });
  await until(() => seen.includes("unlock window"));
  await say("unlock");
  assert.deepEqual((await waits).ok.files, ["made-up.txt"]);
  const asked = JSON.parse(seen.find((l) => l.startsWith("asked ")).slice(6));
  // the file the kernel names for the process this browser runs as
  assert.match(asked.path, /\/chrome$/);
  step(`locked, and the person pressed: the app's window, its question, the answer\n    the question: "${asked.words}" (${asked.path})`);

  seen = [];
  const t = await w.evaluate((m) => time(m, 300), list);
  assert.deepEqual(seen, []);
  step(`300 more requests, not asked again: middle ${t[150].toFixed(2)} ms, 19 in 20 under ${t[285].toFixed(2)} ms, most ${t[299].toFixed(2)} ms`);

  await say("lock");
  assert.match((await ask(list)).error, /locked/);
  step("the app locks: the browser's connection ends with it");

  const bad = await ask({ ask: { do: "passwords.everything" } });
  assert.match(bad.error, /in the Commonty app/);
  step("a request off the agent's list never leaves the host");

  const shut = await stranger.evaluate((m) => ask(m), list);
  assert.match(shut.gone, /forbidden/i);
  step(`another extension: the browser refuses it ("${shut.gone}")`);

  assert.equal(spawnSync(bin, ["chrome-extension://" + "a".repeat(32) + "/"], { env, input: "" }).status, 2);
  step("the host started for another origin ends");

  // any program can start the host and say our origin: the app is asked for
  // that program by its own name, never for the browser
  await say("unlock"); await say("deny"); seen = [];
  const b = Buffer.from(JSON.stringify({ ...list, person: true })), n = Buffer.alloc(4); n.writeUInt32LE(b.length);
  const fake = spawnSync(bin, [origin], { env, input: Buffer.concat([n, b]), timeout: 10000 });
  assert.match(fake.stdout.toString(), /error/);
  await until(() => seen.some((l) => l.startsWith("asked ")));
  const who = JSON.parse(seen.find((l) => l.startsWith("asked ")).slice(6));
  assert.notEqual(who.path, asked.path);
  step(`another program running the host with our origin is itself the program asked about: ${who.path}`);

  // why the design asks more of a browser than the agent does of a program:
  // the agent looks past shells to who ran them (agent.md), so a script that
  // the browser starts is taken as the browser. Passwords will ask that the
  // browser itself started the host. As root no shell is looked past
  seen = [];
  const got = await stranger.evaluate((m) => new Promise((done) => {
    const p = chrome.runtime.connectNative("org.commonty.script");
    p.onMessage.addListener(done); p.onDisconnect.addListener(() => done({ gone: chrome.runtime.lastError?.message }));
    p.postMessage(m);
  }), { ...list, person: true });
  const gap = seen.filter((l) => l.startsWith("asked ")).map((l) => JSON.parse(l.slice(6)).path);
  console.log(`see another extension's shell script running the host: answer ${JSON.stringify(got)}, asked about ${JSON.stringify(gap)}`);
  console.log(`Chromium ${ctx.browser()?.version() ?? ""} on ${process.platform}`);
} finally {
  await ctx?.close();
  app?.stdin.end("end\n");
  rmSync(dir, { recursive: true, force: true });
}
