// The text of Projects' descriptions and comments: its checklist marks, and that
// all of it is written in the editor every app shares, whose own tests have Enter
// in a list, bold and italic (tests/window/editor.mjs, app/web/shared/editor)
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

// (the editor's parts need a window: only what is worked out is tried here)
const text = await readFile(new URL("../../app/web/shared/editor/text.js", import.meta.url), "utf8");
globalThis.window = globalThis.document = { addEventListener() {} };
const { tasks, ticked } = await import(`data:text/javascript,${encodeURIComponent(text.replace(/^import .*$/gm, ""))}`);

test("a checklist's marks are found where they are drawn, and none in code", () => {
  const text = "Before\n- [ ] one\n  * [x] two\n1. [X] three\n> - [ ] four\n```\n- [ ] code\n```\n- [] no\n[ ] no\n- [ ]no\n- - [ ] five\n~~~js\n- [x] code\n```\n~~~\n+ [ ] six";
  assert.equal(tasks(text).map((i) => text[i]).join(""), " xX   ");
  assert.equal(ticked(text, 0), text.replace("[ ] one", "[x] one"));
  assert.equal(ticked(text, 2), text.replace("[X] three", "[ ] three"));
  assert.equal(ticked(text, 5), text.replace("[ ] six", "[x] six"));
  assert.equal(ticked(text, 6), text);
});

test("@ offers whom a word begins, and nobody once they are named", async () => {
  const at = await readFile(new URL("../../app/web/screens/projects/written.js", import.meta.url), "utf8");
  globalThis.document = { addEventListener() {} };
  const { whom } = await import(`data:text/javascript,${encodeURIComponent(at.replace(/^import .*$/gm, ""))}`);
  const people = [["ann", "Ann Li"], ["bob.smith", "Bob Smith"], ["zoe", "Zoë Lind"]].map(([account, name]) => ({ account, name }));
  const who = (text, at = text.length) => whom(people, text, at)?.hits.map((h) => h.link).join() ?? null;
  assert.deepEqual(["@", "ask @li", "(@ZOE", "@bob sm", "@bob.s", "@nobody"].map((t) => who(t)), ["ann,bob.smith,zoe", "ann,zoe", "zoe", "bob.smith", "bob.smith", ""]);
  assert.deepEqual(["ann@x", "@ann ", "@ann l", "no one"].map((t) => who(t)), [null, null, null, null]);
  assert.deepEqual([who("@an is here", 3), who("@an is here")], ["ann", null]);
  const { from, to } = whom(people, "ask @li", 7).hits[0];
  assert.deepEqual([from, to], [4, 7]);
});

test("every long text is written in the one editor", async () => {
  const { readdir } = await import("node:fs/promises");
  const at = new URL("../../app/web/screens/projects/", import.meta.url), found = [];
  for (const f of await readdir(at)) {
    if (!f.endsWith(".js") || f === "written.js") continue;
    for (const line of (await readFile(new URL(f, at), "utf8")).split("\n")) if (line.includes('el("textarea"') && !/ariaLabel: "(Title|Days off, one a line)"/.test(line)) found.push(`${f}: ${line.trim()}`);
  }
  assert.deepEqual(found, []);
});
