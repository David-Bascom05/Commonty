// The users Worker as Cloudflare runs it (core/accounts/worker.nix: WORKER), in workerd
// (WORKERD) on this machine. The storage Worker's answer is its signed list of two made-up boxes.
// Nothing leaves: workerd's own way out is replaced by one that refuses all and writes it to OUTSIDE.
import crypto from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { spawn } from "node:child_process";
const S = process.env.WHOLE;
const raw = (seed) => crypto.createPrivateKey({ key: Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), Buffer.alloc(32, seed)]), format: "der", type: "pkcs8" });
const pub = (seed) => crypto.createPublicKey(raw(seed)).export({ format: "der", type: "spki" }).subarray(-32).toString("hex");
const boxes = [31, 32].map((n, i) => {
  const name = `box${i}`, key = pub(n), at = 1;
  return { name, key, at, sig: crypto.sign(null, Buffer.from(`commonty storage box v1\n${name}\n${key}\n${at}`), raw(9)).toString("hex") };
});
const hex = (n) => Buffer.alloc(32, n).toString("hex"), q = JSON.stringify;
const free = () => new Promise((r) => { const s = net.createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => r(port)); }); });
const port = await free();
const vars = { FLEET_OWNER: hex(5), ADMIN_KEYS: process.env.ADMIN, NAMES_SEED: hex(77), USERS_SEED: hex(78), ALLOWANCE_SEED: hex(44), STORAGE_WORKER_KEY: pub(9), STORAGE_URL: "http://storage.invalid", LINK_ORIGIN: "https://commonty.org", ROOT_ASK: "closed", VERSION: "whole" };
const small = (js) => `(worker = (modules = [(name = "m.js", esModule = ${q(js)})], compatibilityDate = "2026-11-01"))`;
const file = `${process.env.OUTSIDE}.capnp`, clock = process.env.FAKETIME_TIMESTAMP_FILE;
for (const [from, f] of [[S, "clock.js"], [S, "main.js"], [process.env.WORKER, "index.js"], [process.env.WORKER, "index_bg.wasm"]]) fs.copyFileSync(`${from}/${f}`, `${path.dirname(file)}/${f}`);
fs.writeFileSync(file, `using Workerd = import "/workerd/workerd.capnp";
const c :Workerd.Config = (services = [
  (name = "users", worker = (modules = [(name = "main.js", esModule = embed "main.js"), (name = "clock.js", esModule = embed "clock.js"), (name = "index.js", esModule = embed "index.js"), (name = "index_bg.wasm", wasm = embed "index_bg.wasm")],
    compatibilityDate = "2026-11-01", globalOutbound = "internet",
    durableObjectNamespaces = [(className = "Users", uniqueKey = "users", enableSql = true)], durableObjectStorage = (inMemory = void),
    bindings = [(name = "USERS", durableObjectNamespace = "Users"), (name = "STORAGE", service = "storage"), (name = "MAIL", service = "mail"), (name = "CLOCK", service = "clock"), (name = "CLOCK_FILE", text = ${q(path.basename(clock))}),
      ${Object.entries(vars).map(([k, v]) => `(name = ${q(k)}, text = ${q(v)})`).join(", ")}])),
  (name = "clock", disk = (path = ${q(path.dirname(clock))})),
  (name = "storage", ${small(`export default { fetch: () => Response.json(${q({ boxes })}) }`).slice(1)},
  (name = "mail", ${small("export default { fetch: () => Response.json({}) }").slice(1)},
  (name = "internet", ${small('export default { fetch(r) { console.log("OUTSIDE " + r.url); return new Response("no", { status: 599 }) } }').slice(1)}
], sockets = [(name = "http", address = "127.0.0.1:${port}", http = (), service = "users")]);`);
const w = spawn(process.env.WORKERD, ["serve", "--experimental", file, "c"], { stdio: ["ignore", "pipe", "pipe"], env: { PATH: process.env.PATH } });
const seen = (d) => { fs.appendFileSync(process.env.OUTSIDE + ".log", d); if (String(d).includes("OUTSIDE")) fs.appendFileSync(process.env.OUTSIDE, d); };
w.stdout.on("data", seen); w.stderr.on("data", (d) => { seen(d); process.stderr.write(d); });
w.on("exit", (c) => process.exit(c ?? 0));
for (let i = 0; ; i++) {
  try { if ((await (await fetch(`http://127.0.0.1:${port}/v1/version`)).text()) === "whole") break; } catch { /* not up yet */ }
  if (i > 100) { w.kill("SIGKILL"); throw new Error("workerd did not come up"); }
  await new Promise((r) => setTimeout(r, 100));
}
console.log(`http://127.0.0.1:${port}`);
process.stdin.on("end", () => w.kill("SIGKILL")).resume();
