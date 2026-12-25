// The kit's search field over a stand-in page: node --test tests/kit/search.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { settled, type } from "./page.mjs";

await import("../../app/web/shared/kit/search.js");
const { el } = await import("../../app/web/shared/kit/dom.js");

test("what is typed is there after any change, and the typing goes on", async () => {
  const s = el("c-search", { label: "Search", value: "first" });
  document.body.append(s);
  assert.equal(s.input.value, "first");
  type(s.input, "typed since");
  for (const [name, v] of [["disabled", true], ["disabled", false], ["label", "Find a file"], ["size", "small"], ["wait", 200]]) {
    s[name] = v;
    await settled();
    assert.equal(s.input.value, "typed since", name);
    assert.equal(s.value, "typed since", name);
    assert.equal(s.clear.hidden, false, name);
    assert.equal(document.activeElement, s.input, name);
    assert.equal(s.input.selectionStart, "typed since".length, name);
  }
});

test("emptied, it stays empty through a change", async () => {
  const s = el("c-search", { value: "first" });
  document.body.append(s);
  s.empty();
  s.label = "Find";
  await settled();
  assert.equal(s.input.value, "");
  assert.equal(s.clear.hidden, true);
});
