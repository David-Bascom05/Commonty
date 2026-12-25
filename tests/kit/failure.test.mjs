// What is copied of an error, and when the app is asked for its words
//   node --test tests/kit/failure.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { settled } from "./page.mjs";

const { tells, failure, copyDetails, failures, keep, says } = await import("../../app/web/shared/kit/failure.js");
const { el } = await import("../../app/web/shared/kit/dom.js");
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
