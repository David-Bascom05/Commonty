import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// (the kit's elements need a window: only what this file works out itself is read)
const src = readFileSync(new URL("./import.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { placeOf, told, withPictures } = await import(`data:text/javascript;base64,${Buffer.from(src).toString("base64")}`);

test("a picture is found beside its text, from the top, or by its only name", () => {
  const all = ["V/Home/plan.png", "V/pics/cat.png", "V/a/two.png", "V/b/two.png"];
  assert.equal(placeOf("V/Home.md", "Home/plan.png", all), "V/Home/plan.png");
  assert.equal(placeOf("V/a/x.md", "../pics/cat.png", all), "V/pics/cat.png");
  assert.equal(placeOf("V/a/x.md", "pics/cat.png", all), "V/pics/cat.png");
  assert.equal(placeOf("V/Home.md", "cat.png", all), "V/pics/cat.png");
  assert.equal(placeOf("V/Home.md", "two.png", all), null, "two of that name: neither");
  assert.equal(placeOf("V/a/x.md", "../../../etc/cat.jpg", all), null);
});

test("what did not come in stands under its reason", () => {
  assert.deepEqual(told({ made: 1, had: 0, out: [{ path: "a", why: "x" }, { path: "b", why: "y" }, { path: "c", why: "x" }] }),
    { head: "1 page came in.", groups: [{ why: "x", names: ["a", "c"] }, { why: "y", names: ["b"] }] });
  assert.equal(told({ made: 0, had: 2, out: [] }).head, "2 pages were here already and stay as they are.");
  assert.equal(told({ made: 3, had: 0, out: [], stopped: true, left: 4 }).head, "3 pages came in. Stopped with 4 pages to go. Import the folder again to go on.");
});

test("one picture that fails leaves the page and the others", async () => {
  const asked = [], out = [];
  const ask = async (a) => {
    asked.push(a);
    if (a.do === "file_put") { if (a.name === "bad.png") throw new Error("no room"); return { name: `kept/${a.name}`, size: 1 }; }
    return a.files ? { id: "p" } : { id: "p", wants: [{ at: 0, name: "bad.png", path: "bad.png", picture: true }, { at: 1, name: "ok.png", base64: "AA==" }, { at: 2, name: "no.png", path: "no.png", picture: true }, { at: 3, name: "x.pdf", path: "x.pdf" }] };
  };
  const files = new Map([["V/a.md", {}], ["V/bad.png", { name: "bad.png", size: 1 }]]);
  await withPictures(ask, async () => "BB==", { do: "import_page", page: "p" }, files, "V/a.md", out);
  assert.deepEqual(asked.at(-1).files, { 0: null, 1: { name: "kept/ok.png", size: 1 }, 2: null, 3: null });
  assert.deepEqual(out, [{ path: "V/bad.png", why: "no room" }, { path: "no.png in V/a.md", why: "Not in the folder" }]);
});
