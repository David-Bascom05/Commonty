// The guide Monty offers for a question (app/web/monty/help.js), over the
// guides as they are written: node --test tests/web/monty_help.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { helps } from "../../app/web/monty/help.js";
import { unpack } from "../../app/web/screens/docs/guide.js";

const guide = fileURLToPath(new URL("../../docs/guide", import.meta.url));
const ids = readdirSync(guide, { recursive: true }).map((f) => f.replace(/\\/g, "/")).filter((f) => f.endsWith(".md")).map((f) => f.slice(0, -3));
const pages = unpack(ids.map((id) => `${id}\0${readFileSync(join(guide, `${id}.md`), "utf8")}\0`).join(""));

test("a question the guides answer gets its page first", () => {
  for (const [q, id] of [
    ["how do I share an album with my mum?", "apps/photos/share-an-album"],
    ["How do I add a box?", "your-boxes/add-a-box"],
    ["how do I add a device", "start-here/add-a-device"],
    ["can I import photos from Google?", "apps/photos/import"],
    ["what is a recovery key?", "start-here/recovery-key"],
    ["what happens to deleted photos?", "apps/photos/trash"],
    ["how do I clone a repo", "apps/git/clone"],
    ["how do I change my pin?", "start-here/lock-and-pin"],
    ["how can I get more storage", "your-boxes/storage"],
  ]) {
    const found = helps(pages, q);
    assert.equal(found[0]?.id, id, q);
    assert.ok(found.length <= 2 && found[0].title, q);
  }
});

test("anything else gets none", () => {
  for (const q of ["how long does an egg take?", "what is the capital of Australia?", "what can you do?", "how do I share a pizza fairly?", "can you write a letter to my landlord?",
    "how do I hang a picture?", "what is on this page?", "my albums", "open photos", "", "?", "wie teile ich ein Album?"]) {
    assert.deepEqual(helps(pages, q), [], q);
  }
});
