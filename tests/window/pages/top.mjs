import { createRequire } from "node:module"; import { spawn } from "node:child_process"; import http from "node:http"; import { readFile } from "node:fs/promises"; import readline from "node:readline";
const { chromium } = createRequire("/opt/")("playwright");
const root = new URL("../../../app/web/", import.meta.url).pathname;
const types = { svg: "image/svg+xml", js: "text/javascript", css: "text/css", html: "text/html", woff2: "font/woff2" };
const srv = http.createServer(async (q, r) => { const p = q.url.split("?")[0]; try { const b = await readFile(root + (p === "/" ? "index.html" : p)); r.writeHead(200, { "content-security-policy": "img-src 'self' data:; media-src blob:", "content-type": types[p.split(".").pop()] ?? (p === "/" ? "text/html" : "application/octet-stream") }); r.end(b); } catch { r.writeHead(404); r.end(); } }).listen(0);
await new Promise((o) => srv.on("listening", o));
const core = spawn(new URL("../../../target/debug/examples/window_bridge", import.meta.url).pathname, { stdio: ["pipe", "pipe", "inherit"] });
const waiting = []; readline.createInterface({ input: core.stdout }).on("line", (l) => waiting.shift()(JSON.parse(l)));
let slow = 0; const asked = [];
export const stub = {}; const pages = async (a) => { asked.push(a); if (stub[a.do]) return stub[a.do](a); return new Promise((o, no) => { waiting.push((r) => setTimeout(() => r.err !== undefined ? no(new Error(r.err)) : o(r.ok), /undo|redo/.test(a.do) ? slow : 0)); core.stdin.write(JSON.stringify(a) + "\n"); }); };
const b = await chromium.launch(); const errors = [];
let ok = 0, bad = 0; const is = (name, got, want) => { const g = JSON.stringify(got), w = JSON.stringify(want); if (g === w) { ok++; } else { bad++; console.log(`FAILED ${name}\n  got  ${g}\n  want ${w}`); } };
async function open(size) {
  const c = await b.newContext({ viewport: size }); c.setDefaultTimeout(4000); const p = await c.newPage();
  p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error" && !/404/.test(m.text())) errors.push(m.text()); });
  await p.exposeFunction("bridge", async (name, args) => {
    if (name === "pages") return pages(args.action).then((ok) => ({ ok }), (e) => ({ err: e.message }));
    if (name === "status") return { ok: { setUp: true, unlocked: true, username: "ann", account: {}, settings: {}, offline: false } };
    return { ok: null };
  });
  await p.addInitScript(() => { window.__TAURI__ = { core: { invoke: async (n, a) => { const r = await window.bridge(n, a); if (r.err) throw r.err; return r.ok; } }, event: { listen: async () => () => {} } }; });
  await p.goto(`http://127.0.0.1:${srv.address().port}/`); await p.waitForTimeout(500);
  await p.evaluate(async () => { const a = await import("/app.js"); a.go("pages"); }); await p.waitForTimeout(400);
  return p;
}
export { open, pages, is, asked, errors, b, core, srv }; export const setSlow = (n) => { slow = n; }; export const result = () => ({ ok, bad });
