import test from "node:test";
import assert from "node:assert/strict";
import { empty, member, guided, words, apply, applyAll, asked, chip, failed } from "./model.js";

test("a message shows working until the answer", () => {
  let s = member(empty(), "hi");
  assert.equal(s.working, true);
  s = applyAll(s, [{ t: "working" }, { t: "text", text: "Hello." }]);
  assert.equal(s.working, false);
  assert.deepEqual(s.lines.map((l) => l.who), ["member", "monty"]);
});

test("markup in text stays text", () => {
  const s = apply(empty(), { t: "text", text: "<img src=x onerror=alert(1)>" });
  assert.equal(s.lines[0].text, "<img src=x onerror=alert(1)>");
});

test("buttons, ask and go", () => {
  let s = apply(empty(), { t: "buttons", buttons: [{ id: 1, label: "A" }, { id: 2, label: "B" }] });
  assert.equal(s.buttons.length, 2);
  s = apply(s, { t: "ask", id: 7, text: "Move?", always: false });
  assert.equal(s.ask.id, 7);
  s = apply(s, { t: "go", place: "files.trash", item: null });
  assert.equal(s.go.place, "files.trash");
});

test("guides stand beside the answer, and go with the next message or the page he opens", () => {
  const g = [{ id: "a", title: "A" }];
  const s = guided(member(empty(), "how?"), g);
  assert.deepEqual(apply(s, { t: "text", text: "So." }).guides, g);
  assert.deepEqual(apply(s, { t: "go", place: "files.trash" }).guides, []);
  assert.deepEqual(member(s, "and?").guides, []);
});

test("the chip says what Monty sees", () => {
  assert.equal(chip("Files", "Taxes 2026", 3), "Monty can see: Files, Taxes 2026, 3 selected");
  assert.equal(chip("ai", "AI", 0), "Monty can see: AI");
});

test("unknown records change nothing", () => {
  const s = empty();
  assert.deepEqual(apply(s, { t: "zzz" }), s);
});

test("words come as they are written, and what was written stays when it ends early", () => {
  let s = words(words(member(empty(), "hi"), "Hel"), "lo.");
  assert.equal(s.saying, "Hello.");
  assert.equal(s.lines.length, 1);
  // the whole answer takes their place
  const whole = applyAll(s, [{ t: "working" }, { t: "text", text: "Hello." }]);
  assert.deepEqual([whole.lines.length, whole.lines[1].text, whole.saying, whole.working], [2, "Hello.", "", false]);
  // stopped
  s = apply(s, { t: "done" });
  assert.deepEqual([s.lines[1].text, s.saying, s.working], ["Hello.", "", false]);
  // another message instead
  s = member(words(member(empty(), "one"), "An ans"), "two");
  assert.deepEqual(s.lines.map((l) => l.text), ["one", "An ans", "two"]);
  assert.equal(s.saying, "");
  assert.deepEqual(member(empty(), "x").lines.length, 1);
});

test("words that ended in a page make way for it", () => {
  const s = words(member(empty(), "how?"), "Open the");
  for (const e of [{ t: "go", place: "photos.import" }, { t: "buttons", buttons: [{ id: 1, label: "Import" }] }]) {
    const after = applyAll(s, [{ t: "working" }, e, { t: "done" }]);
    assert.deepEqual([after.lines.length, after.saying], [1, ""]);
  }
});

test("whom he asks is said once, before a company gets anything, and a failure offers others", () => {
  const chatgpt = { id: "provider chatgpt gpt-x", name: "ChatGPT", away: true };
  let s = asked(member(empty(), "hi"), chatgpt);
  assert.equal(s.lines.at(-1).text, "Monty asks ChatGPT: it gets your question, this conversation and the app's name.");
  assert.equal(asked(s, chatgpt), s);
  assert.equal(asked(s, { id: "own", name: "your box", away: false }), s);
  s = failed(words(s, "Half an"), "Your ChatGPT plan is used up for now", [{ value: "", label: "Qwen · this device" }]);
  assert.deepEqual(s.lines.slice(-2).map((l) => l.text), ["Half an", "Your ChatGPT plan is used up for now"]);
  assert.equal(s.working, false);
  assert.equal(s.others.length, 1);
  assert.equal(member(s, "again").others.length, 0);
  assert.deepEqual(apply(s, { t: "guides", guides: [{ id: "a/b", title: "B" }] }).guides, [{ id: "a/b", title: "B" }]);
});
