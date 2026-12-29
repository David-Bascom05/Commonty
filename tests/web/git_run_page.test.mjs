// What the run page works out before it draws (app/web/screens/git/runs.js):
// where each job's box is, the lines between them, the run list's rows and
// what a search finds.
//   node --test tests/web/git_run_page.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

globalThis.HTMLElement = class {};
globalThis.CSSStyleSheet = class { replaceSync() {} };
globalThis.customElements = { define() {} };
globalThis.document = { adoptedStyleSheets: [] };
const { grouped, inside, layout, matches, matching, startedBy, told, took } = await import("../../app/web/screens/git/runs.js");

const job = (id, needs = [], legs = 1) => ({ id, needs, legs: Array.from({ length: legs }, (_, i) => ({ name: `${id} ${i}` })) });

test("a job is right of all it needs, and no two boxes meet", () => {
  const jobs = [job("deploy", ["test", "docs", "build"]), job("build"), job("test", ["build"], 30), job("docs"), job("lint", ["build"], 0)];
  const at = layout(jobs);
  for (const j of jobs) for (const n of j.needs) assert.ok(at.boxes.get(n).x + at.boxes.get(n).w < at.boxes.get(j.id).x, `${n} before ${j.id}`);
  const boxes = [...at.boxes.values()];
  for (const [i, a] of boxes.entries()) {
    assert.ok(a.x + a.w <= at.width && a.y + a.h <= at.height);
    for (const b of boxes.slice(i + 1)) assert.ok(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y);
  }
  // a line that passes a column meets no box in it
  for (const e of at.edges) for (const l of e.lanes) for (const b of boxes) assert.ok(b.x !== l.x || l.y < b.y || l.y > b.y + b.h, `${e.from} to ${e.to}`);
  assert.equal(at.edges.find((e) => e.from === "docs").lanes.length, 1);
  // build leads to deploy through test already
  assert.deepEqual(at.edges.map((e) => `${e.from} ${e.to}`).sort(), ["build lint", "build test", "docs deploy", "test deploy"]);
});

test("jobs that need each other, or one that is not there, are still drawn", () => {
  const at = layout([job("a", ["b"]), job("b", ["a"]), job("c", ["gone"])]);
  assert.equal(at.boxes.size, 3);
  assert.deepEqual(layout([]), { boxes: new Map(), edges: [], width: 0, height: 0 });
});

test("a list row is a workflow on a commit, by its newest attempts", () => {
  const run = (job, conclusion, started, more = {}) => ({ commit: "c1", workflow: "w.yml", job, conclusion, started, finished: started + 5, ...more });
  const rows = grouped([run("test", "failure", 10), run("test", "success", 20), run("build", "success", 9), run("test", "failure", 5, { commit: "c0" }),
    { commit: "c2", workflow: "w.yml", live: true, conclusion: "failed, 2 still running" }, { commit: "c3", workflow: "w.yml", live: true, conclusion: "invalid", why: "line 3" }]);
  assert.deepEqual(rows.map((r) => [r.commit, r.state, r.jobs]), [["c2", "failing", 0], ["c3", "invalid", 0], ["c1", "success", 2], ["c0", "failure", 1]]);
});

test("what started a run, in words", () => {
  const by = (event, more = {}) => startedBy({ event, branch: "main", actor: "ann", ...more });
  assert.deepEqual([by("push"), by("pull_request", { pull: 7 }), by("schedule"), by("workflow_dispatch"), by("issue_comment")],
    ["Push by ann", "Pull request #7 by ann", "On schedule", "Started by ann", "issue comment by ann"]);
  assert.deepEqual([startedBy(null), startedBy({ event: "" })], ["", ""], "a run of before this was kept");
  // a row has it from any of its jobs
  const [row] = grouped([{ commit: "c", workflow: "w", job: "a", conclusion: "success", started: 1 }, { commit: "c", workflow: "w", job: "b", conclusion: "success", started: 2, by: { event: "push" }, message: "Beans" }]);
  assert.deepEqual([row.by, row.message], [{ event: "push" }, "Beans"]);
});

test("the list by workflow and state, one's own runs and another's jobs", () => {
  const own = ["success", "failure", "invalid", "failing", "running", "cancelled", "unknown"].map((state, i) => ({ workflow: i % 2 ? "a.yml" : "b.yml", state }));
  const states = (want) => matching(own, { workflow: "", state: "", ...want }).map((r) => r.state).join();
  assert.equal(states({}), own.map((r) => r.state).join());
  assert.deepEqual(["going", "failed", "passed", "stopped"].map((state) => states({ state })), ["failing,running", "failure,invalid,failing", "success", "cancelled"]);
  assert.equal(states({ workflow: "a.yml", state: "failed" }), "failure,failing");
  const jobs = [{ workflow: "a.yml", conclusion: "success" }, { workflow: "a.yml", live: true, conclusion: "failed, 2 still running" }, { workflow: "a.yml", live: true, conclusion: "running" }];
  assert.deepEqual(["going", "failed", "passed"].map((state) => matching(jobs, { workflow: "", state }).length), [2, 1, 1]);
});

test("a search finds every place, whatever its case, and stops at its most", () => {
  const steps = [{ text: "Beans\nno\n" }, { text: "" }, { text: "beans beans" }];
  assert.deepEqual(matches(steps, "BEANS"), [{ step: 0, at: 0 }, { step: 2, at: 0 }, { step: 2, at: 6 }]);
  assert.deepEqual(matches(steps, ""), []);
  assert.equal(matches([{ text: "a".repeat(5000) }], "a").length, 1000);
  // "İ" is two letters when small: the places stay the text's own
  assert.deepEqual(matches([{ text: "İ beans" }], "beans"), [{ step: 0, at: 2 }]);
});

test("errors and warnings a job told of, errors first, each at its place in the log", () => {
  const { steps, all } = told([{ name: "Lint", text: "$ ::error::in the command\nx\n::warning file=a.js,line=3::late%2C beans\n::group\n" },
    { name: "Test", text: "one\n  ::error title=Two%3A three,file=src/b.rs,line=0::first%0Asecond 5%25\n::error::\nend\n" }, { name: "Quiet", text: "nothing\n" }]);
  assert.deepEqual(all.map((a) => [a.level, a.title, a.message, a.file, a.line, a.step]),
    [["error", "Two: three", "first\nsecond 5%", "src/b.rs", "", 1], ["error", "", "", "", "", 1], ["warning", "", "late, beans", "a.js", "3", 0]]);
  assert.deepEqual(all.map((a) => steps[a.step].text.slice(a.at, a.at + a.length)), ["Error: first", "Error: ", "Warning: late, beans"]);
  assert.equal(steps[0].text, "$ ::error::in the command\nx\nWarning: late, beans\n::group\n");
  assert.equal(steps[1].text, "one\nError: first\nsecond 5%\nError: \nend\n");
});

test("only a file of the repository is led to", () => {
  assert.deepEqual(["src/a.rs", "./a b.js"].map(inside), ["src/a.rs", "a b.js"]);
  assert.deepEqual(["", "/etc/passwd", "../a", "a/../../b", "C:\\a", "a\\b", "//host/a", "a//b"].map(inside).join(""), "");
});

test("a time as people say it", () => {
  assert.deepEqual([4.2, 60, 200, 3600, 3900].map(took), ["4 s", "1 min", "3 min 20 s", "1 h", "1 h 5 min"]);
});
