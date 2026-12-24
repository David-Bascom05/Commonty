// The example screen of docs/design/layers.md on a stand-in for the page
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const calls = [];
let answer;
globalThis.document = { activeElement: null };
globalThis.page = {
  el: (_, props, ...children) => ({ ...props, children, textContent: "", value: "" }),
  invoke: async (command, { action }) => { calls.push({ command, ...action }); return answer(action); },
  fail: (e) => { throw e; },
};
const code = readFileSync(new URL("../../docs/design/example_screen.js", import.meta.url), "utf8")
  .replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;");
assert.ok(!/^import /m.test(code));
const { screens: { notes } } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
const settled = () => new Promise((done) => setTimeout(done, 5));
const typed = () => calls.filter((c) => c.do === "type").map((c) => [c.text, c.stamp]);

test("typed, left, refused, opened again: nothing typed is lost", async () => {
  let stamp = 0, full = false, stored = { text: "milk", stamp: "s0" };
  answer = (a) => {
    if (a.do === "open") return stored;
    if (a.do === "words") return 1;
    if (full) throw new Error("this device's disk is full");
    return (stored = { text: a.text, stamp: `s${++stamp}` });
  };
  let [field, said, words] = notes.render().children;
  await settled();
  assert.deepEqual([field.value, field.disabled, words.textContent], ["milk", false, "Words: 1"]);

  // typed, and the screen left before the pause is over: saved, once
  field.value = "milk, tea"; field.oninput(); notes.leave();
  notes.render(); await settled();
  assert.deepEqual(typed(), [["milk, tea", "s0"]]);

  // told of a change: read again, but not over what is being typed
  [field, said] = notes.render().children;
  await settled();
  stored = { text: "from there", stamp: "s9" };
  notes.changed(["mail"]); await settled();
  assert.equal(field.value, "milk, tea");
  notes.changed(["notes"]); await settled();
  assert.equal(field.value, "from there");
  field.value = "from there, eggs"; field.oninput();
  notes.changed(["notes"]); await settled();
  assert.equal(field.value, "from there, eggs");

  // the last save is refused after the screen is left: there when it is back
  full = true;
  notes.leave(); await settled();
  assert.equal(said.textContent, "Not saved: this device's disk is full");
  full = false;
  [field, said] = notes.render().children;
  await settled();
  assert.equal(field.value, "from there, eggs");
  assert.deepEqual([stored.text, typed().at(-1)], ["from there, eggs", ["from there, eggs", "s9"]]);
  assert.equal(said.textContent, "Saved");
  notes.leave();
});
