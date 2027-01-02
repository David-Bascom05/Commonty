import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, statSync, existsSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import worker from "./worker.js";
import { latest, compareVersions, semver, INDEX, KINDS, SUMS_SINCE, kinds } from "./release.mjs";
import { build, markdown, render } from "./build.mjs";
import { CSP } from "./headers.mjs";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";

const hasMinisign = () => spawnSync("minisign", ["-v"]).status === 0;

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
  return fixture.assets.map((n) => n.replaceAll("0.12.0", semver(v)).replaceAll("0.12", v));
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
    if ((!name.endsWith(".dmg") || v !== "0.12") && name !== "update.json") {
      w.files.set(`${name}.sig`, Buffer.from(signed(k, body, `timestamp:1\tfile:${name}\tversion:${semver(v)}`)));
    }
  }
  if (sums) {
    const lines = Object.values(kinds(v)).map((n) => `${createHash("sha256").update(w.files.get(n)).digest("hex")}  ${n}`);
    w.files.set("SHA256SUMS", Buffer.from(lines.join("\n") + "\n"));
    w.files.set("SHA256SUMS.sig", Buffer.from(signed(k, w.files.get("SHA256SUMS"), `timestamp:1\tfile:SHA256SUMS\tversion:${semver(v)}`)));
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

test("a patch of a release, and the release after it, by their own names", async () => {
  for (const [v, whole] of [["0.15", "0.15.0"], ["0.15.3", "0.15.3"]]) {
    const r = await latest({ key: key.tauri, minimum: "0.14", fetcher: github(key, undefined, { v, sums: true }) });
    assert.deepEqual([r.version, r.tag, r.files.deb.name, r.files.macArm.name, r.files.apk.name],
      [v, `app-v${v}`, `Commonty_${whole}_amd64.deb`, `Commonty_${whole}_aarch64.dmg`, `commonty-${v}.apk`]);
  }
  const order = ["0.9", "0.14", "0.14.1", "0.14.3", "0.14.10", "0.15", "0.15.1", "1.0"];
  assert.deepEqual([...order].reverse().sort(compareVersions), order);
  const asked = (v, minimum) => latest({ key: key.tauri, minimum, fetcher: github(key, undefined, { v, sums: true }) });
  await assert.rejects(asked("0.15", "0.15.1"), /names 0.15, older than 0.15.1/);
  await assert.rejects(asked("0.15.1", "0.15.2"), /older than 0.15.2/);
  // one spelling, whoever signed it
  for (const v of ["0.15.0", "0.15.01", "0.15.1.2"]) await assert.rejects(asked(v, "0.14"), /names no version/);
  // a patch's file signed as the release's
  await assert.rejects(latest({ key: key.tauri, fetcher: github(key, (w) => {
    const n = "Commonty_0.15.3_amd64.deb";
    w.files.set(`${n}.sig`, Buffer.from(signed(key, w.files.get(n), `timestamp:1\tfile:${n}\tversion:0.15.0`)));
  }, { v: "0.15.3", sums: true }) }), /signature names Commonty_0.15.3_amd64.deb 0.15.0/);
});

test("from SUMS_SINCE a signed SHA256SUMS naming every file and each disk image's own signature are required", async () => {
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
  // a disk image without its own signature
  await refused((w) => { w.files.delete("Commonty_0.13.0_x64.dmg.sig"); }, /Commonty_0.13.0_x64.dmg has no signature/);
  // a file swapped after the manifest was signed, GitHub's digest following it
  await refused((w) => { w.files.set("Commonty_0.13.0_x64.dmg", Buffer.from("swapped")); }, /Commonty_0.13.0_x64.dmg is not the file SHA256SUMS names/);
  // a manifest signed over a package that is not the one its own signature covers
  await refused((w) => {
    w.files.set("Commonty_0.13.0_amd64.deb", Buffer.from("another build"));
    const lines = Object.values(kinds(v)).map((n) => `${createHash("sha256").update(w.files.get(n)).digest("hex")}  ${n}`);
    w.files.set("SHA256SUMS", Buffer.from(lines.join("\n") + "\n"));
    w.files.set("SHA256SUMS.sig", Buffer.from(signed(key, w.files.get("SHA256SUMS"), "timestamp:1\tfile:SHA256SUMS\tversion:0.13.0")));
  }, /not signed with the update key/);
  // GitHub without a digest for a file
  await refused((w) => {
    w.release.assets = [...w.files].map(([name, body]) => ({ name, size: body.length, browser_download_url: `${base(v)}/${name}` }));
  }, /GitHub has no SHA-256/);
  // a size that is not the bytes'
  await refused((w) => {
    w.release.assets = [...w.files].map(([name, body]) => ({ name, size: body.length + 1,
      digest: `sha256:${createHash("sha256").update(body).digest("hex")}`, browser_download_url: `${base(v)}/${name}` }));
  }, /bytes, GitHub says/);
});

for (const v of ["0.13", "0.15.3"]) test(`app/sign-sums.sh signs only verified files, and its SHA256SUMS passes the deploy's check: ${v}`, { skip: !hasMinisign() && !process.env.REQUIRE_MINISIGN && "no minisign on PATH" }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "sums-"));
  const run = (args, opts = {}) => spawnSync(args[0], args.slice(1), { encoding: "utf8", ...opts });
  // a minisign key with no password, and its public half as Tauri keeps it
  // an Ed25519 key, the kind Tauri's is: minisign 2 asks for one with -E,
  // earlier versions make nothing else and have no -E
  const gen = (more) => run(["minisign", "-G", ...more, "-W", "-p", join(dir, "k.pub"), "-s", join(dir, "k.sec")]);
  assert.equal(gen(["-E"]).status === 0 ? 0 : gen([]).status, 0);
  writeFileSync(join(dir, "update.key"), readFileSync(join(dir, "k.sec")).toString("base64"));
  const pub = readFileSync(join(dir, "k.pub")).toString("base64");
  const files = join(dir, "files");
  mkdirSync(files);
  const digests = {};
  for (const name of Object.values(kinds(v))) {
    writeFileSync(join(files, name), `the bytes of ${name}`);
    digests[name] = createHash("sha256").update(`the bytes of ${name}`).digest("hex");
    assert.equal(run(["minisign", "-S", "-s", join(dir, "k.sec"), "-m", join(files, name), "-x", join(dir, "s"),
      "-t", `timestamp:1\tfile:${name}\tversion:${semver(v)}`]).status, 0);
    writeFileSync(join(files, `${name}.sig`), readFileSync(join(dir, "s")).toString("base64"));
  }
  const sign = (answer = "y\n") => run(["bash", new URL("../../app/sign-sums.sh", import.meta.url).pathname, files, v, join(dir, "update.key")],
    { input: answer, env: { ...process.env, COMMONTY_UPDATE_PUBKEY: pub } });

  // shown, then refused without "y"
  let r = sign("n\n");
  assert.notEqual(r.status, 0);
  assert.match(r.stdout, new RegExp(`Commonty_${semver(v)}_x64.dmg`));
  assert.ok(!existsSync(join(files, "SHA256SUMS")));
  // a package whose signature is for another version
  const deb = `Commonty_${semver(v)}_amd64.deb`;
  const goodDeb = readFileSync(join(files, `${deb}.sig`));
  run(["minisign", "-S", "-s", join(dir, "k.sec"), "-m", join(files, deb), "-x", join(dir, "s"), "-t", `timestamp:1\tfile:${deb}\tversion:0.12.0`]);
  writeFileSync(join(files, `${deb}.sig`), readFileSync(join(dir, "s")).toString("base64"));
  r = sign();
  assert.notEqual(r.status, 0);
  assert.match(r.stderr, /its signature names/);
  writeFileSync(join(files, `${deb}.sig`), goodDeb);
  // a package that is not what its signature covers
  writeFileSync(join(files, deb), "another build");
  assert.match(sign().stderr, /not signed with the update key/);
  writeFileSync(join(files, deb), `the bytes of ${deb}`);
  // a disk image that is not the one signed, and one with no signature
  const dmg = `Commonty_${semver(v)}_x64.dmg`;
  writeFileSync(join(files, dmg), "swapped");
  assert.match(sign().stderr, /not signed with the update key/);
  writeFileSync(join(files, dmg), `the bytes of ${dmg}`);
  const dmgSig = readFileSync(join(files, `${dmg}.sig`));
  writeFileSync(join(files, `${dmg}.sig`), "");
  assert.notEqual(sign().status, 0);
  writeFileSync(join(files, `${dmg}.sig`), dmgSig);

  r = sign();
  assert.equal(r.status, 0, r.stderr);
  const sums = readFileSync(join(files, "SHA256SUMS"), "utf8");
  for (const [n, h] of Object.entries(digests)) assert.ok(sums.includes(`${h}  ${n}`), n);
  // the deploy's check takes the release it made, with an index signed by the same key
  const index = Buffer.from(JSON.stringify({ kind: "app", version: v, tag: `app-v${v}`, base: base(v) }));
  writeFileSync(join(dir, "app.json"), index);
  assert.equal(run(["minisign", "-S", "-s", join(dir, "k.sec"), "-m", join(dir, "app.json"), "-x", join(dir, "s"), "-t", "x"]).status, 0);
  const indexSig = readFileSync(join(dir, "s")).toString("base64");
  const served = new Map(readdirSync(files).map((n) => [n, readFileSync(join(files, n))]));
  const release = { tag_name: `app-v${v}`, published_at: "2026-12-20T00:00:00Z", assets: [...served].map(([name, body]) => ({ name, size: body.length,
    digest: `sha256:${createHash("sha256").update(body).digest("hex")}` })) };
  const fetcher = async (url) => {
    if (url === INDEX) return new Response(index);
    if (url === `${INDEX}.sig`) return new Response(indexSig);
    if (url.startsWith(API)) return Response.json(release);
    const name = url.slice(base(v).length + 1);
    return served.has(name) ? new Response(served.get(name)) : new Response("no", { status: 404 });
  };
  const got = await latest({ key: pub, fetcher });
  assert.equal(got.files.macIntel.sha256, digests[`Commonty_${semver(v)}_x64.dmg`]);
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
    "/privacy/policy/index.html", "/docs/start-here/install/index.html", "/404.html", "/_headers", "/_redirects", "/docs/search.json"]) {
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
  // a camera app's way in: the code stays after the #, the app is named
  const add = readFileSync(join(out, "add", "index.html"), "utf8");
  assert.match(add, /href="\/download\/"/);
  const links = JSON.parse(readFileSync(join(out, ".well-known", "assetlinks.json"), "utf8"));
  assert.equal(links[0].target.package_name, "org.commonty.app");
  assert.deepEqual(links[0].relation, ["delegate_permission/common.handle_all_urls"]);
  const box = readFileSync(join(out, "box", "index.html"), "utf8");
  assert.doesNotMatch(box, /The app can write it|no setup screens/i);
  const install = readFileSync(join(out, "docs", "start-here", "install", "index.html"), "utf8");
  assert.ok(install.includes("chmod +x Commonty_0.12.0_amd64.AppImage"));
  assert.deepEqual(JSON.parse(readFileSync(join(out, "version.json"), "utf8")), { version: "0.12" });
  const stripped = { ...rel, files: { ...rel.files, deb: { ...rel.files.deb, sha256: null } } };
  assert.throws(() => build(join(out, "..", "again"), stripped), /Commonty_0.12.0_amd64.deb is not signed/);
  // the sidebar's folders: those of the shown page are open, and only those
  const albums = readFileSync(join(out, "docs", "apps", "photos", "albums", "index.html"), "utf8");
  assert.deepEqual([...albums.matchAll(/<details data-folder="([^"]*)" open>/g)].map((m) => m[1]), ["Apps", "Apps/Photos"]);
  assert.equal(albums.match(/ aria-current="page"/g).length, 1);
  // the search's words, and where on its page each heading is
  const index = JSON.parse(readFileSync(join(out, "docs", "search.json"), "utf8"));
  assert.ok(files.includes(/data-search="([^"]+)"/.exec(albums)[1]), "the search's script");
  for (const p of index) {
    const html = readFileSync(join(out, p.url, "index.html"), "utf8");
    assert.ok(p.passages.length && p.place, p.url);
    for (const [head, id] of Object.entries(p.ids)) assert.ok(html.includes(` id="${id}"`), `${p.url}: ${head}`);
    for (const { head } of p.passages) assert.ok(!head || p.ids[head], `${p.url}: ${head}`);
  }
  assert.match(readFileSync(join(out, "_redirects"), "utf8"), /^\/docs\/ \/docs\/start-here\/what-commonty-is\/ 302$/m);
});
