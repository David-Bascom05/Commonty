// What a search inside files answered, as the lists say it
// (app/web/shared/file/found.js), on a stand-in for the page. Opening a file
// at its line is in the walk (app/tauri/src/walk.rs, FilesInside...)
//   node --test tests/web/found.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

class Node {
  constructor(tag) { this.tag = tag; this.nodes = []; this.dataset = {}; this.style = {}; this.classList = { add() {} }; }
  append(...n) { this.nodes.push(...n); }
  replaceChildren(...n) { this.nodes = n; }
  setAttribute() {}
  set textContent(t) { this.nodes = [t]; }
}
globalThis.HTMLElement = class {};
globalThis.document = { createElement: (tag) => new Node(tag), createTextNode: (t) => t, adoptedStyleSheets: [], styleSheets: [{ cssRules: [], insertRule() {} }] };
const { inText, lineOf, placeOf, saidIn, together } = await import("../../app/web/shared/file/found.js");
const said = (n) => (typeof n === "string" ? n : `<${n.tag}>${n.nodes.map(said).join("")}</${n.tag}>`);

test("a line is shown as text, its words marked and its place said", () => {
  const f = { query: "paint <b>", line: "PAINT and <b>x</b> <img onerror=1>", page: null, sheet: "Costs", row: 12 };
  assert.equal(said(lineOf(f)), "<span><span>Costs, row 12</span><b>PAINT</b> and <b><b></b>x</b> <img onerror=1></span>");
  // every part of it is a string or an element made here: none of the file's own
  assert.ok(lineOf(f).nodes.every((n) => typeof n === "string" || ["span", "b"].includes(n.tag)));
  assert.equal(placeOf({ page: 3 }), "Page 3");
  assert.equal(placeOf({ page: null, sheet: null, row: null }), "");
});

test("signs a pattern would read are looked for as they are", () => {
  assert.equal(said(lineOf({ query: "a.b (c", line: "axb a.b (c)" })), "<span>axb <b>a.b</b> <b>(c</b>)</span>");
  assert.equal(said(lineOf({ query: " ", line: "as it is" })), "<span>as it is</span>");
  assert.equal(said(lineOf({ query: "1,250", line: "Rent 1250" })), "<span>Rent <b>1250</b></span>");
});

test("a viewer is asked only for the words the line says", () => {
  assert.equal(saidIn({ query: "Budget RENT 1,250", line: "Rent 1250" }), "RENT 1,250");
});

test("files by name come first, each file once, and none that is gone", () => {
  const things = [{ name: "lake.txt" }, { name: "b.txt" }, { name: "a.txt" }];
  const hits = [{ name: "a.txt", line: "the lake", number: 1 }, { name: "gone.txt", line: "lake" }, { name: "lake.txt", line: "a lake", number: 2 }];
  const all = together(things, { hits }, "Lake");
  assert.deepEqual(all.map((t) => [t.name, t.found?.line]), [["lake.txt", "a lake"], ["a.txt", "the lake"]]);
  assert.equal(things[0].found, undefined);
  // a picture that only looks like it: among them, with no line
  assert.deepEqual(together(things, { hits: [{ name: "b.txt" }] }, "zebra").map((t) => [t.name, t.found]), [["b.txt", undefined]]);
  assert.deepEqual(together(things, null, "b.").map((t) => t.name), ["b.txt"]);
});

test("a line is found on the page as it is drawn there, or not at all", () => {
  const cut = (all, line) => { const at = inText(all, line); return at && all.slice(...at); };
  assert.equal(cut("one\nlet a = [b];\n", "let  a = [b];"), "let a = [b];");
  assert.equal(cut("Before we goAsk Ravi for the long ladderRooms", "- [ ] Ask **Ravi** for the [long](https://x.example/a) ladder"), "Ask Ravi for the long ladder");
  assert.equal(cut("RoomWhoPorchRavi 1", "| Porch | Ravi | 1 |"), "PorchRavi 1");
  assert.equal(cut("😀 née 𝒳 end", "# née **𝒳**"), "née 𝒳");
  assert.equal(cut("something else", "- not there"), null);
  assert.equal(cut("a", "- ** -"), null);
});
