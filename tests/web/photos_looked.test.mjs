// The editor's photo as the device draws it (app/web/screens/photos/looked.js),
// two edits told apart (steps.js), and marks of a later version (marks.js)
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { same, plain } from "../../app/web/screens/photos/steps.js";
import { hit, erased } from "../../app/web/screens/photos/marks.js";

globalThis.page = { el: (tag, props) => ({ tag, ...props, decode: async () => {} }) };
const code = readFileSync(new URL("../../app/web/screens/photos/looked.js", import.meta.url), "utf8").replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;");
const { looked } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
const turns = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };
const at = (amount) => ({ exposure: { v: 1, amount } });

test("one is drawn at a time, and the newest next", async () => {
  const asked = [], shown = [];
  const l = looked((tools) => new Promise((done) => asked.push([tools, done])), (img) => shown.push(img?.src ?? null), assert.fail);
  for (const n of [1, 2, 3]) l.want(at(n));
  assert.deepEqual(asked.map((a) => a[0]), [at(1)]);
  asked[0][1]("one");
  await turns();
  assert.deepEqual([asked.map((a) => a[0]), shown], [[at(1), at(3)], ["one"]], "2 is never drawn");
  l.want(at(3));
  asked[1][1]("three");
  await turns();
  assert.deepEqual([asked.length, shown], [2, ["one", "three"]]);
  // all off: as taken at once, and one still on its way is not shown over it
  l.want(at(4));
  l.want({});
  asked[2][1]("four");
  await turns();
  assert.deepEqual([shown, l.on], [["one", "three", null], false]);
});

test("one that fails is said, and the next is drawn", async () => {
  const shown = [], failed = [];
  let bad = true;
  const l = looked(async () => { if (bad) throw new Error("no"); return "ok"; }, (img) => shown.push(img.src), (e) => failed.push(e.message));
  l.want(at(1));
  await turns();
  bad = false;
  l.want(at(2));
  await turns();
  assert.deepEqual([shown, failed], [["ok"], ["no"]]);
});

test("an edit is the same whatever the order of its fields, and one from before tools", () => {
  const tools = { b: { v: 1, amount: 1 }, a: { amount: 2, v: 1 } };
  assert.ok(same({ ...plain(), tools }, { tools: { a: { v: 1, amount: 2 }, b: { amount: 1, v: 1 } } }));
  assert.ok(!same({ tools }, { tools: { a: tools.a } }));
  const { tools: _, ...older } = plain();
  assert.ok(same(older, plain()));
});

test("a mark of a later kind is left alone", () => {
  const later = { kind: "sticker", name: "star" }, size = { w: 100, h: 100 };
  assert.equal(hit([later], { x: 0.5, y: 0.5 }, size, 0.1, () => 0), -1);
  const marks = [later];
  assert.equal(erased(marks, { x: 0, y: 0 }, { x: 1, y: 1 }, 0.5, size, () => 0), marks);
});
