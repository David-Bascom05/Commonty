import test from "node:test";
import assert from "node:assert/strict";
import { blocksOf } from "./blocks.js";

test("a line for each block, its words joined", () => {
  assert.equal(blocksOf("<div><p>Dear <b>Ann</b>,</p><p>It is\n on its way.<br>Bye</p></div>"), "Dear Ann,\n\nIt is on its way.\n\nBye");
  assert.equal(blocksOf("<table><tr><td>One</td><td>Two</td></tr></table>"), "One\n\nTwo");
  assert.equal(blocksOf("no tags"), "no tags");
  assert.equal(blocksOf(""), "");
});

test("what is not said is not there", () => {
  assert.equal(blocksOf("<style>p{a:b}</style><p>A</p><!-- <p>no</p> --><script>x < y</script><p>B</p>"), "A\n\nB");
  assert.equal(blocksOf("<svg><svg>x</svg>y</svg>A"), "A");
  assert.equal(blocksOf("<p>A</p><!-- never closed <p>B"), "A");
});

test("a mark in a value, and a letter by its name or number", () => {
  assert.equal(blocksOf('<a title="a > b" href=\'x>y\'>here</a>'), "here");
  assert.equal(blocksOf("&lt;b&gt; &amp;lt; Zo&#235; &#x1F600; &#0; &#x110000; &unknown;"), "<b> &lt; Zoë 😀 &#0; &#x110000; &unknown;");
  assert.equal(blocksOf("1 < 2"), "1 < 2");
});

test("a hostile page takes no long time", () => {
  for (const bit of ["<", "<a ", "<a \"", "<!--", "<p><", "<svg>", "&#", "<a '\""]) {
    const began = performance.now();
    blocksOf(bit.repeat(100_000));
    const took = performance.now() - began;
    assert.ok(took < 2000, `${JSON.stringify(bit)}: ${took} ms`);
  }
});
