import assert from "node:assert/strict";
import test from "node:test";
import { able, asks, card, dayOf, run } from "./does.js";

const on = () => true;
// a Monday
const now = new Date(2026, 11, 28, 14, 5);

test("the day that is meant, on this device's calendar", () => {
  for (const [word, day] of [["today", [2026, 12, 28]], ["tomorrow", [2026, 12, 29]], ["friday", [2027, 1, 1]], ["monday", [2027, 1, 4]], ["sunday", [2027, 1, 3]], ["+3", [2026, 12, 31]],
    ["28 december", [2026, 12, 28]], ["27 December", [2027, 12, 27]], ["29 february", [2028, 2, 29]], ["14 march 2027", [2027, 3, 14]], ["29 february 2027", null], ["03-05", null], ["soon", null]]) assert.deepEqual(dayOf(word, now), day, word);
});

test("only what this window can do is offered", () => {
  assert.deepEqual(able(on), ["search", "pages.new", "git.new-issue", "pages.new-event"]);
  assert.deepEqual(able(on, true, true), ["search"]);
  assert.deepEqual(able((s) => s === "git"), ["search", "git.new-issue"]);
  assert.deepEqual(able(() => false), []);
});

test("the card says all of it", () => {
  assert.deepEqual(card("pages.new", { title: "Beach", text: "- Towels" }, on), { title: "Make a page", button: "Make it", lines: ["Beach"], body: "- Towels" });
  assert.match(card("pages.new-event", { title: "Dentist", day: "tomorrow", time: "15:30" }, on, now).lines[1], /29.*15:30/);
  assert.equal(card("pages.new-event", { title: "x", day: "29 february 2027" }, on, now), null);
  assert.equal(card("search", { in: "mail", for: "x" }, () => false), null);
  assert.equal(card("files.delete", {}, on), null);
});

test("done as the card said, and nothing before", async () => {
  const sent = [];
  const answers = { repos: [{ name: "garden" }, { name: "house" }], open: { tree: [{ id: "t1", kind: "database", section: "private", title: "Tasks" }, { id: "c1", kind: "database", section: "private", title: "My calendar" }, { id: "p", kind: "page", section: "private" }] },
    db_read: { columns: [{ id: "name", type: "title" }, { id: "d1", type: "date" }], views: [{ type: "table" }, { type: "calendar" }] }, import: { id: "new1" }, add_page: { id: "made" } };
  asks(async (command, { action }) => { sent.push([command, action]); return answers[action.do]; });
  const wrote = () => sent.filter(([, a]) => !["repos", "open", "db_read"].includes(a.do));

  const issue = card("git.new-issue", { title: "x", repository: "ann/House" }, on);
  assert.equal((await issue.pick()).value, "house");

  const a = { title: "Dentist", day: "tomorrow", time: "15:30" }, c = card("pages.new-event", a, on, now), pick = await c.pick();
  assert.deepEqual([pick.value, pick.options.at(-1).value], ["c1\nd1", "new"]);
  assert.deepEqual(wrote(), []);
  assert.deepEqual((await run("pages.new-event", a, c, pick.value)).open, ["pages", { page: "c1", month: "2026-12" }]);
  const [[, edit]] = wrote();
  assert.deepEqual([edit.page, edit.edits[1].value, edit.edits[2].prop, edit.edits[2].value], ["c1", "15:30 Dentist", "d1", { date: Date.UTC(2026, 11, 29) }]);

  // a table with a date in it is no calendar
  answers.db_read = { ...answers.db_read, views: [{ type: "table" }] };
  assert.deepEqual((await c.pick()).options.map((o) => o.value), ["new"]);

  sent.length = 0;
  assert.equal((await run("pages.new-event", a, c, "new")).open[1].page, "made");
  assert.deepEqual(wrote().map(([, x]) => x.do), ["add_page", "db_edit", "edit", "db_edit"]);

  sent.length = 0;
  assert.deepEqual(await run("pages.new", { title: "Beach", text: "- Towels" }), { text: "Made the page “Beach”.", open: ["pages", { page: "new1" }] });
  assert.equal(sent[0][1].markdown, "# Beach\n\n- Towels");
  assert.deepEqual(await run("search", { in: "files", for: "tax" }), { go: ["files", { view: "search", query: "tax" }] });
});
