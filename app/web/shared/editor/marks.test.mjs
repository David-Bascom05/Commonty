import { test } from "node:test";
import assert from "node:assert/strict";
import { address, addressed, around, carried, differ, marked, tidy, toTell, turned, typed, under } from "./marks.js";

const run = (text, ...marks) => ({ text, marks });
const plain = (text) => [run(text)];

test("a mark goes on a part, over what is there, and off again", () => {
  const a = marked(plain("hello world"), 0, 5, "bold", true);
  assert.deepEqual(a, [run("hello", "bold"), run(" world")]);
  const b = marked(a, 3, 8, "italic", true);
  assert.deepEqual(b, [run("hel", "bold"), run("lo", "bold", "italic"), run(" wo", "italic"), run("rld")]);
  assert.equal(marked(marked(b, 0, 11, "italic"), 0, 11, "bold"), undefined);
  assert.deepEqual(marked(a, 6, 11, "link", "https://a.example/")[2], { ...run("world"), link: "https://a.example/" });
});

test("an emoji of one's own is its name under its picture, and typing goes on behind it", () => {
  const cat = marked(plain("Hi :cat:"), 3, 8, "emoji", "a/cat.png");
  assert.deepEqual(cat, [run("Hi "), { ...run(":cat:"), emoji: "a/cat.png" }]);
  assert.deepEqual(typed(cat, "Hi :cat:", "Hi :cat:!").spans, [run("Hi "), { ...run(":cat:"), emoji: "a/cat.png" }, run("!")]);
});

test("what is chosen carries a mark only when all of it does", () => {
  const a = marked(plain("hello world"), 0, 5, "color", "red");
  assert.equal(carried(a, 1, 4, "color"), "red");
  assert.equal(carried(a, 1, 7, "color"), false);
  assert.equal(carried(marked(a, 5, 11, "color", "blue"), 0, 11, "color"), false);
  assert.equal(carried(a, 3, 3, "color"), false);
});

test("typing goes on in bold and colour, and not in a link or code", () => {
  const bold = marked(plain("hello world"), 0, 5, "bold", true);
  assert.deepEqual(typed(bold, "hello world", "hellos world").spans, [run("hellos", "bold"), run(" world")]);
  assert.deepEqual(typed(bold, "hello world", "xhello world").spans, [run("x"), run("hello", "bold"), run(" world")]);
  assert.deepEqual(typed(bold, "hello world", "hello worlds").spans, [run("hello", "bold"), run(" worlds")]);
  const code = marked(plain("hello world"), 0, 5, "code", true);
  assert.deepEqual(typed(code, "hello world", "hellos world").spans, [run("hello", "code"), run("s world")]);
  assert.deepEqual(typed(code, "hello world", "heXllo world").spans, [run("heXllo", "code"), run(" world")]);
  assert.equal(typed(bold, "hello world", " world").spans, undefined);
  assert.equal(typed(bold, "hello world", "").spans, undefined);
});

test("with nothing chosen a key turns a mark on and off for what comes next", () => {
  const p = plain("hello");
  assert.deepEqual(turned(p, 5, null, "bold"), { bold: true });
  assert.equal(turned(p, 5, { bold: true }, "bold"), null);
  assert.deepEqual(turned(p, 5, { bold: true }, "italic"), { bold: true, italic: true });
  const b = marked(p, 0, 5, "bold", true);
  assert.equal(under(b, 5).marks[0], "bold");
  assert.deepEqual(turned(b, 5, null, "bold"), { bold: false });
  assert.equal(turned(b, 5, { bold: false }, "bold"), null);
});

test("runs that are alike are one, and none is nothing", () => {
  assert.deepEqual(tidy([run("a", "bold"), run(""), run("b", "bold"), run("c")]), [run("ab", "bold"), run("c")]);
  assert.equal(tidy([run("a"), run("b")]), undefined);
});

test("a link is a web address, whatever is typed", () => {
  assert.equal(address(" example.com/a?b=1 "), "https://example.com/a?b=1");
  assert.equal(address("http://example.com"), "http://example.com");
  assert.equal(address("example.com:8080/x"), "https://example.com:8080/x");
  for (const bad of ["", "two words", "javascript:alert(1)", "JavaScript:alert(1)", "file:///etc/passwd", "data:text/html,x", "mailto:a@b.example", "https://", `https://a.example/${"x".repeat(2100)}`]) assert.equal(address(bad), "", bad);
});

test("the cursor says which of three like letters is new, and the app is told", () => {
  const b = marked(plain("all"), 0, 2, "bold", true);
  const { spans, from, end } = typed(b, "all", "alll", 3);
  assert.deepEqual([from, end, spans], [2, 3, [run("all", "bold"), run("l")]]);
  assert.deepEqual(differ(typed(b, "all", "alll").spans, spans, 4), [{ start: 2, end: 3, key: "bold", to: true }]);
});

test("what makes one marking of another is said in as few steps as there are", () => {
  const a = marked(marked(plain("hello world"), 0, 5, "bold", true), 0, 11, "color", "red");
  assert.deepEqual(differ(undefined, a, 11), [{ start: 0, end: 5, key: "bold", to: true }, { start: 0, end: 11, key: "color", to: "red" }]);
  assert.deepEqual(differ(a, undefined, 11), [{ start: 0, end: 5, key: "bold", to: false }, { start: 0, end: 11, key: "color", to: false }]);
  assert.deepEqual(differ(a, a, 11), []);
});

test("in and beside code and links the app is told which it is, elsewhere only what it cannot guess", () => {
  const c = marked(plain("hello world"), 0, 5, "code", true);
  const say = (runs, was, now, at) => toTell(runs, was, now, typed(runs, was, now, at).spans);
  assert.deepEqual(say(c, "hello world", "heXllo world", 3), [{ start: 2, end: 3, key: "code", to: true }]);
  assert.deepEqual(say(c, "hello world", "helloX world", 6), [{ start: 5, end: 6, key: "code", to: false }]);
  assert.deepEqual(say(c, "hello world", "hello worldX", 12), []);
  assert.deepEqual(say(marked(plain("hello world"), 0, 5, "bold", true), "hello world", "heXllo world", 3), []);
});

test("a link to a page stays while its line is typed in, and what is typed beside it is none", () => {
  const to = { text: "Tiles", marks: [], page: "ab", title: "Tiles", icon: "" };
  const runs = [run("see "), to, run(" now")];
  assert.deepEqual(typed(runs, "see Tiles now", "see Tiles nXow", 12).spans, [run("see "), to, run(" nXow")]);
  assert.deepEqual(typed(runs, "see Tiles now", "see TilesX now", 10).spans, [run("see "), to, run("X now")]);
  assert.deepEqual(typed([to], "Tiles", "XTiles", 1).spans, [run("X"), to]);
  assert.deepEqual(toTell([to], "Tiles", "TilesX", typed([to], "Tiles", "TilesX", 6).spans), []);
});

test("Markdown's marks around words are taken once the last letter closes them", () => {
  const got = (t, at = t.length) => { const a = around(t, at); return a && [a.key, a.inner, a.from]; };
  assert.deepEqual(got("Take **the**"), ["bold", "the", 5]);
  assert.deepEqual(got("Take **the*"), null);
  assert.deepEqual(got("*so*"), ["italic", "so", 0]);
  assert.deepEqual(got("_so_ far", 4), ["italic", "so", 0]);
  assert.deepEqual(got("~~old~~"), ["strike", "old", 0]);
  assert.deepEqual(got("so ~old~"), ["strike", "old", 3]);
  assert.deepEqual(got("~~old~"), null);
  assert.deepEqual(got("run `ls -l`"), ["code", "ls -l", 4]);
  assert.deepEqual(got("[here](example.com)"), ["link", "here", 0]);
  assert.equal(around("[here](example.com)", 19).to, "https://example.com");
  for (const t of ["2 * 3 *", "about ~5 or ~", "a_b_", "my_long_", "****", "**", "``", "* a*", "[x](not an address)", "__init__".slice(0, 7)]) assert.equal(got(t), null, t);
});

test("an address in the words is seen as a link, and none in code or in a link", () => {
  const at = (text, link, ...marks) => ({ ...run(text, ...marks), link });
  assert.deepEqual(addressed(plain("see https://a.example/x_y, or (http://b.example).")), [run("see "), at("https://a.example/x_y", "https://a.example/x_y"), run(", or ("), at("http://b.example", "http://b.example"), run(").")]);
  assert.equal(addressed([run("https://a.example", "code")])[0].link, undefined);
  assert.deepEqual(addressed([at("https://a.example", "https://b.example")]), [at("https://a.example", "https://b.example")]);
  assert.equal(addressed(plain("https:// no")), undefined);
});
