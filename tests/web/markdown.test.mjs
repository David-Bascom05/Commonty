// What app/web/kit/markdown.js makes of text anyone may have written (a
// repository's README, an issue, a comment), on a stand-in for the page:
// nothing but plain elements, links only to the web or mail, and a long text
// of any shape drawn quickly.
//   node --test tests/web/markdown.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

// every element made, with each property set on it
const made = [];
class Node {
  constructor(tagName) { this.tagName = tagName; this.childNodes = []; }
  append(...nodes) {
    for (const n of nodes) {
      assert.ok(n instanceof Node, "only nodes are put in the page");
      this.childNodes.push(...(n.tagName === "#fragment" ? n.childNodes : [n]));
    }
  }
}
globalThis.HTMLElement = class {};
globalThis.document = {
  createElement: (tag) => { const n = new Node(tag.toUpperCase()); made.push(n); return n; },
  createTextNode: (data) => Object.assign(new Node("#text"), { data }),
  createDocumentFragment: () => new Node("#fragment"),
};
const { markdown } = await import("../../app/web/kit/markdown.js");

const TAGS = ["A", "BLOCKQUOTE", "BR", "CODE", "DEL", "DIV", "EM", "H1", "H2", "H3", "H4", "H5", "H6", "HR", "INPUT", "LI",
  "OL", "P", "PRE", "SPAN", "STRONG", "TABLE", "TBODY", "TD", "TH", "THEAD", "TR", "UL"];
const PROPERTIES = ["ariaLabel", "checked", "childNodes", "className", "disabled", "href", "rel", "start", "tagName", "textContent", "title", "type"];

const PIECES = ["a", " ", "  ", "\n", "\n\n", "\t", "    ", "\\", "_", "*", "**", "__", "~~", "`", "```", "~~~", "[", "]", "(", ")",
  "!", "<", ">", "<!--", "-->", "#", "|", "-", "- ", "1. ", "> ", "=", ":", "\"", "'", "[x] ", "<br>", "</b>",
  "<script>", "<img src=x onerror=alert(1)>", "javascript:alert(1)", "JaVaScRiPt:x", " data:text/html,x", "//host", "file:///etc",
  "http://x.example", "https://x.example/a(b)", "mailto:a@x.example", "vbscript:x"];

test("any text gives plain elements, and links only to the web or mail", () => {
  let seed = 1;
  const under = (n) => (seed = (seed * 48271) % 2147483647) % n;
  for (let round = 0; round < 20000; round++) {
    let text = "";
    for (let k = under(30); k >= 0; k--) text += PIECES[under(PIECES.length)];
    made.length = 0;
    markdown(text);
    for (const node of made) {
      const what = `round ${round}: ${JSON.stringify(text)}: ${node.tagName}`;
      assert.ok(TAGS.includes(node.tagName), what);
      for (const property of Object.keys(node)) assert.ok(PROPERTIES.includes(property), `${what}.${property}`);
      if (node.tagName === "A") assert.match(node.href, /^(https?:\/\/|mailto:)/i, what);
      if (node.tagName === "INPUT") assert.ok(node.disabled && node.type === "checkbox", what);
    }
  }
});

// Shapes that once, or could, take time with the square of their length:
// each then froze the page for seconds to minutes at these sizes
const LONG = 100_000;
const many = (piece) => piece.repeat(Math.floor(LONG / piece.length));
const SHAPES = {
  "names with underscores": many("_a"), "stars that close nothing": many("*a "), "tildes": many("~~a "),
  "open brackets": many("["), "open images": many("!["), "short lines": many("a\n"), "open comments": many("<!--"),
  "spaces in a tag": "<a" + many(" "), "spaces in a link": "[a](" + many(" ") + "x", "spaces in a heading": "# a" + many(" ") + "x",
  "spaces after a fence": "```" + many(" ") + "`", "tildes in a fence": many("~") + " `", "spaces under a table": "a|\n|-" + many(" ") + "x",
  "backticks": many("a` "), "quotes": many("> "), "list items": many("- a\n"),
};

test("a long text of any shape is drawn quickly", () => {
  for (const [shape, text] of Object.entries(SHAPES)) {
    const began = performance.now();
    markdown(text);
    // well under a tenth of a second each; room for a slow machine
    const took = performance.now() - began;
    assert.ok(took < 5000, `${shape}: ${Math.round(took)} ms`);
  }
});

test("headings, links and breaks read as before", () => {
  const draw = (n) => (n.tagName === "#text" ? n.data : `${n.tagName}(${n.childNodes.map(draw).join(",")})`);
  const reads = (text, as) => assert.equal(draw(markdown(text)), `#fragment(${as})`, JSON.stringify(text));
  reads("## A title ##  ", "H2(A title)");
  reads("# C#", "H1(C#)");
  reads("# #", "H1()");
  reads("a  \nb\\\nc\nd", "P(a,BR(),b,BR(),c d)");
  reads("a\\\n_b_\nc", "P(a,BR(),EM(b), c)");
  reads("[a [b] c](https://x.example \"t\")", "P(A(a [b] c))");
  reads("<!-- one --><!-- two", "P(<!-- two)");
  reads("**a** and *b*", "P(STRONG(a), and ,EM(b))");
});

test("typed words keep their lines and tags, and a web address is a link", () => {
  const draw = (n) => (n.tagName === "#text" ? n.data : `${n.tagName}${n.href ? `<${n.href}>` : ""}(${n.textContent ?? n.childNodes.map(draw).join(",")})`);
  const reads = (text, as) => assert.equal(draw(markdown(text, { typed: true })), `#fragment(${as})`, JSON.stringify(text));
  reads("a\nb", "P(a,BR(),b)");
  reads("a Vec<String> <!-- b -->", "P(a Vec<String> <!-- b -->)");
  reads("See https://x.example/a?b=1.", "P(See ,A<https://x.example/a?b=1>(https://x.example/a?b=1),.)");
  reads("(https://x.example), **https://y.example**", "P((,A<https://x.example>(https://x.example),), ,STRONG(A<https://y.example>(https://y.example)))");
  reads("https://x.example/a_(b)", "P(A<https://x.example/a_(b)>(https://x.example/a_(b)))");
  reads("[here](https://x.example) `https://x.example` xhttps://x.example", "P(A<https://x.example>(here), ,CODE(https://x.example), xhttps://x.example)");
  for (const text of [...Object.values(SHAPES), "https://" + ".".repeat(200000), "https://a ".repeat(20000)]) {
    const began = performance.now();
    markdown(text, { typed: true });
    assert.ok(performance.now() - began < 5000, text.slice(0, 20));
  }
});
