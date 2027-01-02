// Movies' refresh behind the page (app/web/screens/movies/movies.js), cut from
// it and run on stand-ins: what it says and logs when storage's copy fails.
//   node --test tests/web/movies.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/movies/movies.js", import.meta.url), "utf8");
const from = text.indexOf("function refreshed(");
const code = text.slice(from, text.indexOf("\n}\n", from) + 3);

async function refused(why) {
  const [asked, said, logged, later] = [[], [], [], []];
  const run = new Function("libSpace", "lib", "ask", "say", "show", "console", "setTimeout", `${code}; return refreshed;`)(
    "me", {}, (a) => { asked.push(a.do); return Promise.reject(why); }, (_, note, retry) => said.push({ note, retry }),
    () => {}, { error: (e) => logged.push(String(e)) }, (f) => later.push(f));
  run({ isConnected: true }, () => {}, 0);
  await new Promise((r) => setImmediate(r));
  return { asked, said, logged, later };
}

test("a refresh the lock refused says nothing, logs nothing and is not asked again", async () => {
  for (const why of ["locked", new String("locked")]) {
    assert.deepEqual(await refused(why), { asked: ["refresh"], said: [], logged: [], later: [] });
  }
});

test("any other failure is logged and said, with a way to try again", async () => {
  const r = await refused("no answer");
  assert.deepEqual(r.logged, ["no answer"]);
  assert.equal(r.said.length, 1);
  assert.match(r.said[0].note, /could not be refreshed/);
  assert.equal(typeof r.said[0].retry, "function");
});

// Remove, cut from the page: what it asks, says and offers
const cut = text.indexOf("async function remove(");
const removal = text.slice(cut, text.indexOf("\n}\n", cut) + 3);

test("a removed film comes back with Undo, in the library it was removed from", async () => {
  const [asked, said, went, wrong] = [[], [], [], []];
  let space = "family";
  const run = new Function("ask", "spaceId", "closeRibbon", "toast", "go", "fail", `${removal}; return remove;`)(
    (a) => { asked.push({ space, ...a }); return Promise.resolve(); }, () => space, () => {},
    (words, tone, undo) => said.push({ words, undo }), (to) => went.push(to), (e) => wrong.push(e));
  await run({ id: "t1", name: "Charade" });
  assert.deepEqual(asked, [{ space: "family", do: "trash", id: "t1" }]);
  assert.equal(said[0].words, "Charade moved to Trash");
  assert.equal(typeof said[0].undo, "function");
  // another library is shown by then
  space = null;
  await said[0].undo();
  assert.deepEqual(asked[1], { space: "family", do: "restore", id: "t1" });
  assert.deepEqual([went.length, wrong.length], [2, 0]);
});
