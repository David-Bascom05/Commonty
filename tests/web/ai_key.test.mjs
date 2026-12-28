// The form for a provider key (app/web/screens/ai/settings.js), cut from it
// and run on stand-ins: the page keeps no key, whatever comes of it.
//   node --test tests/web/ai_key.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/ai/settings.js", import.meta.url), "utf8");
const cut = (name) => { const from = text.indexOf(`function ${name}(`); return text.slice(from, text.indexOf("\n}\n", from) + 3); };
const code = `const PLANS = {}; ${cut("keyForm")} ${cut("addKey")}`;

function form(ask) {
  const made = [];
  const el = (tag, props = {}) => { const e = { tag, value: "", focus() {}, ...props }; made.push(e); return e; };
  let onclose;
  const popup = (p) => { onclose = p.onclose; return { close: () => onclose?.() }; };
  new Function("ai", "el", "ask", "popup", "cancel", "toast", "reload", "fail", `${code}; addKey();`)(
    { state: { providers: [{ id: "openai", name: "OpenAI", keysAt: "platform.openai.com" }] } }, el, ask, popup, (close) => el("cancel", { onclick: close }), () => {}, async () => {}, () => {});
  const secret = made.find((e) => e.label === "Key");
  secret.value = "sk-typed";
  return { secret, name: made.find((e) => e.label === "Name"), add: made.find((e) => e.label === "Add key"), cancel: made.find((e) => e.tag === "cancel") };
}

test("a key is out of its field as it is read, though the provider refuses it", async () => {
  let sent, during;
  const f = form(async (a) => { sent = a.secret; during = f.secret.value; throw new Error("refused"); });
  await f.add.onclick();
  assert.deepEqual([sent, during, f.secret.value, f.add.disabled], ["sk-typed", "", "", false]);
});

test("a key goes with the name given to it", async () => {
  let sent;
  const f = form(async (a) => { sent = a; });
  f.name.value = "Work";
  await f.add.onclick();
  assert.deepEqual([sent.name, sent.secret], ["Work", "sk-typed"]);
});

test("a key typed and cancelled is not left in the page", () => {
  const f = form(async () => {});
  f.cancel.onclick();
  assert.equal(f.secret.value, "");
});
