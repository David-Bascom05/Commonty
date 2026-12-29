import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { COLOURS, KINDS, LINES, TURNS, commandAsked, emojiAsked, found, withUsed, inCell, shortcut } from "./kinds.js";

const all = (q) => found(q).map((k) => k.type);

const name = (k) => (k.type === "columns" ? k.type : null) ?? k.does ?? k.only ?? k.form ?? k.type;

test("a command is found by any word a person would try", () => {
  const by = {
    text: ["text", "paragraph", "plain"], h1: ["h1", "heading", "title", "head", "header", "heading 1"], h2: ["h2", "heading 2", "subtitle"], h3: ["h3", "heading3"],
    todo: ["check", "checkbox", "Checkbox", "todo", "to-do", "to do", "task", "tick", "checklist", "todo list"],
    bullet: ["bullet", "bulleted list", "points"], number: ["numbered", "ordered", "steps", "numbered list"], toggle: ["toggle", "fold", "collapse"],
    quote: ["quote", "blockquote"], callout: ["callout", "note", "tip", "info"], code: ["code", "snippet"], divider: ["divider", "line", "rule", "separator"],
    toc: ["contents", "toc", "outline", "table of contents"], path: ["breadcrumb", "bread crumb", "path"], synced: ["synced", "sync", "synced block"],
    table: ["table", "grid", "simple table", "rows"], columns: ["columns", "column", "2 columns", "3 columns", "side by side", "layout"], database: ["database", "spreadsheet", "table view", "database inline"],
    board: ["board", "kanban", "board view"], calendar: ["calendar", "month", "calendar view"], gallery: ["gallery", "gallery view"], list: ["list", "list view"], timeline: ["timeline", "timeline view", "gantt", "roadmap"],
    page: ["page", "subpage", "sub-page", "new page"], link: ["link to page", "link page", "page link", ..."link mention insert reference".split(" ")],
    show: ["linked view of database", "linked view", "existing table"],
    preview: ["show preview", "preview"],
    webpicture: ["picture from a web address", "picture url", "image address"],
    live: "embed,youtube,google maps,spotify".split(","),
    web: ["web", "web link", "url", "website", "bookmark", "address"],
    image: ["photo", "image", "picture", "img", "upload photo"], video: ["video", "movie", "film"], audio: ["audio", "sound", "voice", "music"], pdf: ["pdf"], attach: ["file", "attachment", "attach"],
    today: ["today", "date", "now", "time", "tomorrow", "yesterday"], emoji: ["emoji", "smiley", "face"],
    turn: ["turn into", "turn", "convert", "become"], colour: ["colour", "color", "text colour", "text color", "background", "highlight"],
    copy: ["duplicate", "copy", "clone"], up: ["move up", "move", "up"], down: ["down", "move down"], moveout: ["move to", "move to page", "transfer"], comment: ["comment", "discuss"], delete: ["delete", "remove", "trash"],
    tone: ["red", "red behind", "red background", "green", "gray", "yellow highlight", "no colour"], become: ["turn into heading", "turn into quote"],
    button: ["button", "press", "template button"],
    person: ["person", "people", "someone"],
    remind: ["date or reminder", "reminder", "remind", "alarm", "due", "deadline"],
    template: ["template", "meeting notes", "recipe", "boilerplate"],
    history: ["history", "versions"], export: ["export", "download", "print"], address: ["share", "copy link"],
  };
  for (const [what, words] of Object.entries(by)) for (const w of words) assert.equal(found(w)[0] && name(found(w)[0]), what, w);
  // (one of its own form is named so below)
  assert.equal(found("full page")[0].form, "page");
  assert.equal(found("database full page")[0].form, "page");
  // and each is found by something
  assert.deepEqual([...new Set(KINDS.map(name))].filter((n) => !by[n] && !["photo", "file"].includes(n)), []);
});

test("a page's commands all lead to one", () => {
  for (const q of ["link to page", ..."link page mention insert embed".split(" ")]) assert.ok(all(q).includes("link"), q);
});

test("a word for several kinds offers them all", () => {
  assert.deepEqual(all("head"), ["h1", "h2", "h3"]);
  assert.deepEqual(all("list"), ["database", "bullet", "number", "todo", "toggle"]);
  assert.deepEqual(all("nothing like it"), []);
  assert.deepEqual(found("red").map((k) => k.label), ["Red", "Red behind"]);
  assert.equal(found("background")[0].does, "colour");
  assert.equal(found("background").filter((k) => k.key === "highlight").length, 10);
});

test("without a word: every command in its group, and not what is only for a search", () => {
  const l = found("");
  assert.ok(l.length < 40 && l[0].group && l.every((k) => !k.quiet && (k.sign || k.icon)));
  assert.deepEqual(l.filter((k) => k.group).map((k) => k.group), ["Text", "Tables", "Pages and links", "Photos and files", "In the text", "This line"]);
  // one letter finds no colour and no turn
  assert.ok(found("r").every((k) => !k.quiet));
});

test("what a line becomes, its colours, and what a cell takes", () => {
  assert.deepEqual(TURNS.map((k) => k.type), LINES.map((k) => k.type));
  const kit = readFileSync(new URL("../../shared/kit/tones.js", import.meta.url), "utf8");
  for (const { tone } of COLOURS) assert.ok(!tone || kit.includes(`["${tone}", `), tone);
  assert.equal(COLOURS.length, 20);
  assert.deepEqual([...new Set(KINDS.filter(inCell).map(name))], ["link", "web", "today", "person", "remind", "emoji", "colour", "tone"]);
});

test("a photo and a file come from this device, or from the app that has them", () => {
  const said = (q) => found(q).map((k) => [k.only ?? k.type, k.label]).slice(0, 2);
  for (const q of ["photo", "image"]) assert.deepEqual(said(q), [["image", "Photo from this device"], ["photo", "Photo from Photos"]]);
  assert.deepEqual(said("file"), [["attach", "File from this device"], ["file", "File from Files"]]);
  assert.deepEqual(found("pdf").map(name), ["pdf", "export"]);
});

test("Markdown at the start of a line", () => {
  assert.equal(shortcut("@ann"), null);
  assert.deepEqual(shortcut("[] milk"), { type: "todo", rest: "milk" });
  assert.deepEqual(shortcut("[ ] milk"), { type: "todo", rest: "milk" });
  assert.deepEqual(shortcut("## a"), { type: "h2", rest: "a" });
  assert.deepEqual(shortcut("12. a"), { type: "number", rest: "a" });
  for (const s of ["* a", "+ a", "- a"]) assert.deepEqual(shortcut(s), { type: "bullet", rest: "a" });
  for (const s of ["a. b", "i. b", "1. b"]) assert.deepEqual(shortcut(s), { type: "number", rest: "b" });
  assert.equal(shortcut("e. coli"), null);
  assert.deepEqual(shortcut("> a"), { type: "toggle", rest: "a" });
  assert.deepEqual(shortcut("> a", (k) => k.type !== "toggle"), { type: "quote", rest: "a" });
  assert.deepEqual(shortcut('" a'), { type: "quote", rest: "a" });
  assert.deepEqual(shortcut("---"), { type: "divider", rest: "" });
  assert.equal(shortcut("-"), null);
});

test("an emoji is asked for behind : and a word, right before the cursor", () => {
  const ask = (t, at = t.length) => emojiAsked(t, at);
  assert.deepEqual(ask(":smi"), { from: 0, to: 4, query: "smi" });
  assert.deepEqual(ask("so (:red_heart"), { from: 4, to: 14, query: "red heart" });
  for (const t of ["", ":", ":s", "10:30", "note: this", "a:bc", ": word", "https://x"]) assert.equal(ask(t), null, t);
});

test("a command is asked for behind / within a line, right before the cursor", () => {
  const ask = (t, at = t.length) => commandAsked(t, at);
  assert.deepEqual(ask("on /tod"), { from: 3, to: 7, query: "tod" });
  assert.deepEqual(ask("on / it", 4), { from: 3, to: 4, query: "" });
  assert.deepEqual(ask("/tablemilk", 6), { from: 0, to: 6, query: "table" });
  assert.deepEqual(ask("milk /turn into h"), { from: 5, to: 17, query: "turn into h" });
  for (const t of ["and/or", "https://a", "1 / 2", "1 /2 ", "a //b", "a /b/c", `a /${"x".repeat(40)}`]) assert.equal(ask(t), null, t);
});

test("a bookmark is a link, or its preview", () => {
  assert.deepEqual(found("bookmark").map((k) => k.label), ["Web link", "Show preview"]);
});

test("the commands used last stand first, under a name of their own", () => {
  const list = withUsed(found(""), ["Divider", "gone", "Checkbox", "Table", "Code", "Quote"]);
  assert.deepEqual(list.slice(0, 5).map((k) => [k.group, k.label]), [["Used last", "Divider"], [undefined, "Checkbox"], [undefined, "Table"], [undefined, "Code"], ["Text", "Text"]]);
  assert.equal(list.length, found("").length + 4);
  assert.deepEqual(withUsed(found(""), []), found(""));
});
