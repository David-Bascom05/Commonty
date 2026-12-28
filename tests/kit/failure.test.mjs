// What is copied of an error, and when the app is asked for its words
//   node --test tests/kit/failure.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { settled } from "./page.mjs";

const { tells, failure, copyDetails, failures, keep, says } = await import("../../app/web/kit/failure.js");
const { el } = await import("../../app/web/kit/dom.js");
globalThis.ClipboardItem = class { constructor(o) { this.o = o; } };
const asked = [], copied = [];
let pressed = false;
// as WebKit does: a write that begins later than the press is refused
const straight = () => { if (!pressed) throw new Error("NotAllowedError"); };
Object.defineProperty(globalThis, "navigator", { configurable: true, value: { clipboard: {
  async writeText(t) { straight(); copied.push(t); },
  async write([item]) { straight(); copied.push(await (await item.o["text/plain"]).text()); },
} } });
const press = async (b) => { pressed = true; b.click(); pressed = false; await settled(); };

test("the app is asked for its words when an error is copied, once, and not when it is shown", async () => {
  tells(() => ({ version: "1" }), async (text) => { asked.push(text); await settled(); return { plain: "could not open …", where: "a.rs:1", causes: [] }; });
  const f = keep(failure("could not open Zanzibar"));
  const shown = [copyDetails(f), says(el("p"), "could not open Zanzibar"), failures()];
  document.body.append(...shown);
  await settled();
  assert.deepEqual(asked, []);
  await press(shown[0]);
  await settled();
  assert.deepEqual(asked, ["could not open Zanzibar"]);
  assert.equal(copied.length, 1);
  assert.match(copied[0], /^could not open …\n[^]*Raised at: a\.rs:1/);
  assert.ok(!copied[0].includes("Zanzibar"));
  await press(shown[0]);
  assert.equal(copied[1], copied[0]);
  assert.equal(asked.length, 1);
});

test("an app that cannot say its words leaves the message out", async () => {
  tells(() => ({}), async () => { throw new Error("locked"); });
  const b = copyDetails(failure("no key of Zanzibar"));
  await press(b);
  assert.match(copied.at(-1), /^\(The message is left out/);
  assert.ok(!copied.at(-1).includes("Zanzibar"));
});

test("nobody answered is one plain line, also in more words, and what was said is only for the copy", () => {
  const away = "\u2063\u2060\u2063";
  for (const said of ["the users service did not answer: it took too long", "the box is away", "its box did not answer"]) {
    const f = failure(said + away), more = failure(`Could not save: ${f}`), whole = failure(`Could not save: ${said}${away}`);
    assert.deepEqual([f.text, f.kind, f.raw], ["No connection", "connection", said]);
    assert.deepEqual([more.text, more.raw, more.id], ["No connection", `Could not save: ${said}`, f.id]);
    assert.deepEqual([whole.text, whole.raw], ["No connection", `Could not save: ${said}`]);
    assert.equal(says(el("p"), f).textContent, "No connection");
  }
});

test("the words alone make no such error, nor does a box at work on a sync", () => {
  for (const said of ["the box is still at work on what it was asked before", "the box has not taken an earlier write yet", "the boxes did not answer within 15 seconds", "refused: wrong PIN", "locked"]) {
    const f = failure(said);
    assert.deepEqual([f.text, f.kind, f.raw], [said, undefined, undefined]);
  }
});

test("Try again is there only for it, and only when the app can", () => {
  let tried = 0;
  const retry = (n) => n.querySelector(".c-again");
  tells(() => ({}), null, (f) => (f.tried ? () => { tried++; } : null));
  const f = failure("the box is away\u2063\u2060\u2063", { tried: {} });
  const b = retry(says(el("p"), f));
  assert.equal(b.textContent, "Try again");
  b.click();
  assert.equal(tried, 1);
  assert.equal(retry(says(el("p"), failure("no room", { tried: {} }))), null);
  assert.equal(retry(says(el("p"), failure("the other box is away\u2063\u2060\u2063"))), null);
});
