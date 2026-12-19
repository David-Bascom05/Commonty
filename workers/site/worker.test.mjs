import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, statSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import worker from "./worker.js";
import { latest, INDEX, KINDS, SUMS_SINCE, kinds } from "./release.mjs";
import { build, markdown, render } from "./build.mjs";
import { CSP } from "./headers.mjs";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";

// app-v0.12's file names on GitHub, as published
const fixture = JSON.parse(readFileSync(new URL("./fixture.json", import.meta.url), "utf8"));

// a minisign key and signatures as Tauri writes them (the files in base64)
function keyPair() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const id = randomBytes(8);
  const raw = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url");
  const pub = `untrusted comment: minisign public key\n${Buffer.concat([Buffer.from("Ed"), id, raw]).toString("base64")}\n`;
  return { id, privateKey, tauri: Buffer.from(pub).toString("base64") };
}
function signed(k, data, comment) {
  const sig = sign(null, createHash("blake2b512").update(data).digest(), k.privateKey);
  const global = sign(null, Buffer.concat([sig, Buffer.from(comment)]), k.privateKey);
  const text = `untrusted comment: signature\n${Buffer.concat([Buffer.from("ED"), k.id, sig]).toString("base64")}\ntrusted comment: ${comment}\n${global.toString("base64")}\n`;
  return Buffer.from(text).toString("base64");
}

const API = "https://api.github.com/repos/David-Bascom05/Commonty/releases/tags/";
const base = (v) => `https://github.com/David-Bascom05/Commonty/releases/download/app-v${v}`;
const BASE = base("0.12");

// the files a release of `v` publishes, named as app-v0.12's are (both Mac
// disk images and updater packages, updater signatures on all but the
// disk images)
function names(v) {
  return fixture.assets.map((n) => n.replaceAll("0.12", v));
}

// GitHub as release `v` signed with `k`, with a signed SHA256SUMS when
// `sums`; `change` alters it before serving
function github(k, change = (x) => x, { v = "0.12", sums = false } = {}) {
  const w = {
    index: Buffer.from(JSON.stringify({ kind: "app", version: v, tag: `app-v${v}`, base: base(v) })),
    files: new Map(),
    release: { tag_name: `app-v${v}`, draft: false, prerelease: false, published_at: "2026-12-10T23:46:04Z" },
  };
  for (const name of names(v)) {
    if (name.endsWith(".sig") || name.endsWith(".minisig")) continue;
    const body = Buffer.from(`the bytes of ${name}`);
    w.files.set(name, body);
    if (!name.endsWith(".dmg") && name !== "update.json") {
      w.files.set(`${name}.sig`, Buffer.from(signed(k, body, `timestamp:1\tfile:${name}\tversion:${v}.0`)));
    }
  }
  if (sums) {
    const lines = Object.values(kinds(v)).map((n) => `${createHash("sha256").update(w.files.get(n)).digest("hex")}  ${n}`);
    w.files.set("SHA256SUMS", Buffer.from(lines.join("\n") + "\n"));
    w.files.set("SHA256SUMS.sig", Buffer.from(signed(k, w.files.get("SHA256SUMS"), `timestamp:1\tfile:SHA256SUMS\tversion:${v}.0`)));
  }
  w.indexSig = Buffer.from(signed(k, w.index, `timestamp:1\tfile:app.json\tversion:${v}`));
  change(w);
  w.release.assets ??= [...w.files].map(([name, body]) => ({ name, size: body.length,
    digest: `sha256:${createHash("sha256").update(body).digest("hex")}`, browser_download_url: `${base(v)}/${name}` }));
  return async (url) => {
    if (url === INDEX) return new Response(w.index);
    if (url === `${INDEX}.sig`) return new Response(w.indexSig);
    if (url.startsWith(API)) return Response.json(w.release);
    const name = url.startsWith(`${base(v)}/`) && url.slice(base(v).length + 1);
    if (name && w.files.has(name)) return new Response(w.files.get(name));
    return new Response("no", { status: 404 });
  };
}

const key = keyPair();
const rel = await latest({ key: key.tauri, fetcher: github(key) });

test("the release app.json names, each file's fingerprint from its signed bytes", () => {
  assert.equal(rel.version, "0.12");
  assert.equal(rel.tag, "app-v0.12");
  assert.equal(rel.files.apk.name, "commonty-0.12.apk");
  assert.equal(rel.files.appimage.url, `${BASE}/Commonty_0.12.0_amd64.AppImage`);
  assert.equal(rel.files.msi.sha256, createHash("sha256").update("the bytes of Commonty_0.12.0_x64_en-US.msi").digest("hex"));
  // before SUMS_SINCE a Mac gets the signed app, never the unsigned disk image
  assert.equal(rel.files.macArm.name, "Commonty_0.12.0_aarch64.app.tar.gz");
  assert.equal(rel.files.macIntel.name, "Commonty_0.12.0_x86_64.app.tar.gz");
  assert.ok(Object.values(rel.files).every((f) => /^[0-9a-f]{64}$/.test(f.sha256)));
  assert.deepEqual(Object.keys(rel.files).sort(), [...KINDS].sort());
  // app-v0.12 as published has every file the site offers for it
  for (const n of Object.values(kinds("0.12"))) assert.ok(fixture.assets.includes(n), n);
});

test("refused: another key, a tampered app.json, a bad signature, a tag or version mismatch, a digest mismatch", async () => {
  const other = keyPair();
  const refused = (change, re) => assert.rejects(latest({ key: key.tauri, fetcher: github(key, change) }), re);
  await assert.rejects(latest({ key: other.tauri, fetcher: github(key) }), /another key/);
  await refused((w) => { w.index = Buffer.from(w.index.toString().replace("0.12", "0.13")); }, /not signed with the update key/);
  await refused((w) => { w.indexSig = Buffer.from(signed(other, w.index, "x")); }, /another key/);
  await refused((w) => {
    w.index = Buffer.from(JSON.stringify({ kind: "app", version: "0.12", tag: "app-v0.12", base: "https://example.com/x" }));
    w.indexSig = Buffer.from(signed(key, w.index, "x"));
  }, /does not name an app release/);
  await refused((w) => { w.release.tag_name = "app-v0.11"; }, /GitHub answered app-v0.11/);
  await refused((w) => { w.release.prerelease = true; }, /not published/);
  await refused((w) => { w.files.set("commonty-0.12.apk", Buffer.from("something else")); }, /not signed with the update key/);
  await refused((w) => {
    const body = w.files.get("commonty-0.12.apk");
    w.files.set("commonty-0.12.apk.sig", Buffer.from(signed(key, body, "timestamp:1\tfile:commonty-0.12.apk\tversion:0.11.0")));
  }, /names commonty-0.12.apk 0.11.0/);
  await refused((w) => {
    w.release.assets = [...w.files].map(([name, body]) => ({ name, size: body.length,
      digest: `sha256:${"0".repeat(64)}`, browser_download_url: `${BASE}/${name}` }));
  }, /GitHub's SHA-256 is not the signed file's/);
  await refused((w) => { w.files.delete("Commonty_0.12.0_x64_en-US.msi"); }, /has no Commonty_0.12.0_x64_en-US.msi/);
});

test("refused: a stripped signature, a replayed older index, a file not named for the version", async () => {
  const refused = (change, re, opts = {}) => assert.rejects(latest({ key: key.tauri, fetcher: github(key, change), ...opts }), re);
  for (const name of ["Commonty_0.12.0_amd64.AppImage", "Commonty_0.12.0_amd64.deb", "Commonty_0.12.0_x64-setup.exe",
    "Commonty_0.12.0_x64_en-US.msi", "commonty-0.12.apk", "Commonty_0.12.0_aarch64.app.tar.gz", "Commonty_0.12.0_x86_64.app.tar.gz"]) {
    await refused((w) => { w.files.delete(`${name}.sig`); }, new RegExp(`${name.replace(/\./g, "\\.")} has no signature`));
  }
  // an index older than the live site, compared as numbers (0.9 < 0.12)
  await refused(() => {}, /names 0.12, older than 0.13/, { minimum: "0.13" });
  assert.equal((await latest({ key: key.tauri, fetcher: github(key), minimum: "0.9" })).version, "0.12");
  // a file not named for 0.12 is not offered, whatever matches loosely
  await refused((w) => {
    const body = w.files.get("commonty-0.12.apk");
    w.files.delete("commonty-0.12.apk");
    w.files.delete("commonty-0.12.apk.sig");
    w.files.set("commonty-0.11.apk", body);
    w.files.set("commonty-0.11.apk.sig", Buffer.from(signed(key, body, "timestamp:1\tfile:commonty-0.11.apk\tversion:0.12.0")));
  }, /has no commonty-0.12.apk/);
});

test("from SUMS_SINCE a signed SHA256SUMS is required, names every file, and gives the disk images", async () => {
  assert.equal(SUMS_SINCE, "0.13");
  const v = SUMS_SINCE;
  const r = await latest({ key: key.tauri, fetcher: github(key, undefined, { v, sums: true }) });
  assert.equal(r.files.macArm.name, `Commonty_${v}.0_aarch64.dmg`);
  assert.equal(r.files.macArm.sha256, createHash("sha256").update(`the bytes of Commonty_${v}.0_aarch64.dmg`).digest("hex"));
  const refused = (change, re, sums = true) => assert.rejects(latest({ key: key.tauri, fetcher: github(key, change, { v, sums }) }), re);
  // without it, even with every package's own signature
  await refused(() => {}, /app-v0.13 has no signed SHA256SUMS/, false);
  await refused((w) => { w.files.delete("SHA256SUMS.sig"); }, /no signed SHA256SUMS/);
  await refused((w) => { w.files.set("SHA256SUMS.sig", Buffer.from(signed(keyPair(), w.files.get("SHA256SUMS"), "timestamp:1\tfile:SHA256SUMS\tversion:0.13.0"))); }, /another key/);
  await refused((w) => { w.files.set("SHA256SUMS.sig", Buffer.from(signed(key, w.files.get("SHA256SUMS"), "timestamp:1\tfile:SHA256SUMS\tversion:0.12.0"))); }, /SHA256SUMS's signature/);
  await refused((w) => {
    const text = w.files.get("SHA256SUMS").toString().split("\n").filter((l) => !l.endsWith("_x64.dmg")).join("\n");
    w.files.set("SHA256SUMS", Buffer.from(text));
    w.files.set("SHA256SUMS.sig", Buffer.from(signed(key, w.files.get("SHA256SUMS"), "timestamp:1\tfile:SHA256SUMS\tversion:0.13.0")));
  }, /does not name Commonty_0.13.0_x64.dmg/);
  await refused((w) => { w.files.set("Commonty_0.13.0_x64.dmg", Buffer.from("swapped")); w.release.assets = undefined; }, /GitHub's SHA-256 is not the signed file's/);
});

test("app/sign-sums.sh signs exactly the files the site offers from SUMS_SINCE", () => {
  const script = readFileSync(new URL("../../app/sign-sums.sh", import.meta.url), "utf8");
  const listed = [...script.matchAll(/"((?:Commonty|commonty)[^"]+)"/g)].map((m) => m[1].replace(/\$\{v\}/g, "0.13.0").replace(/\$\{version\}/g, "0.13"));
  assert.deepEqual(listed.sort(), Object.values(kinds("0.13")).sort());
  assert.match(script, /file:SHA256SUMS\tversion:\$v"/);
});

test("the update key in the app is the one deploy checks with", () => {
  const conf = JSON.parse(readFileSync(new URL("../../app/tauri/tauri.conf.json", import.meta.url), "utf8"));
  assert.match(Buffer.from(conf.plugins.updater.pubkey, "base64").toString(), /minisign public key/);
  const deploy = readFileSync(new URL("./deploy.sh", import.meta.url), "utf8");
  assert.match(deploy, /plugins\.updater\.pubkey/);
  assert.match(deploy, /minimum: process\.env\.MINIMUM/);
});

test("a path no file matches gets the 404 page with status 404", async () => {
  const env = { ASSETS: { fetch: async (r) => new URL(r.url).pathname === "/404"
    ? new Response("<h1>Nothing here</h1>", { headers: { "content-type": "text/html" } })
    : new Response("", { status: 404 }) } };
  const r = await worker.fetch(new Request("https://commonty.org/nope"), env);
  assert.equal(r.status, 404);
  assert.match(await r.text(), /Nothing here/);
  assert.equal(r.headers.get("content-security-policy"), CSP);
  const found = { ASSETS: { fetch: async () => new Response("page") } };
  assert.equal((await worker.fetch(new Request("https://commonty.org/"), found)).status, 200);
});

test("markdown: headings with ids, lists, code, notes and links, escaped", () => {
  const md = markdown("Intro with `a<b>` and [the page](/download/).\n\n## Two words\n\n1. one\n2. **two**\n\n```\nx < y\n```\n\n> **Note.** Kept.\n");
  assert.match(md.html, /<p class="intro">Intro with <code>a&lt;b&gt;<\/code> and <a href="\/download\/">the page<\/a>\.<\/p>/);
  assert.match(md.html, /<h2 id="two-words">Two words<\/h2>/);
  assert.match(md.html, /<ol><li>one<\/li><li><b>two<\/b><\/li><\/ol>/);
  assert.match(md.html, /<pre><code>x &lt; y<\/code><\/pre>/);
  assert.match(md.html, /class="note"/);
  assert.deepEqual(md.headings, [{ id: "two-words", html: "Two words" }]);
  assert.throws(() => markdown("```\nopen"), /unclosed/);
});

test("templates refuse a value or partial they don't have", () => {
  assert.equal(render("{{a}} {{{b}}}", { a: "<x>", b: "<y>" }, {}, {}), "&lt;x&gt; <y>");
  assert.throws(() => render("{{a}}", {}, {}, {}), /no value a/);
  assert.throws(() => render("{{> p}}", {}, {}, {}), /no partial p/);
});

function walk(dir, base = dir) {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    return statSync(p).isDirectory() ? walk(p, base) : [p.slice(base.length)];
  });
}

test("the built site: every page, nothing inline, nothing from elsewhere, every link resolves", () => {
  const out = join(mkdtempSync(join(tmpdir(), "site-")), "out");
  build(out, rel);
  const files = walk(out);
  for (const p of ["/index.html", "/download/index.html", "/box/index.html", "/privacy/index.html",
    "/privacy/policy/index.html", "/docs/install/index.html", "/404.html", "/_headers", "/_redirects", "/docs/search.json"]) {
    assert.ok(files.includes(p), p);
  }
  assert.match(readFileSync(join(out, "_headers"), "utf8"), /Content-Security-Policy: default-src 'none'/);
  for (const f of files.filter((x) => x.endsWith(".html"))) {
    const html = readFileSync(join(out, f), "utf8");
    assert.doesNotMatch(html, /\sstyle=/, `${f}: inline style`);
    assert.doesNotMatch(html, /<style/, `${f}: style element`);
    assert.doesNotMatch(html, /\son[a-z]+=/, `${f}: inline handler`);
    for (const s of html.matchAll(/<script([^>]*)>/g)) {
      assert.ok(/src="\/assets\//.test(s[1]) || /type="application\/json"/.test(s[1]), `${f}: script ${s[1]}`);
    }
    // only links (<a href>) may go elsewhere; nothing is loaded from another origin
    for (const m of html.matchAll(/<(link|script|img|source|iframe)\b[^>]*(?:href|src)="(https?:)?\/\/[^"]*"/g)) {
      if (m[0].includes('rel="canonical"')) continue;
      assert.fail(`${f}: loads ${m[0]}`);
    }
    for (const m of html.matchAll(/(?:href|src)="(\/[^"#?]*)/g)) {
      const p = m[1];
      const ok = existsSync(join(out, p)) && statSync(join(out, p)).isFile()
        || existsSync(join(out, p, "index.html")) || p === "/docs/";
      assert.ok(ok, `${f}: ${p} goes nowhere`);
    }
    assert.match(html, /<html lang="en">/);
    assert.match(html, /<main[^>]*id="main"/, `${f}: main landmark`);
  }
  const dl = readFileSync(join(out, "download", "index.html"), "utf8");
  for (const k of Object.values(rel.files)) {
    assert.ok(dl.includes(`href="${k.url}"`), `download page links ${k.name}`);
    assert.ok(dl.includes(k.sha256), `download page shows ${k.name}'s fingerprint`);
  }
  assert.doesNotMatch(dl, /\.dmg/, "no unsigned disk image offered");
  assert.doesNotMatch(dl, /\.rpm|Fedora/);
  const home = readFileSync(join(out, "index.html"), "utf8");
  assert.doesNotMatch(home, /Passwords|Game servers<\/h3>|Status</);
  const box = readFileSync(join(out, "box", "index.html"), "utf8");
  assert.doesNotMatch(box, /The app can write it|no setup screens/i);
  const install = readFileSync(join(out, "docs", "install", "index.html"), "utf8");
  assert.ok(install.includes("chmod +x Commonty_0.12.0_amd64.AppImage"));
  assert.deepEqual(JSON.parse(readFileSync(join(out, "version.json"), "utf8")), { version: "0.12" });
  const stripped = { ...rel, files: { ...rel.files, deb: { ...rel.files.deb, sha256: null } } };
  assert.throws(() => build(join(out, "..", "again"), stripped), /Commonty_0.12.0_amd64.deb is not signed/);
  assert.match(readFileSync(join(out, "_redirects"), "utf8"), /^\/docs\/ \/docs\/install\/ 302$/m);
});
