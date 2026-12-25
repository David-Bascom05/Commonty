import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("./kit.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const rule = (sel) => css.split("}").map((b) => b.trim()).find((b) => b.startsWith(sel + " {") || b.startsWith(sel + "{"));

test("the strong sidenav's picked section is filled and bold, whatever the colours", () => {
  const picked = rule('c-sidenav.strong button[aria-selected="true"]');
  assert.ok(picked, "a rule for the picked section");
  assert.match(picked, /background: var\(--navy\)/);
  assert.match(picked, /font-weight: 700/);
  assert.match(picked, /box-shadow: inset 4px 0 0 var\(--amber\)/, "a mark that is not only colour");
});

test("the keyboard's place and high contrast each have their own look", () => {
  assert.ok(rule("c-sidenav.strong button:focus-visible"));
  assert.match(css, /@media \(forced-colors: active\)\s*\{\s*c-sidenav\.strong button\[aria-selected="true"\] \{[^}]*Highlight/);
});
