import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, statSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import worker, { release } from "./worker.js";
import { fromGitHub, latest, INDEX } from "./release.mjs";
import { build, markdown, render } from "./build.mjs";
import { CSP } from "./headers.mjs";

const fixture = JSON.parse(readFileSync(new URL("./fixture.json", import.meta.url), "utf8"));
const rel = fromGitHub(fixture);

// GitHub as the fixture: the updater's pointer, then the release by tag
const github = (over = {}) => async (url) => {
  if (url === INDEX) return over.index ?? Response.json({ kind: "app", version: "0.12", tag: "app-v0.12" });
  if (url.endsWith("/releases/tags/app-v0.12")) return over.release ?? Response.json(fixture);
  return new Response("no", { status: 404 });
};

test("a release's files by kind, with their sizes and fingerprints", () => {
  assert.equal(rel.version, "0.12");
  assert.equal(rel.files.apk.name, "commonty-0.12.apk");
  assert.equal(rel.files.appimage.name, "Commonty_0.12.0_amd64.AppImage");
  assert.equal(rel.files.dmgArm.name, "Commonty_0.12.0_aarch64.dmg");
  assert.equal(rel.files.dmgIntel.name, "Commonty_0.12.0_x64.dmg");
  assert.match(rel.files.msi.sha256, /^[0-9a-f]{64}$/);
  assert.equal(rel.notes, "https://github.com/David-Bascom05/Commonty/releases/tag/app-v0.12");
});

test("a release missing a file, a fingerprint, or not an app release is refused", () => {
  assert.throws(() => fromGitHub({ ...fixture, assets: fixture.assets.filter((a) => !a.name.endsWith(".msi")) }), /no msi/);
  assert.throws(() => fromGitHub({ ...fixture, assets: fixture.assets.map((a) => ({ ...a, digest: null })) }), /SHA-256/);
  assert.throws(() => fromGitHub({ ...fixture, tag_name: "v0.44" }), /not an app release/);
  assert.throws(() => fromGitHub({ ...fixture, prerelease: true }), /not published/);
  const elsewhere = fixture.assets.map((a) => ({ ...a, browser_download_url: `https://example.com/${a.name}` }));
  assert.throws(() => fromGitHub({ ...fixture, assets: elsewhere }), /not on the release/);
});

test("the newest release is the one the updater's pointer names", async () => {
  assert.deepEqual(await latest(github()), rel);
  await assert.rejects(latest(github({ index: Response.json({ tag: "v0.44" }) })), /names v0.44/);
});

test("/release.json: from GitHub, cached, and a 502 the page ignores when GitHub fails", async () => {
  const store = new Map();
  const cache = { match: async (k) => store.get(k.url)?.clone(), put: async (k, r) => { store.set(k.url, r); } };
  const req = new Request("https://commonty.org/release.json");
  const r = await release(req, github(), cache);
  assert.equal(r.status, 200);
  assert.equal(r.headers.get("content-security-policy"), CSP);
  assert.deepEqual(await r.json(), rel);
  const again = await release(req, async () => { throw new Error("not asked"); }, cache);
  assert.deepEqual(await again.json(), rel);
  const down = await release(req, github({ release: new Response("", { status: 403 }) }), null);
  assert.equal(down.status, 502);
});

test("a path no file matches gets the 404 page with status 404", async () => {
  const env = { ASSETS: { fetch: async (r) => new URL(r.url).pathname === "/404"
    ? new Response("<h1>Nothing here</h1>", { headers: { "content-type": "text/html" } })
    : new Response("", { status: 404 }) } };
  const r = await worker.fetch(new Request("https://commonty.org/nope"), env);
  assert.equal(r.status, 404);
  assert.match(await r.text(), /Nothing here/);
  assert.equal(r.headers.get("content-security-policy"), CSP);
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
        || existsSync(join(out, p, "index.html")) || p === "/docs/" || p === "/release.json";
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
  assert.doesNotMatch(dl, /\.rpm|Fedora/);
  const home = readFileSync(join(out, "index.html"), "utf8");
  assert.doesNotMatch(home, /Passwords|Game servers<\/h3>|Status</);
  const box = readFileSync(join(out, "box", "index.html"), "utf8");
  assert.doesNotMatch(box, /The app can write it|no setup screens/i);
  const install = readFileSync(join(out, "docs", "install", "index.html"), "utf8");
  assert.ok(install.includes("chmod +x Commonty_0.12.0_amd64.AppImage"));
  assert.match(readFileSync(join(out, "_redirects"), "utf8"), /^\/docs\/ \/docs\/install\/ 302$/m);
});
