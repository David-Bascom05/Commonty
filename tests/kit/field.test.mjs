// c-field: what is typed outlives every change to the field, an error stands
// beside its label, and how a copy went is said outside the button
//   node --test tests/kit/field.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { settled, type } from "./page.mjs";

const { el } = await import("../../app/web/shared/kit/dom.js");
await import("../../app/web/shared/kit/field.js");
const field = (props) => { const f = el("c-field", props); document.body.append(f); return f; };

test("what is typed is there after any change, and the typing goes on", () => {
  for (const change of [{ label: "New" }, { placeholder: "x" }, { required: true }, { readonly: true }, { disabled: true }, { error: "no" }]) {
    for (const how of ["set", "update"]) {
      const f = field({ label: "Name", value: "first" });
      assert.equal(f.value, "first");
      type(f.input, "typed");
      f.input.setSelectionRange(2, 3);
      if (how === "set") Object.assign(f, change); else f.update(change);
      const what = `${how} ${JSON.stringify(change)}`;
      assert.equal(f.value, "typed", what);
      assert.equal(document.activeElement, f.input, what);
      assert.deepEqual([f.input.selectionStart, f.input.selectionEnd], [2, 3], what);
    }
  }
});

test("a secret taken from its field is nowhere in it", () => {
  const f = field({ label: "PIN", type: "password", value: "4821" });
  type(f.input, "482199");
  f.label = "PIN again";
  f.value = "";
  assert.equal(f.value, "");
  assert.ok(!Object.values(f).some((v) => typeof v === "string" && v.includes("4821")));
  f.label = "PIN";
  assert.equal(f.value, "");
});

test("an error stands outside the label, once, and goes", async () => {
  const f = field({ label: "Name" });
  f.error = "too long";
  f.error = "too short";
  await settled();
  const label = f.querySelector("label");
  assert.equal(label.textContent, "Name");
  assert.equal(label.querySelector("button"), null);
  assert.equal(f.wrong.textContent, "too short");
  assert.equal(f.querySelectorAll("button").length, 1);
  assert.equal(f.input.ariaInvalid, "true");
  f.error = null;
  await settled();
  assert.deepEqual([f.wrong.hidden, f.wrong.textContent, f.querySelectorAll("button").length, f.input.ariaInvalid], [true, "", 0, null]);
});

test("Copied is said in one place that was there before, and in no button", async () => {
  const { copyDetails, failure } = await import("../../app/web/shared/kit/failure.js");
  Object.defineProperty(globalThis, "navigator", { value: { clipboard: { writeText: async () => {} } }, configurable: true });
  const a = copyDetails(failure("one")), b = copyDetails(failure("two"));
  document.body.append(a, b);
  const places = document.body.children.filter((n) => n.role === "status" && !n.classList.contains("c-toasts"));
  assert.equal(places.length, 1);
  a.click();
  await settled();
  assert.equal(places[0].textContent, "Copied");
  assert.deepEqual([a.textContent, a.ariaLabel, b.textContent], ["", "Copy details", ""]);
});

test("a first toast goes in the place the page began with", async () => {
  const { toast } = await import("../../app/web/shared/kit/toast.js");
  const began = el("div", { className: "c-toasts", role: "status" });
  document.body.append(began);
  const close = toast("Saved");
  assert.equal(began.children.length, 1);
  assert.equal(document.body.querySelectorAll(".c-toasts").length, 1);
  close();
});

test("the input's own limits are set, 0 too, and none that was not given", async () => {
  const f = el("c-field", { label: "Minutes", type: "number", min: 0, max: 0, step: 0.5, maxlength: 4 });
  document.body.append(f);
  for (const _ of [0, 1]) {
    assert.deepEqual([f.input.min, f.input.max, f.input.step, f.input.maxLength], [0, 0, 0.5, 4]);
    f.label = "Hours";
    await settled();
  }
  const bare = el("c-field", { label: "Name", max: null });
  document.body.append(bare);
  for (const k of ["min", "max", "step", "maxLength"]) assert.ok(!(k in bare.input), k);
});
