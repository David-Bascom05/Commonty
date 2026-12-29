// Which links of an answer can be pressed (app/web/screens/ai/ai.js, plainLinks), cut from it.
//   node --test tests/web/ai_sources.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/ai/ai.js", import.meta.url), "utf8");
const line = (name) => text.match(new RegExp(`^(const ${name} = .*;)$`, "m"))[1];
const { plainLinks, site } = new Function(`${line("plainLinks")} ${line("site")}; return { plainLinks, site };`)();

test("only a page the search found stays a link, and no picture does", () => {
  const sources = [{ url: "https://a.example/1" }];
  assert.equal(plainLinks("Yes. [1](https://a.example/1)", sources), "Yes. [1](https://a.example/1)");
  assert.equal(plainLinks("[1](https://a.example/1?q=words)", sources), "1 (https://a.example/1?q=words)");
  assert.equal(plainLinks("![x](https://a.example/1)", sources), "x (https://a.example/1)");
  assert.equal(plainLinks("[1](https://a.example/1)"), "1 (https://a.example/1)");
  assert.deepEqual([site("https://www.example.org/a"), site("nonsense")], ["example.org", "nonsense"]);
});
