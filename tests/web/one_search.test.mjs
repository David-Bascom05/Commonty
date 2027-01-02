// What the one search decides by (app/web/search-rules.js; docs/design/search.md,
// One search), and the header's chips. The page itself is in the walk
// (app/tauri/src/walk.rs, Search...)
//   node --test tests/web/one_search.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { addChip, appsOf, chipsFor, goodness, inOrder, many, namedApp, said } from "../../app/web/search-rules.js";

const names = [["photos", "Photos"], ["mail", "Mail"]];

test("an app's name and a space at the beginning is that app, and the words stay", () => {
  assert.deepEqual(namedApp("photos ", names), { app: "photos", rest: "" });
  assert.deepEqual(namedApp("Mail dog on a beach", names), { app: "mail", rest: "dog on a beach" });
  for (const t of ["photos", "photosynthesis ", "my photos ", ""]) assert.equal(namedApp(t, names), null, t);
});

test("chips leave their apps, and each app is given its own alone", () => {
  const place = { app: "photos", kind: "place", value: "Lisbon" };
  const chips = addChip(addChip([{ app: "mail" }], place), { ...place });
  assert.equal(chips.length, 2);
  assert.equal(appsOf([]), null);
  assert.deepEqual(appsOf(chips), ["mail", "photos"]);
  assert.deepEqual(chipsFor(chips, "photos"), [{ kind: "place", value: "Lisbon" }]);
  assert.deepEqual(chipsFor(chips, "mail"), []);
});

test("the best group is first, and none that is shown moves for a slower one", () => {
  const good = (how, title) => goodness([{ how, title }], "lake");
  assert.ok(good("named", "Lake") < good("named", "lake house") && good("named", "lake house") < good("named", "a lake"));
  assert.ok(good("named", "a lake") < good("said", "Lake") && good("said", "x") < good("looks", "Lake"));
  assert.ok(goodness([], "lake") > good("looks", "x"));
  const order = ["mail", "files", "photos"], of = (l) => l.map((g) => g.app).join();
  const groups = [{ app: "photos", good: 2 }, { app: "mail", good: 3 }, { app: "files", good: 2 }];
  assert.equal(of(inOrder(groups, [], order)), "files,photos,mail");
  assert.equal(of(inOrder(groups, ["mail"], order)), "mail,files,photos");
});

test("how many is the app's own number, or as many as it gave", () => {
  assert.equal(many({ n: 312, hits: [1] }), 312);
  assert.equal(many({ hits: [1, 2] }), 2);
  assert.equal(said(200, true), "200+");
});
