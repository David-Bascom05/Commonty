// The guides (docs/guide) and what reads them: the sidebar's order, the links
// between pages, the search, and every button they name
//   node --test tests/web/guide.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { around, folders, frontMatter, resolve, sections, slug, unpack } from "../../app/web/screens/docs/guide.js";
import { find, marked, passages } from "../../app/web/screens/docs/find.js";

const root = fileURLToPath(new URL("../..", import.meta.url));
const guide = join(root, "docs", "guide");
const files = (dir) => readdirSync(dir, { recursive: true }).map((f) => f.replace(/\\/g, "/"));
const written = files(guide).filter((f) => f.endsWith(".md")).map((f) => f.slice(0, -3)).sort();
const text = (id) => readFileSync(join(guide, `${id}.md`), "utf8");
const pages = unpack(written.map((id) => `${id}\0${text(id)}\0`).join(""));

test("every guide is in the sidebar once, with a title and a description", () => {
  const listed = sections(JSON.parse(readFileSync(join(guide, "order.json"), "utf8"))).flatMap((s) => s.pages);
  assert.deepEqual([...listed].sort(), written);
  for (const id of written) {
    const { meta } = frontMatter(text(id));
    assert.ok(meta.title && meta.description, id);
  }
});

test("the sidebar's folders hold every guide, and tell where each is", () => {
  const tree = folders(JSON.parse(readFileSync(join(guide, "order.json"), "utf8")), pages);
  for (const id of written) assert.ok(around(tree, id)?.length, id);
  assert.deepEqual(around(tree, "apps/photos/albums"), ["Apps", "Apps/Photos"]);
  assert.equal(around(tree, "apps/photos/none"), null);
  const paths = (list) => list.flatMap((e) => [e.path, ...paths(e.kids ?? [])]);
  assert.equal(new Set(paths(tree)).size, paths(tree).length);
});

test("every link and picture in a guide is there", () => {
  const all = files(guide);
  for (const [id, page] of pages) {
    for (const [, image, link] of page.body.matchAll(/(!?)\[[^\]]*\]\(([^)\s]+)\)/g)) {
      const dir = id.split("/").slice(0, -1).join("/");
      if (image) { assert.ok(all.includes(dir ? `${dir}/${link}` : link), `${id}: ${link}`); continue; }
      const to = resolve(id, link);
      if (!to) { assert.match(link, /^https:\/\//, `${id}: ${link}`); continue; }
      assert.ok(pages.has(to.id), `${id}: ${link}`);
      const heads = pages.get(to.id).body.split("\n").filter((l) => /^#{2,3} /.test(l)).map((l) => slug(l.replace(/^#+ /, "")));
      if (to.hash) assert.ok(heads.includes(to.hash), `${id}: ${link}`);
    }
  }
});

// what another program calls its own buttons
const OTHERS = ["More info", "Run anyway", "System Settings", "Privacy & Security", "Open Anyway"];

test("every button a guide names in bold is on a screen", () => {
  const web = join(root, "app", "web");
  const screens = files(web).filter((f) => /\.(js|html)$/.test(f) && !/^(vendor|guide|screens\/docs)\/|\.test\./.test(f))
    .map((f) => readFileSync(join(web, f), "utf8")).join("\n");
  // a whole string as written: "Name", 'Name' or `Name`
  const shown = (name) => [`"${name}"`, `'${name}'`, `\`${name}\``].some((q) => screens.includes(q));
  // in developers/, bold is also other things (commands, GitHub's words)
  for (const [id, page] of pages) {
    if (id.startsWith("developers/")) continue;
    for (const [, bold] of page.body.matchAll(/\*\*([^*]+)\*\*/g)) {
      // a whole sentence in bold is stress, not a name
      if (/[.!?]$/.test(bold)) continue;
      for (const name of bold.split(" → ")) assert.ok(shown(name) || OTHERS.includes(name), `${id}: no screen says "${name}"`);
    }
  }
});

test("a link from a page resolves from its folder", () => {
  assert.deepEqual(resolve("apps/files/index", "share.md#people"), { id: "apps/files/share", hash: "people" });
  assert.deepEqual(resolve("apps/files/index", "../../start-here/join.md"), { id: "start-here/join", hash: "" });
  assert.deepEqual(resolve("start-here/join", "#your-recovery-key"), { id: "start-here/join", hash: "your-recovery-key" });
  for (const out of ["https://commonty.org/download/", "mailto:a@b.c", "/docs/install/", "javascript:alert(1)"]) assert.equal(resolve("x", out), null, out);
});

const searched = (map) => [...map.values()].map((p) => ({ ...p, passages: passages(p.body) }));
const words = (list) => list.map((p) => p.text).join("");
const hits = (list) => list.filter((p) => p.hit).map((p) => p.text);

test("search wants every word, and a title comes first", () => {
  const some = searched(unpack("a\0---\ntitle: Albums\n---\nMake one.\0b\0---\ntitle: Upload\n---\nPut albums of **photos** here.\0"));
  const ids = (q) => find(some, q).map((r) => r.page.id);
  assert.deepEqual(ids("albums"), ["a", "b"]);
  assert.deepEqual(ids("photos albums"), ["b"]);
  assert.deepEqual(ids("  "), []);
  assert.deepEqual(ids("film"), []);
});

test("a guide is found once, where it says the most of what is asked", () => {
  const body = "A key opens a door.\n\n## Doors\n\n- Any door.\n- A [spare](x.md) `key` for the *old* door\n  is under the mat.\n\n```\nkey door\n```\n\n| Key | Door |\n|---|---|\n| red | left |\n";
  const [r, ...more] = find(searched(unpack(`a\0---\ntitle: Home\n---\n${body}\0`)), "spare door");
  assert.equal(more.length, 0);
  assert.equal(r.head, "Doors");
  assert.equal(words(r.text), "A spare key for the *old* door is under the mat.");
  assert.deepEqual(hits(r.text), ["spare", "door"]);
  assert.deepEqual(passages(body).map((p) => p.text).slice(-3), ["key door", "Key, Door", "red, left"]);
});

test("what is shown around a word is short, and the word is near its beginning", () => {
  for (const q of ["box", "recovery key", "photos", "command", "a", "commonty"]) {
    const found = find(searched(pages), q);
    assert.ok(found.length, q);
    for (const r of found) {
      const text = words(r.text), asked = q.split(" ");
      assert.ok(text.length <= 160, `${q}: ${text}`);
      if (hits(r.text).length) assert.ok(words(r.text.slice(0, r.text.findIndex((p) => p.hit))).length <= 28, `${q}: ${text}`);
      else assert.ok(asked.every((w) => r.page.title.toLowerCase().includes(w)), `${q}: ${r.page.id}`);
      if (r.head) assert.ok(r.page.body.includes("## "), r.page.id);
    }
  }
});

test("words are marked as written, the longest where two begin", () => {
  assert.deepEqual(marked("Boxes box", ["box", "boxes"]), [{ text: "Boxes", hit: true }, { text: " ", hit: false }, { text: "box", hit: true }]);
  assert.deepEqual(marked("İbox", ["box"]), [{ text: "İbox", hit: false }]);
});
