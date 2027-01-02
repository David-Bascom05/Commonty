import { test } from "node:test";
import assert from "node:assert/strict";
import { isOwn, ownName, putEdits, said, lookOf, unseen, unstored } from "./files.js";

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

test("what the others on a shared page do not see is said", () => {
  const at = (name) => own.replace("plan.pdf", name);
  assert.deepEqual(unseen(null), []);
  assert.deepEqual(unseen({ files: [{ name: own, state: "here" }], loose: [] }), []);
  assert.deepEqual(unseen({ files: [{ name: own, state: "here", waits: true }] }), ["The others do not see plan.pdf yet: it is still to be sent."]);
  assert.deepEqual(unseen({ files: [{ name: own, state: "coming", waits: true }, { name: at("b.png"), state: "here", waits: true }, { name: at("c.png"), state: "boxes", waits: true }], loose: [{ photo: "ab" }, { file: "Money/taxes.pdf" }] }), [
    "The others do not see 1 photo, taxes.pdf and plan.pdf: they could not be copied into this page. Remove them and add them again.",
    "The others do not see b.png and c.png yet: they are still to be sent."]);
  assert.match(unseen({ loose: [{ photo: "ab" }] })[0], /^The others do not see 1 photo: it could not/);
});

test("what a page shows of a file itself", () => {
  for (const [name, look] of [["a.PNG", "image"], ["b.jpeg", "image"], ["c.mov", "video"], ["d.opus", "audio"], ["e.pdf", ""], ["f.svg", ""], ["png", ""]]) assert.equal(lookOf(name), look, name);
});

test("a file that could not be stored says why, and what to do", () => {
  assert.match(unstored({ why: "account" }), /your storage is full\. Delete/);
  assert.match(unstored({ why: "space" }), /this space has no room/);
  assert.match(unstored({ why: "boxes" }), /Make room/);
  assert.match(unstored({ why: "other" }), /tries again by itself/);
  assert.equal(unstored({ state: "here" }), "");
});
