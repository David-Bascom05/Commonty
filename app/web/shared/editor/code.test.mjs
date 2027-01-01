import assert from "node:assert/strict";
import { test } from "node:test";
import { LANGUAGES, languageOf, parts } from "./code.js";

const seen = (text, l) => parts(text, l).map(([a, b, k]) => [text.slice(a, b), k]);

test("comments, texts, numbers and words are told apart", () => {
  assert.deepEqual(seen('let x = 12; // "no"', "rust"), [["let", "word"], ["12", "number"], ['// "no"', "comment"]]);
  assert.deepEqual(seen('s = "a \\" # b" # c', "python"), [['"a \\" # b"', "string"], ["# c", "comment"]]);
  assert.deepEqual(seen("`a\nif` /* if\n*/ if", "javascript"), [["`a\nif`", "string"], ["/* if\n*/", "comment"], ["if", "word"]]);
  assert.deepEqual(seen("SELECT a-from FROM t", "sql"), [["SELECT", "word"], ["from", "word"], ["FROM", "word"]]);
  assert.deepEqual(seen('<a href="x">if</a>', "html"), [["<a", "word"], ['"x"', "string"], ["</a", "word"]]);
  assert.deepEqual(seen("+new\n same\n-old", "diff"), [["+new", "added"], ["-old", "gone"]]);
});

test("what is not closed ends with the text, and nothing hangs", () => {
  for (const l of Object.keys(LANGUAGES)) for (const t of ['"', "'a\\", "/*", "`", '"""', "<!--", "{-", "#", "\\", "é漢字🙂 if", "-".repeat(500), "a$-b"]) {
    for (const [a, b] of parts(t, l)) assert.ok(a < b && b <= t.length, `${l} ${t}`);
  }
  assert.deepEqual(parts("if", ""), []);
  assert.deepEqual(parts("if", "constructor"), []);
});

test("a language by its other names", () => {
  assert.deepEqual(["JS", "rust,ignore", "C++", "yml", "klingon", "", null, "toString"].map(languageOf), ["javascript", "rust", "cpp", "yaml", "", "", "", ""]);
});
