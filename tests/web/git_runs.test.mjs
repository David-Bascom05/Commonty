// The runs of a repository's page that have no record yet (app/web/screens/git/
// ci.js), on a stand-in for the page: one still going, one failed already,
// and a workflow file that could not start, with why, as text.
//   node --test tests/web/git_runs.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

class Node {
  constructor(tagName) { this.tagName = tagName; this.childNodes = []; }
  append(...nodes) { this.childNodes.push(...nodes); }
  addEventListener() {}
}
globalThis.HTMLElement = class {};
// the kit takes its styles as it is read
globalThis.CSSStyleSheet = class { replaceSync() {} };
globalThis.customElements = { define() {} };
globalThis.document = {
  adoptedStyleSheets: [],
  createElement: (tag) => new Node(tag),
  createTextNode: (data) => Object.assign(new Node("#text"), { textContent: data }),
  createDocumentFragment: () => new Node("#fragment"),
};
const { liveRun } = await import("../../app/web/screens/git/ci.js");
const words = (n) => [n.text ?? n.textContent, ...n.childNodes.flatMap(words)].filter(Boolean);
const drawn = (run) => words(liveRun({ workflow: "ci.yml", job: null, live: true, ...run }, null));

test("a workflow that could not start says so, and why", () => {
  assert.deepEqual(drawn({ conclusion: "invalid", why: "line 3: <b>no</b> steps" }), ["Could not start", "ci.yml", "line 3: <b>no</b> steps"]);
});

test("a run still going, and one that failed already", () => {
  assert.deepEqual(drawn({ conclusion: "running" }), ["Running", "ci.yml"]);
  assert.deepEqual(drawn({ conclusion: "failed", job: "test" }), ["Failed", "test", "ci.yml"]);
  assert.deepEqual(drawn({ conclusion: "failed, 2 still running", job: "test" }), ["Failed", "test", "ci.yml", "2 still running"]);
});
