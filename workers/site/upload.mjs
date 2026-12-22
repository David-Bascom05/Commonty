// Uploads the built site as the Worker's static assets and the Worker itself
// (Cloudflare's direct upload: a session naming every file by hash, the
// files it lacks in buckets, then the script with the session's token)
//   node upload.mjs <built folder> <account id> <worker name> <token file> [settings]
// `settings`: a JSON file for another Worker with static files (the status
// page): its main_module, modules (paths under workers/), bindings and
// migrations
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const [dir, account, name, tokenFile, settingsFile] = process.argv.slice(2);
const settings = settingsFile ? JSON.parse(readFileSync(settingsFile, "utf8")) : {
  main_module: "site/worker.js",
  // the status page's shared modules keep their place beside the Worker's own
  modules: ["site/worker.js", "site/headers.mjs", "status/beat.js", "status/types.js"],
};
const HERE = fileURLToPath(new URL(".", import.meta.url));
const API = `https://api.cloudflare.com/client/v4/accounts/${account}/workers`;
const token = readFileSync(tokenFile, "utf8").trim();
const TYPES = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".json": "application/json",
  ".svg": "image/svg+xml", ".woff2": "font/woff2", ".txt": "text/plain" };
// read by Cloudflare from the upload's settings, not served
const CONFIG_FILES = ["/_headers", "/_redirects"];

async function call(url, init, bearer = token) {
  const r = await fetch(url, { ...init, headers: { ...init.headers, authorization: `Bearer ${bearer}` } });
  const d = await r.json().catch(() => ({}));
  if (!r.ok || d.success === false) {
    throw new Error(`Cloudflare refused ${init.method} ${url.replace(API, "")}: HTTP ${r.status} ${JSON.stringify(d.errors ?? d)}`);
  }
  return d.result;
}

function walk(d, base = d) {
  return readdirSync(d).flatMap((f) => {
    const p = join(d, f);
    return statSync(p).isDirectory() ? walk(p, base) : [p.slice(base.length)];
  });
}

const files = walk(dir).filter((p) => !CONFIG_FILES.includes(p));
const content = new Map(), manifest = {};
for (const p of files) {
  const bytes = readFileSync(join(dir, p));
  const b64 = bytes.toString("base64");
  const hash = createHash("sha256").update(b64 + extname(p).slice(1)).digest("hex").slice(0, 32);
  content.set(hash, { b64, type: TYPES[extname(p)] ?? "application/octet-stream" });
  manifest[p] = { hash, size: bytes.length };
}

const session = await call(`${API}/scripts/${name}/assets-upload-session`, {
  method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ manifest }),
});
let jwt = session.jwt;
const buckets = session.buckets ?? [];
let sent = 0;
for (const bucket of buckets) {
  const form = new FormData();
  for (const h of bucket) {
    const c = content.get(h);
    form.append(h, new File([c.b64], h, { type: c.type }), h);
  }
  const r = await call(`${API}/assets/upload?base64=true`, { method: "POST", body: form }, session.jwt);
  sent += bucket.length;
  if (r?.jwt) jwt = r.jwt;
}
console.log(`assets: ${files.length} files, ${sent} new`);

const config = { html_handling: "auto-trailing-slash", not_found_handling: "none" };
for (const f of CONFIG_FILES) config[f.slice(1)] = readFileSync(join(dir, f), "utf8");
const metadata = {
  main_module: settings.main_module,
  compatibility_date: "2026-11-01",
  assets: { jwt, config },
  bindings: [{ type: "assets", name: "ASSETS" }, ...(settings.bindings ?? [])],
  ...(settings.migrations ? { migrations: settings.migrations } : {}),
  observability: { enabled: false },
  logpush: false,
};
const form = new FormData();
form.append("metadata", new Blob([JSON.stringify(metadata)], { type: "application/json" }));
for (const m of settings.modules) {
  form.append(m, new File([readFileSync(join(HERE, "..", m))], m, { type: "application/javascript+module" }), m);
}
await call(`${API}/scripts/${name}`, { method: "PUT", body: form });
// the Worker answers only on its routes, not on workers.dev
await call(`${API}/scripts/${name}/subdomain`, {
  method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ enabled: false, previews_enabled: false }),
});
console.log(`deployed ${name}`);
