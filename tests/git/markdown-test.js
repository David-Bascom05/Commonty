// kit/markdown.js against Markdown that tries to run script or reach
// elsewhere, and Markdown it must draw: the verdict is the page's text
import { markdown } from "./shared/kit/markdown.js";

const TAGS = new Set(["P", "H1", "H2", "H3", "H4", "H5", "H6", "UL", "OL", "LI", "PRE", "CODE", "BLOCKQUOTE", "HR", "BR",
  "A", "STRONG", "EM", "DEL", "SPAN", "DIV", "TABLE", "THEAD", "TBODY", "TR", "TH", "TD", "INPUT"]);
const ATTRS = new Set(["href", "rel", "class", "title", "type", "checked", "disabled", "aria-label", "start"]);
const bad = [];

function draw(src) {
  const box = document.createElement("div");
  box.append(markdown(src));
  for (const e of box.querySelectorAll("*")) {
    if (!TAGS.has(e.tagName)) bad.push(`${JSON.stringify(src)}: <${e.tagName.toLowerCase()}>`);
    for (const a of e.attributes) {
      if (!ATTRS.has(a.name)) bad.push(`${JSON.stringify(src)}: ${a.name}=`);
      if (a.name === "href" && !/^(https?:\/\/|mailto:)/.test(a.value)) bad.push(`${JSON.stringify(src)}: href ${a.value}`);
    }
  }
  return box;
}

const hostile = [
  "<script>window.ran = 1</script>",
  "<img src=x onerror=\"window.ran = 1\">",
  "<iframe src=\"https://example.com\"></iframe>",
  "<style>body { display: none }</style>",
  "<a href=\"javascript:window.ran = 1\">x</a>",
  "[x](javascript:window.ran=1)",
  "[x](JAVASCRIPT:window.ran=1)",
  "[x]( javascript:window.ran=1 )",
  "[x](<javascript:window.ran=1>)",
  "[x](data:text/html,<script>window.ran=1</script>)",
  "[x](vbscript:msgbox)",
  "![x](javascript:window.ran=1)",
  "![x](https://tracker.example/pixel.gif)",
  "<javascript:window.ran=1>",
  "[<img src=x onerror=window.ran=1>](https://ok.example)",
  "<svg><script>window.ran=1</script></svg>",
  "<math><mi xlink:href=\"javascript:1\">x</mi></math>",
  "```\n<script>window.ran=1</script>\n```",
  "`<img src=x onerror=window.ran=1>`",
  "> <b onclick=\"window.ran=1\">quoted</b>",
  "| a | b |\n|---|---|\n| <img src=x onerror=window.ran=1> | [x](javascript:1) |",
  "- [x] <b onmouseover=window.ran=1>task</b>",
  "*".repeat(5000),
  "[".repeat(3000) + "](".repeat(3000),
  "_a ".repeat(3000),
  "`".repeat(4000),
];
for (const h of hostile) draw(h);
if (window.ran) bad.push("a script ran");

// what it must draw
const want = (src, check, what) => { const b = draw(src); if (!check(b)) bad.push(`${what}: ${b.innerText}`); };
want("# Title\n\ntext", (b) => b.querySelector("h1")?.textContent === "Title" && b.querySelector("p")?.textContent === "text", "heading and paragraph");
want("Title\n===", (b) => b.querySelector("h1")?.textContent === "Title", "setext heading");
want("**bold** _em_ ~~gone~~ `co*de*`", (b) => b.querySelector("strong")?.textContent === "bold" && b.querySelector("em")?.textContent === "em"
  && b.querySelector("del")?.textContent === "gone" && b.querySelector("code")?.textContent === "co*de*", "inline marks");
want("[ok](https://ok.example/a?b=1)", (b) => b.querySelector("a")?.getAttribute("href") === "https://ok.example/a?b=1", "a web link");
want("<https://ok.example>", (b) => b.querySelector("a")?.textContent === "https://ok.example", "an autolink");
want("- a\n- b\n  - c\n- d", (b) => b.querySelectorAll("ul > li").length === 4 && b.querySelector("ul ul li")?.textContent === "c", "nested list");
want("3. x\n4. y", (b) => b.querySelector("ol")?.start === 3 && b.querySelectorAll("ol li").length === 2, "ordered list");
want("```rust\nfn main() {}\n```", (b) => b.querySelector("pre code")?.textContent === "fn main() {}", "fenced code");
want("    indented\n    code", (b) => b.querySelector("pre code")?.textContent === "indented\ncode", "indented code");
want("| a | b |\n|:-|-:|\n| 1 | 2 |", (b) => b.querySelectorAll("td").length === 2 && b.querySelector("td.a-right")?.textContent === "2", "table");
want("> quoted", (b) => b.querySelector("blockquote p")?.textContent === "quoted", "quote");
want("- [x] done\n- [ ] not", (b) => b.querySelectorAll("li.task input:checked").length === 1, "tasks");
want("a\\*b\\*", (b) => b.textContent === "a*b*", "escapes");
want("<p align=\"center\">Words</p>", (b) => b.textContent.trim() === "Words", "HTML's words kept");

document.getElementById("out").textContent = bad.length ? `MARKDOWN FAILED\n${bad.join("\n")}` : "MARKDOWN OK";
