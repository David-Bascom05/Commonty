// What a provider is said to be sent of a chat (app/web/screens/ai/state.js, newTo), cut from it.
//   node --test tests/web/ai_goes.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/ai/state.js", import.meta.url), "utf8");
const newTo = new Function(`${text.match(/^export (const newTo = .*;)$/m)[1]} return newTo;`)();
const asked = (id) => ({ id, role: "user" });
const by = (id, name, route = "provider") => ({ id, role: "assistant", provenance: { route, name } });
const left = (name, ...path) => newTo(name, path).map((r) => r.id).join();

test("a picture given after a provider's last answer is new to it, though it answered here before", () => {
  const chat = [asked("q1"), by("a1", "Anthropic"), asked("picture"), by("a2", "OpenAI")];
  assert.equal(left("Anthropic", ...chat), "picture,a2");
  assert.equal(left("OpenAI", ...chat), "");
  assert.equal(left("Mistral", ...chat), "q1,a1,picture,a2");
});

test("once it answered after the picture it has it, and an answer that failed says nothing", () => {
  assert.equal(left("Anthropic", asked("picture"), by("a1", "OpenAI"), asked("q2"), by("a2", "Anthropic")), "");
  assert.equal(left("Anthropic", asked("picture"), { id: "failed", role: "assistant", error: "overloaded" }), "picture,failed");
  assert.equal(left("Anthropic", asked("picture"), by("a1", "Anthropic", "own")), "picture,a1");
});
