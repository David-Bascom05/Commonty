// What an answer is waited for with, and how keys are named in the Model list
// (app/web/screens/ai/ai.js), cut from it and run on stand-ins.
//   node --test tests/web/ai_wait.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/ai/ai.js", import.meta.url), "utf8");
const shared = readFileSync(new URL("../../app/web/screens/ai/state.js", import.meta.url), "utf8");
const line = (name) => (text + shared).match(new RegExp(`^(?:export )?(const ${name} = .*;)$`, "m"))[1];
const from = text.indexOf("function waiting(");
const code = `${["CHATGPT", "keyOf", "providerOf", "whom", "keyName"].map(line).join("\n")} ${text.slice(from, text.indexOf("\n}\n", from) + 3)}`;
const el = (tag, props = {}, ...kids) => ({ tag, kids, isConnected: true, ...props });
const page = (keys, every = () => 0) => new Function("ai", "el", "setInterval", "clearInterval", `${code}; return { whom, keyName, waiting };`)(
  { state: { keys, providers: [{ id: "gemini", name: "Google Gemini", levels: true }, { id: "custom", name: "OpenAI-compatible", custom: true }] } }, el, every, () => {});
const said = (w) => w.kids.slice(1).map((k) => k.text ?? k.textContent);

test("the one who answers is named, with the seconds, and then that it thinks", () => {
  let tick;
  const p = page([{ id: "a", provider: "gemini", name: "Work" }, { id: "b", provider: "custom", name: "Mine" }], (f) => { tick = f; });
  const live = { whom: p.whom({ provider: "a" }), since: Date.now() - 4200 };
  const w = p.waiting(live);
  assert.deepEqual(said(w), ["Waiting for Google Gemini", "4 s"]);
  live.since -= 3000;
  tick();
  assert.deepEqual(said(w), ["Waiting for Google Gemini", "7 s"]);
  assert.deepEqual(said(p.waiting({ ...live, thinking: true })), ["Thinking", "7 s"]);
  assert.deepEqual([p.whom({ provider: "b" }), p.whom({ provider: "chatgpt" }), p.whom({}), p.whom({ provider: "gone" })], ["Mine", "ChatGPT", undefined, undefined]);
});

test("two keys of one name are told apart by their last characters", () => {
  const keys = [{ id: "a", name: "Google Gemini", last4: "x1y2" }, { id: "b", name: "Google Gemini", last4: "z3w4" }, { id: "c", name: "Work", last4: "q5r6" }];
  assert.deepEqual(keys.map(page(keys).keyName), ["Google Gemini …x1y2", "Google Gemini …z3w4", "Work"]);
});
