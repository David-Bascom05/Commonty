// A phone's layouts are asked for in one way (handheld.js), and Photos asks
// no other: a width alone never brings a bar to the foot or takes a menu away
import test from "node:test";
import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";

const web = new URL("../../app/web/", import.meta.url);
const files = async () => {
  const all = [];
  for (const d of ["screens/photos/", "shared/photo/"]) for (const f of await readdir(new URL(d, web))) if (/\.(css|js)$/.test(f)) all.push([d + f, await readFile(new URL(d + f, web), "utf8")]);
  return all;
};

test("a narrow screen and a finger, in the same words everywhere", async () => {
  const { HANDHELD } = await import("../../app/web/kit/handheld.js");
  for (const [name, text] of await files()) {
    for (const [, query] of text.matchAll(/@media ([^{]*pointer: coarse[^{]*width[^{]*|[^{]*width[^{]*pointer: coarse[^{]*)\{/g)) assert.equal(query.trim(), HANDHELD, name);
    assert.doesNotMatch(text, /innerWidth\s*(<=?|>=?)\s*72\d/, `${name}: asks handheld()`);
  }
});

test("by its width alone a window takes nothing to the foot and no menu away", async () => {
  for (const [name, text] of await files()) {
    for (const [, query, body] of text.matchAll(/@media ([^{]*)\{((?:[^{}]*\{[^{}]*\})*[^{}]*)\}/g)) {
      if (query.includes("coarse") || !query.includes("width")) continue;
      assert.doesNotMatch(body, /position: fixed|inset: auto 0 0/, `${name}: ${query}`);
    }
  }
});
