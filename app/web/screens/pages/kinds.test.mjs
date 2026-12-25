import { test } from "node:test";
import assert from "node:assert/strict";
import { KINDS, found, shortcut } from "./kinds.js";

const first = (q) => found(q)[0]?.type;
const all = (q) => found(q).map((k) => k.type);

test("a kind is found by the words people use for it", () => {
  const by = {
    todo: ["check", "checkbox", "Checkbox", "todo", "to-do", "to do", "task", "tick", "checklist"],
    bullet: ["bullet", "bulleted list", "points"], number: ["numbered", "ordered", "steps"],
    h1: ["h1", "heading", "title", "head", "header"], h2: ["h2", "heading 2", "subtitle"], h3: ["h3", "heading3"],
    divider: ["divider", "line", "rule", "separator"],
    attach: ["file", "attachment", "upload", "photo", "image", "picture", "img", "video", "sound", "pdf"], file: ["insert"], toggle: ["toggle", "fold", "collapse"], callout: ["callout", "note", "tip"], toc: ["contents", "toc", "outline"], today: ["today", "date"], link: ["link", "mention"], quote: ["quote"], code: ["code", "snippet"], text: ["text", "paragraph"], page: ["page", "subpage", "sub-page"], table: ["table", "grid"], database: ["database", "spreadsheet", "board"],
  };
  for (const [type, words] of Object.entries(by)) for (const w of words) assert.equal(first(w), type, w);
});

test("a word for several kinds offers them all", () => {
  assert.deepEqual(all("head"), ["h1", "h2", "h3"]);
  assert.deepEqual(all("list"), ["bullet", "number", "todo", "toggle"]);
  assert.deepEqual(all(""), KINDS.map((k) => k.type));
  assert.deepEqual(all("nothing like it"), []);
});

test("a photo and a file come from this device, or from the app that has them", () => {
  const said = (q) => found(q).map((k) => [k.only ?? k.type, k.label]).slice(0, 2);
  for (const q of ["photo", "image"]) assert.deepEqual(said(q), [["image", "Photo from this device"], ["photo", "Photo from Photos"]]);
  assert.deepEqual(said("file"), [["attach", "File from this device"], ["file", "File from Files"]]);
  assert.deepEqual(found("pdf").map((k) => k.only), ["pdf"]);
});

test("Markdown at the start of a line", () => {
  assert.equal(shortcut("@ann"), null);
  assert.deepEqual(shortcut("[] milk"), { type: "todo", rest: "milk" });
  assert.deepEqual(shortcut("[ ] milk"), { type: "todo", rest: "milk" });
  assert.deepEqual(shortcut("## a"), { type: "h2", rest: "a" });
  assert.deepEqual(shortcut("12. a"), { type: "number", rest: "a" });
  assert.deepEqual(shortcut("---"), { type: "divider", rest: "" });
  assert.equal(shortcut("-"), null);
});
