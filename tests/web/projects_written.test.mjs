// The text of Projects' descriptions and comments: its checklist marks, the
// next item at Enter, and bold and italic (app/web/screens/projects/written.js)
import test from "node:test";
import assert from "node:assert/strict";
globalThis.HTMLElement = class {};
const { marked, nextItem, tasks, ticked } = await import("../../app/web/screens/projects/written.js");

const put = (text, x) => text.slice(0, x.from) + x.text + text.slice(x.to);

test("a checklist's marks are found where they are drawn, and none in code", () => {
  const text = "Before\n- [ ] one\n  * [x] two\n1. [X] three\n> - [ ] four\n```\n- [ ] code\n```\n- [] no\n[ ] no\n- [ ]no\n- - [ ] five\n~~~js\n- [x] code\n```\n~~~\n+ [ ] six";
  assert.equal(tasks(text).map((i) => text[i]).join(""), " xX   ");
  assert.equal(ticked(text, 0), text.replace("[ ] one", "[x] one"));
  assert.equal(ticked(text, 2), text.replace("[X] three", "[ ] three"));
  assert.equal(ticked(text, 5), text.replace("[ ] six", "[x] six"));
  assert.equal(ticked(text, 6), text);
});

test("Enter goes on with a list, and ends it on an empty item", () => {
  const after = (text, at = text.length) => { const x = nextItem(text, at); return x && put(text, x); };
  assert.equal(after("- milk"), "- milk\n- ");
  assert.equal(after("a\n  9. nine"), "a\n  9. nine\n  10. ");
  assert.equal(after("- [x] done"), "- [x] done\n- [ ] ");
  assert.equal(after("- one two", 5), "- one\n-  two");
  assert.equal(after("- milk\n- "), "- milk\n");
  assert.equal(after("- [ ] a\n- [ ] "), "- [ ] a\n");
  for (const plain of ["", "milk", "-milk", "2026 was", "**bold**"]) assert.equal(after(plain), null, plain);
  assert.equal(nextItem("- milk", 0), null, "before the mark");
});

test("bold and italic are put on and taken off again", () => {
  const on = marked("fix the gate", 4, 7, "**");
  const bold = put("fix the gate", on);
  assert.equal(bold, "fix **the** gate");
  assert.equal(bold.slice(on.a, on.b), "the");
  assert.equal(put(bold, marked(bold, on.a, on.b, "**")), "fix the gate");
  assert.equal(put(bold, marked(bold, on.a, on.b, "*")), "fix ***the*** gate");
  assert.equal(put("*it*", marked("*it*", 1, 3, "*")), "it");
  assert.equal(put("ab", marked("ab", 1, 1, "**")), "a****b");
});

test("every long text is written in the one editor", async () => {
  const { readdir, readFile } = await import("node:fs/promises");
  const at = new URL("../../app/web/screens/projects/", import.meta.url), found = [];
  for (const f of await readdir(at)) {
    if (!f.endsWith(".js") || f === "written.js") continue;
    for (const line of (await readFile(new URL(f, at), "utf8")).split("\n")) if (line.includes('el("textarea"') && !/ariaLabel: "(Title|Days off, one a line)"/.test(line)) found.push(`${f}: ${line.trim()}`);
  }
  assert.deepEqual(found, []);
});
