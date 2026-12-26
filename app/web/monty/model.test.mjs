import test from "node:test";
import assert from "node:assert/strict";
import { empty, member, apply, applyAll, chip, guided } from "./model.js";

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
});

test("unknown records change nothing", () => {
  const s = empty();
  assert.deepEqual(apply(s, { t: "zzz" }), s);
});
