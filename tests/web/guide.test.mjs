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
import { follow, read, steps } from "./guide-walk.mjs";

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

// the scripts of the window, by the folder of screens they are in
const web = join(root, "app", "web");
const scripts = files(web).filter((f) => /\.(js|html)$/.test(f) && !/^(vendor|guide|screens\/docs)\/|\.test\./.test(f))
  .map((f) => ({ f, code: readFileSync(join(web, f), "utf8") }));
const inside = (dir) => scripts.filter((s) => s.f.startsWith(`${dir}/`)).map((s) => s.code).join("\n");
// what is on every screen: the window's own, the header and Home, and the kit's
const FRAME = scripts.filter((s) => !s.f.startsWith("screens/") || /^screens\/[^/]+$/.test(s.f)).map((s) => s.code).join("\n");
// an app's name on Home, and the folder of its screens
const APPS = new Map([...readFileSync(join(web, "apps.js"), "utf8").matchAll(/\{ key: "(\w+)", name: "([^"]+)"/g)].map((m) => [m[2], m[1]]));
APPS.set("Settings", "settings");
const SCREENS = new Map([...APPS.values()].map((key) => [key, inside(`screens/${key}`)]));
// signing in and Settings are what the guides outside an app are about
const GENERAL = [inside("screens/signin"), SCREENS.get("settings")];
// a whole string as written: "Name", 'Name' or `Name`
const shown = (code, name) => [`"${name}"`, `'${name}'`, `\`${name}\``].some((q) => code.includes(q));

// the names in bold on page `id` that are not on the screens it is about: its
// own app's, those of an app it names in bold (Settings among them), and what
// is on every screen
function missing(id, body) {
  const [top, app] = id.split("/");
  const names = [...body.matchAll(/\*\*([^*]+)\*\*/g)].map((m) => m[1].replace(/\s+/g, " "))
    // a whole sentence in bold is stress, but in an app's guide what the app says
    .filter((b) => top === "apps" || !/[.!?]$/.test(b)).flatMap((b) => b.split(" → "));
  const own = top === "apps" ? [SCREENS.get(app)] : GENERAL;
  const code = [FRAME, ...own, ...names.filter((n) => APPS.has(n)).map((n) => SCREENS.get(APPS.get(n)))];
  return names.filter((n) => !OTHERS.includes(n) && !code.some((c) => shown(c, n)));
}

test("every button, menu and message a guide has in bold is on the screens of its app", () => {
  for (const id of pages.keys()) if (id.startsWith("apps/")) assert.ok(SCREENS.get(id.split("/")[1]), `${id}: no app of that name`);
  // in developers/, bold is also other things (commands, GitHub's words)
  const wrong = [...pages].filter(([id]) => !id.startsWith("developers/")).flatMap(([id, p]) => missing(id, p.body).map((n) => `${id}: its screens do not say "${n}"`));
  assert.deepEqual(wrong, []);
});

test("a name from another app's screens is found out, unless the guide goes there", () => {
  assert.deepEqual(missing("apps/files/x", "Press **New album**."), ["New album"]);
  assert.deepEqual(missing("apps/files/x", "Open **Photos** and press **New album**."), []);
  assert.deepEqual(missing("apps/photos/x", "Press **New album**, then **Nowhere to be seen**."), ["Nowhere to be seen"]);
  assert.deepEqual(missing("apps/files/x", "It says **Nothing is ever said so.**"), ["Nothing is ever said so."]);
});

// a walk of five screens: Home, Git's first page, its Settings (open on Keys), a search and a repository
const look = (app, at, names, pressed = []) => ({ app, at, names: [...at, ...names], pressed, wide: true });
const GIT = ["Repositories", "Notifications", "Settings"];
const walk = (...more) => read(JSON.stringify({ sections: ["shell", "git"], looks: [
  look("Commonty", ["Good morning"], ["Git", "Files"]),
  look("Git", ["Repositories"], [...GIT, "New"], [["Git"]]),
  look("Git", ["Settings", "Keys"], [...GIT, "New key", "Name", "Ends", "Make key"], [["Settings"]]),
  look("Git", ["Search"], GIT, [["Search"]]),
  look("Git", ["garden", "Code"], [...GIT, "Issues", "Clone", "Fork"], [["garden"]]), ...more] }));
const faults = (list, on = walk(), id = "apps/git/x") => follow(id, list, on, new Map([["Git", "git"], ["Files", "files"], ["Settings", "settings"]])).wrong.map((w) => `${w.from} > ${w.name}`);

test("a guide is followed screen by screen: a button that moved is found out", () => {
  assert.deepEqual(faults("1. In **Git**, click **Settings**, then **Keys**.\n2. Under **New key**, type a **Name** and click **Make key**."), []);
  // as Git's guide said when its keys had moved into its settings
  assert.deepEqual(faults("1. In **Git**, click **Keys**."), ["Git > Keys"]);
  assert.deepEqual(faults("1. Open **Git** and click **New**.\n2. Click **Fork**."), ["New > Fork"]);
  // Settings is in sight on every page, but not open on this one
  assert.deepEqual(faults("1. In **Git**, click **Settings**, then **Clone**."), ["Settings > Clone"]);
  // after a choice, whichever leads there
  assert.deepEqual(faults("1. Click **Settings** or **Clone**.\n2. Click **Fork**."), []);
});

test("what the walk did not see is said, not held against a guide", () => {
  const got = follow("apps/git/x", "1. In **Git**, click **Archive**.\n2. Click **Clone**.", walk(), new Map([["Git", "git"]]));
  assert.deepEqual([got.wrong, got.unseen], [[], ["Archive"]]);
  assert.deepEqual(faults("1. Open **Files** and click **Trash**."), []);
  assert.deepEqual(faults("1. Click **Clone**.\n\nThen:\n\n1. Click **Make key**."), []);
  assert.throws(() => read('{"sections":["shell"],"looks":null}'), /no screen/);
  assert.deepEqual(steps("**Out**\n\n1. Press **A**. On a phone, tap **B**.\n   - **C**\n").map((l) => l.map((s) => [s.name, s.phone])), [[["A", false], ["B", true]]]);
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
