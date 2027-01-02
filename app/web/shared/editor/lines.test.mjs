import { test } from "node:test";
import assert from "node:assert/strict";
import { inline, lines, markdownOf, wordsOf } from "./lines.js";

const back = (t) => { const { blocks, before } = lines(t); return markdownOf(blocks, before); };
const kinds = (t) => lines(t).blocks.map((b) => (b.asis ? "asis" : b.type) + (b.depth ?? ""));

const TEXTS = [
  "", "one", "one\ntwo", "one\n\ntwo", "one\n\n\n\ntwo\n", "\n\n one \n\n", "a\r\nb\r\n\r\nc\r\n", "# A\n## B\n\n### C ###\n#### D", "Title\n===\n\ntext\n---\nmore",
  "- a\n- b\n  - c\n  - d\n    1. e\n    2. f\n- g", "* a\n* b", "+ a\n\n+ b\n\ntext", "1. a\n2. b\n   more of b\n3. c", "4) d\n5) e", "- [ ] a\n- [x] b\n- [X] c\n\t- d",
  "- a\n\n  second paragraph\n- b", "- a\n  ```\n  code\n  ```\n\nafter", "- a\nlazy\n- b", "1. [ ] a", "-", "- \n- b", "- a\n1. b\n- c",
  "> a\n> b\n\n> - c\n> - d\nlazy", ">quote", "```js\nlet a = 1;\n\n- no list\n```\nafter", "```\nnever closed", "~~~\na\n~~~", "    indented\n\n    code\n\ntext",
  "| a | b |\n|---|:-:|\n| 1 | `x\\|y` |\n| 2 |", "a | b\n--|--\n1 | 2 | 3", "---\n\n***\n___", "![a cat](https://x.org/a.png)\n\nsee ![b](c.png) there",
  "<details>\n<b>x</b>\n</details>", "<!-- note -->\n\ntext", "a **b** _c_ ~~d~~ `e` [f](https://x.org) <https://y.org> https://z.org.", "\\*no\\* a\\_b 2 * 3 * 4 snake_case_name", "[a]: https://x.org\n\n[a]",
  "**a *b* c** ***d***", "[t](https://x.org \"title\") [m](mailto:a@b.org) [r](../x)", "line  \nbreak\\\nend", "#nohead\n\n# \n\n#", "tab\there\n\n\t- code", "emoji 👩‍👩‍👧 é\u0301 :cat:", "a\n- b\nc\n1. d\n2. e\n\n5. f",
];

test("a text nobody changed comes back as it was, letter for letter", () => {
  for (const t of TEXTS) assert.equal(back(t), t, JSON.stringify(t));
  for (const a of TEXTS) for (const b of TEXTS) for (const s of ["\n", "\n\n"]) assert.equal(back(a + s + b), a + s + b, JSON.stringify([a, s, b]));
});

test("one line changed leaves every other as it was", () => {
  const t = "*  a\n*  __b__\n\n\nText with  two   spaces\\!\n\n~~~js\nx\n~~~\n";
  const { blocks, before } = lines(t);
  blocks[0].text = "changed";
  blocks[0].spans = undefined;
  assert.equal(markdownOf(blocks, before), t.replace("*  a", "- changed"));
  const n = lines("1. a\n2. b\n3. c");
  n.blocks.shift();
  assert.equal(markdownOf(n.blocks, n.before), "1. b\n3. c");
  blocks.splice(2, 1);
  assert.equal(markdownOf(blocks, before), "- changed\n*  __b__\n\n~~~js\nx\n~~~\n");
});

// written anew from what the editor holds, it is read as the same
const strip = (blocks) => blocks.map(({ id, was, text = "", spans, table, asis, level, lang, depth, checked, type, alt, url }) => JSON.stringify([type, text, spans?.map((s) => [s.text, [...s.marks].sort(), s.link]), Boolean(checked), depth ?? 0, level, lang ?? "", asis, alt, url, table?.rows.map((r) => r.cells.map((c) => [c.text, c.spans]))]));
test("written anew, a text is read as the same", () => {
  for (const t of TEXTS) {
    const { blocks } = lines(t), bare = blocks.map(({ was, ...b }) => b);
    assert.deepEqual(strip(lines(markdownOf(bare)).blocks), strip(blocks), JSON.stringify([t, markdownOf(bare)]));
  }
});

test("what is typed is said, never read as something else", () => {
  for (const text of ["# no heading", "- no item", "+ 1", "1. no item", "12) x", "> no quote", "---", "***", "*a*", "**a**", "`a`", "~~a~~", "[a](https://x.org)", "a*b*c", "\\", "\\*", "a\\", "| a |", "a\n# b", "<b>", "2 * 3", "```", "a\n---", "snake_case_name", "_a_", "$5 & <x>", "[x] a", "![a](b.png)"]) {
    const [b, ...more] = lines(markdownOf([{ id: "a", type: "text", text }])).blocks;
    assert.deepEqual([b.type, b.text, b.spans, more.length], ["text", text, undefined, 0], text);
    const [i] = lines(markdownOf([{ id: "a", type: "bullet", text: text.replace(/\n/g, " ") }])).blocks;
    assert.deepEqual([i.type, i.text], ["bullet", text.replace(/\n/g, " ")], text);
  }
  // no sign where none is needed
  assert.equal(inline({ text: "2 * 3, snake_case, 5 < 6 [x]" }), "2 * 3, snake_case, 5 < 6 [x]");
});

test("a person's own emoji is a named picture within the words", () => {
  const cat = "files/a_b/1.png", e = (text, ...marks) => ({ text, marks, emoji: cat }), w = (text) => ({ text, marks: [] });
  for (const [md, spans] of [[`Good ![:party_cat:](${cat}) day`, [w("Good "), e(":party_cat:"), w(" day")]], [`![:cat:](${cat})`, [e(":cat:")]], [`![:cat:](${cat})![:cat:](${cat})!`, [e(":cat::cat:"), w("!")]], [`**![:cat:](${cat})**`, [e(":cat:", "bold")]]]) {
    const { blocks } = lines(md);
    assert.deepEqual([blocks.length, blocks[0].type, blocks[0].spans], [1, "text", spans], md);
    for (const type of ["text", "bullet", "h1", "quote"]) assert.deepEqual(lines(markdownOf([{ id: "a", type, text: blocks[0].text, spans }])).blocks[0].spans, spans, `${type} ${md}`);
  }
  // any other picture, and a name alone, are what they were
  assert.deepEqual([lines("![a cat](b.png)").blocks[0].type, lines(":cat:").blocks[0].spans], ["image", undefined]);
});

test("marks are written and read, beside and in each other", () => {
  const m = (text, ...marks) => ({ text, marks });
  for (const spans of [[m("a "), m("b", "bold"), m(" c")], [m("a", "bold"), m("b", "bold", "italic"), m("c", "bold")], [m("a ", "bold"), m("b")], [m("x`", "code")], [m("see "), { ...m("here", "bold"), link: "https://x.org/a_b" }, m("!")], [m("a", "italic"), m("b", "strike")]]) {
    const b = { text: spans.map((s) => s.text).join(""), spans };
    assert.equal(wordsOf(inline(b)).map((r) => r.text).join(""), b.text, inline(b));
  }
  assert.equal(inline({ text: "a b c", spans: [m("a "), m("b", "bold"), m(" c")] }), "a **b** c");
});

test("the kinds of lines", () => {
  assert.deepEqual(kinds("- a\n  1. b\n  2. c\n- [ ] d\n\n> q\n\n# h\n\n```\nx\n```\n\n| a |\n|-|\n| b |\n\n---\n\n![a](b.png)"), ["bullet", "number1", "number1", "todo", "quote", "h1", "code", "table", "divider", "image"]);
  assert.deepEqual(kinds("- a\n\n  more\n\ntext"), ["asis", "text"]);
});
