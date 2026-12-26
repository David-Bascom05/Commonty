import { test } from "node:test";
import assert from "node:assert/strict";
import { isOwn, ownName, putEdits, said, lookOf } from "./files.js";

const own = `.commonty/pages/${"ab".repeat(16)}/f/${"0".repeat(16)}/plan.pdf`;

test("a page's own file is told from one of Files", () => {
  assert.ok(isOwn(own));
  assert.equal(ownName(own), "plan.pdf");
  for (const n of [null, "", "Trip/plan.pdf", `${own}/x`, own.replace("/f/", "/u/")]) assert.ok(!isOwn(n), String(n));
});

test("files go into an empty line, the next behind it, in their order", () => {
  let n = 0;
  const ids = () => `n${++n}`;
  const two = [{ name: "a", size: 1 }, { name: "b", size: 2 }];
  const e = putEdits("x", true, two, ids);
  assert.deepEqual(e.map((x) => [x.do, x.block ?? x.new, x.value ?? x.after ?? x.type ?? x.text]), [
    ["set_text", "x", ""], ["set_type", "x", "file"], ["set_prop", "x", "a"], ["set_prop", "x", 1],
    ["add_block", "n1", "x"], ["set_prop", "n1", "b"], ["set_prop", "n1", 2]]);
});

test("a line with words stays, and the files stand behind it", () => {
  const e = putEdits("x", false, [{ name: "a", size: 1 }], () => "n1");
  assert.deepEqual(e[0], { do: "add_block", after: "x", new: "n1", type: "file" });
  assert.ok(e.every((x) => x.do !== "set_text"));
});

test("a card says why a file cannot be opened", () => {
  assert.match(said({ state: "coming" }), /Not on this device yet/);
  for (const s of ["here", "boxes"]) assert.equal(said({ state: s }), "");
});

test("what a page shows of a file itself", () => {
  for (const [name, look] of [["a.PNG", "image"], ["b.jpeg", "image"], ["c.mov", "video"], ["d.opus", "audio"], ["e.pdf", ""], ["f.svg", ""], ["png", ""]]) assert.equal(lookOf(name), look, name);
});
