import { test } from "node:test";
import assert from "node:assert/strict";
import { alone, cardEdits, linkIn, siteOf } from "./preview.js";

const url = "https://www.example.com/a", link = { text: "example.com/a", marks: [], link: url };

test("where a line leads", () => {
  assert.equal(linkIn({ type: "text", spans: [{ text: "see ", marks: [] }, link] }), url);
  assert.equal(linkIn({ type: "text", text: "see" }), null);
  assert.equal(linkIn({ type: "text", spans: [{ text: "x", marks: [], link: "commonty://pages/1" }] }), null);
  assert.equal(linkIn({ type: "table", table: {}, spans: [link] }), null);
  assert.equal(siteOf(url), "example.com");
});

test("a line that is only the link becomes the card, any other keeps its words", () => {
  const r = { title: "Tiles", about: "", name: "n" };
  assert.equal(alone({ type: "text", text: "example.com/a ", spans: [link, { text: " ", marks: [] }] }), true);
  assert.equal(alone({ type: "text", text: "" }), true);
  assert.equal(alone({ type: "text", text: "see" }), false);
  assert.equal(alone({ type: "todo", spans: [link] }), false);
  assert.equal(alone({ type: "text", text: "example.com/ab", spans: [link, { text: "b", marks: [], link: "https://b.example/" }] }), false);
  assert.deepEqual(cardEdits({ id: "a", type: "text", text: "example.com/a", spans: [link] }, url, r), [
    { do: "set_text", block: "a", text: "Tiles" }, { do: "mark", block: "a", start: 0, end: 5, key: "link", on: true, value: url },
    { do: "set_prop", block: "a", key: "preview", value: "" }, { do: "set_prop", block: "a", key: "name", value: "n" }]);
  const under = cardEdits({ id: "a", type: "todo", depth: 1, spans: [link] }, url, { title: "Tiles", about: "All" }, { id: () => "z", column: 2 });
  assert.deepEqual(under.map((e) => e.key ?? e.do), ["add_block", "depth", "column", "set_text", "link", "preview"]);
  assert.ok(under.slice(1).every((e) => e.block === "z"));
});
