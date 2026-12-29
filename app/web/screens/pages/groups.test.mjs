import test from "node:test";
import assert from "node:assert/strict";
import { DAY, canGroup, daysOf, groupsOf, linesOf, marksOf, putInto, spanOf, startOf, stepped } from "./groups.js";

const d = (t) => Date.parse(t), row = (id, cells) => ({ id, cells });
const said = (l) => l.map((g) => `${g.key}:${g.rows.map((r) => r.id).join("")}`);
const S = { id: "s", name: "Status", type: "select", options: ["todo", "done"] };

test("by a select: its options in their order, empty ones too, and those with nothing last", () => {
  const rows = [row("a", { s: "done" }), row("b", {}), row("c", { s: "done" })];
  assert.deepEqual(said(groupsOf(rows, S, {}).shown), ["todo:", "done:ac", ":b"]);
  assert.deepEqual(said(groupsOf(rows, S, { noempty: true }).shown), ["done:ac", ":b"]);
  const v = groupsOf(rows, S, { lanes: ["", "done"], shut: ["todo"] });
  assert.deepEqual([said(v.shown), said(v.shut)], [[":b", "done:ac"], ["todo:"]]);
  // a value that is no option any more is a group all the same
  assert.deepEqual(said(groupsOf([row("a", { s: "old" })], S, {}).shown), ["todo:", "done:", "old:a", ":"]);
});

test("by a checkbox, several choices, people, linked rows, a number and words", () => {
  assert.deepEqual(said(groupsOf([row("a", { k: true }), row("b", {})], { id: "k", name: "Paid", type: "checkbox" }, {}).shown), ["1:a", ":b"]);
  const many = { id: "m", name: "Tags", type: "text", as: "choices", options: ["x", "y"] };
  assert.deepEqual(said(groupsOf([row("a", { m: ["x", "y"] }), row("b", { m: ["y"] })], many, {}).shown), ["x:a", "y:ab", ":"]);
  const who = { id: "p", name: "Who", type: "text", as: "people" };
  assert.deepEqual(groupsOf([row("a", { p: [{ id: "1", name: "Zoe" }, { id: "2", name: "Ann" }] }), row("b", {})], who, {}).shown.map((g) => [g.name, g.rows.length]), [["Ann", 1], ["Zoe", 1], ["No Who", 1]]);
  const link = { id: "r", name: "Room", type: "relation" };
  assert.deepEqual(groupsOf([row("a", { r: ["r2", "gone"] })], link, { noempty: true }, { r: [{ id: "r1", name: "Hall" }, { id: "r2", name: "" }] }).shown.map((g) => g.name), ["Untitled"]);
  assert.deepEqual(said(groupsOf([row("a", { n: 10 }), row("b", { n: 9 }), row("c", { n: 0 })], { id: "n", name: "Cost", type: "number" }, {}).shown), ["0:c", "9:b", "10:a"]);
  assert.equal(canGroup({ id: "f", type: "text", as: "files" }) || canGroup({ id: "name", type: "text" }) || !canGroup(S), false);
});

test("by a date: its day, week, month or year", () => {
  const D = { id: "d", name: "When", type: "date" }, rows = [row("a", { d: { date: d("2026-12-27") } }), row("b", { d: { date: d("2026-12-28") } }), row("c", { d: { date: d("2027-01-02") } })];
  const of = (v) => said(groupsOf(rows, D, v).shown).map((x) => x.split(":")[1]);
  assert.deepEqual([of({ by: "day" }), of({ by: "week" }), of({ by: "week", week: 0 }), of({}), of({ by: "year" })], [["a", "b", "c"], ["a", "bc"], ["abc"], ["ab", "c"], ["ab", "c"]]);
  assert.equal(startOf(d("2026-12-27"), "week"), d("2026-12-21"));
});

test("a row put into a group leaves the one it came from, and keeps its others", () => {
  const g = (key, value) => ({ key, value }), many = { type: "text", as: "choices" };
  assert.deepEqual(putInto(many, ["x", "z"], g("x", "x"), g("y", "y")), ["z", "y"]);
  assert.deepEqual(putInto(many, ["x", "y"], g("x", "x"), g("y", "y")), ["y"]);
  assert.equal(putInto(many, ["x"], g("x", "x"), g("", null)), null);
  assert.deepEqual(putInto({ type: "text", as: "people" }, [{ id: "1", name: "Z" }], null, g("2", { id: "2", name: "A" })), [{ id: "1", name: "Z" }, { id: "2", name: "A" }]);
  assert.equal(putInto(S, "todo", g("todo", "todo"), g("done", "done")), "done");
});

test("a calendar has whole weeks, from the day they begin on", () => {
  const m = daysOf("2026-12-26", "month"), s = daysOf("2026-12-26", "month", 0), w = daysOf("2026-12-26", "week");
  assert.deepEqual([m.length, m[0], m.at(-1)], [35, d("2026-11-30"), d("2027-01-03")]);
  assert.deepEqual([s.length, s[0]], [35, d("2026-11-29")]);
  assert.deepEqual([w.length, w[0]], [7, d("2026-12-21")]);
  // four weeks and no day more
  assert.equal(daysOf("2027-02-10", "month").length, 28);
  assert.deepEqual([stepped("2026-12-31", "month", 1), stepped("2026-12-31", "week", -1)], ["2027-01-01", "2026-12-24"]);
});

test("an entry over several days keeps its line through the week", () => {
  const days = Array.from({ length: 4 }, (_, i) => i * DAY), x = (id, a, b) => ({ id, a: a * DAY, b: b * DAY });
  const l = linesOf([x("c", 2, 2), x("a", 0, 1), x("b", 1, 3)], days).map((on) => on.map((y) => y?.id ?? "-").join(""));
  assert.deepEqual(l, ["a", "ab", "cb", "-b"]);
  assert.deepEqual(spanOf(row("a", { f: { date: 5 }, t: { date: 3 } }), "f", "t"), { a: 3, b: 5 });
  assert.deepEqual(spanOf(row("a", { t: { date: 3 } }), "f", "t"), { a: 3, b: 3 });
  assert.equal(spanOf(row("a", {}), "f", "t"), null);
});

test("a timeline has a line now and then at every scale", () => {
  for (const [scale, n] of [["week", 53], ["month", 24], ["quarter", 12], ["year", 4]]) assert.ok(Math.abs(marksOf(d("2026-01-01"), 365, scale).length - n) <= 1, scale);
  assert.equal(marksOf(d("2026-12-05"), 5, "year").length, 1);
});

test("a status by its three groups", () => {
  const col = { id: "s", name: "Status", type: "select", options: ["Idea", "Review", "Doing", "Done"], groups: { Review: "doing", Doing: "doing", Done: "done", Idea: "later" } };
  const rows = ["Doing", "Idea", null, "Review", "Old"].map((v, i) => ({ id: i, cells: { s: v } }));
  const g = groupsOf(rows, col, { by: "stage" });
  assert.deepEqual(g.all.map((x) => [x.key, x.name, x.rows.map((r) => r.id)]), [["todo", "To do", [1, 4]], ["doing", "In progress", [0, 3]], ["done", "Complete", []], ["", "No Status", [2]]]);
  assert.deepEqual(g.all.map((x) => putInto(col, "Idea", null, x)), ["Idea", "Review", "Done", null]);
  assert.deepEqual(groupsOf(rows, col, {}).all.map((x) => x.key), ["Idea", "Review", "Doing", "Done", "Old", ""], "without it, by option");
  assert.deepEqual(groupsOf(rows, { ...col, groups: undefined }, { by: "stage" }).all.map((x) => x.key), ["Idea", "Review", "Doing", "Done", "Old", ""], "a select has none");
});
