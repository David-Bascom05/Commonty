// The kit's box to tick over a stand-in page: node --test tests/kit/check.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { settled } from "./page.mjs";

await import("../../app/web/shared/kit/check.js");
const { el } = await import("../../app/web/shared/kit/dom.js");
const changes = [["disabled", true], ["disabled", false], ["label", "Every folder"], ["line", "Also the new ones"]];
// as a person's click, or the browser for the others of a group
const tick = (c, on) => { c.input.checked = on; c.input.indeterminate = false; if (on || !c.group) c.input.dispatchEvent(new Event("change")); };

test("what is ticked is so after any change", async () => {
  for (const first of [false, true]) {
    const c = el("c-check", { label: "All", checked: first });
    document.body.append(c);
    tick(c, !first);
    for (const [name, v] of changes) {
      c[name] = v;
      await settled();
      assert.equal(c.input.checked, !first, name);
      assert.equal(c.checked, !first, name);
    }
  }
});

test("one of a group that the browser unticked stays unticked", async () => {
  const [a, b] = ["a", "b"].map((value) => el("c-check", { group: "g", value, label: value, checked: value === "a" }));
  document.body.append(a, b);
  tick(b, true);
  tick(a, false);
  for (const x of [a, b]) x.disabled = true;
  await settled();
  assert.deepEqual([a.checked, b.checked], [false, true]);
});

test("some of what it stands for: until it is ticked, and not again", async () => {
  const c = el("c-check", { label: "All", some: true });
  document.body.append(c);
  c.label = "Every one";
  await settled();
  assert.equal(c.input.indeterminate, true);
  tick(c, true);
  c.disabled = true;
  await settled();
  assert.deepEqual([c.input.indeterminate, c.input.checked], [false, true]);
});
