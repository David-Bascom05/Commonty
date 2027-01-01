// The words of a page of HTML as a person reads them: a line for each block.
// The page is only scanned, never made into a document, so nothing in it runs
// or loads; what comes out is text, and is shown as text
"use strict";

// what is in these is not said
const OUT = new Set(["script", "style", "head", "title", "template", "noscript", "svg", "math", "textarea"]);
const BLOCK = new Set(("address article aside blockquote body br caption center dd div dl dt fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 header hr html "
  + "li main nav ol p pre section table tbody td tfoot th thead tr ul").split(" "));
const NAMED = { amp: "&", lt: "<", gt: ">", quot: "\"", apos: "'", nbsp: " " };

const said = (text) => text.replace(/&(?:#(\d{1,7})|#x([\da-f]{1,6})|(\w{2,8}));/gi, (all, d, x, name) => {
  if (name) return NAMED[name.toLowerCase()] ?? all;
  const n = d ? Number(d) : parseInt(x, 16);
  return n && n < 0x110000 ? String.fromCodePoint(n) : all;
});

export function blocksOf(html) {
  const lines = [""];
  let out = null, deep = 0;
  // a comment, a tag with its attributes (a `>` may be in a value), a text
  for (const [, tag, quit, name, text] of html.matchAll(/(<!--[\s\S]*?(?:-->|$)|<[!?][^>]*(?:>|$)|<(\/?)([a-z][^\s/>]*)(?:"[^"]*"|'[^']*'|[^"'>])*(?:>|$))|([^<]+|<)/gi)) {
    if (text !== undefined) {
      if (!out) lines[lines.length - 1] += said(text);
      continue;
    }
    if (!name) continue;
    const of = name.toLowerCase();
    if (out) {
      if (of === out && !/\/>$/.test(tag)) deep += quit ? -1 : 1;
      if (!deep) out = null;
    } else if (OUT.has(of) && !quit && !/\/>$/.test(tag)) {
      out = of;
      deep = 1;
    } else if (BLOCK.has(of) && lines.at(-1).trim()) lines.push("");
  }
  return lines.map((l) => l.replace(/\s+/g, " ").trim()).filter(Boolean).join("\n\n");
}
