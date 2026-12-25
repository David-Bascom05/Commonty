// Projects' filter text taken apart for the menu and its chips, and put
// together again (app/web/screens/projects/filters.js)
import test from "node:test";
import assert from "node:assert/strict";
import { flip, has, term, terms, text } from "../../app/web/screens/projects/filters.js";

test("a filter's terms are read, words left as they are", () => {
  const list = terms(`fix a:me -label:bug,"to do" due:<=1w "Room size":Hall http://x "House move"`, ["Room Size"]);
  assert.deepEqual(list.map((t) => [t.key, t.not, t.op, t.values]), [
    [undefined, undefined, undefined, undefined], ["assignee", false, "", ["me"]], ["label", true, "", ["bug", "to do"]], ["due", false, "<=", ["1w"]],
    ["Room Size", false, "", ["Hall"]], [undefined, undefined, undefined, undefined], [undefined, undefined, undefined, undefined]]);
  assert.equal(text(list), `fix a:me -label:bug,"to do" due:<=1w "Room size":Hall http://x "House move"`);
  assert.deepEqual(terms(""), []);
  // half typed: words, for the app to say what is wrong
  for (const t of ["label:", "\"open", "label:\"to do"]) assert.equal(text(terms(t)), t);
});

test("a name with a space, a comma or a quote comes back the same", () => {
  for (const name of ["Garden", "House move", "Paint, then dry", `The "big" one`, "a:b"]) {
    const [t] = terms(term({ key: "project", values: [name, "x"] }).raw);
    assert.deepEqual([t.key, t.values], ["project", [name, "x"]]);
  }
});

test("a value is turned on and off in its term, and the others stay", () => {
  let list = terms("fix -status:started");
  list = flip(list, -1, "label", "Bug", true);
  assert.equal(text(list), "fix -status:started label:Bug");
  list = flip(list, 2, "label", "To do", true);
  assert.equal(text(list), `fix -status:started label:Bug,"To do"`);
  assert.ok(has(list[2], "bug"));
  list = flip(list, 1, "status", "done", true);
  assert.equal(text(list), `fix -status:started,done label:Bug,"To do"`);
  list = flip(flip(list, 2, "label", "bug", false), 2, "label", "to do", false);
  assert.equal(text(list), "fix -status:started,done");
});
